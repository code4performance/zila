## MODIFIED Requirements

### Requirement: Request and Response records
A handler SHALL have the type `type Handler = func(Request) -> Response or error`. `Request` SHALL expose `method` (the enum `Method`: `Get`, `Post`, `Put`, `Delete`, `Patch`, `Head`, `Options`), `version`, `path` (percent-decoded), `raw_path`, `query`, `headers`, `cookies`, `body` and `params`, and the methods `param(name)`, `query_param(name)`, `header(name)` and `cookie(name)` returning `text?`. `Response` SHALL have `status`, `headers`, `cookies` and `body`; the library SHALL provide constructors `web.text`, `web.json_text`, `web.html_page`, `web.not_found` and `web.redirect`, and the JSON constructors `web.json` and `web.created` of the JSON helpers requirement. The server SHALL add `Content-Length` and `Connection` headers to every response and SHALL write each entry of `cookies` as its own `Set-Cookie` header line. A header set with `with_header("Set-Cookie", v)` SHALL be stored as a cookie entry.

#### Scenario: Plain text response
- **WHEN** a handler returns `web.text(200, "hi")`
- **THEN** the client receives status `200`, `Content-Type: text/plain`, `Content-Length: 2` and body `hi`

#### Scenario: Cookies are separate lines
- **WHEN** a handler returns a response with two cookies
- **THEN** the client receives two `Set-Cookie` lines and the response has no other header changed

### Requirement: HTTP client
`web.get(url)`, `web.post(url, body)` and `web.request(method, url, headers, body)` SHALL return `ClientResponse or error` with `status`, `headers`, `cookies` (the `Set-Cookie` lines, unfolded) and `body`. `http://` URLs SHALL use `net`, `https://` URLs SHALL use `tls` with certificate and host name validation that cannot be turned off. The client SHALL read until the connection closes, `Content-Length` bytes, or the last chunk, SHALL fail when the body exceeds `max_response` (default 16 MiB) or the total time exceeds `timeout` (default 30 s), and SHALL follow up to 5 redirects to `http` or `https` URLs (`max_redirects`; `0` returns the 3xx response as it is); a redirect from `https` to `http`, or to any other scheme, SHALL be an error (`web.redirect_allowed(from, to)` is that rule). `web.request_with(opts, ...)` SHALL take the limits in a `ClientOptions` (`max_response`, `timeout`, `max_redirects`, `jar`); `timeout` covers the exchange after the connection is made, all redirects together.

#### Scenario: Local round trip
- **WHEN** a program starts a server with a route returning `ok` and calls `web.get("http://127.0.0.1:PORT/")`
- **THEN** the result has status `200` and body `ok`

#### Scenario: HTTPS
- **WHEN** a program calls `web.get("https://example.com/")`
- **THEN** the result has status `200` and a body that contains `Example Domain`

#### Scenario: Redirect policy
- **WHEN** the redirect policy is asked about `https://a/` to `http://b/`, `http://a/` to `https://b/` and `http://a/` to `ftp://b/`
- **THEN** it refuses the first and the third and allows the second

#### Scenario: Two Set-Cookie lines on the client
- **WHEN** a server answers with two `Set-Cookie` lines
- **THEN** `ClientResponse.cookies` has two entries
