# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors

<#
.SYNOPSIS
  Makes the Windows installer (.msi) from a folder scripts/build-release.sh built.
.DESCRIPTION
  Needs the WiX Toolset, on the PATH or at $env:WIX_EXE, with its three extensions:
    dotnet tool install --tool-path <folder> wix --version 6.0.2
    wix extension add -g WixToolset.UI.wixext/6.0.2 WixToolset.Firewall.wixext/6.0.2 WixToolset.Util.wixext/6.0.2
.EXAMPLE
  packaging\windows\build-msi.ps1 -Version 0.6.0-alpha -PackageDir dist\wittymediaserver-0.6.0-alpha-windows-amd64 -Arch amd64 -OutDir dist
#>
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$PackageDir,
  [ValidateSet("amd64", "arm64")][string]$Arch = "amd64",
  [string]$OutDir = "dist"
)
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
$root = Resolve-Path (Join-Path $here "..\..")
$wix = if ($env:WIX_EXE) { $env:WIX_EXE } elseif (Get-Command wix -ErrorAction SilentlyContinue) { "wix" } else { throw "The WiX Toolset is not installed: see the top of this script." }
$PackageDir = (Resolve-Path $PackageDir).Path
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

# Windows Installer versions are three numbers, at most 255.255.65535; what's after them is for people to read. A build
# named by its date doesn't fit, so its year loses the century and its day and number share the last one:
#   2026.12.22-testing.1 is 26.12.22001, and 2026.12.22-nightly.1 is 126.12.22001.
# So every kind of build has first numbers of its own, and the installer refuses an older one of its own kind only: the
# numbers of two kinds don't say which is later. $kindEnd is where the next kind starts.
$kindEnd = "20.0.0"
if ($Version -match '^(\d{4})\.(\d+)\.(\d+)-(testing|nightly)\.(\d+)$') {
  $year = [int]$Matches[1] - 2000; $month = [int]$Matches[2]; $day = [int]$Matches[3]; $build = [int]$Matches[5]
  if ($year -lt 20 -or $year -gt 99 -or $build -gt 999) { throw "$Version has no Windows Installer version." }
  if ($Matches[4] -eq "nightly") { $year += 100; $kindEnd = "255.255.65535" } else { $kindEnd = "120.0.0" }
  $numeric = "$year.$month.$($day * 1000 + $build)"
} else {
  $numeric = ($Version -replace '^(\d+\.\d+\.\d+).*$', '$1')
  if ($numeric -notmatch '^\d+\.\d+\.\d+$') { $numeric = "0.0.0" }
  if ([int]($numeric -split '\.')[0] -ge 20) { throw "$Version is where the versions of testing builds start: see above." }
}

$work = Join-Path ([IO.Path]::GetTempPath()) ("wms-msi-" + [Guid]::NewGuid())
$pkg = Join-Path $work "package"
$res = Join-Path $work "resources"
New-Item -ItemType Directory -Force $pkg, $res | Out-Null
try {
  Copy-Item -Recurse -Force (Join-Path $PackageDir "*") $pkg
  # The app and the uninstaller are built under their program names, and ship under the names people look for.
  $names = @{ "wittymediaserver-tray.exe" = "WittyMediaServer.exe"; "wittymediaserver-uninstall.exe" = "Uninstall WittyMediaServer.exe" }
  foreach ($built in $names.Keys) {
    foreach ($from in @((Join-Path $pkg $built), (Join-Path $pkg "bin\$built"))) {
      if (Test-Path $from) { Move-Item -Force $from (Join-Path $pkg $names[$built]) }
    }
  }
  # So the server knows who installed it.
  [IO.File]::WriteAllText((Join-Path $pkg "package-info.json"), '{"product":"WittyMediaServer","kind":"msi"}' + "`n")

  Push-Location $root
  try {
    $env:GOOS = $null; $env:GOARCH = $null
    $brand = Join-Path $work "brand"
    cargo run --locked --release -q -p witty-icons -- --target server-package -o $brand
    if ($LASTEXITCODE -ne 0) { throw "making the installer's pictures failed" }
    foreach ($f in "icon.ico", "banner.bmp", "welcome.bmp") { Copy-Item -Force (Join-Path $brand $f) $res }
  } finally { Pop-Location }

  $hasModules = if (Test-Path (Join-Path $pkg "modules")) { "1" } else { "0" }
  $wixArch = if ($Arch -eq "arm64") { "arm64" } else { "x64" }
  $out = Join-Path $OutDir "wittymediaserver-$Version-windows-$Arch.msi"
  & $wix build `
    (Join-Path $here "WittyMediaServer.wxs") (Join-Path $here "WittyUI.wxs") `
    -arch $wixArch `
    -d "Version=$numeric" -d "KindEnd=$kindEnd" -d "DisplayVersion=$Version" -d "HasModules=$hasModules" `
    -bindpath "pkg=$pkg" -bindpath "res=$res" `
    -ext WixToolset.UI.wixext -ext WixToolset.Firewall.wixext -ext WixToolset.Util.wixext `
    -o $out
  if ($LASTEXITCODE -ne 0) { throw "wix build failed" }
  Remove-Item -Force -ErrorAction SilentlyContinue ($out -replace '\.msi$', '.wixpdb')
  Write-Host "   -> $out"
} finally {
  Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $work
}
