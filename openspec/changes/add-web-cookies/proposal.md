## Why

`use web` cannot keep a session. A `Response` holds its headers in a `Map<text, text>`, so it can send only one `Set-Cookie` line, and `Set-Cookie` cannot be folded into one line with `, ` as other headers are (`Expires=Wed, 01 Jan ...` already contains a comma). The request side joins repeated headers, so a `Cookie` header is readable only as raw text. Login, CSRF tokens and "remember me" are the first things a web application needs, and they are the smallest gap in the library's [known gaps](../../../README.md), so they come first.

## What Changes

- `Response` can carry several `Set-Cookie` lines; the server writes each one on its own header line.
- A `Cookie` type (name, value, `Path`, `Domain`, `Max-Age`, `Expires`, `Secure`, `HttpOnly`, `SameSite`) with a constructor whose defaults are the safe ones, and `res.with_cookie(c)`, `web.expire_cookie(name)`.
- `req.cookie(name)` and `req.cookies` read the `Cookie` request header.
- Cookie names and values are validated: a value that could split the header (`;`, `,`, control characters, spaces) is an error, never a second header.
- Signed cookies: `web.sign_cookie(secret, c)` and `req.signed_cookie(secret, name)` using HMAC-SHA-256 from `use crypto`, compared in constant time.
- The client gets a cookie jar: `ClientOptions.jar` stores `Set-Cookie` answers and sends matching cookies on later requests and on redirects.
- **BREAKING**: `Response` and `Request` records gain fields (`cookies`), so a program that builds them with a record literal must name the new fields. The constructors of the library (`web.text`, `web.json`, ...) are unaffected. Allowed below 1.0 (CHANGELOG policy).

## Capabilities

### New Capabilities
- `web-cookies`: cookies on the server (read, set, expire, sign) and the client cookie jar.

### Modified Capabilities
- `web-library`: the Request and Response records requirement gains `cookies`; the server writes one header line per cookie; the HTTP client requirement gains the jar option.

## Impact

- `packages/web/web.zila` (records, `render`, `read_request`, client `exchange`); `packages/web/zila.toml` (dependency on `crypto`, already a package of the repository).
- `tests/web.rs` (programs that need sockets: run by the maintainer, see tasks), `docs/packages.html`, `docs/examples-web-and-ai.html`, `examples/`, `CHANGELOG.md`.
- No compiler change.
