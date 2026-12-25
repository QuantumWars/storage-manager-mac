#!/bin/zsh
# Builds Storage Manager, signs it and puts it in ~/Applications.
set -euo pipefail
cd "${0:A:h}/.."

build="$HOME/Library/Caches/storage-manager-build"
stage="$build/stage"
app="$stage/Storage Manager.app"
menu="$app/Contents/Library/LoginItems/Storage Manager Menu.app"
target="$HOME/Applications/Storage Manager.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

cargo build --release --bins

rm -rf "$stage"
mkdir -p "$app/Contents/"{MacOS,Resources} "$menu/Contents/MacOS"
cp "$build/release/storage-manager" "$app/Contents/MacOS/"
cp "$build/release/storage-manager-menu" "$menu/Contents/MacOS/"

# The icon, in every size that macOS wants.
icons="$stage/icon.iconset"
mkdir -p "$icons"
cargo run --quiet --release --package storage-manager --example icon -- "$stage/icon.png"
for side in 16 32 128 256 512; do
  sips -z $side $side "$stage/icon.png" --out "$icons/icon_${side}x${side}.png" >/dev/null
  sips -z $((side * 2)) $((side * 2)) "$stage/icon.png" --out "$icons/icon_${side}x${side}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/icon.icns"

plist() { # file, id, name, program, more keys
  cat > "$1" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$2</string>
<key>CFBundleName</key><string>$3</string>
<key>CFBundleDisplayName</key><string>$3</string>
<key>CFBundleExecutable</key><string>$4</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>NSHighResolutionCapable</key><true/>
$5
</dict></plist>
END
  plutil -lint -s "$1"
}

why="Storage Manager measures the size of your files. It does not read or send them."
reasons=""
for folder in Desktop Documents Downloads; do
  reasons+="<key>NS${folder}FolderUsageDescription</key><string>$why</string>"
done
plist "$app/Contents/Info.plist" local.storage-manager "Storage Manager" storage-manager \
  "<key>CFBundleIconFile</key><string>icon</string>$reasons"
plist "$menu/Contents/Info.plist" local.storage-manager.menu "Storage Manager Menu" \
  storage-manager-menu "<key>LSUIElement</key><true/>"

# The same certificate each time, so that macOS keeps Full Disk Access.
identity=${SIGN_IDENTITY:-$(security find-identity -v -p codesigning | awk 'NR==1 && $2 ~ /^[0-9A-F]{40}$/ {print $2}')}
if [[ -z "$identity" ]]; then
  echo "No signing certificate was found, so macOS will ask for access after each build." >&2
  identity=-
fi
codesign --force --options runtime --sign "$identity" "$menu"
codesign --force --options runtime --sign "$identity" "$app"
codesign --verify --deep --strict "$app"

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
  rm -rf "$target"
fi
mkdir -p "$HOME/Applications"
ditto "$app" "$target"
echo "Installed $target"
