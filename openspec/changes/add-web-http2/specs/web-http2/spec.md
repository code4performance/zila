## Purpose

HTTP/2 (RFC 9113 with HPACK, RFC 7541) for the `web` server over TLS, mapped onto the same handlers and middleware as HTTP/1.1, with flow control and protection against the published denial-of-service attacks, plus a minimal opt-in HTTP/2 client.

## ADDED Requirements

### Requirement: Negotiation
A server with `app.tls` SHALL offer `h2` and `http/1.1` through ALPN unless `app.http2` is `false`, and SHALL serve a connection that selected `h2` as HTTP/2 and any other as HTTP/1.1. The server SHALL NOT accept HTTP/2 without TLS (no h2c, no `Upgrade: h2c`, no prior-knowledge cleartext). A connection that selected `h2` and does not begin with the client connection preface SHALL be closed with `GOAWAY` and `PROTOCOL_ERROR`. The server's first frame SHALL be a `SETTINGS` frame.

#### Scenario: Browser-style negotiation
- **WHEN** a client offers `h2, http/1.1` to an HTTPS server
- **THEN** the connection is served as HTTP/2 and the handler sees `req.version` equal to `HTTP/2`

#### Scenario: HTTP/1.1 client
- **WHEN** a client offers only `http/1.1`
- **THEN** the same routes are served over HTTP/1.1

#### Scenario: Disabled
- **WHEN** `app.http2 = false`
- **THEN** a client that offers `h2` is served over HTTP/1.1

#### Scenario: Cleartext
- **WHEN** a client sends the HTTP/2 preface to a plain HTTP server
- **THEN** the server answers as it would to any malformed HTTP/1.1 request (`400`) and does not speak HTTP/2

#### Scenario: Bad preface
- **WHEN** a client that selected `h2` sends `GET / HTTP/1.1`
- **THEN** the server sends `GOAWAY` with `PROTOCOL_ERROR` and closes

### Requirement: Requests and responses
Each stream SHALL be handled as one request by the same routing, middleware, handler, limits and error mapping as HTTP/1.1. `:method`, `:path`, `:scheme` and `:authority` SHALL fill `method`, `path`/`raw_path`/`query`, `secure` and the `host` header; repeated header fields SHALL be joined with `, ` and `cookie` fields with `; `. The response status SHALL be sent as `:status`; the headers `Connection`, `Transfer-Encoding`, `Keep-Alive`, `Upgrade` and `Proxy-Connection` SHALL NOT be sent; each cookie of the response SHALL be its own `set-cookie` field. Response header names SHALL be sent in lower case. A response to `HEAD` SHALL have no DATA.

#### Scenario: Plain request
- **WHEN** a client sends `GET /users/42?x=1` and the route `/users/:id` returns the parameter and the query value
- **THEN** the response has status `200` and the body `42 1`

#### Scenario: Cookies joined
- **WHEN** a client sends two `cookie` fields `a=1` and `b=2`
- **THEN** `req.cookie("a")` is `1` and `req.cookie("b")` is `2`

#### Scenario: Several set-cookie
- **WHEN** a handler returns two cookies
- **THEN** the client receives two `set-cookie` header fields

#### Scenario: Connection header
- **WHEN** a handler returns a response with `Connection: close`
- **THEN** the response sent does not contain a `connection` field

#### Scenario: Host and authority disagree
- **WHEN** a request has `:authority` `a.example` and `host` `b.example`
- **THEN** the server answers `400`

### Requirement: Multiplexing
A connection SHALL carry up to `max_streams` (default 100, advertised as `SETTINGS_MAX_CONCURRENT_STREAMS`) concurrent streams, each handled in its own task, and responses SHALL be sent in the order they finish, not the order requests arrived. A HEADERS frame that would exceed the limit SHALL be answered with `RST_STREAM` `REFUSED_STREAM`. A slow handler SHALL NOT delay other streams of the connection.

#### Scenario: Out of order
- **WHEN** a client sends a request to a route that sleeps 500 ms and then one to a fast route on the same connection
- **THEN** the fast response arrives first

#### Scenario: A hundred streams
- **WHEN** a client opens 100 concurrent streams to a route that sleeps 100 ms
- **THEN** all 100 are answered correctly in about 100 ms of total time

#### Scenario: Over the limit
- **WHEN** a client opens 101 concurrent streams
- **THEN** the 101st is reset with `REFUSED_STREAM` and the other 100 complete

### Requirement: Header compression
The server SHALL implement HPACK: the static table, a dynamic table limited to the size the server advertises (4096 bytes by default) whatever the peer asks for, Huffman decoding and encoding, and integers and strings bounded so that overlong or overflowing values are a `COMPRESSION_ERROR` connection error. Headers named `set-cookie`, `cookie` and `authorization` SHALL be encoded as never indexed. The decoded header list size (name length plus value length plus 32 per field) SHALL be limited by `max_head`; above it the stream SHALL be answered `431` while the whole header block is still decoded so that the table stays consistent.

