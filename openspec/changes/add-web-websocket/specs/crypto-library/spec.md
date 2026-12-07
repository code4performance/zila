## ADDED Requirements

### Requirement: SHA-1 for protocol compatibility
`use crypto` SHALL provide `crypto.sha1(data)` returning the 20 byte digest as raw bytes in a `text`, and a streaming form (`crypto.Sha1` with `add` and `finish`) that gives the same digest as the one-shot form for inputs of any length. Results SHALL equal the published vectors (FIPS 180-4 and RFC 3174). The function is for protocols that require it (the WebSocket handshake) and the documentation SHALL say it is not for new security uses.

#### Scenario: SHA-1 vector
- **WHEN** a program hashes `abc` and writes the digest with `crypto.hex`
- **THEN** the output is `a9993e364706816aba3e25717850c26c9cd0d89d`

#### Scenario: Empty input
- **WHEN** a program hashes the empty text
- **THEN** the hex is `da39a3ee5e6b4b0d3255bfef95601890afd80709`

#### Scenario: Streaming equals one-shot
- **WHEN** a program feeds one million `a` characters to a `Sha1` in pieces of 7 bytes
- **THEN** the hex is `34aa973cd4c4daa4f61eeb2bdbad27316534016f`, equal to `crypto.sha1` of the same text in one call

#### Scenario: Same on both targets
- **WHEN** the vector program is built for Windows and Linux and run
- **THEN** both print the same text
