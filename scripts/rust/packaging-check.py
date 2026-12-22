#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""GATE-020: what a release downloads is pinned by version and checksum, and every way of installing brings the server
and its helpers.

    python3 scripts/rust/packaging-check.py

Reads the build scripts and package recipes. Needs no build and no network.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
problems: list[str] = []


def read(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8").replace("\r\n", "\n")


def fail(text: str) -> None:
    problems.append(text)


# ---- downloads

LOCKS = {
    "scripts/ffmpeg.lock": ["win64", "winarm64", "linux64", "linuxarm64", "linux-armhf", "linux-i686",
                            "mac-amd64-ffmpeg", "mac-amd64-ffprobe", "mac-arm64-ffmpeg", "mac-arm64-ffprobe"],
    "packaging/linux/appimage/tools.lock": ["appimagetool-x86_64", "appimagetool-aarch64"],
}
# An address that gives something else tomorrow.
MOVING = re.compile(r"releases/(?:download/)?latest|/redirect/latest|ffmpeg-master-latest|/releases/download/continuous")

for lock, wanted in LOCKS.items():
    names = set()
    for line in read(lock).splitlines():
        if not line or line.startswith("#"):
            continue
        fields = line.split()
        if len(fields) != 3 or not re.fullmatch(r"[0-9a-f]{64}", fields[1]) or not fields[2].startswith("https://"):
            fail(f"{lock}: not `name sha256 https-address`: {line}")
            continue
        if MOVING.search(fields[2]):
            fail(f"{lock}: a moving address: {fields[2]}")
        names.add(fields[0])
    for name in wanted:
        if name not in names:
            fail(f"{lock}: nothing is named {name}")

source = read("scripts/build-ffmpeg-static.sh")
for name, length in [("FFMPEG_SHA256", 64), ("LAME_SHA256", 64), ("OPUS_SHA256", 64), ("X264_COMMIT", 40)]:
    if not re.search(rf"^{name}=[0-9a-f]{{{length}}}\b", source, re.M):
        fail(f"scripts/build-ffmpeg-static.sh: {name} isn't {length} hex digits")

# Every file that builds or packages a release and downloads something has to check a SHA-256.
BUILDERS = ["Dockerfile", "scripts/build-release.sh", "scripts/build-release.ps1", "scripts/build-ffmpeg-static.sh",
            "scripts/ci/nfpm.sh", "packaging", ".github/workflows/release.yml", ".github/workflows/build.yml",
            ".github/workflows/ffmpeg-freebsd.yml", ".github/actions"]
DOWNLOADS = re.compile(r"^(?!\s*#).*?\b(curl|wget|Invoke-WebRequest|Invoke-RestMethod|DownloadFile)\b[^\n]*", re.M)
for entry in BUILDERS:
    path = ROOT / entry
    files = sorted(p for p in path.rglob("*") if p.is_file()) if path.is_dir() else [path]
    for file in files:
        if file.suffix in (".png", ".ico", ".icns", ".bmp", ".lock"):
            continue
        name = file.relative_to(ROOT).as_posix()
        text = file.read_text(encoding="utf-8", errors="replace")
        if MOVING.search("\n".join(l for l in text.splitlines() if not l.lstrip().startswith("#"))):
            fail(f"{name}: uses a moving address")
        # Asking the server that was just started is no download.
        lines = [m[0] for m in DOWNLOADS.finditer(text)
                 if not re.search(r"127\.0\.0\.1|localhost|pkg install|apt(-get)? install|--no-install-recommends|command -v", m[0])]
        fetches = [l for l in lines if re.search(r"https?://|\"\$url\"|\$\{?url\b", l)]
        if fetches and not re.search(r"sha256sum|shasum -a 256|Get-FileHash|--checksum", text):
            fail(f"{name}: downloads without checking a SHA-256: {fetches[0].strip()[:120]}")

# ---- the programs

# What a package ships: the program's name, and the systems whose packages hold it.
EVERY = ("linux", "windows", "darwin", "freebsd")
SHIPPED = {
    "wittymediaserver": EVERY,
    "wittymediaserver-connect": EVERY,
    "wittymediaserver-tray": EVERY,
    "wittymediaserver-uninstall": ("windows", "darwin"),
}
# Programs in the workspace that no package holds: tools for developers and tests.
NOT_SHIPPED = {"witty-release", "wittyinfo", "witty-icons", "wms-contract", "wms-words-scan", "wms-modules-launcher",
               "wms-sandbox-probe"}

programs = set()
for manifest in sorted(ROOT.glob("crates/*/Cargo.toml")):
    text = manifest.read_text(encoding="utf-8")
    named = [m[1] for block in text.split("[[bin]]")[1:] if (m := re.search(r'^name\s*=\s*"([^"]+)"', block, re.M))]
    if (manifest.parent / "src/main.rs").is_file() and 'path = "src/main.rs"' not in text:
        named.append(re.search(r'^name\s*=\s*"([^"]+)"', text, re.M)[1])
    programs.update(named)
for name in sorted(programs - set(SHIPPED) - NOT_SHIPPED):
    fail(f"crates: the program {name} is new: add it to SHIPPED or NOT_SHIPPED in scripts/rust/packaging-check.py")
for name in sorted(set(SHIPPED) - programs):
    fail(f"crates: no crate makes {name}")

build = read("scripts/build-release.sh")
for name in SHIPPED:
    if f" {name}\"" not in build:
        fail(f"scripts/build-release.sh doesn't compile {name}")
for name in ["wittymediaserver", "wittymediaserver-connect"]:
    if f'cp "$programs/{name}$ext" "$out/bin/"' not in build:
        fail(f"scripts/build-release.sh doesn't put {name} in bin")
    if name not in read("Dockerfile"):
        fail(f"Dockerfile doesn't build {name}")
if 'cp "$programs/wittymediaserver-tray$ext"' not in build:
    fail("scripts/build-release.sh doesn't bring the tray app")
if "wittymediaserver-uninstall" not in build:
    fail("scripts/build-release.sh doesn't bring the uninstaller")

# Each way of installing copies only what it names: these are the lines that bring bin, with the server and helpers.
RECIPES = {
    "install.sh (archives)": ("packaging/install.sh", r'cp -R "\$HERE/bin"'),
    "deb and rpm": ("packaging/linux/nfpm.yaml", r"\$\{STAGE\}/bin/"),
    "MSI": ("packaging/windows/WittyMediaServer.wxs", r"bin\\\*\*"),
    "pkg (the app, with its Helpers)": ("packaging/macos/build-pkg.sh", r'cp -R "\$STAGE/WittyMediaServer\.app"'),
    "Mac app": ("scripts/build-release.sh", r'mv "\$out/bin"/\* "\$app/Helpers/"'),
    "FreeBSD pkg": ("packaging/freebsd/build-pkg.sh", r'cp -R "\$STAGE/bin"'),
    "AppImage": ("packaging/linux/appimage/build-appimage.sh", r'cp -R "\$STAGE_DIR/\."'),
    "Flatpak (staged)": ("packaging/linux/flatpak/build-flatpak.sh", r'cp -R "\$STAGE_DIR/\."'),
    "Flatpak (installed)": ("packaging/linux/flatpak/com.wittywilla.WittyMediaServer.yaml", r"cp -R bin "),
    "snap": ("packaging/linux/snap/build-snap.sh", r'cp -R "\$STAGE_DIR/bin"'),
    "Docker image": ("Dockerfile", r"COPY --from=build /out/ /usr/local/bin/"),
}
for recipe, (path, pattern) in RECIPES.items():
    if not re.search(pattern, read(path)):
        fail(f"{recipe}: {path} doesn't copy the programs (looked for {pattern})")

for text in problems:
    print(text)
if problems:
    print(f"{len(problems)} problem(s)", file=sys.stderr)
    sys.exit(1)
print(f"ok: downloads are pinned, and {len(RECIPES)} ways of installing bring {', '.join(SHIPPED)}")
