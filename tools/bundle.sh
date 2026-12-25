#!/bin/zsh
# Builds Storage Manager, signs it and installs it in ~/Applications.
#
#   tools/bundle.sh                 build and install
#   tools/bundle.sh --dmg FOLDER    build a disk image in FOLDER, install nothing
#
# SIGN_IDENTITY picks a certificate. Without it, the installed app gets the first
# valid one. A disk image gets none, since a certificate for development names its
# owner and their email address.
set -euo pipefail

dmg=""
case "${1:-}" in
  "") ;;
  --dmg) dmg="${${2:?--dmg needs a folder}:A}" ;;
  *) sed -n '2,9s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
cd "${0:A:h}/.."

# On the internal disk, since an external one may be ExFAT, which is slow for a
# build and can't hold a signed app.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/storage-manager-build}"
# Programs keep the paths of their source for error messages. Leave out the ones
# that tell about this Mac.
sep=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/home${sep}--remap-path-prefix=$PWD=/storage-manager"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
target="$HOME/Applications/Storage Manager.app"

cargo build --profile dist --bins --locked

# Everything is put together in a folder that goes away at the end, so that no
# second copy of the app is left.
stage=$(mktemp -d)
trap 'rm -rf "${stage:?}"' EXIT
app="$stage/Storage Manager.app"
menu="$app/Contents/Library/LoginItems/Storage Manager Menu.app"
helpers="$app/Contents/Helpers"
mkdir -p "$app/Contents/"{MacOS,Resources,Helpers} "$menu/Contents/MacOS"
cp "$CARGO_TARGET_DIR/dist/storage-manager" "$app/Contents/MacOS/"
cp "$CARGO_TARGET_DIR/dist/storage-manager-menu" "$menu/Contents/MacOS/"
cp "$CARGO_TARGET_DIR/dist/storage-manager-"{cli,mcp} "$helpers/"
cp assets/icon.icns "$app/Contents/Resources/icon.icns"

plist() { # file, id, name, program, more keys
  cat > "$1" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleIdentifier</key><string>$2</string>
<key>CFBundleName</key><string>$3</string>
<key>CFBundleDisplayName</key><string>$3</string>
<key>CFBundleExecutable</key><string>$4</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
<key>NSHighResolutionCapable</key><true/>
$5
</dict></plist>
END
  plutil -lint -s "$1"
}

why="Storage Manager measures the size of your files. It never sends what is in them."
reasons=""
for folder in Desktop Documents Downloads; do
  reasons+="<key>NS${folder}FolderUsageDescription</key><string>$why</string>"
done
plist "$app/Contents/Info.plist" local.storage-manager "Storage Manager" storage-manager \
  "<key>CFBundleIconFile</key><string>icon</string>$reasons"
plist "$menu/Contents/Info.plist" local.storage-manager.menu "Storage Manager Menu" \
  storage-manager-menu "<key>LSUIElement</key><true/>"

# The same certificate each time, so that macOS keeps Full Disk Access.
identity=${SIGN_IDENTITY:-}
if [[ -z "$identity" && -n "$dmg" ]]; then
  identity=-
fi
identity=${identity:-$(security find-identity -v -p codesigning | awk 'NR==1 && $2 ~ /^[0-9A-F]{40}$/ {print $2}')}
if [[ -z "$identity" ]]; then
  echo "No signing certificate was found, so macOS will ask for access after each build." >&2
  identity=-
fi
# Each helper has a name of its own, so that it does not count as the app and gets
# none of its access to files.
for helper in cli mcp; do
  codesign --force --options runtime --identifier "local.storage-manager.$helper" \
    --sign "$identity" "$helpers/storage-manager-$helper"
done
codesign --force --options runtime --sign "$identity" "$menu"
codesign --force --options runtime --sign "$identity" "$app"
codesign --verify --deep --strict "$app"

if [[ -n "$dmg" ]]; then
  mkdir -p "$dmg"
  image="$dmg/Storage-Manager-$version.dmg"
  ln -s /Applications "$stage/Applications"
  hdiutil create -quiet -ov -volname "Storage Manager" -srcfolder "$stage" -format ULFO "$image"
  codesign --sign "$identity" "$image"
  hdiutil verify -quiet "$image"
  echo "Made $image"
  exit
fi

# Replace only our own app.
if [[ -e "$target" ]]; then
  id=$(defaults read "$target/Contents/Info" CFBundleIdentifier 2>/dev/null || true)
  if [[ "$id" != local.storage-manager ]]; then
    echo "$target is another app, so it stays." >&2
    exit 1
  fi
  pkill -f "$target/Contents/" || true
  # macOS can't open the new one while the old one still quits.
  for _ in {1..50}; do
    pgrep -qf "$target/Contents/" || break
    sleep 0.1
  done
  rm -rf "${target:?}"
fi
mkdir -p "${target:h}"
ditto "$app" "$target"
codesign --verify --deep --strict "$target"
echo "Installed $target, version $version"
