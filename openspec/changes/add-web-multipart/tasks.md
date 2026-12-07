## 1. Urlencoded forms and the Form type

- [x] 1.1 `packages/web/web.zila`: add `Form`, `FormFile`, `Form.value/values/file/files`, `web.TooLarge` kind (mapped to `413` in `status_of`) and `read_form` for `application/x-www-form-urlencoded` reusing `unescape(s, true)`; verify the urlencoded, missing-field and wrong-type scenarios (verified socket-free: `read_form` on hand-built Request values in `tests/web.rs`, `FORM_GLOBALS` test)
- [ ] 1.2 `Server.max_parts`, `Server.max_field` with their defaults in `web.server`; verify the limits scenario for an urlencoded form with more pairs than `max_parts` (implemented; maintainer verifies: the pair-count logic is verified socket-free, the `Server` -> `Request` limit hand-over runs only in the socket test `forms_over_the_wire_map_errors_to_statuses_and_respect_max_parts`)

## 2. Multipart parsing

- [x] 2.1 Boundary extraction from `Content-Type` (quoted and unquoted, 70-character limit) and the part splitter that matches `--boundary` only at line starts; verify binary data, boundary-inside-data and missing-closing-boundary scenarios (verified socket-free)
- [x] 2.2 Part headers: `Content-Disposition` (`name`, `filename`, `filename*`) and `Content-Type`; verify the field-and-file and extended-name scenarios (verified socket-free)
- [x] 2.3 File-name sanitising (`filename`, `raw_filename`) and the limits (`max_parts`, `max_field`); verify the traversal, Windows-path, too-many-parts scenarios and the hostile `\r\n--` input finishing inside the read timeout (verified socket-free; four 1 MiB bodies of repeated CRLF and `--` parse-fail in about 80 ms in total)

## 3. Building bodies

- [x] 3.1 `web.form_text` and `web.multipart` (random boundary from `crypto.random`, collision check, header escaping); verify the round trip through a local server and the boundary-collision scenario (verified socket-free: boundary collision and the build-then-`read_form` round trip with binary data; the round trip through a live server is in the socket test, maintainer runs it)
- [x] 3.2 Add the `crypto` dependency to `packages/web/zila.toml` if `add-web-cookies` has not already added it; verify `zila build` of a program using `use web` still resolves packages (no manifest entry is needed: standard-library packages are used with plain `use crypto`, and web already uses tls and json without one; `use web` programs and the examples still build)

## 4. Documentation and wrap-up

- [x] 4.1 Update `docs/packages.html` and `docs/examples-web-and-ai.html`, and add an `examples/` upload program; verify `cargo test --test docs` passes (web docs live in `docs/stdlib.html`, not `docs/packages.html`; `examples/web_upload.zila` added; `cargo test --test docs` passes)
- [x] 4.2 `CHANGELOG.md` under Unreleased (Added); verify the entry names `read_form`, `multipart` and the two limits
- [ ] 4.3 Run `cargo test --test web` and the Linux half under WSL (the maintainer runs them: they open sockets and trigger the Windows firewall prompt); verify both pass, then archive the change
