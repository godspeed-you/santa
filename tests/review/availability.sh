#!/bin/sh
# Runs the independent reviewer's availability probes (unchanged scripts in
# this directory) against a given santa binary: R-04 slow-read exhaustion of
# santa serve, and R-03 reader slow-body lockout of local administration.
#   tests/review/availability.sh <santa-binary> [max_connections]
set -eu
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); n=${2:-4}
here=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mktemp -d /tmp/santa-avail.XXXXXX); R=$W/root; mkdir -p $R/run $W/tls
cleanup() { kill $MP $SP 2>/dev/null || true; rm -rf "$W"; }
trap cleanup EXIT
echo "# binary sha256 $(sha256sum "$bin" | cut -c1-64) ($("$bin" --version))"
# PKI for mTLS (reader identity) via openssl (test tooling only).
cd $W/tls
# Fixture CA with explicit CA extensions (Python >= 3.13 verifies strictly;
# review NF-10). Test fixture only; verification is not weakened.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout ca.key -out ca.pem -days 2 -subj "/CN=Santa Test CA" \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign,cRLSign 2>/dev/null
for c in server reader; do
  openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout $c.key -out $c.csr -subj "/CN=$c" 2>/dev/null
  if [ $c = server ]; then ext="subjectAltName=DNS:localhost"; else ext="extendedKeyUsage=clientAuth"; fi
  openssl x509 -req -in $c.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out $c.pem -days 2 -extfile /dev/stdin 2>/dev/null <<X
$ext
X
  chmod 600 $c.key
done
FP=sha256:$(openssl x509 -in reader.pem -outform der | sha256sum | cut -c1-64)
cd - >/dev/null
MPORT=$(python3 -I -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
SPORT=$(python3 -I -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
cat > $W/manage.toml <<C
config_version = 1
[paths]
private_root = "$R/private"
published_root = "$R/published"
keys_dir = "$R/keys"
trusted_keys_dir = "$R/trusted"
socket = "$R/run/manage.sock"
[limits]
max_connections = $n
[remote]
listen = "127.0.0.1:$MPORT"
cert = "$W/tls/server.pem"
key = "$W/tls/server.key"
client_ca = "$W/tls/ca.pem"
[[remote.clients]]
name = "ci-reader"
fingerprint = "$FP"
scope = "reader"
C
"$bin" init --config $W/manage.toml >/dev/null
F=$("$bin" --json key generate --out-dir $R/keys | sed -n 's/.*"fingerprint": "\([0-9A-F]*\)".*/\1/p')
"$bin" manage --config $W/manage.toml 2>/dev/null & MP=$!
until "$bin" --socket $R/run/manage.sock status >/dev/null 2>&1; do sleep 0.1; done
S="$bin --socket $R/run/manage.sock"
$S repo create tools --type generic --signing-key $F >/dev/null; $S channel create tools stable >/dev/null
head -c 67108864 /dev/urandom > $W/big.bin
D=$($S --json artifact import --format generic --name big --pkg-version 1 --variant x --filename big.bin $W/big.bin | sed -n 's/.*"sha256": "\(sha256:[0-9a-f]*\)".*/\1/p' | head -1)
$S draft add tools stable $D >/dev/null
SN=$($S --json snapshot create tools stable | sed -n 's/.*"id": "\(snap-[0-9a-f]*\)".*/\1/p' | head -1)
$S publish tools stable --snapshot $SN >/dev/null
printf 'config_version = 1\npublished_root = "%s"\nlisten = ["127.0.0.1:%s"]\nallow_writable_root = true\n[limits]\nmax_connections = %s\n' "$R/published" $SPORT $n > $W/serve.toml
"$bin" serve --config $W/serve.toml 2>/dev/null & SP=$!
sleep 1
echo "# R-04: $n stalled readers vs. a fresh /healthz request (reviewer script tests/review/slow_clients.py)"
python3 -I "$here/tests/review/slow_clients.py" 127.0.0.1 $SPORT /generic/tools/stable/files/sha256/${D#sha256:}/big.bin $n
echo "# R-03: $n reader-scope slow-body mTLS clients vs. local administration (tests/review/mgmt_slowbody.py)"
python3 -I "$here/tests/review/mgmt_slowbody.py" 127.0.0.1 $MPORT $n "$bin" $R/run/manage.sock $W/tls
echo "# R-03 (pre-auth): $n unauthenticated TCP holders vs. local administration (tests/review/mgmt_preauth.py)"
python3 -I "$here/tests/review/mgmt_preauth.py" 127.0.0.1 $MPORT $n "$bin" $R/run/manage.sock
