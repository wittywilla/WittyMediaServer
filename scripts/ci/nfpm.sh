#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Puts nfpm, which makes the .deb and .rpm (packaging/linux/build-packages.sh), in a folder: the published program
# for Linux x86_64, at a pinned version and checked against its SHA-256.
#
#   scripts/ci/nfpm.sh <folder>      then NFPM=<folder>/nfpm
set -euo pipefail
dir=${1:?usage: nfpm.sh <folder>}
version=2.46.3
sha=9170d25ea056d7329def38134b2bcad98d02d221f8331610dcd619e84d28c565
mkdir -p "$dir"
file="$dir/nfpm.tar.gz"
curl -fsSL --retry 3 -o "$file" "https://github.com/goreleaser/nfpm/releases/download/v$version/nfpm_${version}_Linux_x86_64.tar.gz"
echo "$sha  $file" | sha256sum -c -
tar -xzf "$file" -C "$dir" nfpm
rm "$file"
