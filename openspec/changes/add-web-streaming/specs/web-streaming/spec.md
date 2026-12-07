## Purpose

Streaming in the `web` library: responses written piece by piece, server-sent events, files sent with range support, request bodies and uploads read without loading them into memory, and a client that reads a response as it arrives.

## ADDED Requirements

### Requirement: Streamed responses
`web.stream(status, content_type, producer)` SHALL return a `Response` whose body is written by `producer`, a function taking a `Writer` and returning `error`. After the middleware chain returns, the server SHALL send the status line and headers, then run the producer. On HTTP/1.1, with no `Content-Length` header on the response, the body SHALL be sent with `Transfer-Encoding: chunked`, one chunk per `w.write(text)`, sent to the connection before `write` returns. When the producer returns without error the server SHALL send the final chunk and keep the connection alive if keep-alive applies; when it returns an error the server SHALL log it and close the connection without the final chunk. For HTTP/1.0 and `Connection: close` requests the body SHALL be delimited by closing the connection. `w.closed()` SHALL be true once a write has failed or the peer has closed. A response with `Content-Length` set by the producer's headers SHALL be sent without chunking, and the server SHALL close the connection if the producer writes a different number of bytes.

#### Scenario: Pieces arrive as written
- **WHEN** a producer writes `a`, waits 200 ms, writes `b`, and a client reads the response
- **THEN** the client receives chunk `a` before the producer writes `b`, and the body is `ab`

#### Scenario: Keep-alive after a stream
- **WHEN** a client makes a request answered by a stream that finishes, then a second request on the same connection
- **THEN** the second request is answered on that connection

#### Scenario: Producer error
- **WHEN** a producer returns an error after writing `a`
- **THEN** the client sees the body end without the final chunk (a truncation error) and the error is logged

#### Scenario: Client leaves
- **WHEN** a client closes the connection while a producer is writing in a loop
- **THEN** a `write` returns an error within `write_timeout` and the producer ends

#### Scenario: Middleware runs first
- **WHEN** a middleware adds a header to a streamed response
- **THEN** the client receives that header with the stream

### Requirement: Stream timeouts and limits
For a streamed response `write_timeout` SHALL apply to each write and there SHALL be no limit on the total duration. The idle timeout SHALL NOT apply while a stream runs. A streaming connection SHALL count against `max_connections`. Stopping the server SHALL make the next write of every running producer fail.

#### Scenario: Stalled reader
- **WHEN** a client stops reading a stream so that the socket buffer fills
- **THEN** after `write_timeout` the write fails and the connection is closed, while other clients keep being served

#### Scenario: Long stream
- **WHEN** a producer writes one piece per second for longer than `read_timeout` and `idle_timeout`
- **THEN** the stream continues to the end

#### Scenario: Server stop
- **WHEN** `Running.stop()` is called while producers are waiting to write
- **THEN** their next write returns an error

### Requirement: Server-sent events
`web.sse(producer)` SHALL return a streamed response with `Content-Type: text/event-stream`, `Cache-Control: no-cache` and `X-Accel-Buffering: no`, whose producer receives an `EventWriter` with `event(data)`, `named(name, data)`, `id(value)`, `retry(ms)` and `comment(text)`. An event SHALL be written in the `field: value` line format ended by a blank line, with every line of multi-line data on its own `data:` line. `id`, `named` names and comments SHALL be rejected with an `InvalidInput` error when they contain `\r` or `\n`. When the producer has written nothing for `sse_heartbeat` (default 15 s) the server SHALL write a `: ping` comment line. `req.last_event_id()` SHALL return the `Last-Event-ID` header as `text?`.

#### Scenario: Event format
- **WHEN** a producer calls `named("tick", "1\n2")` then `id("7")`
- **THEN** the client receives `event: tick\ndata: 1\ndata: 2\n\n` and an id line

#### Scenario: Heartbeat
- **WHEN** a producer waits longer than `sse_heartbeat` between events
- **THEN** the client receives `: ping` during the wait

#### Scenario: Resume
- **WHEN** a client reconnects with `Last-Event-ID: 41`
- **THEN** `req.last_event_id()` is `41`

#### Scenario: Newline in a name
- **WHEN** a producer calls `named("a\nb", "x")`
- **THEN** the call returns an `InvalidInput` error and nothing is written

### Requirement: Sending files
`web.send_file(req, path)` SHALL return `Response or error` that streams the file in pieces without reading it whole, with `Content-Length`, `Accept-Ranges: bytes` and a `Content-Type` chosen from the file extension (`application/octet-stream` when unknown). A `Range: bytes=a-b`, `a-` or `-n` header for one satisfiable range SHALL be answered `206` with `Content-Range` and only those bytes; an unsatisfiable range SHALL be answered `416` with `Content-Range: bytes */size`; a malformed range or one with several ranges SHALL be ignored and the whole file sent with `200`. `HEAD` SHALL send the headers only. A missing file SHALL be an error of kind `NotFound`. `web.safe_join(root, relative)` SHALL return the path of `relative` inside `root` or an error of kind `InvalidInput` when it contains `..` segments that leave `root`, is absolute, has a drive letter, contains `NUL`, or contains a backslash on Windows that would leave `root`.

#### Scenario: Whole file
- **WHEN** a client requests a 10 MiB file
- **THEN** the response has `Content-Length: 10485760`, and the server's memory use does not grow by the file size

#### Scenario: Range
- **WHEN** a client sends `Range: bytes=100-199`
- **THEN** the response is `206`, `Content-Range: bytes 100-199/SIZE` and 100 bytes

