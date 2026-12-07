## Why

Browsers use HTTP/2 for every HTTPS site that offers it: one connection, many concurrent requests, compressed headers. A `web` server that only speaks HTTP/1.1 makes browsers open six connections per host and repeat every header in full. With `add-tls-server` the server can negotiate `h2` through ALPN, and with `add-web-streaming` it can write bodies in pieces, so the pieces for HTTP/2 now exist. This is the last item of the web library's known gaps and the largest, so it comes last and stays on the existing `Handler`: no application code changes to get HTTP/2.

## What Changes

- The server negotiates `h2` over TLS (ALPN) and serves each stream as an ordinary request: the same `Handler`, middleware, routing, limits and error mapping; `Request.version` is `HTTP/2`.
- Frame codec (DATA, HEADERS, CONTINUATION, RST_STREAM, SETTINGS, PING, GOAWAY, WINDOW_UPDATE; PRIORITY accepted and ignored; PUSH_PROMISE never sent), HPACK (static and dynamic table, Huffman decoding and encoding), connection and stream flow control in both directions.
- Concurrency per connection: `max_streams` (default 100) concurrent streams, each handler its own task.
- Protection against the known attacks: rapid reset (CVE-2023-44487), CONTINUATION flood, SETTINGS/PING/RST floods, HPACK bombs, header list size (`max_head`).
- Streamed responses and streamed request bodies of `add-web-streaming` work over HTTP/2 (`Writer` writes become DATA frames subject to flow control).
- Graceful stop: `Running.stop()` sends GOAWAY and lets running streams finish for a bounded time.
- A minimal HTTP/2 **client** (opt-in `ClientOptions.http2`, one request per connection) so the library can test itself and programs can talk to HTTP/2-only servers.
- Out of scope, stated: server push, h2c upgrade, prior-knowledge cleartext HTTP/2 on the server, WebSocket over HTTP/2 (RFC 8441), priorities, trailers, multiplexing in the client.
- Apply after `add-tls-server`, `add-web-streaming` and `add-multi-file-std-packages` (standard-library packages are embedded as one file each; that change lets `web` have `hpack.zila` and `http2.zila`).

## Capabilities

### New Capabilities
- `web-http2`: HTTP/2 on the web server (and a minimal client).

### Modified Capabilities
- `web-library`: "Serving HTTPS" now offers `h2` and `http/1.1` through ALPN; limits and keep-alive are said to apply per stream or connection under HTTP/2.

## Impact

- `packages/web/web.zila` or new modules of the `web` package (the file is already 2,000 lines; the package may split into `http2.zila` and `hpack.zila`: `add-multi-file-std-packages` makes that possible).
- `tests/web.rs`, `tests/data/hpack/*` (RFC 7541 appendix vectors), `docs/packages.html`, `docs/examples-web-and-ai.html`, `CHANGELOG.md`, README gap table.
- No compiler change in this change (the one it needs is `add-multi-file-std-packages`).
