## Why

A `web` handler can read JSON but not an HTML form: `application/x-www-form-urlencoded` bodies arrive as raw text, and a file upload (`multipart/form-data`) cannot be read at all. Forms and uploads are the other half of what browsers send, and parsing them by hand is where servers get path traversal and memory exhaustion wrong. This change parses both, in memory and within `max_body`, with safe defaults. Uploads too big for memory belong to `add-web-streaming`.

## What Changes

- `web.read_form(req)` parses `application/x-www-form-urlencoded` and `multipart/form-data` into a `Form` with text fields and uploaded files.
- `Form.value`, `values`, `file`, `files`; `FormFile` with `name`, `filename`, `content_type`, `data`.
- Safe file names: the `filename` handed to the program has no directory part and no control characters; the original is kept in `raw_filename`.
- Limits: `max_parts` (default 128), `max_field` (default 1 MiB per text field), all file data inside `max_body`.
- A body builder for the client: `web.multipart(parts)` returns the `Content-Type` (with boundary) and the body, to post forms and files with `web.request`.
- `web.form_text(map)` to build an urlencoded body.

## Capabilities

### New Capabilities
- `web-forms`: reading urlencoded and multipart request bodies and building them for the client.

### Modified Capabilities
- `web-library`: the limits requirement gains `max_parts` and `max_field`, and the unsupported-media rule covers `read_form`.

## Impact

- `packages/web/web.zila` (new section after the JSON helpers; `Server` gains two fields; `unescape` is reused for urlencoded decoding).
- `tests/web.rs`, `docs/packages.html`, `docs/examples-web-and-ai.html`, `examples/`, `CHANGELOG.md`.
- No compiler change. Independent of the other web changes.
