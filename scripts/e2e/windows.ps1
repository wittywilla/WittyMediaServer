# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
#
# The end-to-end run on Windows, for manual runs on the owner's PC (scripts/e2e/README.md). Run from the
# repository's root. Everything goes under -Out (default ..\e2e-windows), on the same drive as the checkout.
param(
    [string]$Out = "..\e2e-windows",
    [switch]$NoModules,
    [switch]$NoWeb
)
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path

Push-Location web
npm ci --ignore-scripts --no-audit --no-fund
if ($LASTEXITCODE) { throw "npm ci failed" }
npm run build:app
if ($LASTEXITCODE) { throw "the web app didn't build" }
Pop-Location

cargo build --locked -p wms-server
if ($LASTEXITCODE) { throw "the server didn't build" }

$e2eArgs = @("scripts\e2e\e2e.py", "--server", "target\debug\wittymediaserver.exe", "--report", "$Out\report",
             "--work", "$Out\work", "--media", "$Out\media")
if (-not $NoModules) {
    python scripts\e2e\build-modules.py --out "$Out\packages"
    if ($LASTEXITCODE) { throw "build-modules.py stopped" }
    $e2eArgs += @("--packages", "$Out\packages")
}
if ($NoWeb) {
    $e2eArgs += "--no-web"
} else {
    Push-Location scripts\e2e\web
    npm ci --no-audit --no-fund
    npx playwright install chromium
    Pop-Location
}
python @e2eArgs
exit $LASTEXITCODE
