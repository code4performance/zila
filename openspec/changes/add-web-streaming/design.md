## Context

`Handler = func(Request) -> Response or error`; `serve_loop` calls it, then `render(res)` builds one text and `reply` sends it under `write_timeout`. `Source` buffers reads from a plain or TLS connection. Middleware sees `Response` values. See proposal.md.

## Goals / Non-Goals

**Goals:**
- Streaming without changing `Handler` or `Middleware`, so no existing handler breaks.
- Memory use independent of body size for streams, uploads and downloads.
- A hung or vanished peer never holds a connection forever.

**Non-Goals:**
- Compression (`gzip`, `br`), trailers, `multipart/byteranges` (multiple ranges answer the whole file).
- Streaming request bodies from the client (`request_stream` streams only the response).
- HTTP/2 framing (a later change reuses the same `Writer`).
- Conditional requests (`ETag`, `If-Modified-Since`) in `send_file`.

## Decisions

**D1. The response owns a producer; `Handler` keeps its type.** `Response` gains a field holding an optional `func(Writer) -> error`. A handler or middleware still returns a `Response`; the producer runs only after the whole chain returned, so middleware sets status and headers as usual and cannot be bypassed. Alternative rejected: pass a writer into the handler (`func(Request, Writer)`): breaks every handler and middleware and makes middleware that rewrites responses impossible.

**D2. Consequences for middleware are stated, not hidden.** A middleware that reads or rewrites `res.body` sees empty text for a stream. `web.logger()` reports the status when the head is sent and still prints elapsed time up to the head; a stream's total time is not in the line. `res.is_stream()` lets a middleware (compression, caching) skip streams.

**D3. Framing.** On HTTP/1.1 a stream without `Content-Length` uses `Transfer-Encoding: chunked` and a write is one chunk, flushed at once (no Nagle-style batching: SSE and token streams must reach the client). On HTTP/1.0 or when the client sent `Connection: close`, the body is close-delimited and the connection closes at the end. A stream whose producer sets `Content-Length` in the headers is sent as is, and the server refuses (closes) if the producer writes more or fewer bytes. A producer that returns without error ends the body cleanly (`0\r\n\r\n`) and the connection stays alive; a producer that returns an error closes the connection without the final chunk, so the client sees truncation and not a clean end.

**D4. The `Writer`.** `w.write(text) -> error`, `w.flush() -> error`, `w.closed() -> bool`. A write fails when the peer is gone or the write times out; the producer is expected to return that error. A producer is a normal task: it may `await` timers, channels and other tasks, so a stream can wait for events (`await ch.recv()`).

**D5. Timeouts.** `write_timeout` applies to each write (the peer must keep reading); there is no limit on the total time of a stream. The idle timer is disarmed during a stream. `max_connections` still counts streaming connections. A stopped server (`Running.stop()`) cancels producers by making their next write fail.

**D6. SSE on top of `stream`.** `web.sse(producer)` sets `Content-Type: text/event-stream`, `Cache-Control: no-cache`, `X-Accel-Buffering: no`, and gives an `EventWriter` with `event(data)`, `named(name, data)`, `id(...)`, `retry(ms)`, `comment(text)`. Multi-line data is split into `data:` lines; `\r` and `\n` in `name` and `id` are rejected. A heartbeat comment `: ping` is sent when the producer has written nothing for `sse_heartbeat` (default 15 s) so proxies do not cut the connection; implemented by a timer task that writes through the same serialized writer. `req.last_event_id()` reads `Last-Event-ID`.

**D7. `send_file` reads in 64 KiB pieces.** Type by extension from a small built-in table (html, css, js, json, txt, png, jpg, gif, svg, pdf, wasm, zip, woff2; else `application/octet-stream`). It never resolves paths itself: the program passes the full path, and `web.safe_join(root, relative)` is provided to join a request path to a root and return an error if the result escapes it (`..`, absolute paths, drive letters, NUL, backslash tricks on Windows). `Range: bytes=a-b` / `a-` / `-n` yield `206` with `Content-Range`; unsatisfiable is `416`; a malformed or multi-range header is ignored (whole file, `200`). `Accept-Ranges: bytes` is always sent. A missing file is a `NotFound` error.

