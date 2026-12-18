<#
Builds the Windows installer for this machine's architecture.

    pwsh scripts/build_msi.ps1 [-Version 0.5.0.1] [-Output target\installer]

Needs the Rust toolchain with the wasm32-wasip2 target (`rustup target add
wasm32-wasip2`, for the built-in effects) and the WiX Toolset 5 (`dotnet tool install --global
wix --version 5.0.2`). The version defaults to the workspace's, without any
suffix such as -alpha, followed by `.0`.
#>
param(
    [string]$Version,
    [string]$Output = "target\installer"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

if (-not $Version) {
    $line = Select-String -Path "$root\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    $Version = ($line.Matches[0].Groups[1].Value -replace '-.*$', '') + ".0"
}

$arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq "Arm64") { "arm64" } else { "x64" }

cargo build --release --locked -p openpaintr
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

New-Item -ItemType Directory -Force -Path $Output | Out-Null
$msi = Join-Path $Output "OpenPaintR-$Version-$arch.msi"
wix build -arch $arch `
    -d Version=$Version -d BinDir="$root\target\release" -d Root=$root `
    -o $msi "$root\packaging\windows\openpaintr.wxs"
if ($LASTEXITCODE -ne 0) { throw "wix build failed" }
Write-Host "Built $msi"
