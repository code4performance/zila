## Purpose

WebSocket (RFC 6455) for the `web` library: a server route that upgrades a request and hands the connection to a handler as a `Socket`, and a client that opens such a connection, with origin checking, size limits and liveness handling built in.

## ADDED Requirements

### Requirement: Upgrade handshake
`app.websocket(pattern, handler)` SHALL register a route for `GET` that upgrades the connection. The server SHALL answer `101 Switching Protocols` with `Upgrade: websocket`, `Connection: Upgrade` and `Sec-WebSocket-Accept` (the base64 of the SHA-1 of the request key followed by `258EAFA5-E914-47DA-95CA-C5AB0DC85B11`) when the request has `Connection` containing `upgrade`, `Upgrade: websocket` (any case), a `Sec-WebSocket-Key` that decodes to 16 bytes and `Sec-WebSocket-Version: 13`. A request with another version SHALL get `426` with `Sec-WebSocket-Version: 13`; a request missing or breaking any other element SHALL get `400`; a method other than `GET` on the pattern SHALL get `405` with `Allow: GET`. Routing, the `404` and the middleware chain SHALL run for the handshake request as for any other, so a middleware can refuse it with any status or add headers to the `101`. The server SHALL ignore `Sec-WebSocket-Extensions` and never select an extension.

#### Scenario: Accept key
- **WHEN** a client sends the key `dGhlIHNhbXBsZSBub25jZQ==`
- **THEN** the response has `Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=`

#### Scenario: Wrong version
- **WHEN** a client sends `Sec-WebSocket-Version: 8`
- **THEN** the server answers `426` with `Sec-WebSocket-Version: 13`

#### Scenario: Bad key
- **WHEN** a client sends a key that decodes to 10 bytes
- **THEN** the server answers `400`

#### Scenario: Middleware refuses
- **WHEN** an authentication middleware returns `401` for the handshake
- **THEN** the client receives `401` and the handler does not run

#### Scenario: Plain GET on a socket route
- **WHEN** a client sends a `GET` to the route without `Upgrade` headers
- **THEN** the server answers `400`

### Requirement: Origin check
When the handshake request has an `Origin` header, the server SHALL accept it only if its host and port equal those of the request's `Host` header or the origin is in the list `opts.origins` given to `app.websocket_with`; otherwise it SHALL answer `403`. A request without `Origin` SHALL be accepted. `opts.origins = ["*"]` SHALL accept any origin.

#### Scenario: Same origin
- **WHEN** a browser page served from `localhost:8080` opens a socket to `localhost:8080`
- **THEN** the handshake succeeds

#### Scenario: Foreign origin
- **WHEN** the request has `Origin: https://evil.example` and `Host: localhost:8080`
- **THEN** the server answers `403` and the handler does not run

#### Scenario: Allowed origin
- **WHEN** `https://app.example` is in `opts.origins`
- **THEN** a handshake with that origin succeeds

#### Scenario: Non-browser client
- **WHEN** a client sends no `Origin`
- **THEN** the handshake succeeds

### Requirement: Subprotocols
`opts.protocols` SHALL list the subprotocols the server supports in preference order. When the request's `Sec-WebSocket-Protocol` offers any of them the server SHALL select the first of its own list that the client offered and answer with that name alone; when none match it SHALL answer `101` without the header. `socket.protocol()` SHALL return the selected name or empty text. Names that are not HTTP tokens SHALL NOT be echoed.

#### Scenario: Preference
- **WHEN** the server lists `v2, v1` and the client offers `v1, v2`
- **THEN** the response selects `v2` and `socket.protocol()` is `v2`

#### Scenario: No match
- **WHEN** the client offers only `other`
- **THEN** the response has no `Sec-WebSocket-Protocol` header and `protocol()` is empty

### Requirement: Messages
The `Socket` given to the handler SHALL provide `recv()` returning `Message or error` with `kind` (`Text` or `Binary`) and `data`, `send_text(s)`, `send_binary(data)`, `ping(data)` and `close(code, reason)`. Fragmented messages SHALL be reassembled so `recv` returns whole messages. Text messages SHALL be valid UTF-8 and `recv` SHALL never return invalid text. Calls to `send_*` from different tasks SHALL NOT interleave frames, even while another task waits in `recv`. Frames of the server SHALL NOT be masked. Payloads of any length up to `max_message` SHALL be accepted (lengths below 126, up to 65535 and above).

#### Scenario: Echo
- **WHEN** a client sends the text `hello` and the handler echoes it
- **THEN** the client receives the text message `hello`

#### Scenario: Fragments
- **WHEN** a client sends `hel` as a text frame without FIN and `lo` as a continuation with FIN
- **THEN** `recv` returns one text message `hello`

#### Scenario: Large message
- **WHEN** a client sends a 70000 byte binary message
- **THEN** `recv` returns those bytes

#### Scenario: Concurrent senders
- **WHEN** two tasks each send 1000 messages while the handler task waits in `recv`
- **THEN** the client receives 2000 intact messages

#### Scenario: Frame sent with the handshake
- **WHEN** a client writes its upgrade request and a masked text frame `hi` in one packet
- **THEN** the handler's first `recv` returns the text message `hi`

