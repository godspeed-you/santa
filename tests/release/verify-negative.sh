#!/bin/sh
# Release verification with real Sigstore signatures (SANTA-SPEC-01 §18.8,
# gate K02): positive online and offline verification of a candidate asset
# set, and negative cases that must each fail for the stated reason.
#
#   tests/release/verify-negative.sh <signed-dist> <signed-negatives> <commit> <candidate-ref> <version>
#
# <signed-dist>: asset set signed by the NON-PRODUCTION identity
# release.yml@<candidate-ref>; <signed-negatives>: output of
# make-signed-negatives.sh. SANTA_OTHER_ISSUER_BLOB/_BUNDLE: a blob with a
# valid Sigstore bundle of another identity and issuer (the pinned cosign
# release binary and its bundle); SANTA_FOREIGN_BLOB/_BUNDLE/_VERSION: a
# GitHub Actions bundle of another repository (sigstore/gitsign v0.18.0).
# Needs cosign v3.1.6 in PATH; offline
# checks use a network namespace without interfaces (unshare) when available.
set -u
here=$(cd "$(dirname "$0")/../.." && pwd)
dist=$(cd "$1" && pwd); neg=$(cd "$2" && pwd); commit=$3; ref=$4; v=$5
V=$here/scripts/verify-release.sh
W=$(mktemp -d /tmp/santa-k02.XXXXXX); trap 'rm -rf "$W"' EXIT
pass=0; fail=0
ok() { pass=$((pass + 1)); echo "PASS: $*"; }
bad() { fail=$((fail + 1)); echo "FAIL: $*"; }
# expect_fail <description> <reason ERE> <verify-release args...>
expect_fail() {
  d=$1; why=$2; shift 2
  if "$V" "$@" > "$W/o" 2>&1; then bad "$d: verification succeeded"; sed 's/^/    /' "$W/o"
  elif grep -Eq "$why" "$W/o"; then ok "$d -> rejected ($(grep -Eo "$why" "$W/o" | head -1))"
  else bad "$d: rejected for another reason"; sed 's/^/    /' "$W/o" | tail -5; fi
}
copy() { rm -rf "$W/c"; cp -r "$dist" "$W/c"; echo "$W/c"; }
flip() { python3 -I -c 'import sys; p=sys.argv[1]; b=bytearray(open(p,"rb").read()); b[int(sys.argv[2])]^=1; open(p,"wb").write(b)' "$1" "$2"; }
echo "# cosign $(cosign version --json 2>/dev/null | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["gitVersion"])'); candidate identity release.yml@$ref; commit $commit"

# --- positive ---
"$V" --identity-ref "$ref" --commit "$commit" "$dist" "$v" > "$W/p1" 2>&1 && grep -q '^VERIFIED-NON-PRODUCTION' "$W/p1" \
  && ok "candidate set verifies online with the candidate identity (labelled NON-PRODUCTION)" || { bad "online positive"; cat "$W/p1"; }
mkdir -p "$W/home"; HOME=$W/home cosign initialize >/dev/null 2>&1
root=$(find "$W/home/.sigstore" -name trusted_root.json | head -1)
[ -n "$root" ] && cp "$root" "$W/trusted_root.json"
offline() {
  if unshare -rn true 2>/dev/null; then unshare -rn "$@"
  elif sudo -n true 2>/dev/null; then sudo -n unshare -n sudo -n -u "$(id -un)" env PATH="$PATH" HOME="$W/home-off" "$@"
  else echo "no way to run offline (unshare)"; return 99; fi
}
mkdir -p "$W/home-off"
offline sh -c 'ip -o link 2>/dev/null | grep -v " lo:" | grep -q . && { echo "network present"; exit 98; }; exec "$@"' _ \
  "$V" --trusted-root "$W/trusted_root.json" --identity-ref "$ref" --commit "$commit" "$dist" "$v" > "$W/p2" 2>&1 \
  && grep -q 'trusted root trusted_root.json, offline' "$W/p2" && ok "offline verification in a network namespace without interfaces, independently obtained trusted root (TUF)" \
  || { bad "offline positive"; cat "$W/p2"; }

