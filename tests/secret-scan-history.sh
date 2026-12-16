#!/bin/sh
# MB-3 regression: scripts/secret-scan.sh history scans exactly the history
# reachable from the tested commit. A synthetic SHA-256 repository holds
# harmless, generated scanner markers (a test-only rule; never a real
# credential format):
#
#   root - A(marker-ancestor) - M(merge) - T(tested) - D(marker-descendant)
#        \                   /
#         B(marker-side) ---+                       U(orphan ref + tag, marker-unrelated)
#
# M itself introduces marker-merge (an "evil merge" change).
# Expected for T: marker-ancestor, marker-side and marker-merge detected;
# marker-descendant and marker-unrelated not reported; abbreviated ids, a
# checkout other than T and a shallow clone are refused.
#
#   tests/secret-scan-history.sh
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
scan=$repo/scripts/secret-scan.sh
W=$(mktemp -d /tmp/santa-mb3.XXXXXX); trap 'rm -rf "$W"' EXIT
fail=0
ok() { echo "ok: $*"; }
bad() { echo "FAIL: $*"; fail=1; }
mk() { printf 'SANTA%sSCANMARKER%s\n' "-" "-$1-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n' | tr a-f A-F)"; }
g() { git -C "$W/r" -c user.name=fixture -c user.email=fixture@example.invalid -c commit.gpgsign=false "$@"; }
git init -q --object-format=sha256 -b main "$W/r"
cat > "$W/r/.gitleaks.toml" <<'EOF'
# Test-only rule for synthetic markers (MB-3 regression fixture).
[extend]
useDefault = true
[[rules]]
id = "santa-scan-marker"
description = "Synthetic Santa scanner marker (test fixture, not a secret)"
regex = '''SANTA-SCANMARKER-[a-z]+-[0-9A-F]{12}'''
EOF
echo base > "$W/r/README"; g add -A; g commit -q -m root
mk ancestor > "$W/r/a.txt"; g add -A; g commit -q -m A
g switch -q -c side HEAD~1
mk side > "$W/r/b.txt"; g add -A; g commit -q -m B
g switch -q main
g merge -q --no-ff --no-commit side >/dev/null 2>&1
mk merge > "$W/r/m.txt"; g add -A; g commit -q -m M
echo tested > "$W/r/t.txt"; g add -A; g commit -q -m T
T=$(g rev-parse HEAD)
g switch -q -c later
mk descendant > "$W/r/d.txt"
g add -A; g commit -q -m D
g switch -q --orphan unrelated
g rm -q -rf . >/dev/null 2>&1 || true
git -C "$W/r" show main:.gitleaks.toml > "$W/r/.gitleaks.toml"
mk unrelated > "$W/r/u.txt"; g add -A; g commit -q -m U; g tag -a -m "unrelated tag" u-tag
g switch -q --detach "$T"
[ "$(g rev-parse --show-object-format)" = sha256 ] || { echo "fixture is not SHA-256"; exit 1; }
echo "fixture: tested commit $T; refs: $(g for-each-ref --format='%(refname:short)' | tr '\n' ' ')"

report() { # report <log>: files of the (redacted) findings
  sed -n 's/^File:[[:space:]]*\(.*\)$/\1/p' "$1" | sort -u | tr '\n' ' '
}
set +e
"$scan" history "$T" "$W/r" > "$W/scan.log" 2>&1; st=$?
set -e
files=$(report "$W/scan.log")
echo "findings in files: $files"
[ $st -ne 0 ] && ok "scan of T fails on findings (exit $st)" || bad "scan of T did not fail"
case " $files " in *" a.txt "*) ok "ancestor marker detected" ;; *) bad "ancestor marker missed" ;; esac
case " $files " in *" b.txt "*) ok "merge-ancestry (side branch) marker detected" ;; *) bad "side-branch marker missed" ;; esac
case " $files " in *" m.txt "*) ok "marker introduced by the merge commit itself detected" ;; *) bad "evil-merge marker missed" ;; esac
case " $files " in *" d.txt "*) bad "descendant marker contaminated the result" ;; *) ok "descendant (newer branch) not scanned" ;; esac
case " $files " in *" u.txt "*) bad "unrelated ref/tag marker contaminated the result" ;; *) ok "unrelated ref and tag not scanned" ;; esac
grep -q "scope: history reachable from $T" "$W/scan.log" && ok "scope line names the exact commit" || bad "scope line"

# Exact selection: abbreviated ids and mismatching checkouts are refused.
short=$(echo "$T" | cut -c1-12)
"$scan" history "$short" "$W/r" > "$W/short.log" 2>&1 && bad "abbreviated id accepted" || \
  { grep -q "not a full sha256 commit id" "$W/short.log" && ok "abbreviated id refused" || bad "abbreviated id: wrong reason: $(tail -1 $W/short.log)"; }
g switch -q --detach later
"$scan" history "$T" "$W/r" > "$W/co.log" 2>&1 && bad "scan with another checkout accepted" || \
  { grep -q "not the tested commit" "$W/co.log" && ok "checkout other than the tested commit refused" || bad "checkout check: $(tail -1 $W/co.log)"; }
g switch -q --detach "$T"
# A clean scan of a commit without markers passes (the root commit).
R0=$(g rev-list --max-parents=0 "$T")
g switch -q --detach "$R0"
"$scan" history "$R0" "$W/r" > "$W/root.log" 2>&1 && ok "marker-free history passes" || bad "root commit scan failed: $(tail -2 $W/root.log)"
# Incomplete history: a shallow clone is refused.
git clone -q --depth 1 --no-local "file://$W/r" "$W/shallow" 2>/dev/null
git -C "$W/shallow" checkout -q --detach "$(git -C "$W/shallow" rev-parse HEAD)"
SH=$(git -C "$W/shallow" rev-parse HEAD)
"$scan" history "$SH" "$W/shallow" > "$W/sh.log" 2>&1 && bad "shallow clone accepted" || \
  { grep -q "shallow clone" "$W/sh.log" && ok "shallow clone refused" || bad "shallow: $(tail -1 $W/sh.log)"; }
echo "scanner: $(sed -n 's/^scanner: //p' "$W/scan.log")"
[ $fail -eq 0 ] && echo "MB-3 history scope regression: PASS" || echo "MB-3 history scope regression: FAIL"
exit $fail
