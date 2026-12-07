## 1. Streamed responses

- [x] 1.1 `packages/web/web.zila`: add the producer field to `Response`, `Writer` (`write`, `flush`, `closed`), `web.stream` and `is_stream`; split `render` into head and body parts; verify with a compile of every example that uses `web`
- [ ] 1.2 `serve_loop`: send the head, run the producer, chunked framing (and close-delimited for HTTP/1.0), one writer lock per response, final chunk only on success; verify the pieces-arrive, keep-alive, producer-error and middleware-header scenarios (implemented; maintainer verifies)
- [ ] 1.3 Per-write `write_timeout`, no idle timer during a stream, `Running.stop()` failing the next write; verify the stalled-reader, long-stream, client-leaves and server-stop scenarios (implemented; maintainer verifies)
- [x] 1.4 Adapt `web.logger()` to a streamed response (status at the head, time up to the head); verify its output on a stream

## 2. Server-sent events and files

- [x] 2.1 `web.sse`, `EventWriter`, event formatting, newline validation, `last_event_id`; verify the event-format, resume and newline scenarios
- [x] 2.2 SSE heartbeat task writing through the response's writer lock; verify the heartbeat scenario with a short `sse_heartbeat`
- [x] 2.3 `web.send_file`: type table, 64 KiB reads, `Content-Length`, `HEAD`, `NotFound`; verify the whole-file and missing scenarios, checking memory with a file larger than the test's allowance
- [x] 2.4 `Range` handling (`a-b`, `a-`, `-n`, `416`, malformed and multi-range ignored) and `web.safe_join` with its Windows cases; verify range, suffix, unsatisfiable and traversal scenarios

## 3. Streamed request bodies

- [x] 3.1 `read_request` can stop after the head; `Source` reads the body incrementally; `BodyReader` with `read`, `read_all`, `remaining` for `Content-Length` and chunked; verify the chunked and counted-upload scenarios
- [ ] 3.2 Route registration `post_stream`, `put_stream`, `patch_stream`, `on_stream`; `max_stream_body`; per-read timeout; drain of at most 64 KiB; verify the limit, stalled-upload and unread-body scenarios (implemented; maintainer verifies)
- [ ] 3.3 `Expect: 100-continue` on streaming and buffered routes; verify the expect-100 scenario and that an accepted request receives `100` (implemented; maintainer verifies)
- [x] 3.4 `web.save_form` (uses the `Form` type of `add-web-multipart`): streaming multipart parse, random file names, `max_file`, `max_total`, cleanup on error; verify the big-file, file-too-large and name scenarios

## 4. Streaming client

- [ ] 4.1 `StreamResponse`, `request_stream`, `get_stream`, redirect handling before return, per-read timeout, truncation as an error, `close()`; verify the SSE, truncation and large-download scenarios (implemented; maintainer verifies)

## 5. Documentation and wrap-up

- [x] 5.1 Update `docs/stdlib.html` (web section), `docs/examples-web-and-ai.html`; add `examples/` programs for SSE, file download with ranges and a streaming upload; verify `cargo test --test docs` passes
- [x] 5.2 `CHANGELOG.md` under Unreleased (Added, and Changed for the new `Response` field); README roadmap row for the web library updated: remove "streaming bodies"; verify the README test that checks the roadmap passes
- [ ] 5.3 Run `cargo test --test web` and the Linux half under WSL (the maintainer runs them: they open sockets and trigger the Windows firewall prompt); verify both pass, then archive the change
