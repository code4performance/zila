## Purpose

Server-side TLS for Zila Lang programs on Windows (SChannel) and Linux (OpenSSL 3): loading a certificate and key, accepting a TLS connection on an accepted socket, selecting an application protocol, closing cleanly, and buffered reading and writing, with the same behavior on both.

## ADDED Requirements

### Requirement: Server configuration
`tls.server_config(cert_file, key_file, opts)` SHALL read a PEM certificate chain (leaf first) and a PEM private key (PKCS#8, PKCS#1 RSA or SEC1 EC; RSA of 2048 bits or more, ECDSA P-256 or P-384) and return `ServerConfig or error`. It SHALL fail, with an error that names the file and the problem, when a file cannot be read or parsed, when the key does not match the leaf certificate, when the key type is unsupported, or when the leaf certificate has expired. `opts.alpn` SHALL be the server's list of application protocols in preference order. The private key SHALL NOT be written to disk by the library.

#### Scenario: Valid files
- **WHEN** a program calls `server_config` with the fixture certificate and key
- **THEN** it returns a configuration

#### Scenario: Key does not match
- **WHEN** the key belongs to another certificate
- **THEN** it returns an error that says the key does not match the certificate

#### Scenario: Missing file
- **WHEN** the certificate path does not exist
- **THEN** the error names that path

#### Scenario: Expired certificate
- **WHEN** the leaf certificate's validity ended in the past
- **THEN** it returns an error that says the certificate has expired

### Requirement: Accepting a connection
`tls.accept(raw, config)` SHALL return a future of `tls.Conn or error`. It SHALL run the server handshake over an `net.Conn` obtained from `net.Listener.accept`, offer TLS 1.2 as the lowest version, and never block the other tasks while it waits for the network. Cancelling the underlying connection (the `net.Conn.cancel` used by `web`'s timeouts) SHALL end a pending handshake with an error. On failure `accept` SHALL close the underlying connection. The returned `Conn` SHALL have the same `read`, `write` and `close` as a client connection.

#### Scenario: Client and server in one program
- **WHEN** a program listens, accepts one connection with `tls.accept` and a second task connects with `tls.connect_with` trusting the fixture CA, writes `ping` and reads
- **THEN** the server reads `ping`, replies `pong` and the client reads `pong`

#### Scenario: Plain text to a TLS port
- **WHEN** a client sends `GET / HTTP/1.1` in the clear to the TLS server
- **THEN** `accept` returns an error and the connection is closed

#### Scenario: Stalled handshake
- **WHEN** a client connects and sends nothing, and the connection is cancelled after one second
- **THEN** `accept` returns an error after about one second and other connections are still accepted meanwhile

#### Scenario: Many handshakes at once
- **WHEN** 50 clients connect at the same time
- **THEN** all 50 handshakes complete and each exchange is correct

### Requirement: Server-side ALPN
When `config.alpn` is not empty, `tls.accept` SHALL select the first protocol of the server's list that the client offered and `conn.protocol()` SHALL return it on the server and on the client. When the client offers none of them, the handshake SHALL still succeed with `conn.protocol()` empty. When the client offers no ALPN, `protocol()` SHALL be empty.

#### Scenario: Preference
- **WHEN** the server lists `h2, http/1.1` and the client offers `http/1.1, h2`
- **THEN** both sides report `h2`

#### Scenario: No overlap
- **WHEN** the client offers only `spdy/3`
- **THEN** the handshake succeeds and both sides report empty text

### Requirement: Closing and close_notify
`conn.close()` SHALL send a TLS `close_notify` alert before closing the socket, on client and server connections, without waiting for the peer's alert. `read` SHALL return empty text only after a `close_notify` was received. A connection whose socket ends without one SHALL make `read` return an error with the message `TLS: connection closed without close_notify`, and a connection cut in the middle of a record SHALL remain an error as before. Reading after the connection is closed SHALL return empty text and writing SHALL return an error, as before.

#### Scenario: Clean end
- **WHEN** one side writes `bye` and closes
- **THEN** the other side reads `bye` and then empty text

#### Scenario: Truncation
- **WHEN** a peer closes its socket without sending `close_notify`
- **THEN** the other side's `read` returns the error `TLS: connection closed without close_notify`

#### Scenario: Write after close
- **WHEN** a program writes after `close()`
- **THEN** `write` returns an error

### Requirement: Buffered reader and writer
`tls.Conn.reader()` SHALL return a reader with the same operations as `net.Conn.reader()` (`fill()` and the `bufio` input buffer: reading lines and exact counts), and `tls.Conn.writer()` a writer with `flush()`, so that code written against `bufio` over a socket works over TLS unchanged. The peer's `close_notify` SHALL finish the reader's buffer.

#### Scenario: Lines over TLS
- **WHEN** a peer writes `a\nb\n` and closes
- **THEN** the reader returns the lines `a` and `b` and then reports the end

#### Scenario: Flush
- **WHEN** a program writes three small pieces into the writer and flushes
- **THEN** the peer receives all three in order

### Requirement: Same behavior on Windows and Linux
`tls.server_config`, `tls.accept`, ALPN selection, `close_notify` handling and the buffered reader and writer SHALL give the same results and the same error messages on Windows (SChannel) and Linux (OpenSSL 3). A program that uses the server side on Linux SHALL be dynamically linked (as the client side is). In a bare-metal kernel `use tls` SHALL still be rejected at compile time.

#### Scenario: Same program, same output
- **WHEN** the client-and-server program is built for Windows and Linux and run
- **THEN** both print the same text