### Requirement: Protocol errors close the connection
The server SHALL send a close frame and close the connection with the code `1002` when a client frame is not masked, has reserved bits set, has an unknown opcode, is a control frame longer than 125 bytes or fragmented, is a continuation without a started message, starts a new data message while one is incomplete, or declares a 64-bit length with the high bit set; with `1007` when text is not valid UTF-8 (at the first invalid byte, also across fragments); and with `1009` when a message exceeds `max_message` (default 1 MiB), detected from the declared length before the payload is read where possible. `recv` SHALL then fail with an error of kind `web.SocketClosed`.

#### Scenario: Unmasked frame
- **WHEN** a client sends a text frame without the mask bit
- **THEN** the server sends a close frame with code `1002` and closes

#### Scenario: Invalid UTF-8
- **WHEN** a client sends a text frame with the bytes `FF FE`
- **THEN** the server closes with `1007`

#### Scenario: Too big
- **WHEN** a client declares a 2 MiB frame to a server with the default `max_message`
- **THEN** the server closes with `1009` without reading the payload

#### Scenario: Fragmented control frame
- **WHEN** a client sends a ping without FIN
- **THEN** the server closes with `1002`

### Requirement: Ping, pong and liveness
A ping from the peer SHALL be answered with a pong carrying the same payload without reaching the handler. The server SHALL send a ping every `ping_interval` (default 30 s; `0` disables) and SHALL drop a connection from which no frame arrived within `ping_interval` plus `pong_timeout` (default 10 s), making `recv` fail with an error of kind `Timeout`. `socket.drain()` SHALL start reading and discarding messages while handling control frames, for handlers that only send.

#### Scenario: Pong
- **WHEN** a client sends a ping with payload `x`
- **THEN** it receives a pong with payload `x` and the handler sees nothing

#### Scenario: Dead peer
- **WHEN** a client stops answering and sending
- **THEN** after `ping_interval + pong_timeout` the connection is dropped and the handler's `recv` fails with `Timeout`

#### Scenario: Send-only handler
- **WHEN** a handler that only sends calls `socket.drain()` and the client answers pings
- **THEN** the connection stays open

### Requirement: Closing
`socket.close(code, reason)` SHALL send a close frame with that code (`1000`, `1001`, `1003`, `1008`, `1011` and `3000` to `4999` are valid; other codes SHALL return an `InvalidInput` error) and a reason of at most 123 bytes (longer text is cut at a character boundary), then wait up to `close_timeout` (default 5 s) for the peer's close frame and close the connection. When the peer closes first the server SHALL answer with a close frame carrying the same code, `recv` SHALL fail with `web.SocketClosed` and `socket.close_code()` SHALL return the peer's code and `close_reason()` its reason; a connection that drops without a close frame SHALL make `recv` fail with an error of kind `Io` and `close_code()` return `1006`. When the handler returns the server SHALL close with `1000` if it has not yet. `Running.stop()` SHALL close open sockets with `1001`.

#### Scenario: Client closes
- **WHEN** a client sends a close frame with `1000` and `bye`
- **THEN** `recv` fails with `web.SocketClosed`, `close_code()` is `1000`, `close_reason()` is `bye`, and the client receives a close frame with `1000`

#### Scenario: Invalid code
- **WHEN** a handler calls `close(1005, "")`
- **THEN** the call returns an `InvalidInput` error and nothing is sent

#### Scenario: Abrupt drop
- **WHEN** a client's TCP connection is reset
- **THEN** `recv` fails with `Io` and `close_code()` is `1006`

#### Scenario: Server stop
- **WHEN** `Running.stop()` is called with a socket open
- **THEN** the client receives a close frame with `1001`

### Requirement: Connections and timeouts after the upgrade
An upgraded connection SHALL count against `max_connections` until it ends. After the upgrade the idle and read timeouts SHALL NOT apply; `write_timeout` SHALL apply to each write, and a write that times out SHALL drop the connection.

#### Scenario: Limit
- **WHEN** `max_connections` is 2 and two sockets are open
- **THEN** a third connection gets `503`

#### Scenario: Quiet socket
- **WHEN** a socket is silent for longer than `idle_timeout` but answers pings
- **THEN** it stays open

### Requirement: WebSocket client
`web.connect_ws(url, opts)` SHALL return `Socket or error` for `ws://` and `wss://` URLs (`wss://` over `tls` with the same certificate and host name validation as `web.get`, which cannot be turned off). It SHALL send a random 16 byte key, extra headers from `opts.headers` and the subprotocols of `opts.protocols`, SHALL accept only `101` with correct `Upgrade`, `Connection` and `Sec-WebSocket-Accept` (any other answer is an error that names the problem and carries the status), SHALL NOT follow redirects, and SHALL mask every frame it sends with a fresh random 4 byte key. The `Socket` it returns SHALL have the same methods as the server's, and a frame from the server that is masked SHALL close the connection with `1002`.

#### Scenario: Echo round trip
- **WHEN** a program connects to a local echo server and sends `hi`
- **THEN** `recv` returns the text `hi`

#### Scenario: Refused handshake
- **WHEN** the server answers `403`
- **THEN** `connect_ws` returns an error that includes the status `403`

#### Scenario: Wrong accept key
- **WHEN** a server answers `101` with a wrong `Sec-WebSocket-Accept`
- **THEN** `connect_ws` returns an error that names the header

#### Scenario: Masking
- **WHEN** a raw server inspects the frames of a client made by `connect_ws`
- **THEN** every frame has the mask bit set and the keys differ between frames
