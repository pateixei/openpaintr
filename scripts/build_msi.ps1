<#
Builds the Windows installer for this machine's architecture.

    pwsh scripts/build_msi.ps1 [-BuildNumber 42] [-Output target\installer]

Needs the Rust toolchain with the wasm32-wasip2 target (`rustup target add
wasm32-wasip2`, for the built-in effects) and the WiX Toolset 5 (`dotnet tool install
--global wix --version 5.0.2`).

Version policy. This header is the one place that states it; the product version is
computed here and nowhere else.

  ProductVersion is three fields, MAJOR.MINOR.BUILD. Windows Installer compares only
  the first three fields of the version it stores, so a fourth field would be ignored:
  `0.5.0.41` and `0.5.0.42` are the same version to it, `MajorUpgrade` does not replace
  the earlier install, and the program ends up registered twice.

  MAJOR and MINOR are the workspace version of the root `Cargo.toml`, so `0.5.0-alpha`
  gives 0 and 5; each must be within 0-255. BUILD is the GitHub Actions `run_number` of
  `.github/workflows/windows-installer.yml` for CI builds, passed as `-BuildNumber`, and
  0 for local builds; it must be within 0-65535. The script throws when a field is
  outside its range: 65535 runs of one workflow last years even at dozens of builds a
  day, and a run number past it stops the build rather than wrapping.

  The Cargo patch number and the prerelease suffix (`-alpha`) are not in the product
  version. They appear in the file name, `OpenPaintR-<full cargo version>-<label>-<arch>.msi`,
  for example `OpenPaintR-0.5.0-alpha-build42-x64.msi`, with the label `build<number>`
  for a CI build and `local` for a local build.

  Why this shape: run numbers only increase, so within one MAJOR.MINOR every CI build
  ranks above the previous one; a final build (a tag such as `v0.5.0`) is built after the
  prereleases of 0.5.0 and so ranks higher; a patch release 0.5.1 is built after 0.5.0
  and so ranks higher; a new minor or major outranks every build of the previous one.
  Putting the patch in the third field (`PATCH*1000 + run`) would overflow or wrap at
  65535 within a few hundred builds, and keeping the run number as a fourth field is
  what Windows Installer ignores. The accepted cost: within one minor version the order
  is build order, so a CI build of an older commit made later ranks higher. CI builds
  are test builds, and the newest one is the one to test.

  `AllowSameVersionUpgrades` stays off: it would let an older build of the same version
  replace a newer one. So a local package (BUILD 0) ranks below every CI build of the
  same MAJOR.MINOR: installing a local package over a CI build is refused with the
  downgrade message, and the CI build must be uninstalled first; installing a CI build
  over a local one upgrades it. Two local packages have the same version and are not
  upgrades of each other: uninstall the earlier one first, or pass `-BuildNumber` with a
  higher number to test upgrades locally.

  Caveats. `run_number` belongs to the workflow file: renaming or recreating
  `.github/workflows/windows-installer.yml` restarts it at 1, which would rank the new
  builds below the old ones. Do not rename that file; if it ever must be renamed, add a
  fixed offset in the workflow and say so in this header. A re-run of the same workflow
  run keeps its `run_number`, so its packages carry the same ProductVersion: install
  only one package per run.
#>
param(
    [int]$BuildNumber = 0,
    [string]$Output = "target\installer"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

$line = Select-String -Path "$root\Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
$cargoVersion = $line.Matches[0].Groups[1].Value
$cargoFields = [regex]::Match($cargoVersion, '^(\d+)\.(\d+)\.(\d+)(-[0-9A-Za-z.-]+)?$')
if (-not $cargoFields.Success) {
    throw "the workspace version in Cargo.toml is not MAJOR.MINOR.PATCH with an optional prerelease suffix: '$cargoVersion'"
}
$major = [int]$cargoFields.Groups[1].Value
$minor = [int]$cargoFields.Groups[2].Value
if ($major -gt 255) { throw "the major version $major is above the ProductVersion limit of 255" }
if ($minor -gt 255) { throw "the minor version $minor is above the ProductVersion limit of 255" }
if ($BuildNumber -lt 0 -or $BuildNumber -gt 65535) {
    throw "the build number $BuildNumber is outside the ProductVersion limit of 0-65535"
}

$productVersion = "$major.$minor.$BuildNumber"
$label = if ($BuildNumber -gt 0) { "build$BuildNumber" } else { "local" }

$arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq "Arm64") { "arm64" } else { "x64" }

cargo build --release --locked -p openpaintr
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

New-Item -ItemType Directory -Force -Path $Output | Out-Null
$msi = Join-Path $Output "OpenPaintR-$cargoVersion-$label-$arch.msi"
wix build -arch $arch `
    -d Version=$productVersion -d BinDir="$root\target\release" -d Root=$root `
    -o $msi "$root\packaging\windows\openpaintr.wxs"
if ($LASTEXITCODE -ne 0) { throw "wix build failed" }
Write-Host "Built $msi (ProductVersion $productVersion)"
