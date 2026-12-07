## 1. Spikes (shape the API only after these work)

- [ ] 1.1 Linux: from a scratch Zila program, accept one connection and handshake with `SSL_CTX` memory BIOs, a PEM chain and key; and decide the ALPN selection route of design D3 (callback or thunk); verify `openssl s_client -connect` (run by the maintainer) completes the handshake and echo
- [ ] 1.2 Windows: from a scratch program, import the PEM key with `NCryptImportKey`, attach it to the certificate context and complete a server handshake with `AcceptSecurityContext`; verify `openssl s_client` and `curl` (run by the maintainer) complete the handshake

## 2. Configuration and accept

- [x] 2.1 `tools/make-test-certs.sh`, and `tests/data/tls/` fixtures (CA, `localhost` server certificate and key, expired certificate, mismatched key) with a README that says they are test-only; verify `openssl verify -CAfile` accepts the good one and rejects the expired one
- [x] 2.2 `tls.server_config` on both targets (PEM parsing of PKCS#8/PKCS#1/SEC1 in Zila code on Windows, key and certificate matching, expiry check, errors that name the file); verify the four configuration scenarios (verified by running it on the fixtures on Windows and, under WSL, Linux; note for design D2: SChannel cannot use an ephemeral CNG key, so the key is stored under a random `zila-tls-` name in the user's key container and deleted on drop)
- [ ] 2.3 `tls.accept` on both targets, cancellation by `net.Conn.cancel`, closing the raw connection on failure; verify the client-and-server, plain-text-to-TLS, stalled-handshake and 50-handshakes scenarios (implemented; awaiting maintainer run: tests in tests/tls.rs)
- [ ] 2.4 Server ALPN (`ServerConfig.alpn`, selection, `protocol()` on both ends); verify the preference and no-overlap scenarios (implemented; awaiting maintainer run: tests in tests/tls.rs)

## 3. close_notify and buffered I/O

- [ ] 3.1 Send `close_notify` on `close()` on both targets and both roles; empty read only after a received alert; the `TLS: connection closed without close_notify` error; verify the clean-end, truncation and write-after-close scenarios, and update `tests/tls.rs` expectations that relied on the old behavior (implemented, tls side; awaiting maintainer run: tests in tests/tls.rs)
- [ ] 3.2 Adapt the `web` client (`exchange`): a missing `close_notify` is accepted after a complete `Content-Length` or chunked body and an error for a close-delimited body; verify with `web.get` against a local HTTPS server and against `https://example.com/` (maintainer) (implemented; maintainer verifies: `exchange` reads no further after a complete `Content-Length` or chunked body, so a missing `close_notify` never surfaces there, and a trailer cut by it after the last chunk is tolerated; a close-delimited body fails with the `tls` error; the scenarios are in tests/web.rs, `https_round_trip_secure_flag_and_scheme` and `streams_and_wss_sockets_work_over_tls`)
- [ ] 3.3 `tls.Conn.reader()` and `writer()` matching `net.Conn`'s; verify the lines-over-TLS and flush scenarios (implemented; awaiting maintainer run: tests in tests/tls.rs)

## 4. web over TLS

- [ ] 4.1 `app.tls(cert, key)`, handshake inside the per-connection task under `read_timeout`, `Source.secure`, `Request.secure`, `Running.scheme`, ALPN `http/1.1`; verify the HTTPS-round-trip, secure-flag, bad-key-file, plain-to-HTTPS and stalled-handshake scenarios (implemented; maintainer verifies the socket scenarios: tests/web.rs `https_round_trip_secure_flag_and_scheme`, `plain_http_and_a_stalled_handshake_do_not_hold_the_https_server`, `streams_and_wss_sockets_work_over_tls`; the bad-key-file scenario was verified without sockets on Windows: the error names the key and the certificate, `start()` and `run()` refuse afterwards, missing and expired files are reported; the web client gained `ClientOptions.ca_file` and `SocketOptions.ca_file` so that tests can trust the fixture CA)
- [ ] 4.2 Parity: the same programs built for Linux and run under WSL; verify identical output on both targets and that a kernel build with `use tls` still fails to compile (implemented; maintainer verifies: every new web/tls test program and `examples/web_https.zila` compile for Linux and Windows, and `run_tls` in tests/web.rs compares the two outputs under WSL; the kernel rejection is `tls_is_rejected_in_a_bare_metal_kernel` in tests/tls.rs, not run here because the target also holds socket tests)

## 5. Documentation and wrap-up

- [x] 5.1 Update `docs/packages.html` (tls and web sections), `docs/examples-web-and-ai.html`, add an `examples/` HTTPS server program that reads its certificate paths from arguments; verify `cargo test --test docs` passes (done: the sections are in docs/stdlib.html, which is where the web docs live, plus the example in docs/examples-web-and-ai.html through `zila --docs`; the example reads `TLS_CERT` and `TLS_KEY` from the environment because programs have no command-line arguments; `--test docs` passes, 22 tests)
- [x] 5.2 `CHANGELOG.md` under Unreleased (Added: server TLS, buffered TLS I/O, HTTPS in `web`; Changed: `close_notify` handling); README gap table: remove the "TLS" row and "TLS on the server side" from the not-covered sentence; verify the README roadmap test passes (done: `--test docs` passes)
- [ ] 5.3 Run `cargo test --test tls`, `--test web` and the Linux halves (the maintainer runs them: they open sockets and trigger the Windows firewall prompt); verify they pass, then archive the change
