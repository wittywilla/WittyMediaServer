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
# support). No zip tool is needed. The icons are drawn by crates/witty-icons.
#
# A system's programs are built on that system: cargo can't make the Windows or Mac ones anywhere else.
# So CI builds them on each system (BUILD_ONLY=1) and puts the packages together on one machine (BIN_DIR=).
# Linux builds the other Linux processors with cargo-zigbuild; its own needs only musl-gcc.
#
# usage: scripts/build-release.sh [version] [target ...]
#
#   A version named by its date, 2026.12.31-testing.1 or 2026.12.31-nightly.1, is written into Cargo.toml and Cargo.lock
#   while this runs and taken out again at the end, so the programs say it and the source stays as it is.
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
#   WITTY_WEB_DIST=       the web build to put in the server, instead of web/dist-app. Either way its
#                         index.html must be there when packaging, and in every server program packaged.
#   SKIP_FFMPEG=1         do not bundle FFmpeg (archives then use ffmpeg from PATH)
#   SKIP_ICONS=1          no icons: for trying a build, never for a release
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

VERSION="${1:-$(git describe --tags --match 'v*' --always --dirty 2>/dev/null || echo dev)}"
VERSION="${VERSION#v}"; VERSION="${VERSION#build-}"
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
DATED=""
case "$VERSION" in *-testing*|*-nightly*) DATED=1 ;; esac
if [ -n "$DATED" ] && [ "$VERSION" != "$CARGO_VERSION" ]; then
  before="$(mktemp -d)"
  cp Cargo.toml Cargo.lock "$before/"
  # Written over, not moved in place, so the files stay the same ones.
  put_back() { cat "$before/Cargo.toml" > Cargo.toml; cat "$before/Cargo.lock" > Cargo.lock; rm -rf "$before"; }
  trap put_back EXIT
  scripts/set-version.sh "$VERSION"
  echo "==> the programs say $VERSION (the source is of $CARGO_VERSION)"
elif [ "$VERSION" != "$CARGO_VERSION" ]; then
  if [ "${SIGN:-}" = "1" ] || [ "${GITHUB_REF_TYPE:-}" = tag ]; then
    echo "error: this is version $CARGO_VERSION (Cargo.toml), not $VERSION" >&2
    exit 1
  fi
  echo "   !! the programs say $CARGO_VERSION; the files are named $VERSION" >&2
fi

# Windows wants four numbers. The last is the day's number of a build named by its date (2026.12.22-testing.1), else 0.
NUMERIC_VERSION="$(printf '%s' "$VERSION" | sed -E 's/^([0-9]+\.[0-9]+\.[0-9]+).*/\1/')"
case "$NUMERIC_VERSION" in [0-9]*.[0-9]*.[0-9]*) ;; *) NUMERIC_VERSION=0.0.0 ;; esac
DAYS_BUILD="$(printf '%s' "$VERSION" | sed -nE 's/^[0-9]{4}\.[0-9]+\.[0-9]+-(testing|nightly)\.([0-9]+)$/\2/p')"
DAYS_BUILD="${DAYS_BUILD:-0}"
ICON_ICO="$CACHE/brand/icon.ico"
ICONS_DRAWN=""

# icons: the brand pictures (docs/BRAND.md) for every platform, drawn once into $CACHE/brand.
icons() {
  if [ "${SKIP_ICONS:-}" = "1" ]; then return 1; fi
  [ -z "$ICONS_DRAWN" ] || return 0
  CARGO_TARGET_DIR="$TOOLS/cargo" cargo run --locked --release -q -p witty-icons -- --target server-package -o "$CACHE/brand" >/dev/null || exit 1
  ICONS_DRAWN=1
}

# The web app is part of the server program, so it's built before anything is compiled.
build_web() {
  [ "${SKIP_WEB:-}" != "1" ] || return 0
  echo "==> building web client"
  # Exactly what the lock file says, and no install scripts from packages.
  (cd web && npm ci --ignore-scripts --no-audit --no-fund && npm run build:app)
}

