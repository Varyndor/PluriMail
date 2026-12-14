#Requires -Version 7.0
[CmdletBinding()]
param(
    [Alias('Help')][switch]$Yardim,
    [string]$PostgresArsivi,
    [switch]$Gelistirme,
    [string]$LisansDizini,
    [string]$WebView2Kurucusu,
    [string]$Kaynak,
    [ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+$')][string]$Etiket
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
. (Join-Path $PSScriptRoot '../operator-language.ps1')

function Paket-Metin {
    [CmdletBinding()]
    param(
        [string]$English,
        [string]$Turkish,
        [string]$Spanish,
        [string]$German,
        [string]$French
    )
    Get-OperatorText $English $Turkish $Spanish $German $French
}

if ($Yardim) {
    Paket-Metin 'Usage: windows-package.ps1 -Gelistirme [-LisansDizini PATH] | -Etiket VERSION [-Kaynak PATH]' 'Kullanım: windows-package.ps1 -Gelistirme [-LisansDizini DİZİN] | -Etiket SÜRÜM [-Kaynak DİZİN]' "Uso: windows-package.ps1 -Gelistirme [-LisansDizini RUTA] | -Etiket VERSIÓN [-Kaynak RUTA]" "Verwendung: windows-package.ps1 -Gelistirme [-LisansDizini PFAD] | -Etiket VERSION [-Kaynak PFAD]" "Utilisation : windows-package.ps1 -Gelistirme [-LisansDizini CHEMIN] | -Etiket VERSION [-Kaynak CHEMIN]"
    return
}
. (Join-Path $PSScriptRoot 'windows-localize.ps1')

if (![Environment]::Is64BitProcess -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw (Paket-Metin 'Build the Windows package in x64 PowerShell.' 'Windows paketi x64 PowerShell ortamında hazırlanır.' "Compila el paquete de Windows en PowerShell x64." "Erstellen Sie das Windows-Paket in x64-PowerShell." "Compilez le paquet Windows dans PowerShell x64.")
}

$tezgah = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$repo = $tezgah
$root = Join-Path $tezgah 'tmp/deneme/desktop/windows-package'
$run = Join-Path $root (Get-Date -Format 'yyyyMMdd-HHmmss-fff')
$releaseCommit = $null
$rustPin = $null
if ($Gelistirme) {
    if ($Kaynak -or $Etiket) { throw (Paket-Metin 'The development installer uses this script''s working copy.' 'Geliştirme kurucusu betiğin kendi çalışma kopyasından hazırlanır.' "El instalador de desarrollo usa la copia de trabajo de este script." "Das Entwicklungs-Installationsprogramm verwendet die Arbeitskopie dieses Skripts." "L'installateur de développement utilise la copie de travail de ce script.") }
} else {
    if (!$Etiket -or $LisansDizini) { throw (Paket-Metin 'Specify -Etiket for the release installer. Use licenses from the same tag.' 'Yayın kurucusu için -Etiket verin. Lisanslar aynı etiketli kaynaktan alınır.' "Especifica -Etiket para el instalador de versión. Usa las licencias de la misma etiqueta." "Geben Sie -Etiket für das Release-Installationsprogramm an. Verwenden Sie Lizenzen aus demselben Tag." "Indiquez -Etiket pour l'installateur de version. Utilisez les licences de la même étiquette.") }
    $source = if ($Kaynak) { (Resolve-Path -LiteralPath $Kaynak).Path } else { $tezgah }
    $releaseCommit = & git --no-optional-locks -C $source rev-parse --verify --end-of-options "refs/tags/${Etiket}^{commit}"
    if ($LASTEXITCODE -ne 0) { throw (Paket-Metin 'Couldn''t read the public source tag for the Windows installer.' 'Windows kurucusu için açık kaynak etiketi okunamadı.' "No se pudo leer la etiqueta del código público para el instalador de Windows." "Das öffentliche Quell-Tag für das Windows-Installationsprogramm konnte nicht gelesen werden." "Impossible de lire l'étiquette de source publique de l'installateur Windows.") }
    $headCommit = & git --no-optional-locks -C $source rev-parse HEAD
    if ($LASTEXITCODE -ne 0 -or $headCommit -ne $releaseCommit) { throw (Paket-Metin 'The Windows installer source must be checked out at the selected tag.' 'Windows kurucusunun kaynağı seçilen etiket üzerinde olmalı.' "El código del instalador de Windows debe estar extraído en la etiqueta seleccionada." "Die Quelle des Windows-Installationsprogramms muss beim ausgewählten Tag ausgecheckt sein." "La source de l'installateur Windows doit être extraite à l'étiquette sélectionnée.") }
    $changes = & git --no-optional-locks -C $source status --porcelain
    if ($LASTEXITCODE -ne 0 -or $changes) { throw (Paket-Metin 'The Windows installer source must have a clean working tree.' 'Windows kurucusunun kaynak çalışma ağacı temiz olmalı.' "El código del instalador de Windows debe tener un árbol de trabajo limpio." "Die Quelle des Windows-Installationsprogramms muss einen sauberen Arbeitsbaum haben." "La source de l'installateur Windows doit avoir une arborescence de travail propre.") }
    $manifest = & git --no-optional-locks -C $source show "${releaseCommit}:Cargo.toml"
    if ($LASTEXITCODE -ne 0 -or $manifest -notcontains "version = `"$($Etiket.Substring(1))`"") {
        throw (Paket-Metin 'The Windows installer Cargo version does not match the tag.' 'Windows kurucusunun Cargo sürümü etiketle eşleşmiyor.' "La versión de Cargo del instalador de Windows no coincide con la etiqueta." "Die Cargo-Version des Windows-Installationsprogramms stimmt nicht mit dem Tag überein." "La version Cargo de l'installateur Windows ne correspond pas à l'étiquette.")
    }
    $rustPin = [regex]::Match(($manifest -join "`n"), '(?m)^rust-version = "(\d+\.\d+\.\d+)"\s*$').Groups[1].Value
    if (!$rustPin) { throw (Paket-Metin 'Couldn''t read the Windows installer''s pinned Rust version.' 'Windows kurucusu için kaynak Rust sürümü okunamadı.' "No se pudo leer la versión de Rust fijada del instalador de Windows." "Die festgelegte Rust-Version des Windows-Installationsprogramms konnte nicht gelesen werden." "Impossible de lire la version Rust épinglée de l'installateur Windows.") }
    $releaseNode = (Get-Content -LiteralPath (Join-Path $tezgah '.node-version') -Raw).Trim()
    $webManifest = Get-Content -LiteralPath (Join-Path $tezgah 'web/package.json') -Raw | ConvertFrom-Json
    if (!$webManifest.packageManager -or (& node.exe --version) -ne "v$releaseNode" -or
        (& npm.cmd --version) -ne ($webManifest.packageManager -replace '^npm@','')) {
        throw (Paket-Metin 'Use the pinned Node and npm versions for the Windows release installer.' 'Windows yayın kurucusu için tezgâhın Node ve npm sürümlerini kullanın.' "Usa las versiones fijadas de Node y npm para el instalador de versión de Windows." "Verwenden Sie die festgelegten Node- und npm-Versionen für das Windows-Release-Installationsprogramm." "Utilisez les versions épinglées de Node et npm pour l'installateur de version Windows.")
    }
    New-Item -ItemType Directory -Path $run | Out-Null
    $repo = Join-Path $run 'kaynak'
    & git clone --quiet --no-hardlinks --no-checkout -c core.autocrlf=false -- $source $repo
    if ($LASTEXITCODE -ne 0) { throw (Paket-Metin 'Couldn''t create a separate source copy for the Windows installer.' 'Windows kurucusunun ayrı kaynak kopyası oluşturulamadı.' "No se pudo crear una copia separada del código para el instalador de Windows." "Für das Windows-Installationsprogramm konnte keine separate Quellkopie erstellt werden." "Impossible de créer une copie distincte de la source pour l'installateur Windows.") }
    & git -C $repo checkout --quiet --detach $releaseCommit
    if ($LASTEXITCODE -ne 0) { throw (Paket-Metin 'Couldn''t check out the tagged Windows installer source.' 'Windows kurucusunun etiketli kaynak ağacı hazırlanamadı.' "No se pudo extraer el código etiquetado del instalador de Windows." "Die getaggte Quelle des Windows-Installationsprogramms konnte nicht ausgecheckt werden." "Impossible d'extraire la source étiquetée de l'installateur Windows.") }
}
$licenseNames = @('LICENSE','NOTICE.md','TRADEMARKS.md')
$licenseRoot = if ($LisansDizini) { (Resolve-Path -LiteralPath $LisansDizini).Path } else { $repo }
$licenseFiles = @($licenseNames | ForEach-Object { Join-Path $licenseRoot $_ } | Where-Object {
    (Test-Path -LiteralPath $_ -PathType Leaf) -and (Get-Item -LiteralPath $_).Length
})
if ((!$Gelistirme -or $LisansDizini) -and $licenseFiles.Count -ne $licenseNames.Count) {
    throw (Paket-Metin 'Packaging requires LICENSE, NOTICE.md and TRADEMARKS.md from the tagged source.' 'Paket için LICENSE, NOTICE.md ve TRADEMARKS.md gerekli. Etiketli kaynak girdisini kullanın.' "El empaquetado requiere LICENSE, NOTICE.md y TRADEMARKS.md del código etiquetado." "Das Paketieren erfordert LICENSE, NOTICE.md und TRADEMARKS.md aus der getaggten Quelle." "Le packaging nécessite LICENSE, NOTICE.md et TRADEMARKS.md de la source étiquetée.")
}
$inputs = Join-Path $root 'girdiler'
$pg = Join-Path $run 'postgresql'
$target = Join-Path $root 'target'
$pgVersion = '17.12'
$pgArchiveName = "postgresql-$pgVersion-2-windows-x64-binaries.zip"
$pgArchiveHash = '520C8C6F19ABB3B31FA83EC5E486E2F769EEDD7593D94E60A7CDA8A5BFB4DF91'
$pgArchiveUrl = "https://get.enterprisedb.com/postgresql/$pgArchiveName"
$cliVersion = '2.12.6'
$crtVersion = '14.44.35112'
$webViewName = 'MicrosoftEdgeWebView2RuntimeInstallerX64.exe'
$webViewUrl = "https://msedge.sf.dl.delivery.mp.microsoft.com/filestreamingservice/files/c9f98371-ad68-4ab8-b2d1-35c992a924bd/$webViewName"
$webViewHash = 'E5B687C6AC28691E4D367F2F697E702F387CAC7D41C3EACB28A81AF1661AD81B'
$triple = 'x86_64-pc-windows-msvc'
$cargoCommand = Get-Command cargo.exe -ErrorAction SilentlyContinue
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$cargo = if ($cargoCommand) { $cargoCommand.Source } else { Join-Path $cargoHome 'bin/cargo.exe' }
$npm = (Get-Command npm.cmd).Source

function Invoke-Logged {
    param([string]$Program, [string[]]$Arguments, [string]$Log)
    & $Program @Arguments *> (Join-Path $run $Log)
    if ($LASTEXITCODE -ne 0) {
        Get-Content -LiteralPath (Join-Path $run $Log) -Tail 25
        throw (Paket-Metin "A packaging step failed. Log: $Log" "Paket adımı başarısız oldu. Günlük $Log" "Un paso del empaquetado falló. Registro: $Log" "Ein Paketierungsschritt ist fehlgeschlagen. Protokoll: $Log" "Une étape du packaging a échoué. Journal : $Log")
    }
}

function Get-VerifiedFile {
    param([string]$Url, [string]$Name, [string]$Sha256, [int]$Timeout = 60)
    $path = Join-Path $inputs $Name
    if (!(Test-Path -LiteralPath $path)) {
        $partial = Join-Path $run "$Name.partial"
        Invoke-Logged 'curl.exe' @('--fail','--silent','--show-error','--location','--max-time',"$Timeout",'--output',$partial,$Url) "$Name.log"
        if ((Get-FileHash -LiteralPath $partial).Hash -ne $Sha256) { throw (Paket-Metin "Input SHA-256 mismatch ($Name)." "Girdinin SHA-256 değeri eşleşmedi ($Name)." "El SHA-256 de la entrada no coincide ($Name)." "SHA-256 der Eingabe stimmt nicht überein ($Name)." "L'empreinte SHA-256 de l'entrée ne correspond pas ($Name).") }
        Move-Item -LiteralPath $partial -Destination $path
    }
    if ((Get-FileHash -LiteralPath $path).Hash -ne $Sha256) { throw (Paket-Metin "Input SHA-256 mismatch ($Name)." "Girdinin SHA-256 değeri eşleşmedi ($Name)." "El SHA-256 de la entrada no coincide ($Name)." "SHA-256 der Eingabe stimmt nicht überein ($Name)." "L'empreinte SHA-256 de l'entrée ne correspond pas ($Name).") }
    return $path
}

New-Item -ItemType Directory -Path $run,$inputs -Force | Out-Null
if ($WebView2Kurucusu) {
    $webViewInstaller = (Resolve-Path -LiteralPath $WebView2Kurucusu).Path
    if ((Get-FileHash -LiteralPath $webViewInstaller).Hash -ne $webViewHash) {
        throw (Paket-Metin 'The WebView2 installer SHA-256 does not match.' 'WebView2 kurucusunun SHA-256 değeri eşleşmedi.' "El SHA-256 del instalador de WebView2 no coincide." "Die SHA-256-Prüfsumme des WebView2-Installationsprogramms stimmt nicht überein." "L'empreinte SHA-256 de l'installateur WebView2 ne correspond pas.")
    }
} else {
    $webViewInstaller = Get-VerifiedFile $webViewUrl $webViewName $webViewHash 600
}
if ($PostgresArsivi) {
    $archive = (Resolve-Path -LiteralPath $PostgresArsivi).Path
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $pgArchiveHash) { throw (Paket-Metin 'The PostgreSQL archive SHA-256 does not match.' 'PostgreSQL arşivinin SHA-256 değeri eşleşmedi.' "El SHA-256 del archivo de PostgreSQL no coincide." "Die SHA-256-Prüfsumme des PostgreSQL-Archivs stimmt nicht überein." "L'empreinte SHA-256 de l'archive PostgreSQL ne correspond pas.") }
} else {
    $archive = Get-VerifiedFile $pgArchiveUrl $pgArchiveName $pgArchiveHash 600
}

$unpacked = Join-Path $run 'arsiv'
New-Item -ItemType Directory -Path $unpacked | Out-Null
Invoke-Logged 'tar.exe' @('-xf',$archive,'-C',$unpacked) 'postgres-acma.log'
$original = Join-Path $unpacked 'pgsql'
New-Item -ItemType Directory -Path "$pg/bin","$pg/lib","$pg/share/extension","$pg/lisans" -Force | Out-Null
$tools = @('initdb','postgres','pg_ctl','pg_dump','pg_restore','psql')
$dlls = @(
    'icudt67.dll','icuin67.dll','icuuc67.dll','libcrypto-3-x64.dll','libiconv-2.dll',
    'libintl-9.dll','liblz4.dll','libpq.dll','libssl-3-x64.dll','libxml2.dll','libzstd.dll','zlib1.dll'
)
foreach ($name in @($tools | ForEach-Object { "$_.exe" }) + $dlls) {
    Copy-Item -LiteralPath "$original/bin/$name" -Destination "$pg/bin"
}
# initdb loads the built-in stemmer while setting up text search.
foreach ($name in @('dict_snowball.dll','pg_trgm.dll','plpgsql.dll')) {
    Copy-Item -LiteralPath "$original/lib/$name" -Destination "$pg/lib"
}
Get-ChildItem -LiteralPath "$original/share" | Where-Object Name -NotIn @('doc','extension') |
    ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination "$pg/share" -Recurse }
Get-ChildItem -LiteralPath "$original/share/extension" -File |
    Where-Object Name -Match '^(pg_trgm|plpgsql)(--|\.)' |
    ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination "$pg/share/extension" }
