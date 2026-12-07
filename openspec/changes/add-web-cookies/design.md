## Context

`Response.headers` is `Map<text, text>` and `render` writes one line per entry. `Request.headers` joins repeated names with `, `. See proposal.md for the motivation.

## Goals / Non-Goals

**Goals:**
- Sessions that work in browsers: several cookies per response, correct attributes, no header injection.
- Not breaking handlers, middleware or the `web.text`/`web.json` constructors.

**Non-Goals:**
- Server-side session storage (a map in memory, a database): applications build it on cookies; a session package can follow.
- Encrypted cookies (signed only: the value is readable by the client).
- Cookie prefixes enforcement (`__Host-`, `__Secure-`) beyond requiring `Secure` and `Path=/` when the name carries the prefix, which this design does include; nothing else of RFC 6265bis (partitioned cookies, priority).

## Decisions

**D1. A separate `cookies: []text` field on `Response`, not a multi-valued `headers`.** Changing `headers` to `Map<text, []text>` would break every handler that reads or writes `res.headers[...]`, every middleware that adds a header, and `with_header`. Only `Set-Cookie` needs repetition. The list holds the finished header values; `render` writes `Set-Cookie: <value>` for each. Alternative rejected: a general `add_header` that keeps order in a list of pairs — a better model, but a larger break for one real need. `res.with_header("Set-Cookie", ...)` is not rejected: it is stored as a cookie line too, so the old spelling keeps working.

**D2. `Request.cookies: Map<text, text>` parsed once in `read_request`.** The `Cookie` header is `a=1; b=2`; names are case-sensitive; with a repeated name the first wins (browsers send the most specific path first). A malformed pair is skipped, not a `400`: a bad cookie from a browser extension must not take the site down. `req.cookie(name)` returns `text?` like `param`.

**D3. Defaults of `web.cookie(name, value)`: `Path=/`, `HttpOnly`, `SameSite=Lax`, no `Secure`, session lifetime.** `Secure` is not on by default because the server is plain HTTP on `127.0.0.1` in development and a browser drops `Secure` cookies there; `Secure` is a field, and a name with the `__Host-` or `__Secure-` prefix forces it. `SameSite=None` without `Secure` is an error at encoding time (browsers reject it silently).

**D4. Validation at `with_cookie` time, returning `Response or error`? No: at construction, `web.cookie(...)` returns `Cookie or error`.** The error is `InvalidInput` (mapped to 400/500 by the existing mapper). Name: RFC 7230 token; value: cookie-octets (no CTL, space, `"`, `,`, `;`, `\`), optionally wrapped in double quotes. Callers who have arbitrary text use `web.cookie_encode(text)` (percent-encoding) — the value then round-trips through `req.cookie`.

**D5. Signing format `value.signature`, with `signature = base64url(hmac_sha256(secret, name + "=" + value))`.** The name is part of the MAC so a cookie cannot be moved to another name. Verification uses `crypto.equal` (constant time). A cookie that fails verification reads as `nil`. Rotating secrets: `signed_cookie` takes the current secret; `signed_cookie_any(secrets, name)` tries a list, for rotation. Alternative rejected: encrypting (needs an AEAD the `crypto` package does not have).

**D6. The client jar is a value the program owns (`web.jar()`), given through `ClientOptions.jar`.** No global jar: a library with hidden shared state is a leak between requests. Matching follows RFC 6265 section 5.4 in a reduced form: host-only cookies match the exact host, `Domain` cookies match the domain and subdomains (public-suffix list is not shipped: a cookie whose `Domain` has no dot, or is an IP, is ignored), path-prefix match, `Secure` only over `https`, expiry by `Max-Age` then `Expires`. The jar is shared by redirects inside one call, so a login that answers `302` with `Set-Cookie` works.

## Risks / Trade-offs

- [`Response` literal breaks] → documented under **BREAKING** in CHANGELOG; the examples and tests that build `Response{...}` are updated in the same change.
- [No public-suffix list: a hostile site could set a cookie for `co.uk`] → ignore single-label domains; document the limit; the jar is opt-in.
- [Header injection through a name or value] → validation in D4 plus `render` refusing a `\r` or `\n` in any header value it writes, which also closes the same hole for `with_header`.
