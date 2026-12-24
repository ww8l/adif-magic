#!/bin/sh
#
# Builds the new app (decision 20) as a Mac app to try, at target/WW8L ADIF Magic Preview.app.
# For this Mac only: real packages for three systems come with their CI.
#
# It has its own name and identifier, so it sits beside the app that ships and shares no
# settings with it.
#
# Usage: Scripts/preview.sh

set -eu
cd "$(dirname "$0")/.."

APP="target/WW8L ADIF Magic Preview.app"
PLIST="$APP/Contents/Info.plist"

cargo build --locked --release -p adifmagic

rm -rf "$APP" target/AppIcon.iconset
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" target/AppIcon.iconset
cp target/release/adifmagic "$APP/Contents/MacOS/adifmagic"
cp crates/app/Info.plist "$PLIST"

# The identity is tauri.conf.json's, so that there is one place to change it.
conf() { plutil -extract "$1" raw -o - crates/app/tauri.conf.json; }
version="$(sed -n 's/^version = "\(.*\)"/\1/p' crates/app/Cargo.toml | head -1)"
set_key() { plutil -replace "$1" -string "$2" "$PLIST"; }
set_key CFBundleIdentifier "$(conf identifier)"
set_key CFBundleName "$(conf productName)"
set_key CFBundleDisplayName "$(conf productName)"
set_key LSMinimumSystemVersion "$(conf bundle.macOS.minimumSystemVersion)"
set_key CFBundleShortVersionString "$version"
set_key CFBundleVersion "$version"
set_key CFBundleExecutable adifmagic
set_key CFBundleIconFile AppIcon
set_key CFBundlePackageType APPL
set_key CFBundleInfoDictionaryVersion 6.0
plutil -replace NSHighResolutionCapable -bool true "$PLIST"

for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""; [ "$scale" -eq 1 ] || suffix="@2x"
        out="target/AppIcon.iconset/icon_${size}x${size}$suffix.png"
        sips -z $((size * scale)) $((size * scale)) Support/Icon/AppIcon-1024.png --out "$out" >/dev/null
        # sips exits 0 when it fails.
        [ -s "$out" ] || { echo "error: $out was not made" >&2; exit 1; }
    done
done
iconutil --convert icns target/AppIcon.iconset --output "$APP/Contents/Resources/AppIcon.icns"
rm -rf target/AppIcon.iconset

codesign --force --sign - --timestamp=none "$APP"
codesign --verify --strict "$APP"
echo "Built $APP"