#### Scenario: RFC vectors
- **WHEN** the header blocks of RFC 7541 appendix C.3 to C.6 are decoded in sequence
- **THEN** the header lists and dynamic table states equal those in the RFC

#### Scenario: Encoder round trip
- **WHEN** the server encodes a header list and the test decoder decodes it, repeated 1000 times with changing values
- **THEN** every list is equal

#### Scenario: Invalid integer
- **WHEN** a header block contains an integer with 20 continuation bytes
- **THEN** the server closes the connection with `GOAWAY` and `COMPRESSION_ERROR`

#### Scenario: Huge headers
- **WHEN** a request's decoded headers exceed `max_head`
- **THEN** the client receives `431` for that stream and later requests on the connection still work

### Requirement: Flow control
The server SHALL implement stream-level and connection-level flow control in both directions. It SHALL advertise an initial stream window of 1 MiB and raise the connection window to 16 MiB, return window credit for request body bytes only as the application reads them (streamed routes) or as they are buffered within `max_body` (buffered routes), never send DATA beyond the peer's windows or larger than the peer's maximum frame size, and make a producer's write wait while a window is empty. A `WINDOW_UPDATE` that would raise a window above 2^31-1 SHALL be a stream error (on stream 0: a connection error) `FLOW_CONTROL_ERROR`. A stream whose peer leaves its window at zero for longer than `write_timeout` while data waits SHALL be reset with `CANCEL`.

#### Scenario: Large response, small window
- **WHEN** a client with an initial window of 65535 downloads a 5 MiB response and sends `WINDOW_UPDATE` as it reads
- **THEN** it receives all 5 MiB intact and the server never sends more than the window allows

#### Scenario: Large upload to a streamed route
- **WHEN** a client uploads 50 MiB to a streaming route whose handler reads slowly
- **THEN** the server's buffered data stays within the stream window and the upload completes

#### Scenario: Window overflow
- **WHEN** a client sends a `WINDOW_UPDATE` that makes the connection window exceed 2^31-1
- **THEN** the server closes with `GOAWAY` and `FLOW_CONTROL_ERROR`

#### Scenario: Blocked peer
- **WHEN** a client never raises its window while a response waits
- **THEN** after `write_timeout` that stream is reset with `CANCEL` and the other streams continue

### Requirement: Streaming over HTTP/2
Streamed responses (`web.stream`, `web.sse`, `web.send_file`) SHALL be sent as DATA frames as the producer writes, with `END_STREAM` on the last, and streamed request bodies (`req.body_reader()`) SHALL be read from DATA frames. An error returned by a producer SHALL reset the stream with `INTERNAL_ERROR` instead of ending it cleanly. A client `RST_STREAM` SHALL make the producer's next write fail and the handler's next read fail. Server-sent events SHALL keep their heartbeat.

#### Scenario: SSE
- **WHEN** a client reads an SSE route over HTTP/2 and the producer writes an event every 100 ms
- **THEN** each event arrives within about 100 ms of being written

#### Scenario: Producer error
- **WHEN** a producer returns an error after writing a piece
- **THEN** the client sees `RST_STREAM` with `INTERNAL_ERROR` for that stream and the connection stays open

#### Scenario: Client cancels
- **WHEN** a client sends `RST_STREAM` `CANCEL` during a long download
- **THEN** the producer's next write fails and its task ends

### Requirement: Protocol errors
The server SHALL treat as **stream errors** (`RST_STREAM` `PROTOCOL_ERROR`, or `400` when the request is complete enough to be answered): upper-case header names, connection-specific headers, a `te` other than `trailers`, missing or repeated pseudo-headers, pseudo-headers after regular headers, an empty `:path`, and a `content-length` that disagrees with the DATA received. It SHALL treat as **connection errors** (`GOAWAY` with the code, then close): frames longer than the maximum frame size (`FRAME_SIZE_ERROR`), a stream id that decreases or reuses a closed id for HEADERS, frames that need a stream sent on stream 0 and the reverse, `SETTINGS` with an invalid value, a header block that is not completed by CONTINUATION frames, and a `PUSH_PROMISE` received from a client. DATA or HEADERS on a stream that is not open SHALL be answered as the RFC says (`STREAM_CLOSED`, as a stream or connection error). The server SHALL never send `PUSH_PROMISE`.

#### Scenario: Upper-case header
- **WHEN** a client sends a request with the header name `X-Test`
- **THEN** the stream is reset with `PROTOCOL_ERROR`

