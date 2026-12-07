## Context

The client side is `packages/tls/tls.zila` (Windows: SChannel through `InitializeSecurityContext`, with a `Conn` that keeps the credentials, context, record sizes and a `pending` buffer) and `packages/tls/linux/tls.zila` (OpenSSL 3 driven through memory BIOs so that waiting never blocks the scheduler). Both already expose ALPN on the client and `upgrade_with` for an existing socket. `web`'s `Source` already holds either a `net.Conn` or a `tls.Conn`. See proposal.md.

## Goals / Non-Goals

**Goals:**
- Same functions and same error messages on Windows and Linux, as the client has.
- A server handshake that never blocks other tasks and can be cancelled by the connection's own timeout (`net.Conn.cancel`).
- Certificates that real tools produce (PEM from openssl, Let's Encrypt, mkcert).

**Non-Goals:**
- Client certificates (mutual TLS), SNI-based certificate selection, OCSP stapling, session tickets control, certificate reload without restarting the listener (`ServerConfig` is immutable; build a new one and use it for new connections).
- Choosing cipher suites or protocol versions (the platform defaults for strong crypto: TLS 1.2 minimum).
- PKCS#12 on Linux (PEM only; see D2 for Windows).

## Decisions

**D1. `ServerConfig` is built once and shared by every connection.** `tls.server_config(cert_file, key_file, opts)` reads the PEM files, validates them (the key matches the certificate, the certificate is not yet expired — an expired one is an error that says so, since every client will refuse it), and returns the value. `opts` has `alpn` (preference order). Errors name the file and the problem. Alternative rejected: pass file names to every `accept` — re-parses per connection and moves the failure from startup to the first client.

**D2. Windows: the key is imported to CNG, not written to disk.** SChannel needs a certificate context that has an associated private key. The PEM certificate becomes a `CERT_CONTEXT` (`CertCreateCertificateContext` on the DER); the PEM key (PKCS#8, or PKCS#1 RSA / SEC1 EC converted to PKCS#8 in Zila code) is imported with `NCryptImportKey` as a `BCRYPT_PKCS8_PRIVATE_KEY_BLOB` into a non-persisted key handle and attached with `CertSetCertificateContextProperty(CERT_NCRYPT_KEY_HANDLE_PROP_ID)`. `AcquireCredentialsHandle` then uses `SCH_CRED_NO_DEFAULT_CREDS` and `paCred` with that context for `SECPKG_CRED_INBOUND`. Alternative rejected: converting to PFX and calling `PFXImportCertStore` — needs a password dance and, by default, persists the key in the user's key container. Supported key types: RSA (2048 bits and above) and ECDSA P-256 and P-384.

**D3. Linux: `SSL_CTX` with memory BIOs, as the client does.** `SSL_CTX_new(TLS_server_method())`, `use_certificate_chain_file`, `use_PrivateKey_file`, `check_private_key`, minimum protocol version 1.2, ALPN selection through `SSL_CTX_set_alpn_select_cb` implemented as server preference. The handshake pumps bytes between the socket and the BIOs with `await`, so the scheduler is never blocked. The callback needs a function pointer from Zila Lang; if the compiler cannot supply one, `SSL_CTX_set_alpn_protos` is not usable on the server side, and the fallback (a documented spike in the tasks) is to read the client's offered list with `SSL_get0_alpn_selected` after a handshake whose server callback is the C-level `SSL_select_next_proto`, called through a tiny assembly thunk in `tls.zila`. The task order puts the spike first.

**D4. `close_notify` semantics are the same in both directions and both platforms.** `close()` sends the alert, then closes the socket, never waiting for the peer's. `read` returns empty text only after a received `close_notify` (clean end); a socket that ends first is an error `TLS: connection closed without close_notify`. This changes the client's behavior for servers that just drop the connection after the response (some do), so the error is distinguishable by its message and kind (`errors.Io`), and `web`'s client treats a missing `close_notify` after a complete `Content-Length` or chunked body as fine (the framing already proved completeness) and as an error only for close-delimited bodies. Alternative rejected: keeping today's behavior (truncation undetectable) — it is the gap the README names.

**D5. Buffered reader and writer reuse `bufio`.** `conn.reader()` and `conn.writer()` return the same `Reader` and `Writer` shapes as `net.Conn` (a `bufio.InBuf`/`OutBuf` plus the connection), with `fill()` and `flush()`. `web`'s `Source` keeps its own buffer; this is for other users (the database drivers, user programs).

**D6. `web` over TLS reuses `Source`.** `app.tls(cert_file, key_file)` builds the `ServerConfig` at call time (so a bad file fails at startup with the error returned) and `accept_loop` wraps each accepted connection with `tls.accept` inside the per-connection task, under `read_timeout` for the handshake (a stuck handshake must not hold an accept slot), then continues as for plain HTTP with `Source.secure` set. A client that sends plain HTTP to the TLS port fails the handshake and the connection is closed (no attempt to answer in cleartext). `Request.secure` is true and `Running.scheme` is `https`. ALPN offered is `["http/1.1"]` until `add-web-http2` adds `h2`.

**D7. Test fixtures are committed, with a long validity.** A private CA (`ca.pem`) and a server certificate (`server.pem`, `server.key`) for `localhost`, `127.0.0.1` and `::1` valid for 100 years, plus an expired one, generated by `tools/make-test-certs.sh` (documented, openssl required only to regenerate). Tests trust the CA with the client's `ca_file` option; client validation is never weakened. Keys are test-only and say so in `tests/data/tls/README.md`.

## Risks / Trade-offs

- [SChannel server-side API is intricate and rarely exercised in Zila Lang's FFI] → the first tasks are spikes that print a handshake against `curl`/`openssl s_client` (maintainer-run) before the API is shaped.
- [A server that sends a response and drops without `close_notify` now fails on the client] → D4: only close-delimited bodies are affected, and the message names the cause.
- [Private key material in memory] → not wiped (the runtime has no secure memory); documented; not written to disk on Windows (D2).
- [ALPN callback from Zila Lang on Linux] → spike first, with the thunk fallback of D3.

## Migration Plan

Additive for the API. The `close_notify` check changes the client's failure mode in one case (D4); it is listed under Changed in the CHANGELOG.
