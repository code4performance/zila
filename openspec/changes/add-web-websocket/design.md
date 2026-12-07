## Context

`serve_loop` owns the connection and runs one request at a time; after `add-web-streaming` it can write a response after the head and has a writer lock per response. `Source` already reads from plain or TLS connections. `ClientOptions` and `parse_url` exist for `http`/`https`. See proposal.md.

## Goals / Non-Goals

**Goals:**
- Conformance to RFC 6455 where browsers and common clients are affected (the Autobahn suite's core cases are the acceptance test, run by the maintainer).
- A `Socket` that is hard to misuse: no interleaved frames, no unbounded memory, no silent half-open connections.

**Non-Goals:**
- `permessage-deflate` and other extensions (the server never accepts an extension offer).
- WebSocket over HTTP/2 (RFC 8441): the server does not advertise `SETTINGS_ENABLE_CONNECT_PROTOCOL`.
- A broadcast hub or rooms: programs use channels (`channel`) and tasks; a hub is a library on top.
- Automatic reconnection in the client.

## Decisions

**D1. A route kind, not a response kind.** `app.websocket(pattern, h)` registers a route flagged as an upgrade. Routing, `404`/`405` and the middleware chain run as for any `GET`; the chain's final handler (a built-in) validates the handshake and returns a `101` response carrying a takeover function. The takeover is not a new kind of `Response`: it is the body producer of `add-web-streaming` (the same field of `Response`), run with the connection's read side as well as its writer, so `res.is_stream()` is true for the `101` and a middleware that skips streams (compression, caching) skips it too. `serve_loop` sends the head, then calls the takeover with the connection's `Source` **with its buffer intact** (a client may send its first frame in the same packet as the upgrade request, and those bytes are already buffered), and does not return to the request loop until the takeover finishes; afterwards the connection is closed. Middleware therefore authenticates the handshake (cookies, bearer tokens) and can refuse with any status. Alternative rejected: a bare `app.upgrade(...)` hook outside routing — loses middleware.

**D2. Handshake validation.** Method `GET`, `Connection` contains `upgrade`, `Upgrade` is `websocket` (case-insensitive), `Sec-WebSocket-Key` decodes to exactly 16 bytes, `Sec-WebSocket-Version: 13` (anything else: `426` plus `Sec-WebSocket-Version: 13`). Missing or wrong pieces are `400`; non-`GET` is `405`. `Sec-WebSocket-Accept = base64(sha1(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"))`. The `Sec-WebSocket-Extensions` request header is ignored (no extension is ever accepted).

**D3. Origin check by default.** Cross-site WebSocket hijacking is the standard attack: a browser lets any page open a socket to any host with the user's cookies. When an `Origin` header is present, it must match the `Host` header (scheme-agnostic, host and port) or be in `opts.origins`; otherwise `403`. A request without `Origin` (non-browser clients) is allowed. `opts.origins = ["*"]` allows all and is spelled out in the docs as dangerous with cookie authentication. Alternative rejected: allow by default and document — the failure is silent and exploitable.

**D4. Subprotocols.** `opts.protocols` lists what the server supports in preference order; the first one the client offered in `Sec-WebSocket-Protocol` is selected and echoed; if the client offered some and none match, the handshake succeeds without the header (RFC says the client then decides); `socket.protocol()` says which. A protocol token is validated (`token` characters) before it is echoed.

**D5. Frame codec.** Parse on the connection's `Source` buffer. Rules enforced (each is a close code, see spec): client frames must be masked (`1002`), reserved bits zero (`1002`), unknown opcodes (`1002`), control frames at most 125 bytes and not fragmented (`1002`), continuation without start and a new data frame during a fragmented message (`1002`), text must be valid UTF-8 (`1007`, checked incrementally across fragments so the error appears at the first bad byte), a message above `max_message` (`1009`, detected from the length field before reading the payload for single frames and while accumulating for fragments). The 64-bit length with the high bit set is `1002`. Server frames are never masked; the client's are, with a fresh random 4-byte key from `crypto.random` per frame.

**D6. `Socket` API.** `recv() -> Message or error` where `Message` is `{ kind: Text | Binary, data: text }`; `send_text(s)`, `send_binary(s)`, `ping(data)`, `close(code, reason)`. Pings are answered by the library with a pong carrying the same payload, never surfaced to `recv`; pongs reset the liveness timer. `recv` fails with an error of kind `web.SocketClosed` once the peer closed (clean `1000`/`1001` or any close frame, with `code` and `reason` available through `socket.close_code()`), and with `Io` when the connection dropped without a close frame (`1006`). Sends are serialized through one writer lock, so tasks may call `send_*` concurrently while another task is blocked in `recv` (the pattern a chat server needs). `close` sends the close frame, then waits up to `close_timeout` (default 5 s) for the peer's close before dropping the connection. Control-frame payload and reason are bounded at 123 bytes (longer reasons are truncated at a character boundary).

**D7. Liveness.** A timer task sends a ping every `ping_interval` (default 30 s; `0` disables) and, if no frame of any kind arrived within `ping_interval + pong_timeout` (default 10 s), drops the connection (a close frame cannot be delivered to a dead peer) and makes `recv` fail with an error of kind `Timeout`. The idle and read timeouts of the HTTP loop do not apply after the upgrade; `write_timeout` applies to each write.

**D8. Connection accounting.** An upgraded connection still counts against `max_connections`. `Running.stop()` closes sockets with `1001` (going away) after letting handlers see the failure of their next `recv`.

**D9. The client.** `web.connect_ws(url, opts)` accepts `ws://` and `wss://`, performs the handshake with a random 16-byte key, verifies `101`, `Upgrade`, `Connection` and `Sec-WebSocket-Accept` (any mismatch is an error naming it), supports `opts.protocols` and extra headers (for authentication), no redirects. `wss://` uses `tls` with the same non-optional certificate validation as `web.get`.

**D10. `crypto.sha1`.** Added next to `md5` in the same style (one-shot and streaming `Sha1`), documented as legacy: only for protocol compatibility (WebSocket, and later others), never for new security uses. Test vectors from FIPS 180-4 and RFC 3174.

## Risks / Trade-offs

- [Autobahn is large and not part of the repository] → the maintainer runs it by hand before archiving; the repository's tests cover each close code with raw frames.
- [Cross-site hijacking if someone sets `origins = ["*"]`] → named dangerous in the docs and in the field's comment.
- [A handler that only sends never reads, so pongs and close frames would go unseen and the liveness timer would drop the connection] → `socket.drain()` starts a reader task that discards messages and handles control frames; the docs say send-only handlers call it.
- [Memory: many large fragmented messages] → `max_message` per connection and `max_connections`.

## Migration Plan

Additive; no existing API changes.
