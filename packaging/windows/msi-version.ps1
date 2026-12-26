# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors

<#
.SYNOPSIS
  Says which Windows Installer version a version gets, and where the versions of its kind of build end.
.DESCRIPTION
  Windows Installer versions are three numbers, at most 255.255.65535; what's after them is for people to read. A build
  named by its date doesn't fit, so its year loses the century and its day and number share the last one:

    2026.12.31-testing.1   26.12.31001     year - 2000 . month . day * 1000 + the day's number
    2026.12.31-nightly.1   126.12.31001    the same, with 100 more
    0.10.0-alpha           0.10.0

  It always rises with the date and the number, up to 999 builds a day and the year 2099. Every kind of build has first
  numbers of its own (numbered below 20, testing 20 to 119, nightly from 120), and the installer refuses an older one of
  its own kind only: the numbers of two kinds don't say which is later. KindEnd is where the next kind starts.
.EXAMPLE
  (packaging\windows\msi-version.ps1 -Version 2026.12.31-testing.1).Version
#>
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = "Stop"

$kindEnd = "20.0.0"
if ($Version -match '^(\d{4})\.(\d+)\.(\d+)-(testing|nightly)\.(\d+)$') {
  $year = [int]$Matches[1] - 2000; $month = [int]$Matches[2]; $day = [int]$Matches[3]; $build = [int]$Matches[5]
  if ($year -lt 20 -or $year -gt 99 -or $month -lt 1 -or $month -gt 12 -or $day -lt 1 -or $day -gt 31 -or $build -lt 1 -or $build -gt 999) {
    throw "$Version has no Windows Installer version."
  }
  if ($Matches[4] -eq "nightly") { $year += 100; $kindEnd = "255.255.65535" } else { $kindEnd = "120.0.0" }
  $numeric = "$year.$month.$($day * 1000 + $build)"
} else {
  $numeric = ($Version -replace '^(\d+\.\d+\.\d+).*$', '$1')
  if ($numeric -notmatch '^\d+\.\d+\.\d+$') { $numeric = "0.0.0" }
  if ([int]($numeric -split '\.')[0] -ge 20) { throw "$Version is where the versions of testing builds start: see above." }
}
[pscustomobject]@{ Version = $numeric; KindEnd = $kindEnd }