#### Scenario: Suffix range
- **WHEN** a client sends `Range: bytes=-10` for a 50 byte file
- **THEN** the response is `206` with the last 10 bytes

#### Scenario: Unsatisfiable
- **WHEN** a client sends `Range: bytes=900-` for a 50 byte file
- **THEN** the response is `416`

#### Scenario: Traversal
- **WHEN** a program calls `web.safe_join("/srv/www", "../etc/passwd")`
- **THEN** it returns an `InvalidInput` error

#### Scenario: Missing
- **WHEN** `send_file` is called for a path that does not exist
- **THEN** the client receives `404`

### Requirement: Streamed request bodies
`app.post_stream`, `app.put_stream`, `app.patch_stream` and `app.on_stream(method, pattern, h)` SHALL register routes whose request body is not buffered: the handler SHALL run as soon as the head is parsed, `req.body` SHALL be empty, and `req.body_reader()` SHALL return a `BodyReader` with `read(max)` (up to `max` bytes, empty text at the end of the body), `read_all(limit)` (the rest, failing with `web.TooLarge` above `limit`) and `remaining()` (the bytes still to come when known, such as the rest of a `Content-Length` body, or -1 for a chunked body: the language has no optional `long`). Chunked and `Content-Length` framing SHALL both be decoded. `max_stream_body` (default 1 GiB, `0` for no limit) SHALL replace `max_body` on these routes; exceeding it SHALL make the read fail with `web.TooLarge`. `read_timeout` SHALL apply to each read as an inactivity limit. After the handler returns, the server SHALL discard an unread remainder of at most 64 KiB and keep the connection alive, and SHALL close the connection after the response when more remains. A client that sent `Expect: 100-continue` SHALL receive `100 Continue` when the handler first reads, or, on buffered routes, once the head has passed every limit and the route exists; a request answered before that SHALL get its final status without `100`.

#### Scenario: Large upload counted without keeping it
- **WHEN** a client uploads 200 MiB to a streaming route whose handler reads in 64 KiB pieces and counts the bytes
- **THEN** the handler counts 209715200 and the server's memory use does not grow by the body size

#### Scenario: Chunked upload
- **WHEN** a client sends a chunked body to a streaming route
- **THEN** the handler reads the bytes in order and `remaining()` is -1

#### Scenario: Limit
- **WHEN** a streaming route has `max_stream_body` of 1000 and a client sends 5000 bytes
- **THEN** a read fails with `web.TooLarge`

#### Scenario: Stalled upload
- **WHEN** a client stops sending in the middle of the body
- **THEN** after `read_timeout` the read fails and the server answers `408` if nothing was written yet

#### Scenario: Expect 100
- **WHEN** a client sends `Expect: 100-continue` with a `Content-Length` above `max_body` to a buffered route
- **THEN** the server answers `413` without sending `100 Continue`

#### Scenario: Unread body
- **WHEN** a streaming handler returns without reading a 1 KiB body
- **THEN** the next request on that connection is answered

### Requirement: Uploads to disk
`web.save_form(req, dir, opts)` SHALL be usable in a streaming route and SHALL parse a `multipart/form-data` body while reading it, writing each file part to a new file in `dir` whose name is 16 random hexadecimal characters (never the client's name), and return `Form or error` where each `FormFile` has `path` and `size` instead of `data`, and keeps the sanitised `filename`. Text fields SHALL stay in memory under `max_field`. `opts` SHALL have `max_file` (default 64 MiB), `max_total` (default 256 MiB), `max_parts` and `max_field`. On any error, including a limit, a malformed body or a closed connection, the files already written SHALL be deleted. A request that is not `multipart/form-data` SHALL be an error of kind `web.UnsupportedMedia`.

#### Scenario: Big file
- **WHEN** a client uploads a 100 MiB file part and a field through `save_form`
- **THEN** the file exists in `dir` with `size` 104857600, the field is in `form.value`, and memory use does not grow by the file size

#### Scenario: File too large
- **WHEN** a file part exceeds `max_file`
- **THEN** `save_form` returns an error of kind `web.TooLarge`, no file remains in `dir` and the client receives `413`

#### Scenario: Name is not the client's
- **WHEN** a client uploads a file named `../../x`
- **THEN** the file is created inside `dir` under a random name and `filename` is `x`

### Requirement: Streaming client
`web.request_stream(opts, method, url, headers, body)` and `web.get_stream(url)` SHALL return `StreamResponse or error` as soon as the response head has been read, with `status`, `headers`, `cookies` and a `reader` that returns the body incrementally with the same `read(max)` and `read_all(limit)` as the server's `BodyReader`, decoding `chunked` and `Content-Length` and reading until close otherwise. Redirects SHALL be followed before the response is returned, under the same policy as `web.request`. `max_response` SHALL NOT apply; `timeout` SHALL apply to each read as an inactivity limit. `reader.close()` SHALL close the connection. A body cut off before its end (missing final chunk, fewer bytes than `Content-Length`) SHALL make `read` return an error.

#### Scenario: Reading server-sent events
- **WHEN** a client reads `web.get_stream` of an SSE route in a loop and the server writes an event every 100 ms
- **THEN** each event is returned by `read` within about 100 ms of being written

#### Scenario: Truncation
- **WHEN** the server closes the connection in the middle of a chunked body
- **THEN** `read` returns an error and not empty text

#### Scenario: Large download
- **WHEN** a client reads a 100 MiB response in 64 KiB pieces
- **THEN** its memory use does not grow by the body size
