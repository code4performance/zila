## Purpose

Reading HTML form submissions (urlencoded and multipart, including file uploads) on the `web` server, safely and within the server's limits, and building such bodies for the `web` client.

## ADDED Requirements

### Requirement: Reading a form
`web.read_form(req)` SHALL return `Form or error`. For `Content-Type: application/x-www-form-urlencoded` it SHALL split the body at `&` and `=`, decode `+` as a space and percent escapes, and fail with `InvalidInput` on a bad escape. For `multipart/form-data` it SHALL split the body at the boundary given by the `Content-Type` parameter and return each part with a `name` and no `filename` as a field and each part with a `filename` as a file. Any other `Content-Type`, or none, SHALL be an error of kind `web.UnsupportedMedia`. A missing or over-long (more than 70 characters) boundary, a part without `Content-Disposition: form-data; name=...`, or a body without its closing boundary SHALL be an `InvalidInput` error.

#### Scenario: Urlencoded
- **WHEN** a client posts `a=1&b=x+y%21&a=2` as `application/x-www-form-urlencoded`
- **THEN** `form.value("b")` is `x y!` and `form.values("a")` is `["1", "2"]`

#### Scenario: Multipart with a field and a file
- **WHEN** a client posts a multipart body with a field `title=Hi` and a file part `doc` named `a.txt` of type `text/plain` holding `hello`
- **THEN** `form.value("title")` is `Hi` and `form.file("doc")` has `filename` `a.txt`, `content_type` `text/plain` and `data` `hello`

#### Scenario: Binary data
- **WHEN** a file part holds the 256 byte values 0 to 255 including `\r\n--` inside
- **THEN** `data` equals those bytes exactly

#### Scenario: Wrong type
- **WHEN** a client posts `text/plain` to a handler that calls `read_form`
- **THEN** the server answers `415`

#### Scenario: No closing boundary
- **WHEN** a multipart body ends without the final `--boundary--`
- **THEN** the server answers `400`

### Requirement: Form accessors
`Form.value(name)` SHALL return the first value of a field as `text?`; `Form.values(name)` SHALL return every value in order (empty list when absent); `Form.file(name)` SHALL return the first file of that name as `FormFile?` and `Form.files(name)` every one. `FormFile` SHALL have `name`, `filename`, `raw_filename`, `content_type` (`application/octet-stream` when the part gives none) and `data`. Field and file names are case-sensitive.

#### Scenario: Missing
- **WHEN** a handler asks for a field or file that was not sent
- **THEN** `value` and `file` return `nil` and `values` and `files` return empty lists

#### Scenario: Several files of one name
- **WHEN** a client sends two file parts named `photos`
- **THEN** `form.files("photos")` has both in the order sent

### Requirement: Safe file names
`FormFile.filename` SHALL be the client's file name reduced to its last path component (after the last `/` or `\`), without `NUL` or other control characters, and empty when what is left is `.` or `..`; `filename*=UTF-8''...` (RFC 5987) SHALL take precedence over `filename=` when both are present. `FormFile.raw_filename` SHALL hold the unmodified value the client sent.

#### Scenario: Traversal
- **WHEN** a client sends the file name `../../etc/passwd`
- **THEN** `filename` is `passwd` and `raw_filename` is `../../etc/passwd`

#### Scenario: Windows path
- **WHEN** a client sends `C:\Users\ana\cv.pdf`
- **THEN** `filename` is `cv.pdf`

#### Scenario: Extended name wins
- **WHEN** a part has `filename="cv.pdf"; filename*=UTF-8''curr%C3%ADculo.pdf`
- **THEN** `filename` is `currículo.pdf`

### Requirement: Form limits
The server SHALL have `max_parts` (default 128) and `max_field` (default 1 MiB, applied to each text field), configurable like the other limits. A multipart body with more parts than `max_parts`, or a text field longer than `max_field`, SHALL be answered `413` by `read_form` returning an error of the kind that the error mapping turns into `413`. The total size stays bounded by `max_body`.

#### Scenario: Too many parts
- **WHEN** a client sends 129 parts to a server with the default `max_parts`
- **THEN** the handler's `read_form` fails and the client receives `413`

#### Scenario: Time on hostile input
- **WHEN** a client sends 1 MiB made of `\r\n--` repeated
- **THEN** `read_form` returns an error and the server answers within the read timeout

### Requirement: Building bodies for the client
`web.form_text(fields)` SHALL return an urlencoded body from a map of text to text, escaping names and values. `web.multipart(parts)` SHALL return a record with `content_type` (`multipart/form-data; boundary=...`) and `body`, where the boundary is random, 32 hexadecimal characters, and does not occur inside any part; names and file names SHALL have `"`, `\r` and `\n` percent-encoded. A body built by `web.multipart` and read by `web.read_form` on a server SHALL give back the same fields and files.

#### Scenario: Round trip through a server
- **WHEN** a program posts `web.multipart` with a field and a binary file to a route that echoes `read_form`'s result
- **THEN** the echoed field and file data equal what was sent

#### Scenario: Boundary collision
- **WHEN** a part's data contains the first boundary the builder drew
- **THEN** the builder chooses another boundary and the body still parses
