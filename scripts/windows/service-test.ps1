# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors

# Runs the server as a real Windows service, under a test name, and takes it away again (SYS-296). Needs an
# administrator's PowerShell, and a build: `cargo build -p wms-server`. It registers WittyMediaServer.SvcTest, with
# its own data folder under the build folder and port 19797, and checks: refused outside the service manager; starts,
# answers and stops cleanly; a failed start hands its code to Windows and the recovery rule starts it again; a command
# line it can't use ends it with 2; the log says who started it and why it stopped.
param([string]$Build = $(if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PSScriptRoot\..\..\target" }))
$name = 'WittyMediaServer.SvcTest'
$root = Join-Path $Build 'svctest'
$exe = "$root\bin\wittymediaserver.exe"
$data = "$root\data"
$port = 19797

function Show-State { $q = sc.exe query $name; ($q | Select-String 'STATE|WIN32_EXIT_CODE|SERVICE_EXIT_CODE') -replace '\s+', ' ' }
function Wait-State($want, $seconds = 30) {
    for ($i = 0; $i -lt $seconds * 4; $i++) {
        if ((sc.exe query $name | Select-String 'STATE') -match $want) { return $true }
        Start-Sleep -Milliseconds 250
    }
    return $false
}
function Remove-Test {
    if (Get-Service $name -ErrorAction SilentlyContinue) {
        sc.exe stop $name | Out-Null; Wait-State 'STOPPED' 15 | Out-Null; sc.exe delete $name | Out-Null
    }
}

Remove-Test
if (Test-Path $root) { takeown /f $root /r /d y | Out-Null; icacls $root /grant "*S-1-5-32-544:(OI)(CI)F" /t /q | Out-Null; Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Force "$root\bin" | Out-Null
Copy-Item (Join-Path $Build 'debug\wittymediaserver.exe') $exe

"== 1. Outside the service manager"
cmd /c "`"$exe`" --windows-service 2>&1" | ForEach-Object { "  $_" }
"  exit code: $LASTEXITCODE"

"== 2. Start, answer, stop"
sc.exe create $name binPath= "`"$exe`" --windows-service --data `"$data`" --listen 127.0.0.1:$port" start= demand | Out-Null
sc.exe start $name | Out-Null
"  running: $(Wait-State 'RUNNING')"
$answered = $false
for ($i = 0; $i -lt 60 -and -not $answered; $i++) {
    try { $r = Invoke-WebRequest "http://127.0.0.1:$port/" -UseBasicParsing -TimeoutSec 2; $answered = $true; "  HTTP $($r.StatusCode)" }
    catch { if ($_.Exception.Response) { $answered = $true; "  HTTP $([int]$_.Exception.Response.StatusCode)" } else { Start-Sleep -Milliseconds 500 } }
}
"  answered: $answered"
sc.exe stop $name | Out-Null
"  stopped: $(Wait-State 'STOPPED')"
Show-State | ForEach-Object { "  $_" }

"== 3. A start that fails, and the recovery rule"
$busy = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $port); $busy.Start()
sc.exe failure $name reset= 60 actions= restart/1000 | Out-Null
sc.exe failureflag $name 1 | Out-Null
sc.exe start $name | Out-Null
"  stopped by itself: $(Wait-State 'STOPPED')"
Show-State | ForEach-Object { "  $_" }
$busy.Stop()
"  started again by the recovery rule: $(Wait-State 'RUNNING' 20)"
sc.exe stop $name | Out-Null
"  stopped: $(Wait-State 'STOPPED')"
Show-State | ForEach-Object { "  $_" }

"== 3b. A command line it can't use"
sc.exe config $name binPath= "`"$exe`" --windows-service --no-such-flag" | Out-Null
sc.exe failure $name reset= 0 actions= "" | Out-Null
sc.exe start $name | Out-Null
"  stopped by itself: $(Wait-State 'STOPPED')"
Show-State | ForEach-Object { "  $_" }

"== 4. The log"
$logs = Get-ChildItem -Recurse $data -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'log' }
foreach ($l in $logs) { Get-Content $l.FullName | Select-String 'started|stops|stopped|is up|answer' | Select-Object -Last 12 | ForEach-Object { "  $($_.Line)" } }
if (-not $logs) { "  (no log file; files: $((Get-ChildItem -Recurse $data -ErrorAction SilentlyContinue).FullName -join ', '))" }

"== 5. Taken away"
Remove-Test
"  service left: $([bool](Get-Service $name -ErrorAction SilentlyContinue))"
