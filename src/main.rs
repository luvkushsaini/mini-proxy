use clap::Parser;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tracing::info;

mod proxy;
mod stats;

/// CLI arguments — parsed automatically by clap.
#[derive(Parser, Debug)]
#[command(name = "mini-proxy")]
#[command(version)]
#[command(about = "A beginner-friendly HTTP reverse proxy in Rust")]
struct Args {
    /// Local port to listen on
    #[arg(long, default_value_t = 8080)]
    port: u16,

    /// Upstream server to forward requests to
    #[arg(long, default_value = "http://httpbin.org")]
    upstream: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Set up structured logging (controlled by RUST_LOG env var, defaults to "info")
    tracing_subscriber::fmt()
        .with_target(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();

    // Fail fast if the upstream URL looks wrong
    if !args.upstream.starts_with("http://") && !args.upstream.starts_with("https://") {
        eprintln!(
            "Error: --upstream must start with http:// or https:// (got: {})",
            args.upstream
        );
        std::process::exit(1);
    }

    // Shared state — cloning these is cheap (Arc internally)
    let stats = stats::SharedStats::new();
    let client = proxy::create_http_client();

    let addr = SocketAddr::from(([0, 0, 0, 0], args.port));
    let listener = TcpListener::bind(addr).await?;

    info!(port = args.port, upstream = %args.upstream, "mini-proxy is listening");
    println!(
        "🚀 mini-proxy listening on :{}, forwarding to {}",
        args.port, args.upstream
    );

    // Main accept loop — one tokio task per TCP connection
    loop {
        let (stream, remote_addr) = listener.accept().await?;

        let upstream = args.upstream.clone();
        let stats = stats.clone();
        let client = client.clone();

        tokio::task::spawn(async move {
            let io = TokioIo::new(stream);

            let service = service_fn(move |req| {
                let upstream = upstream.clone();
                let stats = stats.clone();
                let client = client.clone();
                async move { proxy::handle_request(req, &upstream, &stats, &client).await }
            });

            if let Err(err) = http1::Builder::new().serve_connection(io, service).await {
                let error_msg = err.to_string();
                if !error_msg.contains("connection closed")
                    && !error_msg.contains("connection reset")
                {
                    tracing::error!(
                        remote_addr = %remote_addr,
                        error = %err,
                        "Error serving connection"
                    );
                }
            }
        });
    }
}
