#!/bin/bash
set -euo pipefail
work="$(mktemp -d)"
export GNUPGHOME="$work/keys/gnupg"
trap 'gpgconf --kill all || :; rm -rf -- "$work"' EXIT
export LC_ALL=C
repo/gen-signing-key.sh --key-dir "$work/keys" --no-passphrase --name "Test only" --email test@example.invalid --expire 1d
key="$(cut -d: -f1 "$work/keys/public/finnos-trusted")"
repo/gen-signing-key.sh --key-dir "$work/keys" --export-dir "$work/other" --no-passphrase --name "Test only" --email test@example.invalid --expire 1d
other="$(cut -d: -f1 "$work/other/finnos-trusted")"
[[ "$key" != "$other" ]]
db="$work/site/finnos/os/x86_64"
publish() {
    repo/publish.sh --repo-dir "$work/site" --arch x86_64 --gpg-key "$key" "$@"
}
reject() {
    if "$@"; then
        echo "Expected failure from $1" >&2
        exit 1
    fi
}
make_package() {
    mkdir -p "$work/input"
    printf 'pkgname = example\npkgver = %s-1\npkgdesc = Test\nsize = 2\narch = %s\n' "$1" "$2" > "$work/input/.PKGINFO"
    printf 'a\n' > "$work/input/example"
    bsdtar --zstd -cf "$work/example-$1-1-any.pkg.tar.zst" -C "$work/input" .PKGINFO example
}
make_package 1 any
one=example-1-1-any.pkg.tar.zst
publish "$work/$one"
hash="$(sha256sum "$db/finnos.db")"
gpg --verify "$db/finnos.db.sig" "$db/finnos.db"
gpg --verify "$db/finnos.files.sig" "$db/finnos.files"
gpg --verify "$db/$one.sig" "$db/$one"
bsdtar -xOf "$db/finnos.db" 'example-1-1/desc' | grep -q '%PGPSIG%'
make_package 2 aarch64
two=example-2-1-any.pkg.tar.zst
reject publish "$work/$two"
printf 'changed' >> "$work/$one"
reject publish --re-sign "$work/$one"
make_package 2 any
touch "$db/.maintainer"
reject publish "$work/$two"
rm "$db/.maintainer"
mv "$db/$one" "$db/$one.sig" "$work/keys/"
reject publish "$work/$two"
mv "$work/keys/$one" "$work/keys/$one.sig" "$db/"
mv "$db/$one.sig" "$work/saved.sig"
reject publish "$work/$two"
gpg --batch --local-user "$other" --detach-sign --output "$db/$one.sig" "$db/$one"
reject publish "$work/$two"
mv "$work/saved.sig" "$db/$one.sig"
cp "$db/finnos.db" "$work/saved.db"
printf 'altered' >> "$db/finnos.db"
reject publish "$work/$two"
cp "$work/saved.db" "$db/finnos.db"
[[ "$hash" == "$(sha256sum "$db/finnos.db")" && ! -e "$db/$two" ]]
publish "$work/$two"
bsdtar -xOf "$db/finnos.db" 'example-2-1/desc' | grep -q '%PGPSIG%'
gpg --verify "$db/$two.sig" "$db/$two"
