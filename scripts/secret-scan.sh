#!/bin/sh
# Secret and private-context scanning (S-142, SANTA-SPEC-01 §18.3 MB-3).
#
#   scripts/secret-scan.sh history <full-commit-id> [repo]
#       The release/tag gate: the complete Git history reachable from exactly
#       <full-commit-id> (all ancestors, including merge ancestry and the
#       merge commits' own changes), with the scanner configuration and
#       suppressions of that commit's tree. Commits reachable only from
#       other branches, tags or refs are not scanned. Refuses abbreviated or
#       mismatching ids, a checkout other than the commit, a dirty tree and
#       incomplete (shallow or broken) history.
#   scripts/secret-scan.sh tree <full-commit-id> [repo]
#       The tracked files of <full-commit-id> (git archive), no history.
#   scripts/secret-scan.sh files <dir> [label]
#       Arbitrary files, e.g. release assets and extracted package payloads.
#   scripts/secret-scan.sh all-refs [repo]
#       Separate audit scope: every ref of the clone with the current
#       checkout's suppressions (not a release gate).
#
# Prints the scanner version, the scope and the result; exits non-zero on
# findings, on an incomplete scope or when the scanner fails.
set -eu
GITLEAKS_IMAGE=${GITLEAKS_IMAGE:-ghcr.io/gitleaks/gitleaks@sha256:cdbb7c955abce02001a9f6c9f602fb195b7fadc1e812065883f695d1eeaba854}
mode=${1:?mode}
die() { echo "secret-scan: $*" >&2; exit 2; }
gl() { docker run --rm --network none "$@"; }
# Runs gitleaks verbosely (redacted findings: rule, file, line, commit) and
# drops author names and e-mail addresses from the output; keeps the status.
scan() {
  o=$(mktemp /tmp/santa-scan-out.XXXXXX)
  set +e; gl "$@" -v > "$o" 2>&1; st=$?; set -e
  sed -e 's/\x1b\[[0-9;]*m//g' -e '/^Author:/d' -e '/^Email:/d' "$o"; rm -f "$o"
  [ $st -eq 0 ] || { echo "result: FAILED (gitleaks exit $st)"; exit $st; }
}
version=$(gl "$GITLEAKS_IMAGE" version) || die "scanner unavailable"
echo "scanner: gitleaks $version ($GITLEAKS_IMAGE)"

check_commit() { # <id> <repo>: full id, present, equal to HEAD, clean tree, complete history
  id=$1; r=$2
  fmt=$(git -C "$r" rev-parse --show-object-format)
  case $fmt in sha256) n=64 ;; sha1) n=40 ;; *) die "unknown object format $fmt" ;; esac
  echo "$id" | grep -Eqx "[0-9a-f]{$n}" || die "'$id' is not a full $fmt commit id"
  full=$(git -C "$r" rev-parse --verify --quiet "$id^{commit}") || die "commit $id not found"
  [ "$full" = "$id" ] || die "$id resolves to $full"
  [ "$(git -C "$r" rev-parse HEAD)" = "$id" ] || die "the checkout is $(git -C "$r" rev-parse HEAD), not the tested commit $id (configuration and suppressions must come from the tested tree)"
  [ -z "$(git -C "$r" status --porcelain --untracked-files=all)" ] || die "the working tree is not clean"
  [ "$(git -C "$r" rev-parse --is-shallow-repository)" = false ] || die "shallow clone: history of $id is incomplete"
  git -C "$r" rev-list --objects "$id" >/dev/null 2>&1 || die "history of $id is incomplete (missing objects)"
  commits=$(git -C "$r" rev-list --count "$id")
  merges=$(git -C "$r" rev-list --count --merges "$id")
  echo "object format: $fmt"
}

case $mode in
history)
  id=${2:?commit}; r=$(cd "${3:-.}" && pwd)
  check_commit "$id" "$r"
  echo "scope: history reachable from $id ($commits commits, $merges merges; merge commits scanned against each parent); other refs excluded"
  # `git log -p <id>` lists exactly the commits reachable from <id>;
  # `-m` adds the diff of every merge against each parent, so changes made
  # in a merge itself are scanned too. No --all, no --full-history over refs.
  scan -v "$r:/repo:ro" "$GITLEAKS_IMAGE" detect --source /repo --no-banner --redact --log-opts="-m $id" ;;
tree)
  id=${2:?commit}; r=$(cd "${3:-.}" && pwd)
  check_commit "$id" "$r"
  t=$(mktemp -d /tmp/santa-scan-tree.XXXXXX); trap 'rm -rf "$t"' EXIT
  git -C "$r" archive --format=tar "$id" | tar -C "$t" -xf -
  echo "scope: tracked files of $id ($(find "$t" -type f | wc -l) files, git archive)"
  scan -v "$t:/scan:ro" -w /scan "$GITLEAKS_IMAGE" detect --no-git --source . --no-banner --redact ;;
files)
  d=$(cd "${2:?dir}" && pwd); label=${3:-$2}
  echo "scope: files under $label ($(find "$d" -type f | wc -l) files)"
  scan -v "$d:/scan:ro" -w /scan "$GITLEAKS_IMAGE" detect --no-git --source . --no-banner --redact ;;
all-refs)
  r=$(cd "${2:-.}" && pwd)
  echo "scope: AUDIT (not a release gate): all refs of $(git -C "$r" rev-parse --show-toplevel) ($(git -C "$r" rev-list --all --count) commits) with the suppressions of HEAD $(git -C "$r" rev-parse HEAD)"
  scan -v "$r:/repo:ro" "$GITLEAKS_IMAGE" detect --source /repo --no-banner --redact --log-opts="-m --all" ;;
*) die "unknown mode $mode" ;;
esac
echo "result: no leaks found"
