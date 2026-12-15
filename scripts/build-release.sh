#!/bin/sh
# Reproducible static release build of an explicitly identified commit.
#
#   scripts/build-release.sh <x86_64|aarch64> [output-dir] [commit]
#
# * Refuses to run if the repository's working tree is not clean (no modified,
#   staged or untracked files), so no uncommitted input can leak in.
# * Builds from `git archive <commit>` extracted into a fresh temporary
#   directory, with a fresh, randomly named target volume that is removed
#   afterwards. The cargo registry volume is only a download cache: every
#   crate is verified against the checksum pinned in Cargo.lock (--locked).
# * Embeds the source commit and tree into `santa --version`.
# * Writes <output-dir>/santa-<version>-<arch>-linux-musl and
#   <output-dir>/build-info-<arch>.json (machine-readable build record).
set -eu
arch=$1
repo=$(cd "$(dirname "$0")/.." && pwd)
out=${2:-$repo/dist}
rev=${3:-HEAD}
case $arch in
  x86_64) image=${SANTA_X86_64_IMAGE:-ghcr.io/rust-cross/rust-musl-cross@sha256:3f1010eb48311dfde5d51f011163451940af34bd317355c4a8652ce6b4b61051} ;;
  aarch64) image=${SANTA_AARCH64_IMAGE:-ghcr.io/rust-cross/rust-musl-cross@sha256:02e790506c5f15a533bc05b3af8719b16a8a2314480f6f0fdc0166432035d9b4} ;;
  *) echo "unsupported arch $arch" >&2; exit 2 ;;
esac
if [ -n "$(git -C "$repo" status --porcelain --untracked-files=all)" ]; then
  echo "build-release: refusing to build: the working tree is not clean" >&2
  git -C "$repo" status --short >&2
  exit 3
fi
commit=$(git -C "$repo" rev-parse --verify "$rev^{commit}")
tree=$(git -C "$repo" rev-parse "$commit^{tree}")
objfmt=$(git -C "$repo" rev-parse --show-object-format)
target=$arch-unknown-linux-musl
src=$(mktemp -d /tmp/santa-build-src.XXXXXX)
vol=santa-build-$arch-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')
trap 'rm -rf "$src"; docker volume rm -f "$vol" >/dev/null 2>&1 || true' EXIT
git -C "$repo" archive --format=tar --output="$src/source.tar" "$commit"
archive_sha=$(sha256sum "$src/source.tar" | cut -c1-64)
mkdir "$src/santa"
tar -C "$src/santa" -xf "$src/source.tar"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$src/santa/Cargo.toml" | head -1)
lock_sha=$(sha256sum "$src/santa/Cargo.lock" | cut -c1-64)
toolchain=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$src/santa/rust-toolchain.toml")
epoch=$(git -C "$repo" log -1 --format=%ct "$commit")
rustflags="-C target-feature=+crt-static --remap-path-prefix=/build/santa=/santa --remap-path-prefix=/root/.cargo=/cargo --remap-path-prefix=/root/.rustup=/rustup"
mkdir -p "$out"
docker run --rm \
  -v "$src/santa:/build/santa:ro" -v "santa-cargo-registry:/root/.cargo/registry" \
  -v "$vol:/build/target" \
  -e SOURCE_DATE_EPOCH="$epoch" -e CARGO_TARGET_DIR=/build/target -e CARGO_INCREMENTAL=0 \
  -e SANTA_SOURCE_COMMIT="$commit" -e SANTA_SOURCE_TREE="$tree" \
  -e "RUSTFLAGS=$rustflags" \
  -w /build/santa "$image" sh -euc "
    rustup show active-toolchain >/dev/null 2>&1 || rustup toolchain install $toolchain --profile minimal >/dev/null
    rustup target add $target >/dev/null 2>&1
    rustc -vV > /build/target/rustc-vV.txt; cargo -V > /build/target/cargo-V.txt
    cargo build --release --locked --target $target --bin santa
  " >&2
bin=santa-$version-$arch-linux-musl
docker run --rm --platform linux/amd64 -v "$vol:/t:ro" -v "$out:/o" busybox@sha256:80e38f9a1b39188b8bdb28879178edb322a4402b081a9aedda1924609decd6f6 \
  sh -c "cp /t/$target/release/santa /o/$bin && cp /t/rustc-vV.txt /o/.rustc-$arch.txt && cp /t/cargo-V.txt /o/.cargo-$arch.txt && chown $(id -u):$(id -g) /o/$bin /o/.rustc-$arch.txt /o/.cargo-$arch.txt"
sha=$(sha256sum "$out/$bin" | cut -c1-64)
size=$(stat -c %s "$out/$bin")
python3 -I - "$out" "$arch" "$target" "$bin" "$sha" "$size" "$version" "$commit" "$tree" "$objfmt" "$archive_sha" "$lock_sha" "$toolchain" "$image" "$epoch" "$rustflags" <<'PY'
import json, sys
(out, arch, target, binn, sha, size, version, commit, tree, objfmt, archive_sha, lock_sha,
 toolchain, image, epoch, rustflags) = sys.argv[1:]
rustc = open(f"{out}/.rustc-{arch}.txt").read().strip()
cargo = open(f"{out}/.cargo-{arch}.txt").read().strip()
info = {
    "schema": "santa-build-info/1",
    "version": version,
    "source": {"commit": commit, "tree": tree, "object_format": objfmt,
               "git_archive_sha256": archive_sha, "cargo_lock_sha256": lock_sha},
    "builder": {"image": image, "rust_toolchain": toolchain, "rustc_vV": rustc, "cargo_V": cargo},
    "build": {"target": target, "profile": "release", "command": f"cargo build --release --locked --target {target} --bin santa",
              "rustflags": rustflags, "source_date_epoch": int(epoch), "cargo_incremental": 0},
    "artifact": {"name": binn, "sha256": sha, "size": int(size)},
}
json.dump(info, open(f"{out}/build-info-{arch}.json", "w"), indent=1, sort_keys=True)
PY
rm -f "$out/.rustc-$arch.txt" "$out/.cargo-$arch.txt"
echo "$sha  $out/$bin"
