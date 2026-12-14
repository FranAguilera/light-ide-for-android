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
# A link there is to a copy Homebrew installed, or once did: take its place,
# rather than write through it into Homebrew's own files.
if [ -L "$app" ]; then
    echo "Replacing the link in ~/Applications to $(readlink "$app")"
    rm "$app"
fi
./bundle.sh target/release/lightdroid-ide "$app"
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
