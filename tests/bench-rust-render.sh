#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
repo=$(pwd)
rev="${1:-89bcde3}"
opt="${FINN_BENCH_OPT:-s}"
case "$opt" in
    0|1|2|3) opt_toml="$opt" ;;
    *) opt_toml='"'"$opt"'"' ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/baseline/src" "$tmp/candidate/src" "$tmp/src"
for f in state.rs blur_cache.rs shm.rs; do
    git show "$rev:rust/comp/daemon/src/$f" > "$tmp/baseline/src/$f"
    cp "rust/comp/daemon/src/$f" "$tmp/candidate/src/$f"
done

for crate in baseline candidate; do
    cat > "$tmp/$crate/src/lib.rs" <<'LIB'
#![allow(dead_code)]
pub mod blur_cache;
pub mod shm;
pub mod state;
LIB
    cat > "$tmp/$crate/Cargo.toml" <<MANIFEST
[package]
name = "bench-$crate"
version = "0.1.0"
edition = "2021"

[dependencies]
bytemuck = "1"
finn-comp-core = { path = "$repo/rust/comp" }
MANIFEST
done

case "${FINN_RENDER_CHECKS:-0}" in
    0) cp tests/bench_rust_render.rs "$tmp/src/main.rs" ;;
    1) cp tests/bench_render_checks.rs "$tmp/src/main.rs" ;;
    *) echo "FINN_RENDER_CHECKS must be 0 or 1" >&2; exit 2 ;;
esac
cp rust/Cargo.lock "$tmp/Cargo.lock"
cat > "$tmp/Cargo.toml" <<MANIFEST
[package]
name = "bench-render"
version = "0.1.0"
edition = "2021"

[dependencies]
bench-baseline = { path = "baseline" }
bench-candidate = { path = "candidate" }
finn-comp-core = { path = "$repo/rust/comp" }

[profile.release]
opt-level = $opt_toml
lto = "thin"

[workspace]
MANIFEST

echo "bench-rust-render: baseline=$rev opt-level=$opt"
(cd "$tmp" && cargo run --offline --release --quiet)
