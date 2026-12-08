#!/usr/bin/env bash
# Cuts a release on this machine: sets the version, runs every check, builds
# and installs the app, packs it into dist/, then commits and tags.
# Nothing is pushed; the last lines say how.
#
#   ./release.sh 0.2.0
set -euo pipefail
cd "$(dirname "$0")"

version="${1:-}"
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "usage: ./release.sh <version>   e.g. ./release.sh 0.2.0" >&2
    exit 1
fi
tag="v$version"

if [ -n "$(git status --porcelain)" ]; then
    echo "Commit or stash your changes first: a release is cut from a clean tree." >&2
    exit 1
fi
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    echo "Tag $tag already exists." >&2
    exit 1
fi

# The one place the version lives: [workspace.package] in Cargo.toml.
sed -i.bak -E "s/^version = \"[^\"]+\"/version = \"$version\"/" Cargo.toml
rm Cargo.toml.bak
cargo metadata --format-version 1 >/dev/null   # brings Cargo.lock in line

./check.sh
./install.sh

if [ "$(uname)" = "Darwin" ]; then
    app="$HOME/Applications/Light IDE for Android.app"
    mkdir -p dist
    zip="dist/Light-IDE-for-Android-$version-macos-$(uname -m).zip"
    rm -f "$zip"
    ditto -c -k --keepParent "$app" "$zip"
    shasum -a 256 "$zip" > "$zip.sha256"
    echo "Packed $zip"
fi

git commit -am "Release $version"
git tag -a "$tag" -m "Light IDE for Android $version"

echo
echo "Release $version is committed and tagged here. To publish it:"
echo "  git push origin HEAD $tag"
echo "GitHub then creates the release page from the tag. To attach the app built here:"
echo "  gh release upload $tag dist/*$version*"
