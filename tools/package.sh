#!/usr/bin/env bash
# Portable zip and, when Inno Setup is present, the installer. Usage: tools/package.sh [x64|arm64]
set -euo pipefail
cd "$(dirname "$0")/.."
arch=${1:-x64}
case $arch in
  x64) target=x86_64-pc-windows-msvc ;;
  arm64) target=aarch64-pc-windows-msvc ;;
  *) echo "x64 or arm64" >&2; exit 1 ;;
esac
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# Keep the builder's profile folder out of the binaries.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=${USERPROFILE:-$HOME}=~"$'\x1f'"--remap-path-prefix=$(cygpath -w "$PWD")=."
cargo build --release --locked --target "$target"
out=${CARGO_TARGET_DIR:-target}/$target/release
stage=dist/EntityMouseMapper-$version-$arch
rm -rf "$stage" && mkdir -p "$stage"
cp "$out/emm-engine.exe" "$out/emm-ui.exe" LICENSE "$stage/"
touch "$stage/portable.flag"
powershell -NoProfile -Command "Compress-Archive -Force -Path '$stage/*' -DestinationPath '$stage-portable.zip'"
rm -rf "$stage"
if command -v iscc >/dev/null; then
  # SEED_CONFIG=<config.json>: a local build that brings those mappings along. Not for releases.
  MSYS2_ARG_CONV_EXCL='/D' iscc "/DVersion=$version" "/DArch=$arch" "/DSource=$(cygpath -w "$(realpath "$out")")" \
    ${SEED_CONFIG:+"/DSeed=$(cygpath -w "$(realpath "$SEED_CONFIG")")"} installer/setup.iss
else
  echo "Inno Setup (iscc) not found: no installer built"
fi
(cd dist && sha256sum ./EntityMouseMapper-*.zip ./EntityMouseMapper-*.exe 2>/dev/null | sed 's| \*\?\./|  |' > SHA256SUMS.txt || true)
