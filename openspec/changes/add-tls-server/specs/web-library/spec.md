## ADDED Requirements

### Requirement: Serving HTTPS
`app.tls(cert_file, key_file)` SHALL make the server accept TLS connections using `tls.server_config`, returning the configuration error (and leaving the server unusable for `run` and `start`) when the files are bad. Each accepted connection SHALL complete the TLS handshake within `read_timeout`, or be closed, without delaying other connections; a client that sends plain HTTP to the port SHALL be disconnected. Requests SHALL be handled exactly as over plain HTTP, `Request.secure` SHALL be `true` (and `false` otherwise), `Running.scheme` SHALL be `https`, and keep-alive, limits, timeouts and middleware SHALL behave the same. The server SHALL offer `http/1.1` through ALPN.

#### Scenario: HTTPS round trip
- **WHEN** a program starts a server with `app.tls(cert, key)` and a route returning `ok`, and calls `web.get("https://localhost:PORT/")` with a client that trusts the fixture CA
- **THEN** the result has status `200` and body `ok`

#### Scenario: Secure flag
- **WHEN** a handler returns `req.secure` as text over HTTPS and over HTTP on another server
- **THEN** the answers are `true` and `false`

#### Scenario: Bad key file
- **WHEN** `app.tls` is given a key that does not match the certificate
- **THEN** it returns the error and the program can print it

#### Scenario: Plain HTTP to the HTTPS port
- **WHEN** a client sends a plain HTTP request to the TLS port
- **THEN** the connection is closed and other clients are still served

#### Scenario: Stalled handshake
- **WHEN** a client connects to the TLS port and sends nothing
- **THEN** it is disconnected after `read_timeout` and other clients keep being served
