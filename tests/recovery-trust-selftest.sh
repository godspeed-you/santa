#!/bin/sh
# MB-1 self-test of tests/recovery-trust.sh: the real scenario passes, and
# deliberately injected unexpected outcomes make the script exit non-zero:
# an unexpected success, a refusal for the wrong reason, a failed setup step
# and an interrupted (incomplete) run. The injection is a wrapper around the
# real binary; the script under test is unchanged.
#
#   tests/recovery-trust-selftest.sh <santa-binary>
#
# Exits non-zero unless every case behaves as stated.
set -u
repo=$(cd "$(dirname "$0")/.." && pwd)
bin=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
W=$(mktemp -d /tmp/santa-mb1.XXXXXX) || exit 1
trap 'rm -rf "$W"' EXIT
fail=0
wrap() { # wrap <name> <shell snippet run before exec; $1.. are the CLI args>
  mkdir -p "$W/$1"
  printf '#!/bin/sh\n%s\nexec "%s" "$@"\n' "$2" "$bin" > "$W/$1/santa"
  chmod +x "$W/$1/santa"
}
# run <case> <expected: pass|fail> <required output ERE> <binary>
run() {
  "$repo/tests/recovery-trust.sh" "$4" > "$W/$1.log" 2>&1; st=$?
  last=$(tail -n 1 "$W/$1.log")
  if [ "$2" = pass ]; then
    [ $st -eq 0 ] && echo "$last" | grep -q '^RESULT: PASS' || { echo "FAIL [$1]: expected exit 0 / PASS, got exit $st: $last"; fail=1; return; }
  else
    [ $st -ne 0 ] && echo "$last" | grep -q '^RESULT: FAIL' || { echo "FAIL [$1]: expected non-zero exit / FAIL, got exit $st: $last"; fail=1; return; }
  fi
  grep -Eq "$3" "$W/$1.log" || { echo "FAIL [$1]: output lacks /$3/"; fail=1; return; }
  echo "ok [$1]: exit $st, $last"
}
run real pass 'RESULT: PASS \([0-9]+ checks\)' "$bin"
# 1. Unexpected success: every 'draft add' reports success without asking the server.
wrap unexpected-success 'for a in "$@"; do [ "$a" = draft ] && exit 0; done'
run unexpected-success fail 'UNEXPECTED: SA package \(draft add\): succeeded' "$W/unexpected-success/santa"
# 2. Wrong rejection reason: after the setup's first 'draft add', 'draft add'
#    fails, but not because of the revoked key.
wrap wrong-reason "c=$W/wrong-reason/count"'
for a in "$@"; do if [ "$a" = draft ]; then n=$(cat "$c" 2>/dev/null || echo 0); echo $((n + 1)) > "$c"
  [ "$n" -ge 1 ] && { echo "santa: 503 (unavailable): injected" >&2; exit 5; }; fi; done'
run wrong-reason fail 'refused for another reason' "$W/wrong-reason/santa"
# 3. Failed setup: the backup step fails.
wrap setup-failure 'for a in "$@"; do [ "$a" = backup ] && exit 1; done'
run setup-failure fail 'SETUP FAILED: backup' "$W/setup-failure/santa"
# 4. Incomplete execution: the run is terminated during the first restore.
wrap incomplete 'for a in "$@"; do [ "$a" = restore ] && { kill -TERM $PPID; sleep 1; exit 1; }; done'
run incomplete fail 'RESULT: FAIL \(incomplete' "$W/incomplete/santa"
[ $fail -eq 0 ] && echo "recovery-trust self-test: PASS (5 cases)" || echo "recovery-trust self-test: FAIL"
exit $fail