# check_web <server program>: the pages are inside the program, so what is packaged is compared with what the web
# build wrote. A program built before the web app was, or from another build of it, names other files.
check_web() {
  local program="$1" web="${WITTY_WEB_DIST:-web/dist-app}" line
  if [ ! -s "$web/index.html" ]; then
    echo "error: $web/index.html isn't there, so the web app in $program can't be checked." >&2
    echo "       Build it (npm run build:app in web/), or point WITTY_WEB_DIST at the build the programs were made with." >&2
    exit 1
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    line="${line%$'\r'}"
    [ -n "${line//[[:space:]]/}" ] || continue
    if ! LC_ALL=C grep -aqF -- "$line" "$program"; then
      echo "error: $program doesn't serve the index.html in $web: it was built without it, or with an older one." >&2
      echo "       Build the programs again after the web build. Nothing was packaged for it." >&2
      exit 1
    fi
  done < "$web/index.html"
}

# check_version <program>: a program built apart from its package may have been built under another name, and everything
# a server decides by its version (its channel, its updates) would be wrong.
check_version() {
  [ -n "$DATED" ] || return 0
  if ! LC_ALL=C grep -aqF -- "$VERSION" "$1"; then
    echo "error: $1 doesn't say it is $VERSION: it was built under another name. Nothing was packaged for it." >&2
    exit 1
  fi
}

# triple <os> <arch>: Rust's name for the target.
triple() {
  case "$1/$2" in
    windows/amd64) echo x86_64-pc-windows-msvc ;;
    windows/arm64) echo aarch64-pc-windows-msvc ;;
    darwin/amd64)  echo x86_64-apple-darwin ;;
    darwin/arm64)  echo aarch64-apple-darwin ;;
    linux/amd64)   echo x86_64-unknown-linux-musl ;;
    linux/arm64)   echo aarch64-unknown-linux-musl ;;
    linux/arm)     echo armv7-unknown-linux-musleabihf ;;
    linux/386)     echo i686-unknown-linux-musl ;;
    freebsd/amd64) echo x86_64-unknown-freebsd ;;
    *) return 1 ;;
  esac
}

# win_resource <name> <description> <file name>: the icon, description and version Task Manager and a
# file's Properties show, compiled by the Windows SDK. Prints the file to give the linker.
win_resource() {
  local name="$1" desc="$2" file="$3" dir="$CACHE/rc" rc commas="${NUMERIC_VERSION//./,},$DAYS_BUILD"
  rc="$(ls "/c/Program Files (x86)/Windows Kits/10/bin"/*/x64/rc.exe 2>/dev/null | sort -V | tail -n 1)"
  [ -n "$rc" ] || { echo "error: rc.exe (the Windows SDK) wasn't found" >&2; return 1; }
  mkdir -p "$dir"
  {
    if [ -f "$ICON_ICO" ]; then cp "$ICON_ICO" "$dir/icon.ico"; echo '1 ICON "icon.ico"'; fi
    cat <<EOF
1 VERSIONINFO
FILEVERSION $commas
PRODUCTVERSION $commas
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "WittyWilla"
      VALUE "ProductName", "WittyMediaServer"
      VALUE "ProductVersion", "$VERSION"
      VALUE "FileVersion", "$NUMERIC_VERSION.$DAYS_BUILD"
      VALUE "FileDescription", "$desc"
      VALUE "OriginalFilename", "$file"
      VALUE "LegalCopyright", "Copyright (C) 2026 WittyWilla and contributors"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
EOF
  } > "$dir/$name.rc"
  (cd "$dir" && MSYS2_ARG_CONV_EXCL='*' "$rc" -nologo -fo "$name.res" "$name.rc" >&2) || return 1
  cygpath -w "$(cd "$dir" && pwd)/$name.res"
}

