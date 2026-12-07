#!/usr/bin/env bash
# Regenerates the TLS test fixtures in tests/data/tls/. Needs openssl; nothing else uses it.
# The keys are TEST-ONLY (see tests/data/tls/README.md). Valid for 100 years, except expired.pem.
set -euo pipefail
export MSYS_NO_PATHCONV=1   # Git Bash on Windows: keep "/CN=..." as it is

here="$(cd "$(dirname "$0")/.." && pwd)"
out="$here/tests/data/tls"
mkdir -p "$out"
cd "$out"
work="$(mktemp -d)"
if command -v cygpath >/dev/null 2>&1; then work="$(cygpath -m "$work")"; fi   # Windows openssl wants C:/ paths
trap 'rm -rf "$work"' EXIT

# a minimal configuration, so that a missing or broken system openssl.cnf does not matter
cat > "$work/openssl.cnf" <<CNF
[req]
distinguished_name = dn
[dn]
CNF
export OPENSSL_CONF="$work/openssl.cnf"

days=36500
san="subjectAltName=DNS:localhost,IP:127.0.0.1,IP:::1"
printf 'basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n%s\n' "$san" > "$work/leaf.ext"

# the private CA (what tests pass as the client's ca_file)
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/ca.key" -out ca.pem -days $days \
    -subj "/CN=Zila Test CA (test only)" \
    -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign"

sign() { # sign <csr> <out.pem> <days>
    openssl x509 -req -in "$1" -CA ca.pem -CAkey "$work/ca.key" -CAcreateserial -CAserial "$work/ca.srl" \
        -out "$2" -days "$3" -extfile "$work/leaf.ext" 2>/dev/null
}

# server.pem + server.key: RSA 2048, key in PKCS#8
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out server.key
openssl req -new -key server.key -subj "/CN=localhost" -out "$work/server.csr"
sign "$work/server.csr" server.pem $days
# the same key as PKCS#1 ("BEGIN RSA PRIVATE KEY")
openssl rsa -in server.key -traditional -out server-pkcs1.key 2>/dev/null || openssl rsa -in server.key -out server-pkcs1.key 2>/dev/null   # 1.1.1 has no -traditional and writes PKCS#1 already

# ec.pem: ECDSA P-256 (key as SEC1 in ec.key, as PKCS#8 in ec-pkcs8.key) and P-384 (ec384.*)
openssl ecparam -name prime256v1 -genkey -noout -out ec.key
openssl pkcs8 -topk8 -nocrypt -in ec.key -out ec-pkcs8.key
openssl req -new -key ec.key -subj "/CN=localhost" -out "$work/ec.csr"
sign "$work/ec.csr" ec.pem $days
openssl ecparam -name secp384r1 -genkey -noout -out ec384.key
openssl req -new -key ec384.key -subj "/CN=localhost" -out "$work/ec384.csr"
sign "$work/ec384.csr" ec384.pem $days

# other.key: a key that belongs to no certificate here (the "mismatched key")
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out other.key

# expired.pem (+ expired.key): signed by the CA, valid for one day in 2020
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out expired.key
openssl req -new -key expired.key -subj "/CN=localhost" -out "$work/expired.csr"
mkdir -p "$work/ca"; : > "$work/ca/index.txt"; echo 01 > "$work/ca/serial"
cat > "$work/ca.cnf" <<CNF
[ca]
default_ca = c
[c]
database = $work/ca/index.txt
new_certs_dir = $work/ca
serial = $work/ca/serial
default_md = sha256
policy = p
unique_subject = no
copy_extensions = none
[p]
commonName = supplied
CNF
openssl ca -batch -config "$work/ca.cnf" -cert ca.pem -keyfile "$work/ca.key" -in "$work/expired.csr" \
    -out expired.pem -startdate 20200101000000Z -enddate 20200102000000Z -extfile "$work/leaf.ext" 2>/dev/null
# `openssl ca` writes a text dump before the PEM: keep only the certificate
openssl x509 -in expired.pem -out "$work/e.pem" && mv "$work/e.pem" expired.pem

# a chain file: leaf first, then the CA
cat server.pem ca.pem > chain.pem

echo "== checks =="
openssl verify -CAfile ca.pem server.pem ec.pem ec384.pem chain.pem
if openssl verify -CAfile ca.pem expired.pem >/dev/null 2>&1; then echo "expired.pem was accepted"; exit 1; else echo "expired.pem: rejected, as expected"; fi
