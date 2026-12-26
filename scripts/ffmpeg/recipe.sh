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
# For the packages it is built inside an image with an old glibc (the recipe's build-ffmpeg-glibc228.sh), so it runs on
# old systems too. Needs git, curl and podman or docker. For a Docker image (--for docker-...) it is built on the image's
# own system: that needs a C and C++ compiler, clang, make, nasm (x86_64), git, curl, xz, python3, pkg-config.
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
command -v git >/dev/null || { echo "git is missing: see the top of this script." >&2; exit 1; }
WORK="${FFMPEG_WORK:-$HERE/../../.tools/ffmpeg-recipe}"
mkdir -p "$WORK/recipe"
WORK="$(cd "$WORK" && pwd)"

# FFmpeg says in itself how and where it was built, and a path in somebody's home folder says their name. So for the
# packages it is built at /mnt, which only this run sees as the work folder: nothing outside changes.
WHAT="${3:-}"
if [ "$WHAT" = "${WHAT#docker-}" ] && [ "$WORK" != /mnt ] && [ "${WORK#"$HOME"}" != "$WORK" ]; then
  unshare -Urm true || { echo "This system doesn't let a program have a view of its own (user namespaces): set FFMPEG_WORK to a folder outside your home folder." >&2; exit 1; }
  WMP_ENGINE=rootfs FFMPEG_WORK=/mnt exec unshare -Urm bash -c 'mount --bind "$1" /mnt; shift; exec bash "$@"' \
    view "$WORK" "$HERE/$(basename "${BASH_SOURCE[0]}")" "$OUT" ${2:+"$2"} ${WHAT:+"$WHAT"}
fi
R="$WORK/recipe"
[ -d "$R/.git" ] || git init -q "$R"
git -C "$R" cat-file -e "$RECIPE_COMMIT^{commit}" 2>/dev/null || git -C "$R" fetch -q --depth 1 "$RECIPE_REPO" "$RECIPE_COMMIT"
git -C "$R" checkout -qf "$RECIPE_COMMIT"
[ "$(git -C "$R" rev-parse HEAD)" = "$RECIPE_COMMIT" ] || { echo "The recipe isn't at the pinned commit." >&2; exit 1; }

case "${3:-}" in
  docker-*)
    T="$WORK/toolchain" P="$WORK/toolchain/ffmpeg-server"
    WMP_FFMPEG_KIND=server WMP_FFMPEG_PROFILE=desktop WMP_TOOLCHAIN="$T" WMP_FFMPEG_PREFIX="$P" \
      bash "$R/scripts/build-ffmpeg.sh"
    ;;
  *)
    T="$WORK/toolchain-glibc228" P="$WORK/toolchain-glibc228/ffmpeg-server"
    WMP_TOOLCHAIN="$T" WMP_FFMPEG_PREFIX="$P" bash "$R/scripts/build-ffmpeg-glibc228.sh"
    ;;
esac

# What the server counts on: disc playback joins parts of files with these protocols, photos may be JPEG XL, and these
# filters map HDR and keep a converted picture on the graphics card.
protocols="$("$P/bin/ffmpeg" -hide_banner -protocols)"
decoders="$("$P/bin/ffmpeg" -hide_banner -decoders)"
filters="$("$P/bin/ffmpeg" -hide_banner -filters)"
has() { # <what kind> <the list> <names...>
  local kind="$1" list="$2" n
  shift 2
  for n in "$@"; do
    grep -qw "$n" <<<"$list" || { echo "The FFmpeg built has no $n $kind." >&2; exit 1; }
  done
}
has protocol "$protocols" subfile concat concatf
has decoder "$decoders" libjxl libdav1d
has filter "$filters" zscale libplacebo
[ "$(uname -m)" != x86_64 ] || has filter "$filters" scale_cuda bwdif_cuda
cp "$P/bin/ffmpeg" "$P/bin/ffprobe" "$OUT/"
mkdir -p "$OUT/lib"
cp "$P"/bin/lib/* "$OUT/lib/"
cp "$P/ffmpeg-libs.tsv" "$P/ffmpeg-sources.txt" "$OUT/"
echo "FFmpeg is in $OUT"