# hide_paths <os>: what is compiled from here on names no folder of this computer. Compilers write the paths they work
# with into programs (for messages of a failure), and a home folder's path is a person's name. The packing tool looks
# through every finished file and refuses to pack one that still does.
hide_paths() {
  [ -z "${CARGO_ENCODED_RUSTFLAGS:-}" ] || return 0 # done for the target before
  local sep=$'\x1f' flags c="" from to cargo_home sysroot repo home
  native() { if [ "$1" = windows ]; then cygpath -w "$2"; else printf '%s' "$2"; fi; }
  cargo_home="${CARGO_HOME:-$HOME/.cargo}"
  sysroot="$(rustc --print sysroot)"
  repo="$(pwd)"; home="$HOME"
  # shellcheck disable=SC2086 # one flag a word
  flags="$(printf '%s' "$(echo ${RUSTFLAGS:-})" | tr ' ' "$sep")"
  # The last that fits counts, so the home folder, which holds the others, comes first.
  while IFS='|' read -r from to; do
    from="$(native "$1" "$from")"
    flags="${flags:+$flags$sep}--remap-path-prefix=$from=$to"
    # C and C++ in Rust packages. A path with a space can't be given to them.
    case "$from" in *' '*) continue ;; esac
    if [ "$1" = windows ]; then c="$c -d1trimfile:$from"; else c="$c -ffile-prefix-map=$from=$to"; fi
  done <<EOF
$home|/home
$sysroot|/rust
$cargo_home|/cargo
$repo|/wittymediaserver
EOF
  unset RUSTFLAGS
  export CARGO_ENCODED_RUSTFLAGS="$flags" CFLAGS="${CFLAGS:-}$c" CXXFLAGS="${CXXFLAGS:-}$c"
}

# build_programs <os> <arch>: compiles one system's programs into $BIN_OUT/<os>-<arch>/.
build_programs() {
  local os="$1" arch="$2" t ext="" host build=build p
  t="$(triple "$os" "$arch")" || { echo "error: $os/$arch can't be built" >&2; return 1; }
  [ "$os" = windows ] && ext=.exe
  host="$(rustc -vV | sed -n 's/^host: //p')"
  case "$os" in
    windows) case "$host" in *-windows-msvc) ;; *) echo "error: $os/$arch is built on Windows (or give BIN_DIR)" >&2; return 1 ;; esac ;;
    darwin) case "$host" in *-apple-darwin) ;; *) echo "error: $os/$arch is built on a Mac (or give BIN_DIR)" >&2; return 1 ;; esac ;;
    freebsd) case "$host" in *-freebsd) ;; *) echo "error: $os/$arch is built on FreeBSD (or give BIN_DIR)" >&2; return 1 ;; esac ;;
    linux)
      case "$host" in *-linux-*) ;; *) echo "error: $os/$arch is built on Linux (or give BIN_DIR)" >&2; return 1 ;; esac
      if [ "${host%%-*}" != "${t%%-*}" ]; then
        command -v cargo-zigbuild >/dev/null || { echo "error: $os/$arch on this machine needs cargo-zigbuild and zig" >&2; return 1; }
        build=zigbuild
      fi ;;
  esac
  if command -v rustup >/dev/null; then rustup target add "$t" >/dev/null; fi

  # "<package> <program>" for each. Every package has the peer to peer helper (private connections).
  local programs=("wms-server wittymediaserver" "wittymediaserver-tray wittymediaserver-tray"
    "wittymediaserver-connect wittymediaserver-connect")
  if [ "$os" = windows ] || [ "$os" = darwin ]; then
    programs+=("wittymediaserver-uninstall wittymediaserver-uninstall")
  fi

  echo "==> compiling for $t"
  hide_paths "$os"
  local out="$BIN_OUT/$os-$arch" args=() res desc file features
  mkdir -p "$out"
  if [ "$os" = windows ]; then
    # Nothing to install first: the C runtime is inside each program.
    export CARGO_ENCODED_RUSTFLAGS="$CARGO_ENCODED_RUSTFLAGS"$'\x1f-C\x1ftarget-feature=+crt-static'
    icons || true
    for p in "${programs[@]}"; do
      read -r pkg bin <<<"$p"
      features=()
      case "$bin" in
        wittymediaserver) desc="WittyMediaServer: the server and its command line" file=wittymediaserver.exe ;;
        wittymediaserver-tray) desc="WittyMediaServer: the app with the tray icon" file=WittyMediaServer.exe
          features=(--features gui) ;;
        wittymediaserver-uninstall) desc="Uninstall WittyMediaServer" file="Uninstall WittyMediaServer.exe" ;;
        *) desc="WittyMediaServer: private connections" file="$bin.exe" ;;
      esac
      res="$(win_resource "$bin" "$desc" "$file")"
      local link=(-C "link-arg=$res")
      # The app and the uninstaller open no console window behind them.
      case "$bin" in *-tray|*-uninstall) link+=(-C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup) ;; esac
      cargo rustc --release --locked --target "$t" -p "$pkg" --bin "$bin" ${features[@]+"${features[@]}"} -- "${link[@]}"
    done
  else
    [ "$os" = darwin ] && export MACOSX_DEPLOYMENT_TARGET=11.0
    for p in "${programs[@]}"; do
      read -r pkg bin <<<"$p"
      args+=(-p "$pkg" --bin "$bin")
    done
    cargo "$build" --release --locked --target "$t" "${args[@]}" --features wittymediaserver-tray/gui
  fi
  for p in "${programs[@]}"; do
    read -r pkg bin <<<"$p"
    cp "$TARGET_DIR/$t/release/$bin$ext" "$out/"
  done
}

