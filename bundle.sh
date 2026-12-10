#!/bin/sh
# Wraps a built `lightdroid-ide` binary in a macOS app bundle, so the Dock and
# the app switcher show its name and icon. Used by install.sh, release.sh and
# the Homebrew formula.
#
#   ./bundle.sh target/release/lightdroid-ide "path/to/Light IDE for Android.app"
set -eu

if [ $# -ne 2 ]; then
    echo "usage: ./bundle.sh <lightdroid-ide binary> <destination .app>" >&2
    exit 1
fi
case "$1" in /*) binary="$1" ;; *) binary="$PWD/$1" ;; esac
case "$2" in /*) app="$2" ;; *) app="$PWD/$2" ;; esac
cd "$(dirname "$0")"

name="Light IDE for Android"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Icon: every size macOS asks for, from the one PNG.
set_dir="$work/icon.iconset"
mkdir -p "$set_dir"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" crates/lightdroid-ide/assets/icon.png --out "$set_dir/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" crates/lightdroid-ide/assets/icon.png --out "$set_dir/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o "$work/icon.icns"

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/lightdroid-ide"
cp "$work/icon.icns" "$app/Contents/Resources/icon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$name</string>
    <key>CFBundleDisplayName</key><string>$name</string>
    <key>CFBundleIdentifier</key><string>dev.lightide.android</string>
    <key>CFBundleExecutable</key><string>lightdroid-ide</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSHumanReadableCopyright</key><string>Copyright 2026 Fran Aguilera. Apache License 2.0.</string>
</dict>
</plist>
PLIST
# An ad-hoc signature is enough for an app built on the Mac that runs it. To
# sign with an Apple Developer ID instead, name the identity:
#   CODESIGN_IDENTITY="Developer ID Application: Name (TEAMID)" ./install.sh
if [ -n "${CODESIGN_IDENTITY:-}" ]; then
    codesign --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$app"
else
    codesign --force --sign - "$app" >/dev/null 2>&1 || true
fi
touch "$app"
