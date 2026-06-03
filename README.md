# mini-proxy

A simple HTTP reverse proxy I built in Rust to learn how proxies work under the hood.

It sits between a client and an upstream server — any request you send to it gets forwarded to the upstream, and the response comes back to you. It also tracks some basic stats like request count and latency.

## How to build and run

```bash
cargo build --release

# run with defaults (port 8080, upstream httpbin.org)
cargo run

# or specify your own
cargo run -- --port 9090 --upstream http://httpbin.org
```

## Try it out

```bash
# basic GET — gets forwarded to httpbin
curl http://localhost:8080/get

# POST with JSON body
curl -X POST http://localhost:8080/post \
  -H "Content-Type: application/json" \
  -d '{"hello": "world"}'

# query params work too
curl "http://localhost:8080/get?name=mini-proxy"

# check stats (this one is NOT forwarded, handled locally)
curl http://localhost:8080/proxy-stats
```

Stats response looks like:
```json
{
  "total_requests": 3,
  "total_errors": 0,
  "average_latency_ms": 127.35
}
```

You can also hit `http://localhost:8080/status/500` to see error counting in action.

## Project structure

```
src/
├── main.rs    — CLI args, server setup, accept loop
├── proxy.rs   — request forwarding + routing logic
└── stats.rs   — thread-safe request counters
```

## How this relates to production proxies like NGINX/Cloudflare

This project does the bare minimum of what a reverse proxy does: take a request, forward it, return the response. Real proxies like NGINX, Envoy, or Cloudflare do a *lot* more:

- **TLS termination** — handling HTTPS so backends don't have to
- **Load balancing** — distributing traffic across multiple backends
- **Caching** — storing responses so repeated requests don't hit the backend
- **Rate limiting** — protecting backends from too much traffic
- **Health checks** — detecting when a backend is down and routing around it
- **Streaming** — we buffer the entire body in memory, real proxies stream it chunk by chunk
- **Connection pooling** — we do have a shared client, but production proxies tune pool sizes, timeouts, keep-alive settings, etc.

Basically, mini-proxy is the "hello world" of reverse proxies. It helped me understand the core request-forward-response flow that everything else is built on top of.

## Built with

- [tokio](https://tokio.rs/) — async runtime
- [hyper](https://hyper.rs/) — HTTP library
- [clap](https://docs.rs/clap/) — CLI parsing
- [tracing](https://docs.rs/tracing/) — logging
