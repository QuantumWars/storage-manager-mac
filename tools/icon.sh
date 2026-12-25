#!/bin/zsh
# Draws the icon again, after a change in crates/app/examples/icon.rs.
set -euo pipefail
cd "${0:A:h}/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/storage-manager-build}"

work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
icons="$work/icon.iconset"
mkdir "$icons"
cargo run --quiet --release --package storage-manager --example icon -- "$work/icon.png"
for side in 16 32 128 256 512; do
  sips -z $side $side "$work/icon.png" --out "$icons/icon_${side}x${side}.png" >/dev/null
  sips -z $((side * 2)) $((side * 2)) "$work/icon.png" --out "$icons/icon_${side}x${side}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o assets/icon.icns
