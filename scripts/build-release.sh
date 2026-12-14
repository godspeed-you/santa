#!/bin/sh
# Reproducible static release build inside a pinned musl cross-build image.
#
#   scripts/build-release.sh x86_64|aarch64 [output-dir]
#
# Uses the toolchain pinned in rust-toolchain.toml and Cargo.lock (--locked).
# Output: <output-dir>/santa-<version>-<arch>-linux-musl (default dist/).
set -eu
arch=$1
here=$(cd "$(dirname "$0")/.." && pwd)
out=${2:-$here/dist}
case $arch in
  x86_64) image=${SANTA_X86_64_IMAGE:-ghcr.io/rust-cross/rust-musl-cross@sha256:3f1010eb48311dfde5d51f011163451940af34bd317355c4a8652ce6b4b61051} ;;
  aarch64) image=${SANTA_AARCH64_IMAGE:-ghcr.io/rust-cross/rust-musl-cross@sha256:02e790506c5f15a533bc05b3af8719b16a8a2314480f6f0fdc0166432035d9b4} ;;
  *) echo "unsupported arch $arch" >&2; exit 2 ;;
esac
target=$arch-unknown-linux-musl
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -1)
epoch=${SOURCE_DATE_EPOCH:-$(git -C "$here" log -1 --format=%ct 2>/dev/null || echo 0)}
vol=${SANTA_TARGET_VOLUME:-santa-target-$arch}
mkdir -p "$out"
docker run --rm \
  -v "$here:/build/santa:ro" -v "santa-cargo-registry:/root/.cargo/registry" \
  -v "$vol:/build/target" \
  -e SOURCE_DATE_EPOCH="$epoch" -e CARGO_TARGET_DIR=/build/target -e CARGO_INCREMENTAL=0 \
  -e "RUSTFLAGS=-C target-feature=+crt-static --remap-path-prefix=/build/santa=/santa --remap-path-prefix=/root/.cargo=/cargo --remap-path-prefix=/root/.rustup=/rustup" \
  -w /build/santa "$image" sh -euc "
    rustup show active-toolchain >/dev/null 2>&1 || rustup toolchain install \$(sed -n 's/^channel = \"\(.*\)\"/\1/p' rust-toolchain.toml) --profile minimal
    rustup target add $target >/dev/null 2>&1
    rustc --version; cargo --version
    cargo build --release --locked --target $target --bin santa
  "
docker run --rm --platform linux/amd64 -v "$vol:/t:ro" -v "$out:/o" busybox:musl \
  sh -c "cp /t/$target/release/santa /o/santa-$version-$arch-linux-musl && chown $(id -u):$(id -g) /o/santa-$version-$arch-linux-musl"
sha256sum "$out/santa-$version-$arch-linux-musl"
