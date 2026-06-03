use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use std::convert::Infallible;
use std::time::Instant;
use tracing::{error, info};

use crate::stats::SharedStats;

pub type ProxyClient = Client<HttpConnector, Full<Bytes>>;

/// These headers are specific to the connection between two hops,
/// so we shouldn't forward them to the upstream.
const HOP_BY_HOP_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailers",
    "transfer-encoding",
    "upgrade",
];

/// Creates a reusable HTTP client. Call once at startup, then clone it
/// into each handler (cloning is cheap, they share a connection pool).
pub fn create_http_client() -> ProxyClient {
    Client::builder(TokioExecutor::new()).build_http()
}

/// Routes incoming requests: /proxy-stats is handled locally,
/// everything else is forwarded upstream.
pub async fn handle_request(
    req: Request<Incoming>,
    upstream: &str,
    stats: &SharedStats,
    client: &ProxyClient,
) -> Result<Response<Full<Bytes>>, Infallible> {
    if req.uri().path() == "/proxy-stats" {
        let json = stats.to_json();
        let response = Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(json)))
            .unwrap();
        return Ok(response);
    }

    Ok(forward_upstream(req, upstream, stats, client).await)
}

/// Forwards a request to the upstream server and returns its response.
async fn forward_upstream(
    req: Request<Incoming>,
    upstream: &str,
    stats: &SharedStats,
    client: &ProxyClient,
) -> Response<Full<Bytes>> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = req
        .uri()
        .query()
        .map(|q| format!("?{}", q))
        .unwrap_or_default();

    // Build upstream URI: e.g. "http://httpbin.org" + "/get" + "?foo=bar"
    let upstream_uri_string = format!("{}{}{}", upstream.trim_end_matches('/'), path, query);
    let upstream_uri = match upstream_uri_string.parse::<hyper::Uri>() {
        Ok(uri) => uri,
        Err(err) => {
            error!(upstream_uri = %upstream_uri_string, error = %err, "Bad upstream URI");
            stats.record(0.0, true);
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Failed to construct upstream URI");
        }
    };

    // Read the full request body into memory
    let (parts, body) = req.into_parts();
    let body_bytes = match body.collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(err) => {
            error!(error = %err, "Failed to read request body");
            stats.record(0.0, true);
            return error_response(StatusCode::BAD_REQUEST, "Failed to read request body");
        }
    };

    // Build the upstream request, copying over method + headers
    let mut upstream_req_builder = Request::builder()
        .method(method.clone())
        .uri(upstream_uri);

    // Copy headers but skip hop-by-hop ones and Host (hyper sets Host from the URI)
    for (name, value) in parts.headers.iter() {
        let name_lower = name.as_str().to_lowercase();
        if !HOP_BY_HOP_HEADERS.contains(&name_lower.as_str()) && name_lower != "host" {
            upstream_req_builder = upstream_req_builder.header(name, value);
        }
    }

    let upstream_req = match upstream_req_builder.body(Full::new(body_bytes)) {
        Ok(req) => req,
        Err(err) => {
            error!(error = %err, "Failed to build upstream request");
            stats.record(0.0, true);
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Failed to build upstream request");
        }
    };

    // Send it and measure how long it takes
    let start = Instant::now();
    let upstream_result = client.request(upstream_req).await;
    let latency_ms = start.elapsed().as_secs_f64() * 1000.0;

    match upstream_result {
        Ok(upstream_response) => {
            let status = upstream_response.status();
            let is_error = status.is_server_error();

            info!(
                http.method = %method,
                http.path = %path,
                http.status = status.as_u16(),
                latency_ms = format!("{:.2}", latency_ms),
                "Request completed"
            );

            stats.record(latency_ms, is_error);

            // Read upstream response body
            let (resp_parts, resp_body) = upstream_response.into_parts();
            let resp_bytes = resp_body
                .collect()
                .await
                .map(|collected| collected.to_bytes())
                .unwrap_or_default();

            // Build our response, copying status + headers back
            let mut builder = Response::builder().status(resp_parts.status);
            for (name, value) in resp_parts.headers.iter() {
                let name_lower = name.as_str().to_lowercase();
                if !HOP_BY_HOP_HEADERS.contains(&name_lower.as_str()) {
                    builder = builder.header(name, value);
                }
            }

            builder.body(Full::new(resp_bytes)).unwrap()
        }

        Err(err) => {
            error!(
                http.method = %method,
                http.path = %path,
                error = %err,
                latency_ms = format!("{:.2}", latency_ms),
                "Upstream request failed"
            );

            stats.record(latency_ms, true);

            error_response(
                StatusCode::BAD_GATEWAY,
                &format!("Upstream request failed: {}", err),
            )
        }
    }
}

/// Builds a JSON error response.
fn error_response(status: StatusCode, message: &str) -> Response<Full<Bytes>> {
    let body = serde_json::json!({
        "error": message,
        "status": status.as_u16()
    });

    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}
