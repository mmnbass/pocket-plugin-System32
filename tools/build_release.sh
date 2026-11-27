#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Release build of the plugin: the only supported way to make release assets.
#
#   tools/build_release.sh <commit> <outdir> [--patterns <private file>]
#
# 1. Exports <commit> (git archive: exactly the committed source) into a fresh temporary directory.
# 2. Builds plugin.wasm there with --locked and Rust path remapping, so no path of the build machine ends up in the binary:
#    the cargo home -> /cargo, the rustup home -> /rustup, the home directory -> /builder, the source directory -> /src.
#    (rustc's own standard-library paths are already /rustc/<commit>.) The result does not depend on where it is built.
# 3. Checks THIRD_PARTY_NOTICES.txt is current (tools/gen_notices.py --check) for that source.
# 4. Scans the assets with tools/privacy_scan.py (identity of this machine + optional private patterns): any finding fails.
# 5. Writes <outdir>/plugin.wasm, plugin.json, THIRD_PARTY_NOTICES.txt and SHA256SUMS.
set -eu
[ $# -ge 2 ] || { echo "usage: tools/build_release.sh <commit> <outdir> [--patterns <file>]" >&2; exit 2; }
COMMIT=$1; OUT=$2; shift 2
REPO=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
CH=${CARGO_HOME:-$HOME/.cargo}; RH=${RUSTUP_HOME:-$HOME/.rustup}
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
SRC="$W/src"; mkdir "$SRC"
git -C "$REPO" archive "$COMMIT" | tar -x -C "$SRC"
# rustc applies the LAST matching --remap-path-prefix, so the generic home mapping comes first and the specific ones after it.
US=$(printf '\037')
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/builder$US--remap-path-prefix=$CH=/cargo$US--remap-path-prefix=$RH=/rustup$US--remap-path-prefix=$W=/build$US--remap-path-prefix=$SRC=/src"
export CARGO_ENCODED_RUSTFLAGS
unset RUSTFLAGS 2>/dev/null || true
(cd "$SRC" && cargo build --locked -q -p system32-roms --release --target wasm32-wasip1)
(cd "$SRC" && python3 tools/gen_notices.py --check)
cp "$SRC/target/wasm32-wasip1/release/plugin.wasm" "$SRC/plugin.json" "$SRC/THIRD_PARTY_NOTICES.txt" "$OUT/"
python3 "$REPO/tools/privacy_scan.py" "$@" "$OUT/plugin.wasm" "$OUT/plugin.json" "$OUT/THIRD_PARTY_NOTICES.txt" >/dev/null || {
  python3 "$REPO/tools/privacy_scan.py" "$@" "$OUT/plugin.wasm" "$OUT/plugin.json" "$OUT/THIRD_PARTY_NOTICES.txt"; exit 1; }
(cd "$OUT" && shasum -a 256 plugin.wasm plugin.json THIRD_PARTY_NOTICES.txt > SHA256SUMS && cat SHA256SUMS)
echo "release assets for $(git -C "$REPO" rev-parse --short "$COMMIT") in $OUT: privacy scan clean, notices current"