**D8. Streaming request bodies are opt-in per route.** `app.post_stream(pattern, h)`, `put_stream`, `patch_stream` and `on_stream(method, pattern, h)` register routes whose body is not buffered: the server reads the head, matches the route, then runs the handler; `req.body` is empty and `req.body_reader()` returns a `BodyReader` with `read(max) -> text or error` (empty text at the end), `read_all(limit) -> text or error` and `remaining() -> long` (the bytes still to come when known, -1 when chunked: the language has no optional `long`). Opt-in because the buffered path is the safe default (`max_body`, the whole body validated before the handler runs). `max_stream_body` (default 1 GiB, `0` for none) replaces `max_body` on these routes; exceeding it makes the next read fail with `web.TooLarge`, and since the head is already sent for nothing yet, the handler's error maps to `413` if no response byte was written. `read_timeout` becomes inactivity: each read must make progress within it.

**D9. After the handler of a streaming route returns, the unread body is drained** up to 64 KiB to keep the connection alive; more than that closes the connection after the response. `Expect: 100-continue` is answered `100 Continue` when the handler first reads from `body_reader` (or, on buffered routes, right after the head passed all limits and the route exists); a request refused before that (413, 404, 405, middleware answering) gets its final status without `100`, and the connection closes if the client was going to send a large body.

**D10. `save_form` writes while parsing.** `web.save_form(req, dir, opts)` (a streaming route) feeds the multipart parser from `body_reader` with a bounded window (boundary length plus buffer), writes each file part to a new file `dir/<random 16 hex>` (never the client's name; the client's sanitised name is kept in `FormFile.filename`), and returns the multipart capability's `Form` where each `FormFile` has `path` and `size` instead of `data`. `opts`: `max_file` (default 64 MiB), `max_total` (default 256 MiB), `max_parts`, `max_field` (text fields stay in memory). On any error the files written so far are deleted. Alternative rejected: let the program loop over parts (a pull API): more flexible, but the cleanup-on-error and the traversal-safe naming are exactly what programs get wrong.

**D11. Client streaming.** `web.request_stream(opts, method, url, headers, body)` returns `StreamResponse or error` with `status`, `headers`, `cookies` and `reader` (a `BodyReader`): it decodes `chunked` and `Content-Length` and reads to close otherwise; redirects are followed before the reader is returned (up to `max_redirects`, bodies of 3xx drained); `max_response` does not apply, `timeout` becomes per-read inactivity. The reader must be closed (`close()`) or finished, else the connection leaks until dropped.

## Risks / Trade-offs

- [Middleware that buffers `res.body` silently skips streams] → `is_stream()`, documented; `logger` adapted.
- [A slow reader pins a task and a connection] → per-write `write_timeout`; `max_connections` still applies.
- [Producers run after the chain: a panic or error inside cannot become a 500] → the head is already sent; the error is logged and the connection closed (truncation signals failure).
- [Drain of unread body is an amplification vector] → 64 KiB cap, otherwise close.
- [SSE heartbeat timer and producer both write] → one writer lock per response so chunks never interleave.

## Migration Plan

Additive. `Response` literals already change in `add-web-cookies`; this change adds one more field, listed in the CHANGELOG.

**D12. Decisions taken while implementing.**
- *`web.stream` was taken.* The client function `web.stream(opts, method, url, headers, body, on_piece)` of the AI client already had the name and the language has no overloading, so it is now `web.stream_pieces(...)` (a breaking change, in the CHANGELOG; `ai` uses the new name) and `web.stream(status, content_type, producer)` is the streamed response as specified.
- *`fs.size(path)` and `fs.remove(path)`* were added to the standard `fs` library (Windows and Linux): `send_file` needs the size for `Content-Length` and `Range`, and `save_form` must delete the files of a failed upload; `fs` had neither. A range starts by setting `fs.Reader.offset`.
- *Request timeouts of a streamed body* are the error kind `web.RequestTimeout` (408), not `Timeout` (504, kept for upstream failures).
- *`Request` carries its reader* (`req.reader`, `req.body_reader()`): a memory reader over `req.body` on buffered routes, the connection on streaming ones; `web.text_reader(text)` builds one (tests, shared handlers). `web.writer_to(f)` builds a `Writer` over any function (tests, other transports).
- *Framing.* A stream with neither a declared length nor HTTP/1.1 keep-alive (HTTP/1.0, `Connection: close`) is close-delimited and closes the connection. A 101 response keeps its own `Connection` and `Upgrade` headers, is not framed and closes the connection after its producer returns (the hook `add-web-websocket` uses). `HEAD`, 204 and 304 never run the producer.
- *Client requests* of `request_stream` carry no `Connection: close` (the reader owns the connection and closes it at the end or on `close()`), so a chunked response whose connection drops is a truncation error.
- *`web.safe_join`* treats `/` and the backslash as separators on every system and also refuses `:`, control characters, segments of dots and spaces and Windows device names.