#### Scenario: Oversized frame
- **WHEN** a client sends a frame larger than 16384 bytes
- **THEN** the server closes with `GOAWAY` and `FRAME_SIZE_ERROR`

#### Scenario: Decreasing stream id
- **WHEN** a client opens stream 5 and then stream 3
- **THEN** the server closes with `GOAWAY` and `PROTOCOL_ERROR`

#### Scenario: Content-Length mismatch
- **WHEN** a request declares `content-length: 10` and sends 5 bytes before `END_STREAM`
- **THEN** the stream is reset with `PROTOCOL_ERROR` and the handler does not see a complete request

### Requirement: Denial-of-service limits
The server SHALL answer with `GOAWAY` and `ENHANCE_YOUR_CALM` and close the connection when a peer: sends more than 200 `RST_STREAM` frames in 10 seconds; leaves more than 100 control frames that need an acknowledgement (`SETTINGS`, `PING`) unacknowledged in the send queue; sends more than 10 consecutive empty `DATA` frames without `END_STREAM` on one stream; or sends a header block of more than 32 `CONTINUATION` frames. A stream SHALL count against `max_streams` until its handler task has ended, not until the client resets it. `read_timeout` SHALL limit the time from a stream's first `HEADERS` to its `END_STREAM` (reset with `CANCEL`, `408` when answerable); `idle_timeout` SHALL close, with `GOAWAY` and `NO_ERROR`, a connection with no open streams; and a connection SHALL count against `max_connections`.

#### Scenario: Rapid reset
- **WHEN** a client opens and resets 1000 streams as fast as it can
- **THEN** the server closes the connection with `ENHANCE_YOUR_CALM` after at most 200 resets, and no more than `max_streams` handlers ever run at once

#### Scenario: Ping flood
- **WHEN** a client sends pings without reading the acknowledgements
- **THEN** the server closes with `ENHANCE_YOUR_CALM` once 100 acknowledgements are queued

#### Scenario: Continuation flood
- **WHEN** a client sends HEADERS and then 1000 CONTINUATION frames without END_HEADERS
- **THEN** the server closes with `ENHANCE_YOUR_CALM` and memory use stays bounded by `max_head`

#### Scenario: Slow request
- **WHEN** a client opens a stream, sends HEADERS and never finishes the body
- **THEN** after `read_timeout` the stream is reset and other streams are unaffected

#### Scenario: Idle connection
- **WHEN** a connection has no open streams for longer than `idle_timeout`
- **THEN** the server sends `GOAWAY` with `NO_ERROR` and closes

### Requirement: Graceful stop
`Running.stop()` SHALL send `GOAWAY` with `NO_ERROR` and the last stream id accepted on every HTTP/2 connection, refuse new streams, wait up to `stop_grace` (default 5 s) for running streams to end, and then close the connections. A `GOAWAY` received from the peer SHALL stop new work on that connection and let running streams finish.

#### Scenario: Stop with a running stream
- **WHEN** `stop()` is called while a handler needs 1 s to finish
- **THEN** the client receives `GOAWAY`, the response completes, and the connection then closes

#### Scenario: Stop with a stuck stream
- **WHEN** a handler runs longer than `stop_grace`
- **THEN** the connection is closed after `stop_grace`

### Requirement: Minimal HTTP/2 client
With `ClientOptions.http2` set to `true` (default `false`), `web.request_with` over `https://` SHALL offer `h2` and `http/1.1` through ALPN and, when `h2` is selected, send the client preface and `SETTINGS`, send the request on stream 1, return the response (status, headers, cookies, body, limited by `max_response`), update flow-control windows as it reads, and close the connection with `GOAWAY`. It SHALL follow redirects under the same policy as HTTP/1.1, with one connection per request. When `http/1.1` is selected it SHALL behave exactly as the HTTP/1.1 client. Certificate and host name validation cannot be turned off.

#### Scenario: Against the local server
- **WHEN** a program starts a local HTTPS server and calls `web.request_with` with `http2` on
- **THEN** the handler sees `req.version` equal to `HTTP/2` and the client gets the response

#### Scenario: Fallback
- **WHEN** the server selects `http/1.1`
- **THEN** the request completes over HTTP/1.1 with the same result

#### Scenario: Default unchanged
- **WHEN** `http2` is not set
- **THEN** the client offers only `http/1.1`

### Requirement: Same behavior on Windows and Linux
HTTP/2 SHALL behave identically on Windows and Linux, since it is written on `tls`, `net` and `task` only.

#### Scenario: Same program, same output
- **WHEN** a program that serves two routes over HTTP/2 and queries them with the HTTP/2 client is built for Windows and Linux and run
- **THEN** both print the same text