# --- negative: payload, manifest, provenance, inventory ---
c=$(copy); flip "$c/santa-$v-x86_64-linux-musl" 4096
expect_fail "modified standalone binary" "digest mismatch: santa-$v-x86_64-linux-musl" --identity-ref "$ref" "$c" "$v"
c=$(copy); flip "$c/santa_${v}_amd64.deb" 2000
expect_fail "modified DEB package" "digest mismatch: santa_${v}_amd64.deb" --identity-ref "$ref" "$c" "$v"
c=$(copy); flip "$c/santa-$v-1.aarch64.rpm" 3000
expect_fail "modified RPM package" "digest mismatch: santa-$v-1.aarch64.rpm" --identity-ref "$ref" "$c" "$v"
c=$(copy); sed -i '1s/^./f/' "$c/SHA256SUMS"; [ "$(head -c1 "$dist/SHA256SUMS")" = f ] && sed -i '1s/^./e/' "$c/SHA256SUMS"
expect_fail "modified SHA256SUMS" "Sigstore verification" --identity-ref "$ref" "$c" "$v"
c=$(copy); sed -i "s/$commit/$(echo "$commit" | tr 0-9a-f 1-9a-f0)/" "$c/provenance.json"
expect_fail "modified provenance (commit re-pointed)" "digest mismatch: provenance.json" --identity-ref "$ref" "$c" "$v"
c=$(copy); rm "$c/SHA256SUMS.sigstore.json"
expect_fail "missing signature bundle" "missing asset SHA256SUMS.sigstore.json" --identity-ref "$ref" "$c" "$v"
c=$(copy); rm "$c/santa_${v}_arm64.deb.spdx.json"
expect_fail "missing payload asset" "missing asset santa_${v}_arm64.deb.spdx.json" --identity-ref "$ref" "$c" "$v"
c=$(copy); echo extra > "$c/santa-$v-extra-payload"
expect_fail "extra unsigned payload" "unexpected file santa-$v-extra-payload" --identity-ref "$ref" "$c" "$v"
expect_fail "duplicate manifest entry (signed)" "duplicate entry" --identity-ref "$ref" "$neg/duplicate-entry" "$v"
expect_fail "unsafe manifest name (signed)" "unsafe file name" --identity-ref "$ref" "$neg/unsafe-name" "$v"
expect_fail "manifest omits an asset (signed)" "covers .* differently" --identity-ref "$ref" "$neg/missing-entry" "$v"
expect_fail "manifest lists an absent asset (signed)" "covers .* differently" --identity-ref "$ref" "$neg/extra-entry" "$v"

# --- negative: identity, issuer, trust root, transparency, source ---
expect_fail "valid signature of another identity (candidate ref) under the production policy" "Sigstore verification" "$dist" "$v"
expect_fail "wrong ref (another branch)" "Sigstore verification" --identity-ref refs/heads/not-the-candidate "$dist" "$v"
if [ -n "${SANTA_OTHER_ISSUER_BLOB:-}" ]; then
  c=$(copy); cp "$SANTA_OTHER_ISSUER_BLOB" "$c/SHA256SUMS"; cp "$SANTA_OTHER_ISSUER_BUNDLE" "$c/SHA256SUMS.sigstore.json"
  cosign verify-blob --bundle "$c/SHA256SUMS.sigstore.json" --certificate-identity-regexp '.*' --certificate-oidc-issuer-regexp '.*' "$c/SHA256SUMS" >/dev/null 2>&1 \
    && ok "control: the other-issuer bundle is itself a valid Sigstore signature" || bad "control: other-issuer bundle invalid"
  expect_fail "valid signature from another repository and OIDC issuer" "Sigstore verification" --identity-ref "$ref" "$c" "$v"
