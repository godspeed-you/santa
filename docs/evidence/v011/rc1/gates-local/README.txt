# Local gate run (tests/run-gates.sh) on the signed candidate set of release run 49784098851, development host x86_64.
# availability-review rc=1: host limitation - Python 3.14 (VERIFY_X509_STRICT) rejects the reviewer harness test CA without keyUsage; the same gate passes in hosted CI run 49784098892 (native-clients, Python 3.12). Not a product failure.
# A first attempt (aborted, not evidence) lacked cargo-audit and exec bits on the downloaded binaries.
# ANSI colour codes removed; otherwise unmodified. private-context-scan used a patterns file kept outside the repository (counts only).
# home-directory paths of the development host replaced by "~" (redaction; no other change).
