#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Builds self-contained WittyMediaServer release archives for every supported platform:
# the app, the server and its command line, FFmpeg, and on Windows the uninstaller. Nothing
# needs to be installed on the target machine. The real installers are made from these
# folders: packaging/windows, packaging/linux, packaging/macos.
#
# What a package holds, and what everything is called, is in crates/wms-update/src/layout.rs.
#
# Runs on Linux, macOS, FreeBSD and Windows (Git Bash). Needs Rust, Node.js, curl, unzip and tar (with xz
# support). No zip tool is needed. Go is needed only to draw the icons (scripts/genicon).
#
# A system's programs are built on that system: cargo can't make the Windows or Mac ones anywhere else.
# So CI builds them on each system (BUILD_ONLY=1) and puts the packages together on one machine (BIN_DIR=).
# Linux builds the other Linux processors with cargo-zigbuild; its own needs only musl-gcc.
#
# usage: scripts/build-release.sh [version] [target ...]
#
#   default targets:
#     windows/amd64 windows/arm64
#     darwin/amd64 darwin/arm64
#     linux/amd64 linux/arm64 linux/arm (ARMv7, 32-bit Raspberry Pi OS) linux/386
#     freebsd/amd64
#   (freebsd/arm64 can't be built: Rust ships no standard library for it.)
#
# env:
#   BUILD_ONLY=1          only build the programs, into BIN_OUT (default dist/bin)/<os>-<arch>/
#   BIN_DIR=              programs already built, as <dir>/<os>-<arch>/: nothing is compiled for those targets
#   SKIP_WEB=1            reuse web/dist-app
#   SKIP_FFMPEG=1         do not bundle FFmpeg (archives then use ffmpeg from PATH)
#   SKIP_ICONS=1          no icons, on a machine without Go: for trying a build, never for a release
#   STRICT_FFMPEG=1       fail if any archive could not get its FFmpeg
#   FFMPEG_FREEBSD_DIR=   static FreeBSD ffmpeg/ffprobe: <dir>/<arch>/, <dir>/ffmpeg-freebsd-<arch>/
#                         or (amd64 only) <dir>/ (see scripts/build-ffmpeg-static.sh)
#   SIGN=1                sign the checksum list, so installs can update to this build from
#                         Settings. Only for a real release: see docs/PUBLISHING.md. Test builds
#                         stay unsigned, so a signed copy of a test build can't exist.
#   WMS_SIGNING_KEY=      with SIGN=1, the key (default ~/.wms-signing/release.key)
#   REQUIRE_SIGNING=1     with SIGN=1, fail when there is no signing key
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:-$(git describe --tags --always --dirty 2>/dev/null || echo dev)}"
VERSION="${VERSION#v}"
shift || true
TARGETS=("$@")
if [ ${#TARGETS[@]} -eq 0 ]; then
  TARGETS=(windows/amd64 windows/arm64 darwin/amd64 darwin/arm64 linux/amd64 linux/arm64 linux/arm linux/386 freebsd/amd64)
fi
DIST="${DIST:-dist}" # DIST=elsewhere builds into another folder
CACHE=.tools/ffmpeg-dl
TOOLS=.tools/bin
BIN_OUT="${BIN_OUT:-$DIST/bin}"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
mkdir -p "$DIST" "$CACHE" "$TOOLS"
MISSING=()

HOSTEXE=""
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) HOSTEXE=".exe" ;; esac

# The programs say the workspace's version of themselves, so a release must be of that version.
CARGO_VERSION="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)"
if [ "$VERSION" != "$CARGO_VERSION" ]; then
  if [ "${SIGN:-}" = "1" ] || [ "${GITHUB_REF_TYPE:-}" = tag ]; then
    echo "error: this is version $CARGO_VERSION (Cargo.toml), not $VERSION" >&2
    exit 1
  fi
  echo "   !! the programs say $CARGO_VERSION; the files are named $VERSION" >&2
fi

icons "$ICON_ICO" || true

ARCHIVES=()
for t in "${TARGETS[@]}"; do
  os="${t%/*}"; arch="${t#*/}"
  label="$arch"; [ "$os/$arch" = linux/arm ] && label=armv7
  name="wittymediaserver-${VERSION}-${os}-${label}"
  out="$DIST/$name"
  # A package folder someone runs in place keeps its data (library, accounts,
  # progress) in data/: never delete that.
  if [ -e "$out/data" ]; then
    echo "error: $out/data exists: a copy is being used from this folder, and its data must not be deleted." >&2
    echo "       Stop it and move the data folder out, or build elsewhere: DIST=dist/next $0 $VERSION" >&2
    exit 1
  fi
  # Moved first, which fails while a copy is running from it. Windows lets rm take a
  # running program's files, leaving that copy with nothing to fall back on.
  if [ -d "$out" ]; then
    if ! mv "$out" "$out.being-replaced"; then
      echo "error: $out is in use: a copy is running from it. Nothing was changed." >&2
      echo "       Stop it, or build elsewhere: DIST=dist/next $0 $VERSION" >&2
      exit 1
    fi
    rm -rf "$out.being-replaced"
  fi
  rm -rf "$out.zip" "$out.tar.gz"; mkdir -p "$out/bin" "$out/docs"
  echo "==> $t"
  ext=""; [ "$os" = windows ] && ext=".exe"
  programs="$BIN_OUT/$os-$arch"
  if [ -n "${BIN_DIR:-}" ] && [ -d "$BIN_DIR/$os-$arch" ]; then programs="$BIN_DIR/$os-$arch"; fi
  cp "$programs/wittymediaserver$ext" "$out/bin/"
  if [ -f "$programs/wittymediaserver-connect$ext" ]; then cp "$programs/wittymediaserver-connect$ext" "$out/bin/"; fi
  # The app people open.
  cp "$programs/wittymediaserver-tray$ext" "$out/WittyMediaServer$ext"
  [ "$os" = windows ] && cp "$programs/wittymediaserver-uninstall$ext" "$out/Uninstall WittyMediaServer$ext"
  # Passing files between CI jobs can lose what says a program runs.
  chmod +x "$out/bin/"* "$out/WittyMediaServer$ext"
  marker "$out/package-info.json" archive
  # A starter set of signed modules, for a package that works offline (docs/MODULES.md). It's
  # only ever copied: nothing here builds a module.
  if [ -n "${WMS_STARTER:-}" ]; then
    [ -f "$WMS_STARTER/catalog.json" ] && [ -f "$WMS_STARTER/catalog.json.sig" ] || { echo "error: $WMS_STARTER has no signed catalogue" >&2; exit 1; }
    mkdir -p "$out/modules"
    cp -R "$WMS_STARTER/." "$out/modules/"
    rm -f "$out/modules/test.key" "$out/modules/test-key.pub" "$out/modules/.wittymodule"
  fi
  if [ "${SKIP_FFMPEG:-}" != "1" ]; then
    if ! bundle_ffmpeg "$out" "$os" "$arch"; then
      echo "   !! no FFmpeg bundled for $t (the server will use ffmpeg from PATH on that machine)" >&2
      MISSING+=("$t")
    fi
  fi
  cp README.md LICENSE NOTICE THIRD_PARTY_LICENSES.md CHANGELOG.md "$out/docs/"
  case "$os" in
    windows) ;;
    darwin)  make_app_bundle "$out" "$programs" ;;
    *)       cp packaging/install.sh "$out/"; mkdir -p "$out/share"; icons "$out/share/wittymediaserver.png" 256 || true
             cp packaging/linux/wittymediaserver.desktop "$out/share/"
             if [ "$os" = freebsd ]; then cp packaging/freebsd/wittymediaserver.rc "$out/share/"; fi ;;
  esac
  archive="$name.tar.gz"; [ "$os" = windows ] && archive="$name.zip"
  "$RELEASE_TOOL" pack "$out" "$DIST/$archive"
  ARCHIVES+=("$archive")
  echo "   -> $DIST/$archive"
