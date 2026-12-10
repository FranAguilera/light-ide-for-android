#!/usr/bin/env bash
# Reads and updates CHANGELOG.md for releases.
#
#   ./changelog.sh stamp 0.2.0   turn "## [Unreleased]" into "## [0.2.0] - <today>"
#                                and start a new, empty Unreleased section
#   ./changelog.sh notes 0.2.0   print that version's notes (the release page)
set -euo pipefail
cd "$(dirname "$0")"
file=CHANGELOG.md

repo=https://github.com/FranAguilera/light-ide-for-android

# The lines under one "## [name]" heading, without its link line.
section() {
    awk -v name="$1" '
        /^## / { head = $2; gsub(/[][]/, "", head); on = (head == name); next }
        on && !/^\[[^]]+\]: /' "$file"
}

# Drops "### Heading" lines that have nothing under them, and blank lines at
# both ends.
tidy() {
    awk '
        /^### / { held = $0; next }
        !NF     { gap = 1; next }
        {
            if (held != "") { if (out) print ""; print held; print ""; held = ""; gap = 0 }
            if (gap && out) print ""
            gap = 0; out = 1; print
        }'
}

case "${1:-}" in
notes)
    notes=$(section "${2:?version}" | tidy)
    [ -n "$notes" ] || { echo "CHANGELOG.md has no notes for ${2}." >&2; exit 1; }
    printf '%s\n' "$notes"
    ;;
stamp)
    version="${2:?version}"
    notes=$(section Unreleased | tidy)
    if [ -z "$notes" ]; then
        echo "Nothing is listed under \"## [Unreleased]\" in CHANGELOG.md. Say what changed first." >&2
        exit 1
    fi
    if grep -q "^## \[$version\]" "$file"; then
        echo "CHANGELOG.md already has a section for $version." >&2
        exit 1
    fi
    # The release before this one, for the "what changed" link.
    previous=$(sed -n 's/^## \[\([0-9][^]]*\)\].*/\1/p' "$file" | head -1)
    if [ -n "$previous" ]; then
        link="$repo/compare/v$previous...v$version"
    else
        link="$repo/releases/tag/v$version"
    fi
    new=$(mktemp)
    printf '%s\n' "$notes" > "$new.notes"
    awk -v version="$version" -v today="$(date +%Y-%m-%d)" -v notes="$new.notes" -v repo="$repo" -v link="$link" '
        /^## \[Unreleased\]/ {
            print "## [Unreleased]"
            print "[Unreleased]: " repo "/compare/v" version "...HEAD"
            print "\n### Added\n\n### Changed\n\n### Fixed\n"
            print "## [" version "] - " today
            print "[" version "]: " link "\n"
            while ((getline line < notes) > 0) print line
            print ""
            skip = 1; next
        }
        /^## / { skip = 0 }
        !skip
    ' "$file" > "$new"
    mv "$new" "$file"
    rm -f "$new.notes"
    ;;
*)
    echo "usage: ./changelog.sh stamp <version> | notes <version>" >&2
    exit 1
    ;;
esac
