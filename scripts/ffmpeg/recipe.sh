#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Builds the server's FFmpeg from the shared recipe at the commit scripts/ffmpeg/recipe.lock pins.
#
#   scripts/ffmpeg/recipe.sh <out folder> [--for <what>]
#
# The folder gets ffmpeg, ffprobe and lib/ (libva), which go together, ffmpeg-libs.tsv (what is inside, with licence
# and source) and ffmpeg-sources.txt (the source archives to publish beside what ships them). With --for, the folder
# is made empty when recipe.lock doesn't name <what>. Linux x86_64 and aarch64.
#
# Needs: a C and C++ compiler, clang, make, nasm (x86_64), git, curl, xz, python3, pkg-config.
# FFMPEG_WORK is where it is built and kept between runs (default .tools/ffmpeg-recipe).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=recipe.lock
. "$HERE/recipe.lock"
OUT="${1:?usage: recipe.sh <out folder> [--for <what>]}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
if [ "${2:-}" = --for ]; then
  case " $RECIPE_FOR " in *" ${3:?--for what} "*) ;; *) echo "recipe.lock: ${3} keeps its own FFmpeg"; exit 0 ;; esac
fi
for tool in git clang; do command -v "$tool" >/dev/null || { echo "$tool is missing: see the top of this script." >&2; exit 1; }; done
WORK="${FFMPEG_WORK:-$HERE/../../.tools/ffmpeg-recipe}"
mkdir -p "$WORK/recipe"
WORK="$(cd "$WORK" && pwd)"
R="$WORK/recipe"
[ -d "$R/.git" ] || git init -q "$R"
git -C "$R" cat-file -e "$RECIPE_COMMIT^{commit}" 2>/dev/null || git -C "$R" fetch -q --depth 1 "$RECIPE_REPO" "$RECIPE_COMMIT"
git -C "$R" checkout -qf "$RECIPE_COMMIT"
[ "$(git -C "$R" rev-parse HEAD)" = "$RECIPE_COMMIT" ] || { echo "The recipe isn't at the pinned commit." >&2; exit 1; }

# What the server needs that the recipe doesn't have yet. Take each out when the recipe has it.
need() { # <file> <sed expression>: the recipe's file is changed, or this stops.
  sed -i "$2" "$R/$1"
  ! git -C "$R" diff --quiet -- "$1" || { echo "recipe.sh: $1 no longer looks as expected: see 'need' here." >&2; exit 1; }
}
# Disc playback joins parts of files with these protocols.
need scripts/ffmpeg-components.sh 's/^SERVER_PROTOCOLS="/SERVER_PROTOCOLS="subfile,concat,concatf,/'
# The filters that keep a converted picture on an NVIDIA card (scale_cuda, bwdif_cuda), compiled by clang.
need scripts/build-ffmpeg.sh 's/--enable-nvdec --enable-cuvid)/--enable-nvdec --enable-cuvid --enable-cuda-llvm)/'

P="$WORK/toolchain/ffmpeg-server"
WMP_FFMPEG_KIND=server WMP_FFMPEG_PROFILE=desktop WMP_TOOLCHAIN="$WORK/toolchain" WMP_FFMPEG_PREFIX="$P" \
  bash "$R/scripts/build-ffmpeg.sh"

protocols="$("$P/bin/ffmpeg" -hide_banner -protocols)"
for p in subfile concat concatf; do
  grep -qw "$p" <<<"$protocols" || { echo "The FFmpeg built has no $p protocol." >&2; exit 1; }
done
cp "$P/bin/ffmpeg" "$P/bin/ffprobe" "$OUT/"
mkdir -p "$OUT/lib"
cp "$P"/bin/lib/* "$OUT/lib/"
cp "$P/ffmpeg-libs.tsv" "$P/ffmpeg-sources.txt" "$OUT/"
echo "FFmpeg is in $OUT"
