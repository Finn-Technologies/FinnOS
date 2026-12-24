#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git show "${1:-2be9c33}:rust/comp/src/blur.rs" > "$tmp/baseline.rs"
cp rust/comp/src/blur.rs "$tmp/candidate.rs"
cp tests/bench_rust_glass.rs "$tmp/bench.rs"
rustc --edition 2021 -O -D warnings "$tmp/bench.rs" -o "$tmp/bench"
"$tmp/bench"