Copy-Item -LiteralPath "$original/server_license.txt","$original/commandlinetools_3rd_party_licenses.txt" -Destination "$pg/lisans"
$snowballLicense = Get-VerifiedFile 'https://raw.githubusercontent.com/snowballstem/snowball/v2.2.0/COPYING' 'snowball-2.2.0.txt' 'F6F9E4C0E737728CA980DE8595DED046D5E077017C1BB0EE05DC794A01434DAE'
Copy-Item -LiteralPath $snowballLicense -Destination "$pg/lisans"

$vswhere = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles(x86)')) 'Microsoft Visual Studio/Installer/vswhere.exe'
$visualStudio = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if ($LASTEXITCODE -ne 0 -or !$visualStudio) { throw (Paket-Metin 'Visual Studio x64 build tools were not found.' 'Visual Studio x64 derleme araçları bulunamadı.' "No se encontraron las herramientas de compilación x64 de Visual Studio." "Die x64-Buildtools von Visual Studio wurden nicht gefunden." "Les outils de compilation x64 de Visual Studio sont introuvables.") }
$crt = Join-Path $visualStudio "VC/Redist/MSVC/$crtVersion/x64/Microsoft.VC143.CRT"
$crtHashes = [ordered]@{
    'msvcp140.dll' = '0F885B509A685D2BBFA652FED26B5FB31D88FBDAB0A978C641D1C7B8AA460AA9'
    'vcruntime140.dll' = 'D5E4D9A3E835FA679450145D6A7D94E36573A509317111904D9B3712C30D9066'
    'vcruntime140_1.dll' = '1F2D41C4AA5DB0BC33EBF7B66D72943A817D7CE6CBE880502A9403823633093F'
}
foreach ($name in $crtHashes.Keys) {
    if ((Get-FileHash -LiteralPath "$crt/$name").Hash -ne $crtHashes[$name]) {
        throw (Paket-Metin "Microsoft runtime input SHA-256 mismatch ($name)." "Microsoft çalışma zamanı girdisinin SHA-256 değeri eşleşmedi ($name)." "El SHA-256 de la entrada de runtime de Microsoft no coincide ($name)." "SHA-256 der Microsoft-Runtime-Eingabe stimmt nicht überein ($name)." "L'empreinte SHA-256 de l'entrée du runtime Microsoft ne correspond pas ($name).")
    }
    Copy-Item -LiteralPath "$crt/$name" -Destination "$pg/bin"
}
Set-Content -LiteralPath "$pg/lisans/microsoft-vc143.txt" -Encoding utf8 -Value @(
    'Microsoft Visual C++ Redistributable for Visual Studio 2022'
    'MSVC Redist 14.44.35112, x64 Microsoft.VC143.CRT'
    'https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files?view=msvc-170'
)
foreach ($tool in $tools) {
    $version = & "$pg/bin/$tool.exe" --version
    $expectedVersion = '\(PostgreSQL\) ' + [regex]::Escape($pgVersion) + '(?:\s|$)'
    if ($LASTEXITCODE -ne 0 -or $version -notmatch $expectedVersion) { throw (Paket-Metin "Bundled PostgreSQL tool version mismatch ($tool)." "Paket içindeki PostgreSQL araç sürümü eşleşmedi ($tool)." "La versión de la herramienta PostgreSQL incluida no coincide ($tool)." "Die Version des mitgelieferten PostgreSQL-Werkzeugs stimmt nicht überein ($tool)." "La version de l'outil PostgreSQL inclus ne correspond pas ($tool).") }
    Add-Content -LiteralPath "$run/postgres-araclari.log" -Value $version -Encoding utf8
}

