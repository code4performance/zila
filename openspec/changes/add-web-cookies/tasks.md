## 1. Records and rendering

- [x] 1.1 `packages/web/web.zila`: add `cookies` to `Request` and `Response`, `Response.with_cookie`, make `with_header("Set-Cookie", ...)` store a cookie entry; update every `Response{...}`/`Request{...}` literal in the package, `examples/` and `tests/`; verify `cargo run -- build` of every example that uses `web` compiles
- [ ] 1.2 `render`: write one `Set-Cookie` line per entry and refuse (`500`, logged) any header value with `\r` or `\n`; verify with a raw-socket scenario (header-with-line-break) in `tests/web.rs`
- [x] 1.3 `read_request`: parse `Cookie` into `Request.cookies` (first wins, malformed pairs skipped) and add `req.cookie`; verify the "two cookies" and "malformed pair" scenarios

## 2. Cookie type and validation

- [x] 2.1 `Cookie` record, `web.cookie`, attribute encoding, `web.expire_cookie`, prefix rules (`__Host-`, `__Secure-`), `SameSite=None` needs `Secure`; verify the defaults, expiring and prefix scenarios
- [x] 2.2 `web.cookie_encode` / `web.cookie_decode` and the `InvalidInput` validation of names, values, domain and path; verify the injection and round-trip scenarios

## 3. Signed cookies

- [x] 3.1 add the `crypto` dependency to `packages/web/zila.toml`; implement `sign_cookie`, `signed_cookie`, `signed_cookie_any` with `crypto.hmac_sha256` and `crypto.equal`; verify round trip, tampering, moved-name and rotation scenarios

## 4. Client jar

- [x] 4.1 `ClientResponse.cookies` and `Set-Cookie` parsing on the client (`Expires` date parser, `Max-Age`, `Domain`, `Path`, `Secure`); verify with unit-style programs on text inputs (no sockets)
- [ ] 4.2 `web.jar()`, `ClientOptions.jar`, matching rules (host-only, domain, path, scheme, expiry, ignored single-label domain) and use across redirects in `request_with`; verify the login-redirect, secure-over-http and deleted-by-server scenarios

## 5. Documentation and wrap-up

- [x] 5.1 Update `docs/packages.html` (web section), `docs/examples-web-and-ai.html` and add an `examples/` program that logs in with a signed cookie; verify `cargo test --test docs` passes (it does not open sockets)
- [x] 5.2 `CHANGELOG.md` under Unreleased (Added: cookies, jar; Changed: the BREAKING record fields), README gap table unchanged for this item; verify the entry names the breaking change
- [ ] 5.3 Run the socket-opening target `cargo test --test web` (the maintainer runs it: it opens sockets and Windows shows a firewall prompt; the agent does not run it) and the Linux half under WSL; verify both pass, then archive the change