done

SUM="sha256sum"; command -v sha256sum >/dev/null 2>&1 || SUM="shasum -a 256"
SUMS="wittymediaserver-${VERSION}-SHA256SUMS.txt"
(cd "$DIST" && $SUM "${ARCHIVES[@]}" > "$SUMS")
# Sign the checksum list: the in-app updater installs nothing without it.
rm -f "$DIST/$SUMS.sig"
KEY="${WMS_SIGNING_KEY:-$HOME/.wms-signing/release.key}"
if [ "${SIGN:-}" != "1" ]; then
  echo "   (not signed: SIGN=1 signs a real release)"
elif [ -f "$KEY" ]; then
  "$RELEASE_TOOL" sign --key "$KEY" "$DIST/$SUMS"
  "$RELEASE_TOOL" verify "$DIST/$SUMS" || { echo "error: the signing key is not the one built into the server (crates/wms-update/src/verify.rs)" >&2; exit 1; }
else
  echo "   !! no signing key at $KEY: $SUMS is not signed, and installs can't update to this release from Settings" >&2
  [ "${REQUIRE_SIGNING:-}" = "1" ] && exit 1
fi
echo
echo "==> built ${#ARCHIVES[@]} files in $DIST/ (checksums: $SUMS$([ -f "$DIST/$SUMS.sig" ] && echo ", signed"))"
if [ ${#MISSING[@]} -gt 0 ]; then
  echo "   without bundled FFmpeg: ${MISSING[*]}"
  [ "${STRICT_FFMPEG:-}" = "1" ] && exit 1
fi
echo "done."
