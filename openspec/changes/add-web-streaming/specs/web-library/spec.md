## MODIFIED Requirements

### Requirement: Limits and timeouts
The server SHALL enforce `max_head` (default 16 KiB; `431` when exceeded, `414` for a request line over 8 KiB), `max_body` (default 1 MiB; `413`), `max_parts` (default 128) and `max_field` (default 1 MiB) for form bodies (`413`), `max_stream_body` (default 1 GiB, for routes registered as streaming; see the `web-streaming` capability), `read_timeout` (default 10 s for a started request; `408`; on a streamed request body it applies to each read), `idle_timeout` (default 5 s between requests on a kept-alive connection; closed silently) and `write_timeout` (default 10 s; on a streamed response it applies to each write). Timeouts SHALL use the task scheduler and SHALL NOT block other connections. All limits SHALL be configurable on the server.

#### Scenario: Oversized body
- **WHEN** a client declares `Content-Length` larger than `max_body`
- **THEN** the server answers `413` without reading the body and closes the connection

#### Scenario: Slow client
- **WHEN** a client sends half a request head and stops
- **THEN** after `read_timeout` the server answers `408` and closes, while other clients keep being served

### Requirement: Keep-alive
HTTP/1.1 connections SHALL stay open for further requests unless either side sends `Connection: close`; HTTP/1.0 connections SHALL close unless `Connection: keep-alive` was requested. Requests on one connection SHALL be answered in order. A streamed response that ends without error SHALL leave the connection open; one whose producer failed SHALL close it.

#### Scenario: Two requests on one connection
- **WHEN** a client sends two requests on one connection without `Connection: close`
- **THEN** it receives two responses in order on that connection

#### Scenario: After a failed stream
- **WHEN** a streamed response's producer returns an error
- **THEN** the connection is closed

### Requirement: Request and Response records
A handler SHALL have the type `type Handler = func(Request) -> Response or error`. `Request` SHALL expose `method` (the enum `Method`: `Get`, `Post`, `Put`, `Delete`, `Patch`, `Head`, `Options`), `version`, `path` (percent-decoded), `raw_path`, `query`, `headers`, `cookies`, `body` and `params`, and the methods `param(name)`, `query_param(name)`, `header(name)` and `cookie(name)` returning `text?` and `body_reader()` (on routes registered as streaming). `Response` SHALL have `status`, `headers`, `cookies` and `body`, and MAY be a streamed response made by `web.stream`, `web.sse` or `web.send_file`, for which `res.is_stream()` is true and `body` is empty; the library SHALL provide constructors `web.text`, `web.json_text`, `web.html_page`, `web.not_found` and `web.redirect`, and the JSON constructors `web.json` and `web.created` of the JSON helpers requirement. The server SHALL write each entry of `cookies` as its own `Set-Cookie` header line, SHALL store a header set with `with_header("Set-Cookie", v)` as a cookie entry, and SHALL add `Content-Length` (for non-streamed responses and streamed ones that declare it) and `Connection` headers, and `Transfer-Encoding: chunked` for streamed responses without a length.

#### Scenario: Plain text response
- **WHEN** a handler returns `web.text(200, "hi")`
- **THEN** the client receives status `200`, `Content-Type: text/plain`, `Content-Length: 2` and body `hi`

#### Scenario: Streamed response is detectable
- **WHEN** a middleware receives the response of `web.sse(...)` from `next`
- **THEN** `res.is_stream()` is true and `res.body` is empty
