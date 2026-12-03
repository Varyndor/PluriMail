#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
profile=debug
build_options=(--debug)
case "${1:-}:$#" in
    :0) ;;
    --release:1) profile=release; build_options=() ;;
    *) printf '%s\n' 'Kullanım: linux-paket.sh [--release]' >&2; exit 2 ;;
esac
. /etc/os-release
if [[ $(dpkg --print-architecture) != amd64 ]]; then
    printf '%s\n' 'Linux paketi amd64 ortamında hazırlanır.' >&2
    exit 1
fi
case "${ID:-}:${VERSION_ID:-}" in
    debian:13)
        platform='Debian 13'
        icu=libicu76
        suffix=
        distribution=debian-13
        ;;
    ubuntu:24.04)
        platform='Ubuntu 24.04'
        icu=libicu74
        suffix=-ubuntu-24.04
        distribution=ubuntu-24.04
        ;;
    *)
        printf '%s\n' 'Linux paketi Debian 13 veya Ubuntu 24.04 ortamında hazırlanır.' >&2
        exit 1
        ;;
esac

postgres_version=17.12
postgres_hash=9cf136a703d8ee2f83465c43be4e9e8e7930c82b0bfba13be7e2537be769ac55
tauri_cli=2.12.6
target=x86_64-unknown-linux-gnu
output=${PLURIMAIL_LINUX_BUILD_DIR:-"$repo/tmp/deneme/masaustu/linux-paket"}
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)
run=$(mktemp -d "$output/derleme.XXXXXXXX")
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$output/target$suffix"}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}
export CARGO_PROFILE_DEV_DEBUG=0
jobs=$CARGO_BUILD_JOBS

archive="$output/girdiler/postgresql-$postgres_version.tar.bz2"
mkdir -p -- "$output/girdiler"
if [[ ! -f $archive ]]; then
    curl --fail --location --silent --show-error --retry 2 \
        "https://ftp.postgresql.org/pub/source/v$postgres_version/${archive##*/}" \
        --output "$run/${archive##*/}"
    printf '%s  %s\n' "$postgres_hash" "$run/${archive##*/}" | sha256sum --check --status
    mv -- "$run/${archive##*/}" "$archive"
fi
printf '%s  %s\n' "$postgres_hash" "$archive" | sha256sum --check

printf '%s\n' 'PostgreSQL kaynakları hazırlanıyor.'
tar -xjf "$archive" -C "$run"
prefix=/opt/plurimail-postgresql
(
    cd -- "$run/postgresql-$postgres_version"
    ./configure --prefix="$prefix" --with-icu --with-ssl=openssl --with-lz4 --with-zstd --without-readline
    make -s -j "$jobs"
    make -s -C contrib/pg_trgm -j "$jobs"
    make -s install DESTDIR="$run/kurulum"
    make -s -C contrib/pg_trgm install DESTDIR="$run/kurulum"
) >"$run/postgresql-derleme.log" 2>&1 || { tail -40 "$run/postgresql-derleme.log" >&2; exit 1; }

resources="$run/postgresql"
installed="$run/kurulum$prefix"
mkdir -p -- "$resources/bin" "$resources/lib" "$resources/share" "$resources/lisans"
tools=(initdb postgres pg_ctl pg_dump pg_restore psql)
for tool in "${tools[@]}"; do
    install -m 755 -- "$installed/bin/$tool" "$resources/bin/$tool"
    patchelf --set-rpath '$ORIGIN/../lib' "$resources/bin/$tool"
done
find "$installed/lib" -maxdepth 1 -type f -name '*.so' -exec cp -t "$resources/lib" -- {} +
cp -L -- "$installed/lib/libpq.so.5" "$resources/lib/libpq.so.5"
for library in "$resources/lib/"*; do
    patchelf --set-rpath '$ORIGIN' "$library"
done
cp -a -- "$installed/share/." "$resources/share/"
cp -- "$run/postgresql-$postgres_version/COPYRIGHT" "$resources/lisans/PostgreSQL.txt"
test -f "$resources/lib/pg_trgm.so"
test -f "$resources/share/extension/pg_trgm.control"

check_libraries() {
    local file libraries
    for file in "$@"; do
        libraries=$(ldd "$file")
        if [[ $libraries == *'not found'* ]]; then
            printf '%s\n%s\n' "$file" "$libraries" >&2
            return 1
        fi
    done
}
check_libraries "$resources/bin/"* "$resources/lib/"*
"$resources/bin/postgres" --version | grep -F " $postgres_version"
ldd "$resources/bin/psql" | grep -F "$resources/bin/../lib/libpq.so.5"
(
    cd -- "$resources"
    find . -type f -print0 | sort -z | xargs -0 sha256sum
) >"$run/postgresql.sha256"

