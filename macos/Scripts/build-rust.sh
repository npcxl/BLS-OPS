#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
dest="$PWD/macos/Frameworks"
mkdir -p "$dest"
export MACOSX_DEPLOYMENT_TARGET=14.0
if [[ ${1:-} == --debug ]]; then
  cargo build --locked -p ops-ffi
  cp "${CARGO_TARGET_DIR:-target}/debug/libops_ffi.a" "$dest/"
else
  for arch in aarch64 x86_64; do
    cargo build --locked -p ops-ffi --release --target "$arch-apple-darwin"
  done
  xcrun lipo -create "${CARGO_TARGET_DIR:-target}"/{aarch64,x86_64}-apple-darwin/release/libops_ffi.a -output "$dest/libops_ffi.a"
  xcrun lipo -verify_arch arm64 x86_64 "$dest/libops_ffi.a"
fi
cp crates/ops-ffi/include/{ops.h,module.modulemap} "$dest/"