$cliRoot = Join-Path $inputs "tauri-cli-$cliVersion"
$cli = Join-Path $cliRoot 'node_modules/.bin/tauri.cmd'
if (!(Test-Path -LiteralPath $cli)) {
    Invoke-Logged $npm @('install','--prefix',$cliRoot,'--no-package-lock','--no-save','--no-audit','--no-fund',"@tauri-apps/cli@$cliVersion") 'tauri-cli.log'
}
if ((& $cli --version) -ne "tauri-cli $cliVersion" -or $LASTEXITCODE -ne 0) { throw (Paket-Metin 'The Tauri CLI version does not match.' 'Tauri CLI sürümü eşleşmedi.' "La versión de Tauri CLI no coincide." "Die Tauri-CLI-Version stimmt nicht überein." "La version de Tauri CLI ne correspond pas.") }

$templateUrl = "https://raw.githubusercontent.com/tauri-apps/tauri/tauri-cli-v$cliVersion/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi"
$templateHash = 'D00089D3B1A2C4A30D7B6E098079100CB8F25E980F84D4515ACA4597B95E967D'
$originalTemplate = Get-VerifiedFile $templateUrl "nsis-$cliVersion.nsi" $templateHash
$templatePath = Join-Path $run 'installer.nsi'
$template = Get-Content -LiteralPath $originalTemplate -Raw -Encoding utf8
$webViewTemplate = [ordered]@{
    '{{install_webview2_mode}}' = 'offlineInstaller'
    '{{webview2_installer_args}}' = '/silent'
    '{{webview2_installer_path}}' = $webViewInstaller.Replace('/','\').Replace('$','$$')
}
foreach ($token in $webViewTemplate.Keys) {
    if (!$template.Contains($token)) { throw (Paket-Metin "WebView2 field missing from the NSIS template ($token)." "WebView2 alanı NSIS şablonunda bulunamadı ($token)." "Falta el campo de WebView2 en la plantilla NSIS ($token)." "Das WebView2-Feld fehlt in der NSIS-Vorlage ($token)." "Le champ WebView2 est manquant dans le modèle NSIS ($token).") }
    $template = $template.Replace($token, $webViewTemplate[$token])
}
$template = Set-PluriMailNsisTemplate $template
Set-Content -LiteralPath $templatePath -Value $template -Encoding utf8NoBOM -NoNewline

$overlay = Join-Path $run 'tauri.windows-package.json'
$resources = @{}
$resources[$pg.Replace('\','/') + '/'] = 'postgresql/'
foreach ($licenseFile in $licenseFiles) {
    $resources[$licenseFile.Replace('\','/')] = "lisans/$(Split-Path -Leaf $licenseFile)"
}
@{
    bundle = @{
        active = $true
        windows = @{
            webviewInstallMode = @{ type = 'skip' }
            nsis = @{ installMode = 'currentUser'; languages = @('English','Turkish','Spanish','German','French'); displayLanguageSelector = $true; template = $templatePath }
        }
        resources = $resources
    }
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $overlay -Encoding utf8NoBOM

$priorTarget = $env:CARGO_TARGET_DIR
$priorPath = $env:Path
$priorRust = $env:RUSTUP_TOOLCHAIN
$buildLock = [IO.File]::Open((Join-Path $root 'derleme.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
Push-Location -LiteralPath $repo
try {
    $env:CARGO_TARGET_DIR = $target
    $env:Path = "$(Split-Path -Parent $cargo);$priorPath"
    if ($rustPin) { $env:RUSTUP_TOOLCHAIN = $rustPin }
    $metadata = & $cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw (Paket-Metin 'Couldn''t read Cargo package metadata.' 'Cargo paket bilgisi alınamadı.' "No se pudieron leer los metadatos del paquete de Cargo." "Cargo-Paketmetadaten konnten nicht gelesen werden." "Impossible de lire les métadonnées du paquet Cargo.") }
    $version = ($metadata | ConvertFrom-Json).packages | Where-Object name -EQ 'plurimail' | Select-Object -ExpandProperty version
    $commit = git rev-parse HEAD
    if ($LASTEXITCODE -ne 0) { throw (Paket-Metin 'Couldn''t read the source commit.' 'Kaynak commit bilgisi alınamadı.' "No se pudo leer el commit del código." "Der Quell-Commit konnte nicht gelesen werden." "Impossible de lire le commit de la source.") }
    $dirty = [bool](git status --porcelain)
    if ($LASTEXITCODE -ne 0) { throw (Paket-Metin 'Couldn''t read the source working tree status.' 'Kaynak çalışma ağacı okunamadı.' "No se pudo leer el estado del árbol de trabajo del código." "Der Status des Quellarbeitsbaums konnte nicht gelesen werden." "Impossible de lire l'état de l'arborescence de travail de la source.") }
    if (!$Gelistirme -and ($dirty -or $commit -ne $releaseCommit -or "v$version" -ne $Etiket)) {
        throw (Paket-Metin 'Couldn''t verify the Windows release source before building.' 'Windows yayın kaynağı derleme öncesi doğrulanamadı.' "No se pudo verificar el código de la versión de Windows antes de compilar." "Die Windows-Release-Quelle konnte vor dem Erstellen nicht überprüft werden." "Impossible de vérifier la source de version Windows avant la compilation.")
    }

    Push-Location -LiteralPath 'web'
    try {
        Invoke-Logged $npm @('ci') 'npm-ci.log'
        Invoke-Logged $npm @('run','build') 'vite.log'
    } finally { Pop-Location }

    $profile = if ($Gelistirme) { 'debug' } else { 'release' }
    $argsBuild = @('build','--ci','--features','desktop','--target',$triple,'--bundles','nsis','--config',$overlay)
    if ($Gelistirme) { $argsBuild += '--debug' }
    Push-Location -LiteralPath 'crates/plurimail'
    try {
        Invoke-Logged $cli ($argsBuild + @('--','--locked')) 'tauri-derleme.log'
    } finally { Pop-Location }
    $bundleFile = "PluriMail_$($version)_x64-setup.exe"
    $file = if ($Gelistirme) {
        "PluriMail_$($version)_x64-gelistirme-setup.exe"
    } else {
        "PluriMail_$($version)_windows-desktop_x64-setup.exe"
    }
    $installer = Join-Path $run $file
    Copy-Item -LiteralPath "$target/$triple/$profile/bundle/nsis/$bundleFile" -Destination $installer
    $sha = (Get-FileHash -LiteralPath $installer).Hash
    Set-Content -LiteralPath "$installer.sha256" -Value "$($sha.ToLowerInvariant())  $file" -Encoding ascii
    Get-ChildItem -LiteralPath $pg -File -Recurse | Sort-Object FullName | ForEach-Object {
        $relative = $_.FullName.Substring($pg.Length+1).Replace('\','/')
        "$((Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant())  $relative"
    } | Set-Content -LiteralPath "$run/postgresql.sha256" -Encoding utf8
    [ordered]@{
        hedef = $triple
        derleme = $profile
        plurimail = $version
        etiket = $Etiket
        kaynak_commit = $commit
        calisma_agaci_degisik = $dirty
        cargo_lock_sha256 = (Get-FileHash -LiteralPath 'Cargo.lock').Hash
        npm_kilit_sha256 = (Get-FileHash -LiteralPath 'web/package-lock.json').Hash
        node = (& node.exe --version)
        npm = (& $npm --version)
        postgresql_arsivi = $pgArchiveUrl
        postgresql_surumu = $pgVersion
        postgresql_sha256 = $pgArchiveHash
        tauri_cli = $cliVersion
        tauri = '2.12.7'
        nsis_sablon_sha256 = $templateHash
        webview2_sha256 = $webViewHash
        kurucu_sha256 = $sha
    } | ConvertTo-Json | Set-Content -LiteralPath "$run/paket.json" -Encoding utf8
    Get-Item -LiteralPath $installer
} finally {
    $env:CARGO_TARGET_DIR = $priorTarget
    $env:Path = $priorPath
    $env:RUSTUP_TOOLCHAIN = $priorRust
    Pop-Location
    $buildLock.Dispose()
}
