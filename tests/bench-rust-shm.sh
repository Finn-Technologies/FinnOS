#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/src"
git show "${1:-e375b8c}:rust/comp/daemon/src/shm.rs" > "$tmp/src/baseline.rs"
cp rust/comp/daemon/src/shm.rs "$tmp/src/candidate.rs"
cp tests/bench_rust_shm.rs "$tmp/src/main.rs"
cp rust/Cargo.lock "$tmp/Cargo.lock"
cat > "$tmp/Cargo.toml" <<'MANIFEST'
[package]
name = "bench-shm"
version = "0.1.0"
edition = "2021"
[dependencies]
bytemuck = "1"
[workspace]
MANIFEST
(cd "$tmp" && cargo run --offline --release)
