[CmdletBinding()]
param(
    [string]$PostgresArsivi,
    [switch]$Gelistirme
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if (![Environment]::Is64BitProcess -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw 'Windows paketi x64 PowerShell ortamında hazırlanır.'
}

$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$root = Join-Path $repo 'tmp/deneme/masaustu/windows-paket'
$run = Join-Path $root (Get-Date -Format 'yyyyMMdd-HHmmss-fff')
$inputs = Join-Path $root 'girdiler'
$pg = Join-Path $run 'postgresql'
$target = Join-Path $root 'target'
$pgVersion = '17.12'
$pgArchiveName = "postgresql-$pgVersion-2-windows-x64-binaries.zip"
$pgArchiveHash = '520C8C6F19ABB3B31FA83EC5E486E2F769EEDD7593D94E60A7CDA8A5BFB4DF91'
$pgArchiveUrl = "https://get.enterprisedb.com/postgresql/$pgArchiveName"
$cliVersion = '2.12.6'
$crtVersion = '14.44.35112'
$triple = 'x86_64-pc-windows-msvc'
$cargoCommand = Get-Command cargo.exe -ErrorAction SilentlyContinue
$cargo = if ($cargoCommand) { $cargoCommand.Source } else { Join-Path $env:USERPROFILE '.cargo/bin/cargo.exe' }
$npm = (Get-Command npm.cmd).Source

function Invoke-Logged {
    param([string]$Program, [string[]]$Arguments, [string]$Log)
    & $Program @Arguments *> (Join-Path $run $Log)
    if ($LASTEXITCODE -ne 0) {
        Get-Content -LiteralPath (Join-Path $run $Log) -Tail 25
        throw "Paket adımı başarısız oldu. Günlük $Log"
    }
}

function Get-VerifiedFile {
    param([string]$Url, [string]$Name, [string]$Sha256, [int]$Timeout = 60)
    $path = Join-Path $inputs $Name
    if (!(Test-Path -LiteralPath $path)) {
        $partial = Join-Path $run "$Name.partial"
        Invoke-Logged 'curl.exe' @('--fail','--silent','--show-error','--location','--max-time',"$Timeout",'--output',$partial,$Url) "$Name.log"
        if ((Get-FileHash -LiteralPath $partial).Hash -ne $Sha256) { throw "Girdinin SHA-256 değeri eşleşmedi ($Name)." }
        Move-Item -LiteralPath $partial -Destination $path
    }
    if ((Get-FileHash -LiteralPath $path).Hash -ne $Sha256) { throw "Girdinin SHA-256 değeri eşleşmedi ($Name)." }
    return $path
}

New-Item -ItemType Directory -Path $run,$inputs -Force | Out-Null
if ($PostgresArsivi) {
    $archive = (Resolve-Path -LiteralPath $PostgresArsivi).Path
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $pgArchiveHash) { throw 'PostgreSQL arşivinin SHA-256 değeri eşleşmedi.' }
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
if ($LASTEXITCODE -ne 0 -or !$visualStudio) { throw 'Visual Studio x64 derleme araçları bulunamadı.' }
$crt = Join-Path $visualStudio "VC/Redist/MSVC/$crtVersion/x64/Microsoft.VC143.CRT"
$crtHashes = [ordered]@{
    'msvcp140.dll' = '0F885B509A685D2BBFA652FED26B5FB31D88FBDAB0A978C641D1C7B8AA460AA9'
    'vcruntime140.dll' = 'D5E4D9A3E835FA679450145D6A7D94E36573A509317111904D9B3712C30D9066'
    'vcruntime140_1.dll' = '1F2D41C4AA5DB0BC33EBF7B66D72943A817D7CE6CBE880502A9403823633093F'
}
foreach ($name in $crtHashes.Keys) {
    if ((Get-FileHash -LiteralPath "$crt/$name").Hash -ne $crtHashes[$name]) {
        throw "Microsoft çalışma zamanı girdisinin SHA-256 değeri eşleşmedi ($name)."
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
    if ($LASTEXITCODE -ne 0 -or $version -notmatch $expectedVersion) { throw "Paket içindeki PostgreSQL araç sürümü eşleşmedi ($tool)." }
    Add-Content -LiteralPath "$run/postgres-araclari.log" -Value $version -Encoding utf8
}

$cliRoot = Join-Path $inputs "tauri-cli-$cliVersion"
$cli = Join-Path $cliRoot 'node_modules/.bin/tauri.cmd'
if (!(Test-Path -LiteralPath $cli)) {
    Invoke-Logged $npm @('install','--prefix',$cliRoot,'--no-package-lock','--no-save','--no-audit','--no-fund',"@tauri-apps/cli@$cliVersion") 'tauri-cli.log'
}
if ((& $cli --version) -ne "tauri-cli $cliVersion" -or $LASTEXITCODE -ne 0) { throw 'Tauri CLI sürümü eşleşmedi.' }

$templateUrl = "https://raw.githubusercontent.com/tauri-apps/tauri/tauri-cli-v$cliVersion/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi"
$templateHash = 'D00089D3B1A2C4A30D7B6E098079100CB8F25E980F84D4515ACA4597B95E967D'
$originalTemplate = Get-VerifiedFile $templateUrl "nsis-$cliVersion.nsi" $templateHash
$templatePath = Join-Path $run 'installer.nsi'
$template = Get-Content -LiteralPath $originalTemplate -Raw -Encoding utf8
# NSIS expands the product name after the package directory is chosen.
$product = '$' + '{PRODUCTNAME}'
$originalPath = 'StrCpy $INSTDIR "$LOCALAPPDATA\' + $product + '"'
$programPath = 'StrCpy $INSTDIR "$LOCALAPPDATA\Programs\' + $product + '"'
if (!$template.Contains($originalPath)) { throw 'Varsayılan kurulum dizini şablonda bulunamadı.' }
$install = [regex]::new('(?m)^Section Install(?=\r?$)')
if ($install.Matches($template).Count -ne 1) { throw 'NSIS kurulum bölümü şablonda bulunamadı.' }
$separateProfile = @'
Section Install
  System::Call 'kernel32::GetFullPathNameW(w "$LOCALAPPDATA\PluriMail", i ${NSIS_MAX_STRLEN}, w .R0, p 0) i.R2'
  System::Call 'kernel32::GetFullPathNameW(w "$INSTDIR", i ${NSIS_MAX_STRLEN}, w .R1, p 0) i.R3'
  ${If} $LOCALAPPDATA == ""
  ${OrIf} $R2 = 0
  ${OrIf} $R2 >= ${NSIS_MAX_STRLEN}
  ${OrIf} $R3 = 0
  ${OrIf} $R3 >= ${NSIS_MAX_STRLEN}
    SetErrorLevel 1
    MessageBox MB_OK|MB_ICONSTOP "Kurulum dizini doğrulanamadı." /SD IDOK
    Abort
  ${EndIf}
  StrLen $R2 "$R0\"
  StrCpy $R3 "$R1\" $R2
  ${If} $R3 == "$R0\"
    SetErrorLevel 1
    MessageBox MB_OK|MB_ICONSTOP "Kurulum dizini PluriMail posta profilinin dışında olmalı." /SD IDOK
    Abort
  ${EndIf}
'@
$template = $install.Replace($template.Replace($originalPath,$programPath), [Text.RegularExpressions.MatchEvaluator]{ $separateProfile })
$uninstall = [regex]::new('(?m)^  !ifmacrodef NSIS_HOOK_POSTUNINSTALL(?=\r?$)')
if ($uninstall.Matches($template).Count -ne 1) { throw 'NSIS kaldırma bölümü şablonda bulunamadı.' }
$removeAutostart = @'
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${BUNDLEID}"
  ${EndIf}
  !ifmacrodef NSIS_HOOK_POSTUNINSTALL
'@
$template = $uninstall.Replace($template, [Text.RegularExpressions.MatchEvaluator]{ $removeAutostart })
Set-Content -LiteralPath $templatePath -Value $template -Encoding utf8NoBOM -NoNewline

$overlay = Join-Path $run 'tauri.windows-paket.json'
$resources = @{}
$resources[$pg.Replace('\','/') + '/'] = 'postgresql/'
foreach ($licenseName in @('LICENSE','NOTICE.md','TRADEMARKS.md')) {
    $licensePath = Join-Path $repo $licenseName
    $resources[$licensePath.Replace('\','/')] = "lisans/$licenseName"
}
@{
    bundle = @{
        active = $true
        windows = @{
            webviewInstallMode = @{ type = 'offlineInstaller'; silent = $true }
            nsis = @{ installMode = 'currentUser'; languages = @('Turkish'); template = $templatePath }
        }
        resources = $resources
    }
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $overlay -Encoding utf8NoBOM

$priorTarget = $env:CARGO_TARGET_DIR
$priorPath = $env:Path
Push-Location -LiteralPath $repo
try {
    $env:CARGO_TARGET_DIR = $target
    $env:Path = "$(Split-Path -Parent $cargo);$priorPath"
    $metadata = & $cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cargo paket bilgisi alınamadı.' }
    $version = ($metadata | ConvertFrom-Json).packages | Where-Object name -EQ 'plurimail' | Select-Object -ExpandProperty version
    $commit = git rev-parse HEAD
    if ($LASTEXITCODE -ne 0) { throw 'Kaynak commit bilgisi alınamadı.' }
    $dirty = [bool](git status --porcelain)
    if ($LASTEXITCODE -ne 0) { throw 'Kaynak çalışma ağacı okunamadı.' }

    Push-Location -LiteralPath 'web'
    try {
        if (!(Test-Path -LiteralPath 'node_modules/.bin/vite.cmd')) {
            Invoke-Logged $npm @('ci') 'npm-ci.log'
        }
        Invoke-Logged $npm @('run','build') 'vite.log'
    } finally { Pop-Location }

    $profile = if ($Gelistirme) { 'debug' } else { 'release' }
    $argsBuild = @('build','--ci','--features','masaustu','--target',$triple,'--bundles','nsis','--config',$overlay)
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
        kaynak_commit = $commit
        calisma_agaci_degisik = $dirty
        cargo_lock_sha256 = (Get-FileHash -LiteralPath 'Cargo.lock').Hash
        postgresql_arsivi = $pgArchiveUrl
        postgresql_surumu = $pgVersion
        postgresql_sha256 = $pgArchiveHash
        tauri_cli = $cliVersion
        tauri = '2.12.7'
        nsis_sablon_sha256 = $templateHash
        kurucu_sha256 = $sha
    } | ConvertTo-Json | Set-Content -LiteralPath "$run/paket.json" -Encoding utf8
    Get-Item -LiteralPath $installer
} finally {
    $env:CARGO_TARGET_DIR = $priorTarget
    $env:Path = $priorPath
    Pop-Location
}
