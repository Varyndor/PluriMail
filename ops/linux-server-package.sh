#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
source "$repo/ops/package-language.sh"
case "${1:-}:$#" in
    :0) ;;
    --help:1)
        paket_metin 'Usage: linux-server-package.sh [--help]' 'Kullanım: linux-server-package.sh [--help]' 'Uso: linux-server-package.sh [--help]' 'Verwendung: linux-server-package.sh [--help]' 'Utilisation : linux-server-package.sh [--help]'
        exit ;;
    *) paket_metin 'Usage: linux-server-package.sh [--help]' 'Kullanım: linux-server-package.sh [--help]' 'Uso: linux-server-package.sh [--help]' 'Verwendung: linux-server-package.sh [--help]' 'Utilisation : linux-server-package.sh [--help]' >&2; exit 2 ;;
esac
if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
    paket_metin 'Build the server archive on Linux x86_64.' 'Sunucu arşivi Linux x86_64 ortamında hazırlanır.' 'El archivo del servidor se prepara en un entorno Linux x86_64.' 'Das Serverarchiv wird auf Linux x86_64 erstellt.' 'L’archive serveur est préparée sur Linux x86_64.' >&2
    exit 1
fi

cd -- "$repo"
license_dir=${PLURIMAIL_LISANS_DIZINI:-"$repo"}
documents=(README.md README.tr.md README.es.md README.de.md README.fr.md
    CHANGELOG.md CHANGELOG.tr.md CHANGELOG.es.md CHANGELOG.de.md CHANGELOG.fr.md
    plurimail.example.toml)
licenses=("$license_dir/LICENSE" "$license_dir/NOTICE.md" "$license_dir/TRADEMARKS.md")
for file in "${documents[@]}" "${licenses[@]}"; do
    if [[ ! -f $file || ! -s $file ]]; then
        paket_metin "Missing package document: ${file##*/}" "Paket belgesi eksik: ${file##*/}" "Falta el documento del paquete: ${file##*/}" "Paketdokument fehlt: ${file##*/}" "Document du paquet manquant : ${file##*/}" >&2
        exit 1
    fi
done
metadata=$(cargo metadata --locked --no-deps --format-version 1)
version=$(printf '%s\n' "$metadata" | node -e '
    const fs = require("node:fs");
    const pkg = JSON.parse(fs.readFileSync(0, "utf8")).packages.find(pkg => pkg.name === "plurimail");
    console.log(pkg.version);
')
base="PluriMail-v$version-linux-x86_64"
commit=${PLURIMAIL_SOURCE_COMMIT:-$(git rev-parse HEAD 2>/dev/null || printf '%s\n' bilinmiyor)}
source_dirty=${PLURIMAIL_SOURCE_DIRTY:-}
if [[ -z $source_dirty ]] && status=$(git status --porcelain 2>/dev/null); then
    if [[ -n $status ]]; then source_dirty=true; else source_dirty=false; fi
fi
if [[ $source_dirty == true ]]; then commit=degisiklik-var; fi
if [[ ! $commit =~ ^([a-f0-9]{40}|bilinmiyor|degisiklik-var)$ ]]; then
    paket_metin 'The source commit value is invalid.' 'Kaynak commit değeri geçersiz.' 'El valor del commit del código no es válido.' 'Der Wert des Quell-Commits ist ungültig.' 'La valeur du commit de la source n’est pas valide.' >&2
    exit 1
fi
schema=$(sed -nE 's/\r$//; s/^pub const VERSION: i64 = ([0-9]+);$/\1/p' crates/plurimail/src/schema.rs)
if [[ ! $schema =~ ^[0-9]+$ ]]; then
    paket_metin 'Couldn’t read the database schema version.' 'Veritabanı şema sürümü okunamadı.' 'No se pudo leer la versión del esquema de la base de datos.' 'Die Datenbankschemaversion konnte nicht gelesen werden.' 'Impossible de lire la version du schéma de la base de données.' >&2
    exit 1
fi
output=${PLURIMAIL_LINUX_BUILD_DIR:-"$repo/tmp/deneme/linux-server-package"}
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)
run=$(mktemp -d "$output/derleme.XXXXXXXX")
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$output/target"}
mkdir -p -- "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR=$(cd -- "$CARGO_TARGET_DIR" && pwd)

paket_metin 'Building the server archive.' 'Sunucu arşivi hazırlanıyor.' 'Preparando el archivo del servidor.' 'Serverarchiv wird erstellt.' 'Préparation de l’archive serveur.'
(
    cd -- web
    npm ci
    npm run build
)
cargo build --release --locked -p plurimail --target x86_64-unknown-linux-gnu --bin plurimail --example schema

build="$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release"
files="$run/$base"
mkdir -- "$files"
install -m 0755 -- "$build/plurimail" "$files/plurimail"
install -m 0755 -- "$build/examples/schema" "$files/plurimail-schema"
# Compatibility copy for scripts that still invoke the pre-0.0.x tool name.
install -m 0755 -- "$build/examples/schema" "$files/plurimail-sema"
install -m 0644 -- "${licenses[@]}" "${documents[@]}" "$files/"
printf 'v%s\t%s\t%s\n' "$version" "$commit" "$schema" >"$files/VERSION.tsv"
cp -- "$files/VERSION.tsv" "$files/SURUM.tsv"

(
    cd -- "$run"
    tar -czf "$base.tar.gz" "$base"
    sha256sum -- "$base.tar.gz" >"$base.tar.gz.sha256"
    sha256sum --check "$base.tar.gz.sha256"
)
tag=
if [[ $source_dirty == false && $commit =~ ^[a-f0-9]{40}$ ]] &&
   tagged_commit=$(git rev-parse --verify "refs/tags/v$version^{commit}" 2>/dev/null) &&
   [[ $tagged_commit == "$commit" ]]; then
    tag="v$version"
fi
node - "$version" "$schema" "$commit" "$tag" \
    "$(sha256sum Cargo.lock | cut -d ' ' -f 1)" "$(sha256sum web/package-lock.json | cut -d ' ' -f 1)" \
    "$(cut -d ' ' -f 1 "$run/$base.tar.gz.sha256")" >"$run/sunucu.paket.json" <<'JS'
const [plurimail, schema, commit, tag, cargo_lock_sha256, npm_kilit_sha256, arsiv_sha256] = process.argv.slice(2);
console.log(JSON.stringify({
  hedef: 'x86_64-unknown-linux-gnu',
  derleme: 'release',
  plurimail, sema: Number(schema), etiket: tag || null,
  kaynak_commit: /^[a-f0-9]{40}$/.test(commit) ? commit : null,
  cargo_lock_sha256, npm_kilit_sha256, arsiv_sha256,
}, null, 2));
JS
printf '%s\n' "$run/$base.tar.gz"
