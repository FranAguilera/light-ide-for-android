#!/bin/sh
# Builds and installs Light IDE for Android:
#   - `lightdroid`, in ~/.cargo/bin: `lightdroid path/to/project` opens the
#     editor, `lightdroid refs Name` and the other subcommands query the index
#   - the editor as an app in ~/Applications (so the Dock shows its name and
#     icon), with a `lightdroid-ide` launcher in ~/.cargo/bin that `lightdroid` uses
# Run from anywhere: ./install.sh
set -eu

cd "$(dirname "$0")"

if ! command -v cargo >/dev/null 2>&1; then
    echo "Rust is not installed. Install it from https://rustup.rs and run this again." >&2
    exit 1
fi

bin="${CARGO_HOME:-$HOME/.cargo}/bin"
cargo install --locked --path crates/lightdroid-cli
cargo build --release --locked -p lightdroid-ide

if [ "$(uname)" != "Darwin" ]; then
    install -m 755 target/release/lightdroid-ide "$bin/lightdroid-ide"
    echo "Installed. Open an Android project with: lightdroid path/to/android/repo"
    exit 0
fi

name="Light IDE for Android"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app="$HOME/Applications/$name.app"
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
cp target/release/lightdroid-ide "$app/Contents/MacOS/lightdroid-ide"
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
    <key>NSHumanReadableCopyright</key><string>MIT License</string>
</dict>
</plist>
PLIST
# Locally built, so an ad-hoc signature is enough for this Mac.
codesign --force --sign - "$app" >/dev/null 2>&1 || true
touch "$app"
# Tell Launch Services and Spotlight about the app, so it can be found by name.
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
[ -x "$lsregister" ] && "$lsregister" -f "$app" >/dev/null 2>&1 || true
mdimport "$app" >/dev/null 2>&1 || true

# `lightdroid` starts the editor through this launcher, so it runs under the
# app's name and icon.
mkdir -p "$bin"
rm -f "$bin/lightdroid-ide"
cat > "$bin/lightdroid-ide" <<LAUNCH
#!/bin/sh
exec "$app/Contents/MacOS/lightdroid-ide" "\$@"
LAUNCH
chmod 755 "$bin/lightdroid-ide"

case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Note: add $bin to your PATH to run the commands by name." ;;
esac

echo
echo "Installed $name $version in ~/Applications."
echo "Open an Android project with:"
echo "    lightdroid path/to/android/repo"
