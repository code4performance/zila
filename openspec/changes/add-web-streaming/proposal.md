## Why

Every `web` body is one `text` in memory: a handler returns the whole response and the server reads the whole request before the handler runs. That rules out server-sent events and live progress, downloads larger than memory, uploads larger than `max_body`, and consuming a streaming HTTP response (an LLM answer arriving token by token is the case this language was born for). It is also the shared foundation of `add-web-websocket`, which needs a handler that writes after it returned its head.

## What Changes

- A handler can answer with a **stream**: `web.stream(status, content_type, producer)` where `producer(w: Writer)` writes pieces; the server sends `Transfer-Encoding: chunked` (HTTP/1.1) and flushes every write.
- `web.sse(producer)` for server-sent events, with an event writer, comment heartbeats and `Last-Event-ID` access.
- `web.send_file(req, path)` streams a file with `Content-Length`, a `Content-Type` by extension, and single-range `Range` requests.
- A route registered as streaming (`app.post_stream`, `app.put_stream`, `app.on_stream`) does not buffer the request body: the handler reads it through `req.body_reader()` in pieces, with `Expect: 100-continue` honored and a separate `max_stream_body`.
- `web.save_form(req, dir, opts)` parses a streamed `multipart/form-data` upload straight to files in a directory, with per-file and total limits.
- Client: `web.get_stream` / `web.request_stream` return the head and a `BodyReader` so a program reads a response as it arrives (SSE, large downloads, chunked answers).
- Timeouts for streams are per operation (inactivity), not for the whole response.
- Apply after `add-web-multipart` (`save_form` returns its `Form` type) and `add-web-cookies` (both change `Response`).

## Capabilities

### New Capabilities
- `web-streaming`: streamed responses, server-sent events, file sending with ranges, streamed request bodies and uploads to disk, and the streaming client.

### Modified Capabilities
- `web-library`: the Request and Response records requirement gains the stream form and `body_reader`; limits gain `max_stream_body`; keep-alive says a finished stream keeps the connection.

## Impact

- `packages/web/web.zila`: `Response` gains a stream producer, `render` splits into head and body writers, `serve_loop` runs the producer after the head is sent, `read_request` can stop after the head; `Source` gains incremental body reading.
- `std/fs*.zila` is used for files (`send_file`, `save_form`) and gains `fs.size` and `fs.remove` (design D12).
- `tests/web.rs`, `docs/packages.html`, `docs/examples-web-and-ai.html`, `examples/`, `CHANGELOG.md`.
- No compiler change.

**Order of archiving.** `add-web-cookies`, then `add-web-multipart`, then this change: the three modify the same `web-library` requirements, and this change's deltas already contain the text of the first two.
