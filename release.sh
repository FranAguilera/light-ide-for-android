#!/usr/bin/env bash
# Cuts a release on this machine: sets the version, moves the "Unreleased"
# notes in CHANGELOG.md under it, runs every check, commits and tags, then
# builds and installs the app.
# Nothing is pushed; the last lines say how.
#
# The usual way to release is the "Release" action on GitHub, which runs this
# script there with RELEASE_CI=1: it then leaves installing out, because the
# workflow builds the app itself, and pushes the result.
#
#   ./release.sh minor     0.1.3 -> 0.2.0   (also: patch, major)
#   ./release.sh 0.2.0     an exact version
set -euo pipefail
cd "$(dirname "$0")"

current=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=. read -r major minor patch <<<"$current"
case "${1:-}" in
    major) version="$((major + 1)).0.0" ;;
    minor) version="$major.$((minor + 1)).0" ;;
    patch) version="$major.$minor.$((patch + 1))" ;;
    *) version="${1:-}" ;;
esac
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "usage: ./release.sh patch|minor|major|<version>   e.g. ./release.sh 0.2.0" >&2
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

# Fails here, before anything is changed, if the changelog says nothing new.
./changelog.sh stamp "$version"

# The one place the version lives: [workspace.package] in Cargo.toml.
sed -i.bak -E "s/^version = \"[^\"]+\"/version = \"$version\"/" Cargo.toml
rm Cargo.toml.bak
cargo metadata --format-version 1 >/dev/null   # brings Cargo.lock in line
# The Homebrew formula builds the tag this release creates.
sed -i.bak -E "s/tag: \"v[^\"]+\"/tag: \"$tag\"/" Formula/lightdroid.rb
rm Formula/lightdroid.rb.bak

./check.sh

git commit -am "Release $version"
git tag -a "$tag" -m "Light IDE for Android $version"
if [ -n "${RELEASE_CI:-}" ]; then
    exit 0
fi

./install.sh

echo
echo "Release $version is committed and tagged here. To publish it:"
echo "  git push origin HEAD $tag"
echo "GitHub then creates the release page from the tag, with these notes from CHANGELOG.md:"
./changelog.sh notes "$version" | sed 's/^/    /'
