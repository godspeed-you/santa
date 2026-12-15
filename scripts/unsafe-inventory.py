#!/usr/bin/env python3
"""Inventory of `unsafe` in the crates linked into the release binary
(build tooling). Usage: scripts/unsafe-inventory.py <target-triple>.
Counts `unsafe {`, `unsafe fn` and `unsafe impl` in each crate's sources
(excluding tests/benches/examples and build output) and flags bundled C/asm.
Santa's own crate is reported from its lint configuration."""
import os, re, subprocess, sys
target = sys.argv[1]
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
out = subprocess.check_output(["cargo", "tree", "--locked", "-p", "santa", "-e", "normal,no-proc-macro", "--target", target,
                               "--prefix", "none", "--format", "{p}"], cwd=root, text=True)
linked = {tuple(re.match(r"^(\S+) v(\S+)", l).groups()) for l in out.splitlines() if re.match(r"^(\S+) v(\S+)", l)}
import json
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=root))
dirs = {(p["name"], p["version"]): os.path.dirname(p["manifest_path"]) for p in meta["packages"]}
lints = open(os.path.join(root, "Cargo.toml")).read()
print("santa: unsafe_code = \"forbid\" (crate-wide lint)" if 'unsafe_code = "forbid"' in lints else "santa: WARNING unsafe not forbidden")
rows = []
skip = ("/tests", "/benches", "/examples", "/target", "/fuzz")
for (n, v) in sorted(linked):
    if n == "santa":
        continue
    d = dirs[(n, v)]; cnt = 0; c = False
    for r, _, fs in os.walk(d):
        if any(x in r[len(d):] for x in skip):
            continue
        for f in fs:
            if f.endswith(".rs"):
                cnt += len(re.findall(r"\bunsafe\s*(\{|fn\b|impl\b)", open(os.path.join(r, f), errors="replace").read()))
            elif f.endswith((".c", ".S")):
                c = True
    rows.append((cnt, n, v, c))
rows.sort(reverse=True)
for cnt, n, v, c in rows:
    if cnt or c:
        print(f"{cnt:6d}  {n} {v}{'  [C/asm]' if c else ''}")
print(f"crates without unsafe or C: {sum(1 for r in rows if not r[0] and not r[3])} of {len(rows)}")
