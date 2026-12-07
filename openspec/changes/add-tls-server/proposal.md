## Why

`use tls` only connects: a Zila Lang program can be an HTTPS client but not an HTTPS server, so `web` cannot serve `https://`, browsers refuse features that need a secure context, and HTTP/2 (`add-web-http2`) has nothing to negotiate on. The README lists "TLS: server side, `close_notify`, a buffered reader" as a known gap. This change closes all three, on both targets, and lets `web` serve HTTPS.

## What Changes

- `tls.server_config(cert_file, key_file, opts)` loads a PEM certificate chain and private key and returns a `ServerConfig`; `tls.accept(raw, config)` runs the server handshake on an accepted `net.Conn` and returns the same `tls.Conn` the client uses.
- Server-side ALPN: `opts.alpn` is the server's preference list; `conn.protocol()` says what was selected.
- `close_notify`: `conn.close()` sends it on both sides; a received `close_notify` is a clean end (`read` returns empty text); a connection that ends without one is an error (truncation), which `web` uses to tell a complete body from a cut one.
- A buffered reader and writer over `tls.Conn` (`conn.reader()`, `conn.writer()`), the same shape as `net.Conn`'s, so `bufio` code works on both.
- `web`: `app.tls(cert_file, key_file)` makes the server speak HTTPS; `Running.scheme`; `Request.secure`.
- Test fixtures: a private CA and a `localhost`/`127.0.0.1` server certificate under `tests/data/tls/`, trusted through the client's existing `ca_file` option.

## Capabilities

### New Capabilities
- `tls-server`: server-side TLS (configuration, accept, ALPN, `close_notify`, buffered reader/writer).

### Modified Capabilities
- `web-library`: ADDED requirement for serving HTTPS.

## Impact

- `packages/tls/tls.zila` (Windows, SChannel) and `packages/tls/linux/tls.zila` (OpenSSL 3 through memory buffers); `packages/web/web.zila` (`Source` already can wrap a `tls.Conn`).
- `tests/tls.rs`, `tests/web.rs`, `tests/data/tls/*` (fixtures), `docs/packages.html`, `docs/examples-web-and-ai.html`, `CHANGELOG.md`, README gap table.
- No compiler change. Needs no new package; on Linux `libssl.so.3` as before (the dynamic-linking rule of `tls-client` already covers it).
