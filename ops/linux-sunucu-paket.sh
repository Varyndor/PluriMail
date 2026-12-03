#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
    printf '%s\n' 'Sunucu arşivi Linux x86_64 ortamında hazırlanır.' >&2
    exit 1
fi

cd -- "$repo"
metadata=$(cargo metadata --locked --no-deps --format-version 1)
version=$(printf '%s\n' "$metadata" | node -e '
    const fs = require("node:fs");
    const pkg = JSON.parse(fs.readFileSync(0, "utf8")).packages.find(pkg => pkg.name === "plurimail");
    console.log(pkg.version);
')
base="PluriMail-v$version-linux-x86_64"
commit=$(git rev-parse HEAD 2>/dev/null || printf '%s\n' bilinmiyor)
if [[ $commit != bilinmiyor && -n $(git status --porcelain) ]]; then
    commit=degisiklik-var
fi
schema=$(sed -nE 's/^pub const VERSION: i64 = ([0-9]+);$/\1/p' crates/plurimail/src/schema.rs)
[[ $schema =~ ^[0-9]+$ ]]
output=${PLURIMAIL_LINUX_BUILD_DIR:-"$repo/tmp/deneme/linux-sunucu-paket"}
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)
run=$(mktemp -d "$output/derleme.XXXXXXXX")
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$output/target"}
mkdir -p -- "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR=$(cd -- "$CARGO_TARGET_DIR" && pwd)

(
    cd -- web
    npm ci
    npm run build
)
cargo build --release --locked -p plurimail --target x86_64-unknown-linux-gnu --bin plurimail --example sema

build="$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release"
files="$run/$base"
mkdir -- "$files"
install -m 0755 -- "$build/plurimail" "$files/plurimail"
install -m 0755 -- "$build/examples/sema" "$files/plurimail-sema"
install -m 0644 -- LICENSE NOTICE.md TRADEMARKS.md README.md plurimail.example.toml "$files/"
printf 'v%s\t%s\t%s\n' "$version" "$commit" "$schema" >"$files/SURUM.tsv"

(
    cd -- "$run"
    tar -czf "$base.tar.gz" "$base"
    sha256sum -- "$base.tar.gz" >"$base.tar.gz.sha256"
    sha256sum --check "$base.tar.gz.sha256"
)
printf '%s\n' "$run/$base.tar.gz"
