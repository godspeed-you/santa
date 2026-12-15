#!/bin/sh
# Server-side actions during the client matrix (runs as root in the server
# container; management actions go through the API as the santa-operator user).
set -eu
. /exchange/state
S="setpriv --reuid=santa-operator --regid=santa-operator --init-groups --no-new-privs santa"
P=/var/lib/santa/published
case $1 in
  publish-b-apt) $S publish deb stable --snapshot "$SNAP_B" >/dev/null ;;
  rollback-a-apt) $S rollback deb stable --snapshot "$SNAP_A" >/dev/null ;;
  publish-b-rpm) $S publish el stable --snapshot "$RSNAP_B" >/dev/null ;;
  rollback-a-rpm) $S rollback el stable --snapshot "$RSNAP_A" >/dev/null ;;
  # Simulated storage/transport tampering (attacker modifies served bytes).
  tamper-pkg) f=$(ls $P/$2); cp "$f" /tmp/orig; chmod u+w "$f"; off=$(( $(stat -c %s "$f") - 10 ))
    b=$(dd if="$f" bs=1 skip=$off count=1 2>/dev/null | od -An -tu1 | tr -d ' ')
    printf "\\$(printf %03o $(( (b + 1) % 256 )))" | dd of="$f" bs=1 seek=$off conv=notrunc 2>/dev/null
    cmp -s "$f" /tmp/orig && { echo "tamper failed"; exit 1; } || true ;;
  restore-pkg) f=$(ls $P/$2); cat /tmp/orig > "$f" ;;
  # The tampered file must be *newer* than the original (as a replaced file
  # would be): mutable files of rapidly published generations can carry
  # mtimes ahead of the clock, and a tampered copy with an older mtime is
  # answered 304 — the client then keeps its verified copy and never sees
  # the tampered bytes, so the negative test would prove nothing.
  tamper-meta) f=$P/$2; cp "$f" /tmp/orig-meta; t=$(stat -c %Y "$f"); echo "$t" > /tmp/orig-meta.mtime
    sed -i "$3" "$f"; n=$(date +%s); [ "$n" -gt "$t" ] || n=$((t + 1)); touch -d "@$n" "$f" ;;
  restore-meta) f=$P/$2; cat /tmp/orig-meta > "$f"; t=$(cat /tmp/orig-meta.mtime); n=$(date +%s)
    [ "$n" -gt "$((t + 1))" ] || n=$((t + 2)); touch -d "@$n" "$f" ;;
  stop-manage) kill "$(cat /run/santa-manage.pid)"; sleep 1; ! kill -0 "$(cat /run/santa-manage.pid)" 2>/dev/null ;;
  *) echo "unknown action $1"; exit 2 ;;
esac
