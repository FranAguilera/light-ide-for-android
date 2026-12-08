#!/usr/bin/env bash
# Everything a change has to pass. CI runs this same script, so a green run
# here means a green pull request.
set -euo pipefail
cd "$(dirname "$0")"

echo "== format"
cargo fmt --check

echo "== lint"
cargo clippy --all-targets --locked -- -D warnings

echo "== tests"
cargo test --locked

echo "== dependency advisories"
if cargo audit --version >/dev/null 2>&1; then
    cargo audit
else
    echo "cargo-audit is not installed, skipped. To add it: cargo install cargo-audit --locked"
fi

echo "All checks passed."
