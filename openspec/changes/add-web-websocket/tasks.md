## 1. SHA-1

- [x] 1.1 `packages/crypto/crypto.zila`: add `sha1` and the streaming `Sha1` in the style of `sha256`/`md5`; verify the `abc`, empty and one-million-`a` vectors with a socket-free test target (`tests/crypto.rs` or the existing crypto test file) and that the Linux build prints the same
- [x] 1.2 Update `docs/packages.html` (crypto section) with `sha1` and its legacy-only note; verify `cargo test --test docs` passes

## 2. Frame codec (no sockets)

- [x] 2.1 `packages/web/web.zila`: frame encoder and decoder over text buffers (7-bit, 16-bit and 64-bit lengths, masking, opcodes, FIN and continuation); verify with a socket-free program that round-trips frames of 0, 125, 126, 65535, 65536 bytes and checks the RFC 6455 section 5.7 examples
- [x] 2.2 Message assembly, incremental UTF-8 validation across fragments, `max_message`, and the protocol-error table (`1002`, `1007`, `1009`); verify each close-code scenario at codec level (inputs as bytes, expected code as output)

## 3. Server upgrade

- [x] 3.1 `Server.websocket`, `websocket_with`, route flag and the built-in final handler that validates the handshake (key, version, `426`/`400`/`405`), computes `Sec-WebSocket-Accept`; verify the accept-key (RFC example), wrong-version, bad-key and plain-GET scenarios
- [x] 3.2 Origin check and `origins` option; subprotocol negotiation; verify the origin and subprotocol scenarios
- [x] 3.3 Takeover in `serve_loop` (needs `add-web-streaming`'s writer lock): send the `101`, run the handler on the connection, then close with `1000`; the takeover is the streaming producer (`is_stream()` true for the `101`) and starts from the `Source` with its buffer intact; middleware runs on the handshake; verify the middleware-refuses, echo and frame-sent-with-the-handshake scenarios
- [x] 3.4 `Socket` (`recv`, `send_text`, `send_binary`, `ping`, `close`, `close_code`, `close_reason`, `protocol`, `drain`), serialized sends, `web.SocketClosed` kind; verify the echo, fragments, large-message and concurrent-senders scenarios
- [ ] 3.5 Close handshake with `close_timeout`, close codes validation, peer-first close, abrupt drop as `1006`/`Io`, `Running.stop()` closing with `1001`; verify the closing scenarios (implemented; maintainer verifies: the close codes, peer-first close, abrupt drop as 1006/`Io` and the 1001 goodbye on stop were verified without sockets, in tests/web_frames.rs; the `close_timeout` expiry and a real `Running.stop()` need sockets)
- [ ] 3.6 `ping_interval`, `pong_timeout`, auto-pong, `max_connections` accounting and no idle/read timeout after upgrade; verify the pong, dead-peer, send-only and quiet-socket scenarios with short intervals (implemented; maintainer verifies: auto-pong, ping interval, dead peer as `Timeout` and `drain` were verified without sockets, in tests/web_frames.rs; `max_connections` accounting and the quiet-socket case need sockets, see tests/web.rs)

## 4. Client

- [ ] 4.1 `web.connect_ws` for `ws://` (handshake validation, masked frames, protocols, headers, no redirects); verify the echo, refused-handshake, wrong-accept and masking scenarios (implemented; maintainer verifies: tests/web.rs has the echo, refused-handshake, wrong-accept and masking scenarios)
- [ ] 4.2 `wss://` through `tls` (depends on `add-tls-server` for a local test; until then the public-host case is verified by the maintainer by hand); verify with a local `wss` echo once that change is archived (implemented through `tls.connect` by the same `open_source` that `https://` uses; maintainer verifies by hand against a public host; the local `wss` echo needs the server side of `add-web-websocket` over `add-tls-server`, which `web` does not have yet) Update: `app.tls` now exists (add-tls-server), `SocketOptions.ca_file` lets the client trust the fixture CA, and tests/web.rs has the local `wss` echo in `streams_and_wss_sockets_work_over_tls`; the maintainer runs it.

## 5. Documentation and wrap-up

- [x] 5.1 Update `docs/packages.html` and `docs/examples-web-and-ai.html`; add an `examples/` chat program (browser page plus a channel-based broadcast); verify `cargo test --test docs` passes
- [x] 5.2 `CHANGELOG.md` under Unreleased (Added: WebSocket server and client, `crypto.sha1`); README gap table: remove "WebSocket" from the not-covered list; verify the README roadmap test passes
- [ ] 5.3 Run `cargo test --test web` and the Linux half under WSL (the maintainer runs them: they open sockets and trigger the Windows firewall prompt), and the Autobahn `fuzzingclient` core cases (1, 2, 3, 4, 5, 6, 7, 9 minus compression) by hand; verify they pass, then archive the change
