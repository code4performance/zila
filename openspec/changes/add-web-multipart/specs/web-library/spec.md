## MODIFIED Requirements

### Requirement: Limits and timeouts
The server SHALL enforce `max_head` (default 16 KiB; `431` when exceeded, `414` for a request line over 8 KiB), `max_body` (default 1 MiB; `413`), `max_parts` (default 128) and `max_field` (default 1 MiB) for form bodies (`413`, see the `web-forms` capability), `read_timeout` (default 10 s for a started request; `408`), `idle_timeout` (default 5 s between requests on a kept-alive connection; closed silently) and `write_timeout` (default 10 s). Timeouts SHALL use the task scheduler and SHALL NOT block other connections. All limits SHALL be configurable on the server.

#### Scenario: Oversized body
- **WHEN** a client declares `Content-Length` larger than `max_body`
- **THEN** the server answers `413` without reading the body and closes the connection

#### Scenario: Slow client
- **WHEN** a client sends half a request head and stops
- **THEN** after `read_timeout` the server answers `408` and closes, while other clients keep being served

#### Scenario: Form limits are configurable
- **WHEN** a program sets `app.max_parts = 2` and a client sends three parts
- **THEN** `read_form` fails and the client receives `413`

### Requirement: Error mapping
When a handler or middleware returns an error, the server SHALL answer with the status for the error's kind: `InvalidInput` 400, `Unauthenticated` 401, `PermissionDenied` 403, `NotFound` 404, `AlreadyExists` 409, `Unavailable` 503, `Timeout` 504, `web.UnsupportedMedia` 415, `web.TooLarge` 413, any other kind or an error without kind 500. 4xx bodies SHALL be JSON `{"error": message}`; 5xx bodies SHALL be the text `internal error` and the message SHALL be written to the log only. `app.on_error(f)` SHALL replace the mapper.

#### Scenario: Not found
- **WHEN** a handler returns an error of kind `NotFound` with message `no customer 7`
- **THEN** the client receives `404` and `{"error":"no customer 7"}`

#### Scenario: Internal errors do not leak
- **WHEN** a handler returns an error of unknown kind with message `disk /var/db failed`
- **THEN** the client receives `500` and `internal error`, and the message is logged

#### Scenario: Too large
- **WHEN** a handler returns an error of kind `web.TooLarge`
- **THEN** the client receives `413`
