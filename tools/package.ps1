# Empaquette la version Rust d'Aeria : exécutable de release, ZIP portable, installateur Inno Setup, SHA256SUMS.
# Ne publie rien : les fichiers sont rangés dans dist\.
#
#   powershell -ExecutionPolicy Bypass -File tools\package.ps1 -Version 1.5.0
#
# Il faut MSYS2 MINGW64 (gcc, cmake, ninja, windres) pour la voix et l'icône, et Inno Setup 6 pour l'installateur
# (sans lui, seul le ZIP est produit). Les noms de fichiers sont ceux qu'attend l'updater (src/updater.rs) :
# Aeria-v<version>-windows-x64-setup.exe et SHA256SUMS.
param(
    # 1.2.3, ou 1.2.3-dev1 pour un tag de test (pre-release : l'updater ne le propose jamais)
    [Parameter(Mandatory = $true)][ValidatePattern('^\d{1,5}\.\d{1,5}\.\d{1,5}(-[0-9A-Za-z.]{1,20})?$')][string]$Version,
    [string]$Msys = 'C:\msys64\mingw64\bin'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$stage = Join-Path $root 'stage'
$dist = Join-Path $root 'dist'
$target = Join-Path $root 'target\package'

if (Test-Path $Msys) { $env:PATH = "$Msys;$env:PATH" }
$env:AERIA_VERSION = $Version
$env:CARGO_TARGET_DIR = $target
Push-Location $root
try {
    cargo build --release --target x86_64-pc-windows-gnu
    if ($LASTEXITCODE -ne 0) { throw "cargo build a échoué ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

Remove-Item -Recurse -Force $stage, $dist -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage, $dist | Out-Null
Copy-Item (Join-Path $target 'x86_64-pc-windows-gnu\release\aeria.exe') (Join-Path $stage 'Aeria.exe')

# ZIP portable (pas de mise à jour automatique : il n'y a pas d'unins000.exe à côté).
$zip = Join-Path $dist "Aeria-v$Version-windows-x64.zip"
Compress-Archive -Path (Join-Path $stage 'Aeria.exe') -DestinationPath $zip

# Installateur
$iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iscc) {
    & $iscc "/DAppVersion=$Version" "/DStageDir=$stage" "/DOutDir=$dist" (Join-Path $root 'installer\windows\aeria.iss')
    if ($LASTEXITCODE -ne 0) { throw "ISCC a échoué ($LASTEXITCODE)" }
} else {
    Write-Warning 'Inno Setup 6 introuvable : pas d''installateur, seulement le ZIP.'
}

# Empreintes, au format de sha256sum (lues par l'updater)
$lines = Get-ChildItem $dist -File | Where-Object Name -like 'Aeria-*' | Sort-Object Name | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
}
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS'), (($lines -join "`n") + "`n"))
Get-ChildItem $dist | Format-Table Name, Length
