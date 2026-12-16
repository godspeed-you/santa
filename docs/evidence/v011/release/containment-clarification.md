# Final containment clarification: the descriptor-chain completion check (release order §2)

Question: is the weaker descriptor-chain completion check of the fallback
walk (`"completion_check":"descriptor-chain"`) reachable under supported
deployment configurations, and does it satisfy the filesystem containment
requirements (S-013, S-070, S-100 "filesystem traversal / symlink attack")?

## Reachability

`santa serve` selects the mode at startup (`src/serve.rs`, `run_serve`):

| `openat2` probe | procfs (`/proc/self/fd` resolves the root) | Mode |
|---|---|---|
| usable | required, else refusal to start | `openat2-resolve-beneath` |
| `ENOSYS`/`EPERM`/`EOPNOTSUPP` | yes | `beneath-walk-fallback`, completion check `procfs` (atomic, kernel-computed location) |
| `ENOSYS`/`EPERM`/`EOPNOTSUPP` | no | `beneath-walk-fallback`, completion check `descriptor-chain` |
| any other error | — | refusal to start |

* Every system of the supported matrix (`docs/COMPATIBILITY.md`) has
  kernel ≥ 5.14 with `openat2`. The packaged `santa-serve.service` no
  longer filters it (NF-4); `ProtectProc=invisible`/`ProcSubset=pid` keep
  `/proc/self/fd`. Hosted booted-systemd tests assert the `openat2` mode on
  Ubuntu 24.04 (x86_64, arm64) and AlmaLinux 9.9; the container tests ran
  `openat2` mode or the deliberately forced fallback with `procfs`; no
  evidence file of v0.1.1 contains `descriptor-chain`.
* procfs is a documented requirement of `santa serve` (`docs/OPERATIONS.md` §2).
* The descriptor-chain mode therefore requires an unsupported environment:
  no `openat2` (pre-5.6 kernel, a filter rejecting it, qemu-user) **and**
  no usable procfs. It is reachable only deliberately; demonstrated in
  `containment-clarification-demo.log` (a), with a tmpfs over `/proc`.

## Containment in that mode

The walk's own resolution is unchanged by the completion check: components
are opened relative to held descriptors with `O_NOFOLLOW`, links are
expanded lexically, absolute targets are refused, `..` is accepted only to
the recorded parent directory and never above the root. Demo (b): in
descriptor-chain mode an absolute and a relative link to a serve-only file
outside the tree both answer 404.

The only residual is the moved-directory race (review NF-5): a directory
the walk holds is moved out of the tree, a file is placed into it and the
directory is moved back; without an atomic completion check the walk can
serve that file (43 in 40,000 lookups in the implementation's unit test).
This needs the identity that can rename directories of the published tree
(the management identity or root), and the file served is one that
identity placed there. The kernel denies it the primitives to bring in a
file it cannot already publish: `rename(2)` of a file from a directory it
cannot write fails (`EACCES`) and a hard link to a file it does not own
fails with `fs.protected_hardlinks=1` (`EPERM`); demo (b). The serving
identity's own secrets (e.g. its TLS key) therefore stay unreachable, so
there is no cross-identity disclosure as in F-1, and anonymous clients
cannot trigger the race.

## Disposition

No material containment defect: the F-1 security boundary (no disclosure
of files the tree writer cannot already publish) holds in all modes. The
descriptor-chain mode is a **verified, documented limitation** of an
unsupported environment (strict contract deviation without capability
gain, as classified for NF-5 by the independent review, §16.2). No
production-code change; a startup warning for this mode is a candidate for
a later release (review §16.4).
