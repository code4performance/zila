## Why

Chat, live dashboards, collaborative editing and the streams of model tool servers need a two-way channel on one connection. `use web` has none: a handler returns one response and the connection goes back to the request loop. WebSocket (RFC 6455) is what browsers speak for this, and `add-web-streaming` already gives the server the missing half (a connection that is written to after the head). This change adds the upgrade, the framing and a small `Socket` API, with the safe defaults (origin check, size limits, ping/pong) that hand-written servers usually forget.

## What Changes

- `app.websocket(pattern, handler)`: a route that upgrades a `GET` with `Upgrade: websocket`; the handler receives the `Request` and a `Socket`, and the connection belongs to it until it returns.
- `Socket` API: `recv()`, `send_text`, `send_binary`, `ping`, `close(code, reason)`; messages are reassembled from fragments, text is validated as UTF-8, sends from several tasks never interleave.
- The handshake: version check (`426` with `Sec-WebSocket-Version: 13`), key check, subprotocol negotiation, and an `Origin` check that is **on by default** (same host only; a list can allow others).
- Limits and liveness: `max_message` (default 1 MiB), automatic `pong`, server pings every `ping_interval` (default 30 s) and a `pong_timeout`.
- Middleware runs on the handshake request (authentication, logging), not on frames.
- Client: `web.connect_ws(url)` for `ws://` and `wss://` with masked frames, the same `Socket`.
- `crypto.sha1` (the handshake needs SHA-1 of the key; it is used for nothing else).
- Apply after `add-web-streaming` (shares its connection-writer lock); `wss://` for the server comes with `add-tls-server`.

## Capabilities

### New Capabilities
- `web-websocket`: the WebSocket server upgrade and `Socket`, and the WebSocket client.

### Modified Capabilities
- `crypto-library`: adds `crypto.sha1` (and its streaming form) to the hashes.

## Impact

- `packages/web/web.zila` (route kind, upgrade path in `serve_loop`, frame codec, `Socket`, client connect), `packages/crypto/crypto.zila`.
- `tests/web.rs`, `tests/crypto.rs`-style vectors (no sockets), `docs/packages.html`, `docs/examples-web-and-ai.html`, `examples/`, `CHANGELOG.md`.
- No compiler change.