if [ "${BUILD_ONLY:-}" = "1" ]; then
  build_web
  for t in "${TARGETS[@]}"; do build_programs "${t%/*}" "${t#*/}"; done
  exit 0
fi

# Where each target's programs are: given, or built now.
NEED_BUILD=()
for t in "${TARGETS[@]}"; do
  [ -n "${BIN_DIR:-}" ] && [ -d "$BIN_DIR/${t%/*}-${t#*/}" ] || NEED_BUILD+=("$t")
done
if [ ${#NEED_BUILD[@]} -gt 0 ]; then
  build_web
  for t in "${NEED_BUILD[@]}"; do build_programs "${t%/*}" "${t#*/}"; done
fi

# The tool that packs the archives, and signs.
echo "==> building the release tool"
cargo build --locked -p witty-release
RELEASE_TOOL="$TARGET_DIR/debug/witty-release$HOSTEXE"

# fetch <out> <url> [url...]: downloads the first URL that works (cached).
fetch() {
  local out="$1"; shift
  [ -s "$out" ] && return 0
  local url i
  for url in "$@"; do
    for i in 1 2 3; do
      if curl -fsSL --retry 2 -A wms-build -o "$out.part" "$url"; then mv "$out.part" "$out"; return 0; fi
      sleep $((i * 2))
    done
    echo "   (download failed: $url)" >&2
  done
  rm -f "$out.part"
  return 1
}

# fetch_locked <out> <name>: exactly the file scripts/ffmpeg.lock names, whatever is cached or wherever
# it came from. What goes in a release is what the release signature vouches for.
fetch_locked() {
  local out="$1" name="$2" want url got
  read -r want url < <(awk -v n="$name" '$1 == n { print $2, $3 }' "$(dirname "${BASH_SOURCE[0]}")/ffmpeg.lock")
  if [ -z "$want" ] || [ -z "$url" ]; then
    echo "   !! scripts/ffmpeg.lock names no file for $name" >&2
    return 1
  fi
  got=$( [ -s "$out" ] && { sha256sum "$out" 2>/dev/null || shasum -a 256 "$out"; } | cut -d' ' -f1)
  [ "$got" = "$want" ] && return 0
  rm -rf "$out" "${out%.zip}" "${out%.tar.xz}"
  fetch "$out" "$url" || return 1
  got=$( (sha256sum "$out" 2>/dev/null || shasum -a 256 "$out") | cut -d' ' -f1)
  if [ "$want" != "$got" ]; then
    echo "   !! $url does not match scripts/ffmpeg.lock" >&2
    rm -f "$out"
    return 1
  fi
}

# untar <archive> <dir>: extracts once.
untar() { [ -d "$2" ] || { mkdir -p "$2" && tar -xf "$1" -C "$2"; }; }
unzipd() { [ -d "$2" ] || { mkdir -p "$2" && unzip -qo "$1" -d "$2"; }; }

# Whether this package's FFmpeg is built from the shared recipe (scripts/ffmpeg/recipe.lock), for <os>-<arch>.
. scripts/ffmpeg/recipe.lock
from_recipe() { case " $RECIPE_FOR " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

# Puts the recipe's ffmpeg, ffprobe and their lib/ into <bin>. Built here, or taken from FFMPEG_RECIPE_DIR (a folder
# scripts/ffmpeg/recipe.sh made). Programs that need a newer glibc than packages promise are refused.
bundle_recipe() {
  local bin="$1" from="${FFMPEG_RECIPE_DIR:-}" newest
  if [ -z "$from" ]; then
    from="$CACHE/recipe-linux-amd64"
    [ -x "$from/ffmpeg" ] || scripts/ffmpeg/recipe.sh "$from" || return 1
  fi
  [ -x "$from/ffmpeg" ] && [ -x "$from/ffprobe" ] || { echo "   !! no FFmpeg in $from" >&2; return 1; }
  newest=$(cat "$from/ffmpeg" "$from/ffprobe" "$from"/lib/* | grep -ao 'GLIBC_2\.[0-9]*' | cut -d_ -f2 | sort -V | tail -1)
  if [ "$(printf '%s\n%s\n' "$newest" "$PACKAGE_GLIBC" | sort -V | tail -1)" != "$PACKAGE_GLIBC" ]; then
    echo "   !! the FFmpeg in $from needs glibc $newest, and packages promise $PACKAGE_GLIBC: build it on an older system" >&2
    return 1
  fi
  mkdir -p "$bin/lib"
  cp "$from/ffmpeg" "$from/ffprobe" "$bin/" && cp "$from"/lib/* "$bin/lib/"
}

# Puts ffmpeg + ffprobe into $1/bin for $2/$3. Returns 1 if it could not.
bundle_ffmpeg() {
  local dir="$1" os="$2" arch="$3" bin="$1/bin"
  mkdir -p "$bin"
  if from_recipe "$os-$arch"; then bundle_recipe "$bin"; return; fi
  case "$os/$arch" in
    windows/amd64|windows/arm64)
      local n=win64; [ "$arch" = arm64 ] && n=winarm64
      fetch_locked "$CACHE/$n.zip" "$n" || return 1
      unzipd "$CACHE/$n.zip" "$CACHE/$n"
      cp "$CACHE"/$n/*/bin/ffmpeg.exe "$CACHE"/$n/*/bin/ffprobe.exe "$bin/" ;;
    linux/amd64|linux/arm64)
      local n=linux64; [ "$arch" = arm64 ] && n=linuxarm64
      fetch_locked "$CACHE/$n.tar.xz" "$n" || return 1
      untar "$CACHE/$n.tar.xz" "$CACHE/$n"
      cp "$CACHE"/$n/*/bin/ffmpeg "$CACHE"/$n/*/bin/ffprobe "$bin/" ;;
    linux/arm|linux/386)
      # BtbN has no 32-bit Linux builds; John Van Sickle's static builds do.
      local n=armhf; [ "$arch" = 386 ] && n=i686
      fetch_locked "$CACHE/linux-$n.tar.xz" "linux-$n" || return 1
      untar "$CACHE/linux-$n.tar.xz" "$CACHE/linux-$n"
      cp "$CACHE"/linux-$n/*/ffmpeg "$CACHE"/linux-$n/*/ffprobe "$bin/" ;;
    darwin/*)
      local f
      for f in ffmpeg ffprobe; do
        fetch_locked "$CACHE/mac-$arch-$f.zip" "mac-$arch-$f" || return 1
        # Only the program, wherever the archive keeps it.
        unzip -qoj "$CACHE/mac-$arch-$f.zip" "$f" -d "$bin"
      done ;;
    freebsd/*)
      local d src=""
      for d in "${FFMPEG_FREEBSD_DIR:-}/$arch" "${FFMPEG_FREEBSD_DIR:-}/ffmpeg-freebsd-$arch"; do
        [ -n "${FFMPEG_FREEBSD_DIR:-}" ] && [ -f "$d/ffmpeg" ] && src="$d" && break
      done
      if [ -z "$src" ] && [ "$arch" = amd64 ] && [ -n "${FFMPEG_FREEBSD_DIR:-}" ] && [ -f "$FFMPEG_FREEBSD_DIR/ffmpeg" ]; then src="$FFMPEG_FREEBSD_DIR"; fi
      [ -n "$src" ] || return 1
      cp "$src/ffmpeg" "$src/ffprobe" "$bin/" ;;
    *) return 1 ;;
  esac
}

# marker <file> <kind>: what says a folder is an installed package, and how it got there.
marker() {
  printf '{"product":"WittyMediaServer","kind":"%s"}\n' "$2" > "$1"
}

# Puts the macOS files where Apple wants them: the app in MacOS, everything else in Helpers.
make_app_bundle() {
  local out="$1" programs_dir="$2" app="$1/WittyMediaServer.app/Contents"
  [ -f "$out/WittyMediaServer" ] || return 0
  mkdir -p "$app/MacOS" "$app/Helpers" "$app/Resources"
  mv "$out/WittyMediaServer" "$app/MacOS/"
  mv "$out/bin"/* "$app/Helpers/" && rmdir "$out/bin"
  mv "$out/package-info.json" "$app/Resources/"
  # A starter set goes with the app, so whatever copies the app has it too (layout.Modules).
  if [ -d "$out/modules" ]; then mv "$out/modules" "$app/Resources/modules"; fi
  # The icon, from the brand drawings (docs/BRAND.md): every size macOS asks for, on its grid.
  if icons; then
    cp "$CACHE/brand/icon.icns" "$app/Resources/WittyMediaServer.icns"
    cp "$CACHE/brand/icon.png" "$app/Resources/icon.png"
  fi
  # A Mac's uninstaller is an app of its own, so it's found the way an app is.
  local un="$out/Uninstall WittyMediaServer.app/Contents"
  mkdir -p "$un/MacOS"
  cp "$programs_dir/wittymediaserver-uninstall" "$un/MacOS/Uninstall WittyMediaServer"
  chmod +x "$un/MacOS/Uninstall WittyMediaServer"
  cat > "$un/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Uninstall WittyMediaServer</string>
  <key>CFBundleDisplayName</key><string>Uninstall WittyMediaServer</string>
  <key>CFBundleIdentifier</key><string>com.wittywilla.wittymediaserver.uninstall</string>
  <key>CFBundleVersion</key><string>${NUMERIC_VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>Uninstall WittyMediaServer</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
  cat > "$app/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>WittyMediaServer</string>
  <key>CFBundleDisplayName</key><string>WittyMediaServer</string>
  <key>CFBundleIdentifier</key><string>com.wittywilla.wittymediaserver</string>
  <key>CFBundleVersion</key><string>${NUMERIC_VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>WittyMediaServer</string>
  <key>CFBundleIconFile</key><string>WittyMediaServer</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSUIElement</key><true/>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>So the WittyMediaServer apps on your phone, TV and other computers can find this server and play your media.</string>
  <key>NSBonjourServices</key><array><string>_wittymedia._tcp</string></array>
  <key>NSDesktopFolderUsageDescription</key><string>So WittyMediaServer can play the media in a library you keep on your Desktop.</string>
  <key>NSDocumentsFolderUsageDescription</key><string>So WittyMediaServer can play the media in a library you keep in Documents.</string>
  <key>NSDownloadsFolderUsageDescription</key><string>So WittyMediaServer can play the media in a library you keep in Downloads.</string>
  <key>NSRemovableVolumesUsageDescription</key><string>So WittyMediaServer can play the media in a library on a drive you plug in.</string>
  <key>NSNetworkVolumesUsageDescription</key><string>So WittyMediaServer can play the media in a library on a network drive.</string>
  <key>NSCameraUsageDescription</key><string>So WittyMediaServer can record from a capture device you add as a tuner.</string>
  <key>NSMicrophoneUsageDescription</key><string>So WittyMediaServer can record the sound from a capture device you add as a tuner.</string>
</dict></plist>
EOF
  # Unsigned, macOS's Local Network privacy can't tell the server apart from any other
  # program, and it never gets through. Without a Mac, build-pkg.sh signs it.
  if [ "$(uname -s)" = Darwin ]; then
    packaging/macos/sign-app.sh "$out"
  else
    echo "   (the macOS app isn't signed: that needs a Mac, and packaging/macos/build-pkg.sh does it)" >&2
  fi
}

icons || true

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
  check_web "$programs/wittymediaserver$ext"
  check_version "$programs/wittymediaserver$ext"
  cp "$programs/wittymediaserver$ext" "$out/bin/"
  cp "$programs/wittymediaserver-connect$ext" "$out/bin/"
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
    *)       cp packaging/install.sh "$out/"; mkdir -p "$out/share"
             if icons; then cp "$CACHE/brand/wittymediaserver.png" "$out/share/wittymediaserver.png"; fi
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
