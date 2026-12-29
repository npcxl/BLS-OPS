#Requires -Version 7.0
[CmdletBinding()]
param(
    [ValidateRange(1,64)][int] $Jobs = 4,
    [string] $ReleaseTag = '',
    [switch] $RequireClean
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Windows x64 and the MSVC Rust toolchain are required.' }

Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $metadata = cargo metadata --locked --format-version 1 --no-deps
    if ($LASTEXITCODE -ne 0) { throw 'Cannot resolve locked native workspace.' }
    $workspace = $metadata | ConvertFrom-Json
    $version = ($workspace.packages | Where-Object name -eq 'rust-ops-app').version
    if ($ReleaseTag -and $ReleaseTag -cnotin @("win-work-v$version", "airlock-win-v$version")) {
        throw "Expected win-work-v$version or airlock-win-v$version, got $ReleaseTag."
    }
    $revision = git rev-parse --short=12 HEAD
    if ($LASTEXITCODE -ne 0) { throw 'Cannot identify the source revision.' }
    $changes = git status --porcelain --untracked-files=normal
    if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect working tree.' }
    if ($changes) {
        if ($RequireClean -or $ReleaseTag) { throw 'CI packaging requires a clean checkout.' }
        $revision += '-local'
    }

    cargo build --locked --release -p rust-ops-app --bin bls-ops-windows -j $Jobs
    if ($LASTEXITCODE -ne 0) { throw 'Native release build failed.' }
    $exe = Join-Path $workspace.target_directory 'release/bls-ops-windows.exe'
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
    if ($info.FileDescription -cne 'Airlock' -or $info.ProductName -cne 'Airlock' -or
        $info.ProductVersion -cne $version -or $info.FileVersion -cne $version) {
        throw "Missing or mismatched Windows application name or version. Expected Airlock $version."
    }
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($exe))
    try {
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw 'Expected an x64 Windows executable.'
        }
    } finally { $reader.Dispose() }

    $out = Join-Path $PWD 'target/windows-work'
    [void][IO.Directory]::CreateDirectory($out)
    $name = "Airlock-Windows-$version-x64-$revision.zip"
    $zip = Join-Path $out $name
    # Never copy a runtime data directory or credentials.
    $files = @($exe, "$PWD/crates/app/WINDOWS_NOTES.md", "$PWD/LICENSE", "$PWD/src/assets/ai-logos/LICENSE.txt")
    $stream = [IO.File]::Create($zip)
    try {
        $archive = [IO.Compression.ZipArchive]::new($stream, 'Create')
        try {
            foreach ($file in $files) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                    $archive, $file, [IO.Path]::GetFileName($file), 'Optimal')
            }
        } finally { $archive.Dispose() }
    } finally { $stream.Dispose() }

    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        foreach ($file in $files) {
            $source = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
            $entryStream = $archive.GetEntry([IO.Path]::GetFileName($file)).Open()
            try {
                if ((Get-FileHash -InputStream $entryStream -Algorithm SHA256).Hash -ne $source) {
                    throw "Archive verification failed for $file."
                }
            } finally { $entryStream.Dispose() }
        }
    } finally { $archive.Dispose() }
    $digest = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$zip.sha256", "$digest  $name`n", [Text.Encoding]::ASCII)
    Write-Host "Verified $zip (SHA256 $digest)"
} finally { Pop-Location }
