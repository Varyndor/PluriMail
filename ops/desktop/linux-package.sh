#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
source "$repo/ops/package-language.sh"
license_files=(LICENSE NOTICE.md TRADEMARKS.md)

desktop_entry() {
    local -a entries
    mapfile -t entries < <(find "$1/usr/share/applications" -maxdepth 1 -type f -name '*.desktop')
    if (( ${#entries[@]} != 1 )); then
        paket_metin 'Expected exactly one desktop launcher.' 'Tek bir masaüstü başlatıcısı bekleniyor.' 'Se esperaba exactamente un lanzador de escritorio.' 'Genau ein Desktop-Starter wurde erwartet.' 'Un seul lanceur de bureau était attendu.' >&2
        return 1
    fi
    desktop-file-validate "${entries[0]}"
    test -x "$1/usr/bin/plurimail"
    grep -Fxq 'Name=PluriMail' "${entries[0]}"
    grep -Fxq 'Comment=Read and send mail across accounts' "${entries[0]}"
    grep -Fxq 'Comment[tr]=Birden fazla hesapta posta okuyun ve gönderin' "${entries[0]}"
    grep -Fxq 'Comment[es]=Lee y envía correo desde varias cuentas' "${entries[0]}"
    grep -Fxq 'Comment[de]=E-Mails in mehreren Konten lesen und senden' "${entries[0]}"
    grep -Fxq 'Comment[fr]=Lire et envoyer des messages depuis plusieurs comptes' "${entries[0]}"
    grep -Eq '^Exec=(/usr/bin/)?plurimail( %[UF])?$' "${entries[0]}"
}

birlestir() (
    if (( $# != 2 )); then
        paket_metin 'Usage: linux-package.sh --birlestir UBUNTU_DEB DEBIAN_DEB' 'Kullanım: linux-package.sh --birlestir UBUNTU_DEB DEBIAN_DEB' 'Uso: linux-package.sh --birlestir UBUNTU_DEB DEBIAN_DEB' 'Verwendung: linux-package.sh --birlestir UBUNTU_DEB DEBIAN_DEB' 'Utilisation : linux-package.sh --birlestir UBUNTU_DEB DEBIAN_DEB' >&2
        exit 2
    fi
    local ubuntu debian output run package version name
    ubuntu=$(realpath -e -- "$1")
    debian=$(realpath -e -- "$2")
    output=${PLURIMAIL_LINUX_BUILD_DIR:-"$repo/tmp/deneme/desktop/linux-package"}
    mkdir -p -- "$output"
    run=$(mktemp -d "$(realpath -- "$output")/linux-desktop.XXXXXXXX")

    version=$(node - \
        "$(paket_metin 'Invalid Linux Desktop build metadata or package digest: ' 'Linux Desktop derleme bilgisi veya paket özeti geçersiz: ' 'Metadatos de compilación o resumen del paquete Linux Desktop no válidos: ' 'Ungültige Linux-Desktop-Buildmetadaten oder Paketprüfsumme: ' 'Métadonnées de compilation ou empreinte du paquet Linux Desktop non valides : ')" \
        "$(paket_metin 'The Linux Desktop builds do not match: ' 'Linux Desktop derlemeleri uyuşmuyor: ' 'Las compilaciones de Linux Desktop no coinciden: ' 'Die Linux-Desktop-Builds stimmen nicht überein: ' 'Les compilations Linux Desktop ne correspondent pas : ')" \
        "$ubuntu" "$debian" <<'JS'
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const [invalidBuild, mismatch, ...paths] = process.argv.slice(2);
const [ubuntu, debian] = paths.map((file, index) => {
  const build = JSON.parse(fs.readFileSync(path.join(path.dirname(file), 'paket.json'), 'utf8'));
  const expectedBase = index === 0 ? 'Ubuntu 24.04' : 'Debian 13';
  const digest = crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
  if (build.taban !== expectedBase || build.derleme !== 'release' ||
      build.calisma_agaci_degisik !== false || build.kurucu_sha256 !== digest ||
      !/^[a-f0-9]{40}$/.test(build.kaynak_commit) ||
      !/^[a-f0-9]{64}$/.test(build.npm_kilit_sha256)) {
    throw new Error(invalidBuild + file);
  }
  return build;
});
for (const field of ['hedef', 'plurimail', 'kaynak_commit', 'cargo_lock_sha256', 'npm_kilit_sha256', 'postgresql_surumu', 'postgresql_sha256', 'tauri_cli']) {
  if (ubuntu[field] !== debian[field]) {
    throw new Error(mismatch + field);
  }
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
    desktop_entry "$run/paket"
    desktop_entry "$run/debian"
    local -a ubuntu_pg debian_pg
    mapfile -t ubuntu_pg < <(find "$run/paket/usr/lib" -type d -name postgresql)
    mapfile -t debian_pg < <(find "$run/debian/usr/lib" -type d -name postgresql)
    test "${#ubuntu_pg[@]}" -eq 1
    test "${#debian_pg[@]}" -eq 1
    for name in "${license_files[@]}"; do
        cmp -- "${ubuntu_pg[0]%/postgresql}/lisans/$name" "${debian_pg[0]%/postgresql}/lisans/$name"
    done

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
    dpkg-deb -x "$run/$package" "$run/birlesik"
    desktop_entry "$run/birlesik"
    [[ $(dpkg-deb -f "$run/$package" Depends) == 'libicu74 | libicu76, '* ]]
    local final_resources="$run/birlesik/${resources#"$run/paket/"}"
    for name in "${license_files[@]}"; do
        cmp -- "${resources%/postgresql}/lisans/$name" "${final_resources%/postgresql}/lisans/$name"
    done
    for tool in initdb postgres pg_ctl pg_dump pg_restore psql; do
        test "$(readlink -- "$final_resources/bin/$tool")" = pg-launcher
        test -x "$final_resources/ubuntu-24.04/bin/$tool"
        test -x "$final_resources/debian-13/bin/$tool"
    done
    (
        cd -- "$run"
        sha256sum -- "$package" >"$package.sha256"
        sha256sum --check --status "$package.sha256"
        node - "$(dirname -- "$ubuntu")/paket.json" "$(dirname -- "$debian")/paket.json" "$package.sha256" >paket.json <<'JS'
const fs = require('node:fs');
const [ubuntu, debian, checksum] = process.argv.slice(2);
const inputs = [ubuntu, debian].map(file => JSON.parse(fs.readFileSync(file, 'utf8')));
const build = { ...inputs[0] };
build.postgresql_tabanlari = inputs.map(input => input.taban);
build.ara_paketler = inputs.map(({taban, kurucu_sha256, postgresql_surumu, postgresql_sha256}) =>
  ({taban, kurucu_sha256, postgresql_surumu, postgresql_sha256}));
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
    --help:1)
        paket_metin 'Usage: linux-package.sh [--release | --birlestir UBUNTU_DEB DEBIAN_DEB]' 'Kullanım: linux-package.sh [--release | --birlestir UBUNTU_DEB DEBIAN_DEB]' 'Uso: linux-package.sh [--release | --birlestir UBUNTU_DEB DEBIAN_DEB]' 'Verwendung: linux-package.sh [--release | --birlestir UBUNTU_DEB DEBIAN_DEB]' 'Utilisation : linux-package.sh [--release | --birlestir UBUNTU_DEB DEBIAN_DEB]'
        exit ;;
    *) paket_metin 'Usage: linux-package.sh [--release]' 'Kullanım: linux-package.sh [--release]' 'Uso: linux-package.sh [--release]' 'Verwendung: linux-package.sh [--release]' 'Utilisation : linux-package.sh [--release]' >&2; exit 2 ;;
esac
. /etc/os-release
if [[ $(dpkg --print-architecture) != amd64 ]]; then
    paket_metin 'Build the Linux package in an amd64 environment.' 'Linux paketi amd64 ortamında hazırlanır.' 'Compila el paquete de Linux en un entorno amd64.' 'Erstellen Sie das Linux-Paket in einer amd64-Umgebung.' 'Compilez le paquet Linux dans un environnement amd64.' >&2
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
        paket_metin 'Build the Linux package on Debian 13 or Ubuntu 24.04.' 'Linux paketi Debian 13 veya Ubuntu 24.04 ortamında hazırlanır.' 'Compila el paquete de Linux en Debian 13 o Ubuntu 24.04.' 'Erstellen Sie das Linux-Paket unter Debian 13 oder Ubuntu 24.04.' 'Compilez le paquet Linux sous Debian 13 ou Ubuntu 24.04.' >&2
        exit 1
        ;;
esac

postgres_version=17.12
postgres_hash=9cf136a703d8ee2f83465c43be4e9e8e7930c82b0bfba13be7e2537be769ac55
tauri_cli=2.12.6
target=x86_64-unknown-linux-gnu
output=${PLURIMAIL_LINUX_BUILD_DIR:-"$repo/tmp/deneme/desktop/linux-package"}
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)
run=$(mktemp -d "$output/derleme.XXXXXXXX")
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$output/target$suffix"}
export CARGO_PROFILE_DEV_DEBUG=0
jobs=${CARGO_BUILD_JOBS:-1}
source_commit=${PLURIMAIL_SOURCE_COMMIT:-$(git -C "$repo" rev-parse HEAD 2>/dev/null || true)}
source_dirty=${PLURIMAIL_SOURCE_DIRTY:-}
if [[ -z $source_dirty ]] && source_status=$(git -C "$repo" status --porcelain 2>/dev/null); then
    if [[ -n $source_status ]]; then source_dirty=true; else source_dirty=false; fi
fi
npm_lock_hash=$(sha256sum "$repo/web/package-lock.json" | cut -d ' ' -f 1)
build_version=$(
    cd -- "$repo"
    cargo metadata --locked --no-deps --format-version 1 |
        node -e 'const fs = require("node:fs"); console.log(JSON.parse(fs.readFileSync(0, "utf8")).packages.find(pkg => pkg.name === "plurimail").version)'
)
if [[ $profile == release ]]; then
    if ! tagged_commit=$(git -C "$repo" rev-parse --verify "refs/tags/v$build_version^{commit}" 2>/dev/null) ||
       [[ $tagged_commit != "$source_commit" || $tagged_commit != "$(git -C "$repo" rev-parse HEAD)" ||
          $source_dirty != false || -n $(git -C "$repo" status --porcelain) ]]; then
        paket_metin 'Release packaging requires a clean checkout of the matching version tag.' 'Yayın paketi için ilgili sürüm etiketinde temiz bir kaynak ağacı gerekli.' 'El empaquetado de versión requiere una copia limpia de la etiqueta de versión correspondiente.' 'Das Release-Paketieren erfordert einen sauberen Checkout des passenden Versions-Tags.' 'Le packaging de version nécessite une copie propre de l’étiquette de version correspondante.' >&2
        exit 1
    fi
    for name in "${license_files[@]}"; do
        if [[ ! -f $repo/$name ]]; then
            paket_metin "Release license file is missing: $name" "Yayın lisans dosyası eksik: $name" "Falta el archivo de licencia de la versión: $name" "Lizenzdatei der Veröffentlichung fehlt: $name" "Le fichier de licence de la version est absent : $name" >&2
            exit 1
        fi
    done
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

paket_metin 'Preparing PostgreSQL sources.' 'PostgreSQL kaynakları hazırlanıyor.' 'Preparando las fuentes de PostgreSQL.' 'PostgreSQL-Quellen werden vorbereitet.' 'Préparation des sources PostgreSQL.'
tar -xjf "$archive" -C "$run"
prefix=/opt/plurimail-postgresql
(
    export LC_ALL=C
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
        libraries=$(LC_ALL=C ldd "$file")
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

paket_metin 'Building the Vite bundle.' 'Vite paketi hazırlanıyor.' 'Compilando el paquete de Vite.' 'Vite-Bundle wird erstellt.' 'Compilation du bundle Vite.'
(
    cd -- "$repo/web"
    npm ci
    npm run build
) >"$run/vite.log" 2>&1 || { tail -40 "$run/vite.log" >&2; exit 1; }
test "$npm_lock_hash" = "$(sha256sum "$repo/web/package-lock.json" | cut -d ' ' -f 1)"

cat >"$run/plurimail.desktop.hbs" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=PluriMail
Comment=Read and send mail across accounts
Comment[tr]=Birden fazla hesapta posta okuyun ve gönderin
Comment[es]=Lee y envía correo desde varias cuentas
Comment[de]=E-Mails in mehreren Konten lesen und senden
Comment[fr]=Lire et envoyer des messages depuis plusieurs comptes
Exec={{exec}}{{exec_arg}}
Icon={{icon}}
Categories={{categories}}
{{#if mime_type}}MimeType={{mime_type}}
{{/if}}Terminal=false
DESKTOP
node - "$resources" "$icu" "$run/plurimail.desktop.hbs" "$repo" "${license_files[@]}" >"$run/tauri.linux-package.json" <<'JS'
const { existsSync } = require('node:fs');
const { join } = require('node:path');
const [postgres, icu, desktopTemplate, repo, ...licenses] = process.argv.slice(2);
const resources = { [postgres + '/']: 'postgresql/' };
for (const name of licenses) {
  const path = join(repo, name);
  if (existsSync(path)) resources[path] = `lisans/${name}`;
}
console.log(JSON.stringify({
  bundle: {
    active: true,
    shortDescription: 'Read and send mail across accounts',
    resources,
    linux: {
      deb: {
        desktopTemplate,
        depends: [icu, 'liblz4-1', 'libssl3t64', 'libzstd1', 'zlib1g'],
        section: 'mail',
      },
    },
  },
}, null, 2));
JS

paket_metin "Building PluriMail $build_version for $platform." "PluriMail $build_version paketi $platform için hazırlanıyor." "Compilando PluriMail $build_version para $platform." "PluriMail $build_version wird für $platform erstellt." "Compilation de PluriMail $build_version pour $platform."
(
    cd -- "$repo/crates/plurimail"
    npx --yes --package="@tauri-apps/cli@$tauri_cli" tauri build --ci "${build_options[@]}" \
        --features desktop --target "$target" --bundles deb \
        --config "$run/tauri.linux-package.json" -- --locked
) >"$run/tauri-derleme.log" 2>&1 || { tail -60 "$run/tauri-derleme.log" >&2; exit 1; }

bundle="$CARGO_TARGET_DIR/$target/$profile/bundle/deb"
mapfile -t packages < <(find "$bundle" -maxdepth 1 -type f -name "*_${build_version}_amd64.deb")
if (( ${#packages[@]} != 1 )); then
    paket_metin 'Expected exactly one amd64 Debian package.' 'Beklenen tek amd64 Debian paketi bulunamadı.' 'Se esperaba exactamente un paquete Debian amd64.' 'Genau ein amd64-Debian-Paket wurde erwartet.' 'Un seul paquet Debian amd64 était attendu.' >&2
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
desktop_entry "$run/paket-icerigi"
mapfile -t packaged_resources < <(find "$run/paket-icerigi/usr/lib" -type d -name postgresql)
test "${#packaged_resources[@]}" -eq 1
for name in "${license_files[@]}"; do
    if [[ -f $repo/$name ]]; then
        cmp -- "$repo/$name" "${packaged_resources[0]%/postgresql}/lisans/$name"
    fi
done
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
node - "$platform" "$profile" "$build_version" "$source_commit" "$source_dirty" "$lock_hash" "$npm_lock_hash" "$postgres_version" \
    "$postgres_hash" "$tauri_cli" "$package_hash" >"$run/paket.json" <<'JS'
const [taban, derleme, plurimail, kaynak_commit, dirty, cargo_lock_sha256, npm_kilit_sha256, postgresql_surumu, postgresql_sha256, tauri_cli, kurucu_sha256] = process.argv.slice(2);
console.log(JSON.stringify({
  hedef: 'x86_64-unknown-linux-gnu',
  taban,
  derleme,
  plurimail, kaynak_commit, calisma_agaci_degisik: dirty ? dirty === 'true' : null,
  cargo_lock_sha256, npm_kilit_sha256, postgresql_surumu, postgresql_sha256, tauri_cli, kurucu_sha256,
}, null, 2));
JS
printf '%s\n' "$package"
