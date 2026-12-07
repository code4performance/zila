## Purpose

Reading, setting, expiring and signing HTTP cookies on the `web` server, and a cookie jar for the `web` client, so that applications can keep sessions without header injection.

## ADDED Requirements

### Requirement: Reading cookies
`Request` SHALL expose `cookies` (a map of the `Cookie` request header, split at `;`, names case-sensitive, whitespace around names and values trimmed, surrounding double quotes of a value removed) and `req.cookie(name)` returning `text?`. When a name repeats, the first occurrence SHALL win. A pair without `=` or with an empty name SHALL be skipped and SHALL NOT cause an error response.

#### Scenario: Two cookies
- **WHEN** a client sends `Cookie: sid=abc; theme=dark`
- **THEN** `req.cookie("sid")` is `abc`, `req.cookie("theme")` is `dark` and `req.cookie("none")` is `nil`

#### Scenario: Malformed pair
- **WHEN** a client sends `Cookie: ; junk; sid=abc`
- **THEN** the handler runs and `req.cookie("sid")` is `abc`

### Requirement: Setting cookies
`web.cookie(name, value)` SHALL return `Cookie or error` with the attributes `path` (default `/`), `domain`, `max_age`, `expires`, `secure` (default `false`), `http_only` (default `true`) and `same_site` (`Lax` by default, `Strict`, `None`). `res.with_cookie(c)` SHALL return the response with that cookie added, and the server SHALL write every cookie of a response on its own `Set-Cookie` header line, in the order added, never folded into one line. `web.expire_cookie(name)` SHALL produce a cookie that makes the browser delete `name` (`Max-Age=0` and an `Expires` in the past, with the same `Path`).

#### Scenario: Two cookies on one response
- **WHEN** a handler returns `web.text(200, "ok").with_cookie(a).with_cookie(b)`
- **THEN** the client receives two separate `Set-Cookie` header lines, `a` first

#### Scenario: Defaults
- **WHEN** a handler sets `web.cookie("sid", "abc")` and returns it
- **THEN** the header reads `Set-Cookie: sid=abc; Path=/; HttpOnly; SameSite=Lax`

#### Scenario: Expiring
- **WHEN** a handler returns a response with `web.expire_cookie("sid")`
- **THEN** the header contains `sid=`, `Max-Age=0`, an `Expires` in the past and `Path=/`

### Requirement: Cookie validation
`web.cookie` SHALL return an error of kind `InvalidInput` when the name is not an HTTP token, when the value contains a control character, space, `"`, `,`, `;` or `\`, when `same_site` is `None` and `secure` is `false`, or when `domain` or `path` contains `;` or a control character. A name that starts with `__Secure-` SHALL force `secure`, and one that starts with `__Host-` SHALL force `secure`, `path` `/` and no `domain`. `web.cookie_encode(text)` and `web.cookie_decode(text)` SHALL percent-encode and decode a value so that any text round-trips. No response header value, cookie or not, SHALL ever be written with a `\r` or `\n` in it: the server SHALL answer `500` and log the header name instead.

#### Scenario: Injection attempt
- **WHEN** a program calls `web.cookie("sid", "a; Path=/admin")`
- **THEN** it returns an `InvalidInput` error

#### Scenario: Prefix forces Secure
- **WHEN** a program sets `web.cookie("__Host-sid", "abc")` with defaults
- **THEN** the header contains `Secure` and `Path=/` and no `Domain`

#### Scenario: Encoded value
- **WHEN** a program encodes `a b;c` with `web.cookie_encode`, sends it as a cookie and decodes `req.cookie(...)`
- **THEN** the handler sees `a b;c`

#### Scenario: Header with a line break
- **WHEN** a handler returns `with_header("X-A", "1\r\nSet-Cookie: x=y")`
- **THEN** the client receives `500` and no `X-A` header

### Requirement: Signed cookies
`web.sign_cookie(secret, c)` SHALL return a cookie whose value is `value`, a dot and the base64url HMAC-SHA-256 of `name=value` under `secret`. `req.signed_cookie(secret, name)` SHALL return the original value when the signature verifies (compared in constant time) and `nil` when the cookie is absent, malformed or its signature is wrong. `req.signed_cookie_any(secrets, name)` SHALL accept a signature made by any secret of the list.

#### Scenario: Round trip
- **WHEN** a handler signs `user=ana` with secret `s1` and the client sends the cookie back
- **THEN** `req.signed_cookie("s1", "user")` is `ana`

#### Scenario: Tampered value
- **WHEN** the client sends the cookie with the value changed and the signature kept
- **THEN** `req.signed_cookie("s1", "user")` is `nil`

#### Scenario: Moved to another name
- **WHEN** the client sends the signed value of cookie `user` under the name `admin`
- **THEN** `req.signed_cookie("s1", "admin")` is `nil`

#### Scenario: Rotation
- **WHEN** a cookie was signed with the old secret and the handler checks with the list `[new, old]`
- **THEN** `signed_cookie_any` returns the value

### Requirement: Client cookie jar
`web.jar()` SHALL create an empty jar and `ClientOptions.jar` SHALL take one. A client call with a jar SHALL store each `Set-Cookie` of every response it receives (redirects included) and send, on each request, the cookies that match the host (host-only cookies on the exact host; `Domain` cookies on the domain and its subdomains), the path (prefix match), the scheme (`Secure` cookies only over `https`) and the time (`Max-Age`, then `Expires`; an expired cookie is dropped). A `Domain` with no dot, or an IP address as `Domain`, SHALL be ignored. A call without a jar SHALL neither store nor send cookies.

#### Scenario: Login redirect
- **WHEN** a client with a jar posts to `/login`, which answers `302 /home` with `Set-Cookie: sid=1`, and follows the redirect
- **THEN** the request to `/home` carries `Cookie: sid=1`

#### Scenario: Secure over http
- **WHEN** the jar holds a `Secure` cookie and the client requests an `http://` URL
- **THEN** the cookie is not sent

#### Scenario: Deleted by the server
- **WHEN** the server answers `Set-Cookie: sid=; Max-Age=0` for a cookie in the jar
- **THEN** the jar no longer sends it