else bad "no other-issuer fixture (SANTA_OTHER_ISSUER_BLOB)"; fi
# Same issuer, same workflow file name, a tag ref - another repository (a
# real GitHub Actions bundle; independent review of rc.1, NF follow-up).
if [ -n "${SANTA_FOREIGN_BLOB:-}" ]; then
  fv=${SANTA_FOREIGN_VERSION:?}
  cosign verify-blob --bundle "$SANTA_FOREIGN_BUNDLE" --certificate-identity-regexp '^https://github.com/sigstore/' \
    --certificate-oidc-issuer https://token.actions.githubusercontent.com "$SANTA_FOREIGN_BLOB" >/dev/null 2>&1 \
    && ok "control: the foreign-repository bundle is a valid GitHub Actions signature" || bad "control: foreign bundle invalid"
  rm -rf "$W/f"; mkdir "$W/f"
  for f in "$dist"/*; do n=$(basename "$f"); cp "$f" "$W/f/$(echo "$n" | sed "s/$v/$fv/")"; done
  cp "$SANTA_FOREIGN_BLOB" "$W/f/SHA256SUMS"; cp "$SANTA_FOREIGN_BUNDLE" "$W/f/SHA256SUMS.sigstore.json"
  expect_fail "valid GitHub Actions signature of another repository (release.yml, tag ref)" "Sigstore verification" "$W/f" "$fv"
  expect_fail "same, with the foreign ref as candidate identity" "Sigstore verification" --identity-ref "refs/tags/v$fv" "$W/f" "$fv"
else bad "no foreign-repository fixture (SANTA_FOREIGN_BLOB)"; fi
python3 -I - "$W/trusted_root.json" "$W/untrusted_root.json" <<'PY'
import json, sys
r = json.load(open(sys.argv[1])); r["certificateAuthorities"] = []  # remove every Fulcio CA
json.dump(r, open(sys.argv[2], "w"))
PY
expect_fail "untrusted root (trusted root without the issuing Fulcio CA)" "Sigstore verification" --trusted-root "$W/untrusted_root.json" --identity-ref "$ref" "$dist" "$v"
c=$(copy); python3 -I - "$c/SHA256SUMS.sigstore.json" <<'PY'
import base64, json, sys
p = sys.argv[1]; b = json.load(open(p)); e = b["verificationMaterial"]["tlogEntries"][0]
proof = e.get("inclusionProof", {})
if proof.get("hashes"):
    h = bytearray(base64.b64decode(proof["hashes"][0])); h[0] ^= 1; proof["hashes"][0] = base64.b64encode(bytes(h)).decode()
else:
    body = bytearray(base64.b64decode(e["canonicalizedBody"])); body[-2] ^= 1; e["canonicalizedBody"] = base64.b64encode(bytes(body)).decode()
json.dump(b, open(p, "w"))
PY
expect_fail "invalid transparency evidence (inclusion proof altered)" "Sigstore verification" --identity-ref "$ref" "$c" "$v"
other=$(echo "$commit" | tr 0-9a-f 1-9a-f0)
expect_fail "wrong source commit" "Sigstore verification" --identity-ref "$ref" --commit "$other" "$dist" "$v"
expect_fail "replay as a newer release (same signed set claimed as $v.9)" "missing asset" --identity-ref "$ref" "$dist" "$(echo "$v" | sed 's/\.\([0-9]*\)$/.9\1/')"
c=$(copy); for f in "$c"/*; do n=$(basename "$f"); m=$(echo "$n" | sed "s/$v/0.9.9/"); [ "$n" = "$m" ] || mv "$f" "$c/$m"; done
expect_fail "replay with renamed assets (claimed as 0.9.9)" "covers .* differently|Sigstore verification|provenance is for version" --identity-ref "$ref" "$c" 0.9.9
echo "release verification: $pass passed, $fail failed"
[ $fail -eq 0 ]
