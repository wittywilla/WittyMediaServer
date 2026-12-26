#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Prints the version a .deb or .rpm gets, so that apt and dnf put them in the right order.
#
#   packaging/linux/package-version.sh <version>
#
#   0.10.0-alpha           0.10.0~alpha             both systems read ~ as "before": this comes before 0.10.0
#   2026.12.31-testing.1   2026.12.31.1~testing
#   2026.12.31-nightly.1   2026.12.31.1+nightly     and + as "after": the same code, once it was tested
#
# The date and the day's number come first, so a later build is newer whichever of the two it is, and every one of them
# is newer than the 0.8 and 0.9 releases.
set -eu
printf '%s\n' "${1:?version}" | sed -E \
  -e 's/^([0-9]{4}\.[0-9]+\.[0-9]+)-testing\.([0-9]+)$/\1.\2~testing/; t' \
  -e 's/^([0-9]{4}\.[0-9]+\.[0-9]+)-nightly\.([0-9]+)$/\1.\2+nightly/; t' \
  -e 's/-/~/'
