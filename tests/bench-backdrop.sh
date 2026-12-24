#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
rustc --edition=2021 --crate-name finn_comp_core --crate-type=rlib -C opt-level=s \
    rust/comp/src/lib.rs -o "$tmp/libfinn_comp_core.rlib"
source_file=rust/comp/daemon/src/blur_cache.rs
cp tests/bench_backdrop.rs "$tmp/bench.rs"
git show "${1:-a49d1e2}:$source_file" > "$tmp/baseline.rs"
cp "$source_file" "$tmp/candidate.rs"
for version in baseline candidate; do
    cp "$tmp/$version.rs" "$tmp/cache.rs"
    rustc --edition=2021 -A dead_code -C opt-level=s --extern finn_comp_core="$tmp/libfinn_comp_core.rlib" \
        "$tmp/bench.rs" -o "$tmp/$version"
    echo "$version"
    "$tmp/$version" "$tmp/$version.pixels"
done
cmp "$tmp/baseline.pixels" "$tmp/candidate.pixels"
