#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Exe,
    [Parameter(Mandatory)][string] $Version,
    [Parameter(Mandatory)][string] $OutDir,
    [string] $TestInstallDir,
    [ValidateSet('bls-ops-windows-work', 'airlock-windows')][string] $Product = 'bls-ops-windows-work'
)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw 'A stable Airlock for Windows version is required.' }
$compiler = @(
    (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
    "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
    "$env:ProgramFiles\NSIS\makensis.exe"
    "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
) | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
if (!$compiler) { throw 'Install NSIS 3 to build the Airlock for Windows installer.' }
$exePath = (Resolve-Path -LiteralPath $Exe).Path
$out = (Resolve-Path -LiteralPath $OutDir).Path
$icon = (Resolve-Path -LiteralPath "$PSScriptRoot/../crates/app/assets/icon.ico").Path
$name = "$Product-$Version-x86_64-setup.exe"
$defines = @("/DINPUT=$exePath", "/DVERSION=$Version", "/DICON=$icon")
if ($TestInstallDir) {
    $name = "test-$name"
    $defines += "/DTEST_INSTALL_DIR=$TestInstallDir"
    $defines += '/DTEST_WAIT=40'
}
$file = Join-Path $out $name
& $compiler /INPUTCHARSET UTF8 /V2 @defines "/DOUTPUT=$file" "$PSScriptRoot/windows-work.nsi"
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $file)) { throw 'NSIS compilation failed.' }
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$file.sha256", "$hash  $name`n", [Text.Encoding]::ASCII)
Write-Host "Created $name ($hash)"