printf '%s\n' 'Vite paketi hazırlanıyor.'
(
    cd -- "$repo/web"
    npm ci
    npm run build
) >"$run/vite.log" 2>&1 || { tail -40 "$run/vite.log" >&2; exit 1; }

node - "$resources" "$icu" "$repo" >"$run/tauri.linux-paket.json" <<'JS'
const [resources, icu, repo] = process.argv.slice(2);
console.log(JSON.stringify({
  bundle: {
    active: true,
    resources: {
      [resources + '/']: 'postgresql/',
      [repo + '/LICENSE']: 'lisans/LICENSE',
      [repo + '/NOTICE.md']: 'lisans/NOTICE.md',
      [repo + '/TRADEMARKS.md']: 'lisans/TRADEMARKS.md',
    },
    linux: {
      deb: {
        depends: [icu, 'liblz4-1', 'libssl3t64', 'libzstd1', 'zlib1g'],
        section: 'mail',
      },
    },
  },
}, null, 2));
JS

build_version=$(
    cd -- "$repo"
    cargo metadata --locked --no-deps --format-version 1 |
        node -e 'const fs = require("node:fs"); console.log(JSON.parse(fs.readFileSync(0, "utf8")).packages.find(pkg => pkg.name === "plurimail").version)'
)
printf '%s\n' "PluriMail $build_version paketi $platform için hazırlanıyor."
(
    cd -- "$repo/crates/plurimail"
    npx --yes --package="@tauri-apps/cli@$tauri_cli" tauri build --ci "${build_options[@]}" \
        --features masaustu --target "$target" --bundles deb \
        --config "$run/tauri.linux-paket.json" -- --locked
) >"$run/tauri-derleme.log" 2>&1 || { tail -60 "$run/tauri-derleme.log" >&2; exit 1; }

bundle="$CARGO_TARGET_DIR/$target/$profile/bundle/deb"
mapfile -t packages < <(find "$bundle" -maxdepth 1 -type f -name "*_${build_version}_amd64.deb")
if (( ${#packages[@]} != 1 )); then
    printf '%s\n' 'Beklenen tek amd64 Debian paketi bulunamadı.' >&2
    exit 1
fi
if [[ $profile == release ]]; then
    package="$run/PluriMail_${build_version}_amd64-$distribution.deb"
else
    package="$run/PluriMail_${build_version}_amd64-gelistirme$suffix.deb"
fi
cp -- "${packages[0]}" "$package"
dpkg-deb -x "$package" "$run/paket-icerigi"
dpkg-deb -f "$package" Package Version Architecture Depends
desktop=$(find "$run/paket-icerigi/usr/share/applications" -type f -name '*.desktop' -print -quit)
desktop-file-validate "$desktop"
grep -Fx 'Name=PluriMail' "$desktop"
mapfile -t packaged_resources < <(find "$run/paket-icerigi/usr/lib" -type d -name postgresql)
test "${#packaged_resources[@]}" -eq 1
(
    cd -- "${packaged_resources[0]}"
    sha256sum --check --status "$run/postgresql.sha256"
)
check_libraries "$run/paket-icerigi/usr/bin/plurimail"
(
    cd -- "$run"
    sha256sum -- "${package##*/}" >"${package##*/}.sha256"
)
source_commit=${PLURIMAIL_SOURCE_COMMIT:-$(git -C "$repo" rev-parse HEAD 2>/dev/null || true)}
source_dirty=${PLURIMAIL_SOURCE_DIRTY:-}
if [[ -z $source_dirty ]] && source_status=$(git -C "$repo" status --porcelain 2>/dev/null); then
    if [[ -n $source_status ]]; then source_dirty=true; else source_dirty=false; fi
fi
lock_hash=$(sha256sum "$repo/Cargo.lock" | cut -d ' ' -f 1)
package_hash=$(cut -d ' ' -f 1 "$package.sha256")
node - "$platform" "$profile" "$build_version" "$source_commit" "$source_dirty" "$lock_hash" "$postgres_version" \
    "$postgres_hash" "$tauri_cli" "$package_hash" >"$run/paket.json" <<'JS'
const [taban, derleme, plurimail, kaynak_commit, dirty, cargo_lock_sha256, postgresql_surumu, postgresql_sha256, tauri_cli, kurucu_sha256] = process.argv.slice(2);
console.log(JSON.stringify({
  hedef: 'x86_64-unknown-linux-gnu',
  taban,
  derleme,
  plurimail, kaynak_commit, calisma_agaci_degisik: dirty ? dirty === 'true' : null,
  cargo_lock_sha256, postgresql_surumu, postgresql_sha256, tauri_cli, kurucu_sha256,
}, null, 2));
JS
printf '%s\n' "$package"
