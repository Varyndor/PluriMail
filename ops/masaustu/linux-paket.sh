#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
birlestir() (
    if (( $# != 2 )); then
        printf '%s\n' 'Kullanım: linux-paket.sh --birlestir UBUNTU_DEB DEBIAN_DEB' >&2
        exit 2
    fi
    local ubuntu debian output run package version
    ubuntu=$(realpath -e -- "$1")
    debian=$(realpath -e -- "$2")
    output=${PLURIMAIL_LINUX_BUILD_DIR:-"$repo/tmp/deneme/masaustu/linux-paket"}
    mkdir -p -- "$output"
    run=$(mktemp -d "$(realpath -- "$output")/linux-desktop.XXXXXXXX")

    version=$(node - "$ubuntu" "$debian" <<'JS'
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const [ubuntu, debian] = process.argv.slice(2).map((file, index) => {
  const build = JSON.parse(fs.readFileSync(path.join(path.dirname(file), 'paket.json'), 'utf8'));
  const expectedBase = index === 0 ? 'Ubuntu 24.04' : 'Debian 13';
  const digest = crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
  if (build.taban !== expectedBase || build.derleme !== 'release' ||
      build.calisma_agaci_degisik !== false || build.kurucu_sha256 !== digest ||
      !/^[a-f0-9]{40}$/.test(build.kaynak_commit)) {
    throw new Error('Linux Desktop derleme bilgisi veya paket özeti geçersiz: ' + file);
  }
  return build;
});
for (const field of ['hedef', 'plurimail', 'kaynak_commit', 'cargo_lock_sha256', 'postgresql_surumu', 'postgresql_sha256']) {
  if (ubuntu[field] !== debian[field]) throw new Error('Linux Desktop derlemeleri uyuşmuyor: ' + field);
}
process.stdout.write(ubuntu.plurimail);
JS
    )
    for package in "$ubuntu" "$debian"; do
        test "$(dpkg-deb -f "$package" Package)" = pluri-mail
        test "$(dpkg-deb -f "$package" Architecture)" = amd64
        test "$(dpkg-deb -f "$package" Version)" = "$version"
    done
    dpkg-deb -R "$ubuntu" "$run/paket"
    dpkg-deb -x "$debian" "$run/debian"
    local -a ubuntu_pg debian_pg
    mapfile -t ubuntu_pg < <(find "$run/paket/usr/lib" -type d -name postgresql)
    mapfile -t debian_pg < <(find "$run/debian/usr/lib" -type d -name postgresql)
    test "${#ubuntu_pg[@]}" -eq 1
    test "${#debian_pg[@]}" -eq 1

    # Keep the ICU version used to initialize each distribution’s existing profiles.
    local resources=${ubuntu_pg[0]} tool
    mv -- "$resources" "$run/postgresql-ubuntu"
    mkdir -p -- "$resources/bin"
    mv -- "$run/postgresql-ubuntu" "$resources/ubuntu-24.04"
    mv -- "${debian_pg[0]}" "$resources/debian-13"
    cat >"$resources/bin/pg-launcher" <<'SH'
#!/bin/sh
set -eu
. /etc/os-release
case "${ID:-}:${VERSION_ID:-}" in
    debian:13) platform=debian-13 ;;
    *) platform=ubuntu-24.04 ;;
esac
exec "${0%/*}/../$platform/bin/${0##*/}" "$@"
SH
    chmod 755 -- "$resources/bin/pg-launcher"
    for tool in initdb postgres pg_ctl pg_dump pg_restore psql; do
        test -x "$resources/ubuntu-24.04/bin/$tool"
        test -x "$resources/debian-13/bin/$tool"
        ln -s -- pg-launcher "$resources/bin/$tool"
    done

    local control="$run/paket/DEBIAN/control"
    grep -q '^Depends: libicu74, ' "$control"
    sed -i 's/^Depends: libicu74, /Depends: libicu74 | libicu76, /' "$control"
    (
        cd -- "$run/paket"
        find usr -type f -print0 | LC_ALL=C sort -z | xargs -0 md5sum >DEBIAN/md5sums
    )
    package="PluriMail_${version}_linux-desktop_amd64.deb"
    dpkg-deb --build --root-owner-group "$run/paket" "$run/$package"
    (
        cd -- "$run"
        sha256sum -- "$package" >"$package.sha256"
        node - "$(dirname -- "$ubuntu")/paket.json" "$package.sha256" >paket.json <<'JS'
const fs = require('node:fs');
const [input, checksum] = process.argv.slice(2);
const build = JSON.parse(fs.readFileSync(input, 'utf8'));
build.postgresql_tabanlari = ['Ubuntu 24.04', 'Debian 13'];
build.kurucu_sha256 = fs.readFileSync(checksum, 'utf8').split(' ')[0];
console.log(JSON.stringify(build, null, 2));
JS
    )
    printf '%s\n' "$run/$package"
)

if [[ ${1:-} == --birlestir ]]; then
    shift
    birlestir "$@"
    exit
fi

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
source_commit=${PLURIMAIL_SOURCE_COMMIT:-$(git -C "$repo" rev-parse HEAD 2>/dev/null || true)}
source_dirty=${PLURIMAIL_SOURCE_DIRTY:-}
if [[ -z $source_dirty ]] && source_status=$(git -C "$repo" status --porcelain 2>/dev/null); then
    if [[ -n $source_status ]]; then source_dirty=true; else source_dirty=false; fi
fi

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
