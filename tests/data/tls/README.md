# TLS test fixtures

**Test-only.** Every key in this directory is public (it is committed) and must never be used for
anything real. The certificates are valid for 100 years, so that tests never start failing with
the calendar; `expired.pem` is the exception (valid for one day in 2020).

| File | What it is |
|---|---|
| `ca.pem` | Private test CA. Tests trust it through the client's `ca_file` option. |
| `server.pem`, `server.key` | `localhost`, `127.0.0.1`, `::1`; RSA 2048; key as PKCS#8 |
| `server-pkcs1.key` | the same key as PKCS#1 (`BEGIN RSA PRIVATE KEY`) |
| `chain.pem` | `server.pem` followed by `ca.pem` (leaf first) |
| `ec.pem`, `ec.key` / `ec-pkcs8.key` | ECDSA P-256; key as SEC1 / as PKCS#8 |
| `ec384.pem`, `ec384.key` | ECDSA P-384; key as SEC1 |
| `other.key` | a key that matches none of the certificates (the mismatched key) |
| `expired.pem`, `expired.key` | an expired certificate signed by the CA |

Regenerate with `bash tools/make-test-certs.sh` (needs `openssl`; nothing else does). It ends by
running `openssl verify -CAfile ca.pem` on the good certificates and checking that `expired.pem`
is rejected.
