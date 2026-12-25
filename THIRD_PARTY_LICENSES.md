# Third-party notices

WittyMediaServer (AGPL-3.0-or-later, see LICENSE and NOTICE) bundles or depends on the following open-source components.

**Settings, About** lists every library in the program you're running, with its version, license and full license
text. That list is made from what's really compiled in (`crates/wms-diag/data/libraries.json`), and this file is the summary of it.

## Bundled in release archives / the Docker image

| Component | Licence | Notes |
|---|---|---|
| **FFmpeg** (`bin/ffmpeg`, `bin/ffprobe`) | GPL-2.0-or-later (builds include libx264) | Run as a separate process for probing, transcoding and stills. Windows/Linux builds from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds); macOS builds from [ffmpeg.martin-riedl.de](https://ffmpeg.martin-riedl.de); FreeBSD built from source by `scripts/build-ffmpeg-static.sh`. The Docker image on x86-64 builds FFmpeg from WittyMedia's shared recipe (`scripts/ffmpeg/`, GPL-3.0-or-later, libraries below); on other processors it uses Debian's `ffmpeg` package (GPL-2.0-or-later, with x264 and x265). Source: <https://ffmpeg.org>. If you need an LGPL-only deployment, point `WMS_FFMPEG` at an LGPL build with `libopenh264` or a hardware encoder; nothing in WittyMediaServer requires GPL components. |
| libx264 (inside FFmpeg) | GPL-2.0-or-later | <https://www.videolan.org/developers/x264.html> |
| LAME, Opus (inside FFmpeg) | LGPL-2.1 / BSD-3-Clause | |
| zlib 1.4 (inside the recipe's FFmpeg) | Zlib | <https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.gz> |
| bzip2 1.0.8 (inside the recipe's FFmpeg) | bzip2-1.0.6 | <https://sourceware.org/pub/bzip2/bzip2-1.0.8.tar.gz> |
| xz 5.8.5 (inside the recipe's FFmpeg) | 0BSD | <https://github.com/tukaani-project/xz/releases/download/v5.8.5/xz-5.8.5.tar.xz> |
| libxml2 2.15.4 (inside the recipe's FFmpeg) | MIT | <https://download.gnome.org/sources/libxml2/2.15/libxml2-2.15.4.tar.xz> |
| freetype 2.15.0 (inside the recipe's FFmpeg) | FTL | <https://download.savannah.gnu.org/releases/freetype/freetype-2.15.0.tar.xz> |
| fribidi 1.0.18 (inside the recipe's FFmpeg) | LGPL-2.1-or-later | <https://github.com/fribidi/fribidi/releases/download/v1.0.18/fribidi-1.0.18.tar.xz> |
| harfbuzz 15.2.0 (inside the recipe's FFmpeg) | MIT | <https://github.com/harfbuzz/harfbuzz/releases/download/15.2.0/harfbuzz-15.2.0.tar.xz> |
| fontconfig 2.18.4 (inside the recipe's FFmpeg) | HPND-sell-variant | <https://gitlab.freedesktop.org/api/v4/projects/890/packages/generic/fontconfig/2.18.4/fontconfig-2.18.4.tar.xz> |
| libass 0.17.5 (inside the recipe's FFmpeg) | ISC | <https://github.com/libass/libass/releases/download/0.17.5/libass-0.17.5.tar.xz> |
| zvbi 0.2.47 (inside the recipe's FFmpeg) | LGPL-2.0-or-later | <https://github.com/zapping-vbi/zvbi/archive/refs/tags/v0.2.47.tar.gz> |
| davs2 1.7 (inside the recipe's FFmpeg) | GPL-2.0-or-later | <https://github.com/pkuvcl/davs2/archive/refs/tags/1.7.tar.gz> |
| libaribcaption 1.1.2 (inside the recipe's FFmpeg) | MIT | <https://github.com/xqq/libaribcaption/archive/refs/tags/v1.1.2.tar.gz> |
| dav1d 1.5.5 (inside the recipe's FFmpeg) | BSD-2-Clause | <https://code.videolan.org/videolan/dav1d/-/archive/1.5.5/dav1d-1.5.5.tar.gz> |
| libvpx 1.17.0 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://github.com/webmproject/libvpx/archive/refs/tags/v1.17.0.tar.gz> |
| uavs3d 1.2 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://github.com/uavs3/uavs3d/archive/refs/tags/1.2.tar.gz> |
| xevd 0.8.0 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://github.com/mpeg5/xevd/archive/refs/tags/v0.8.0.tar.gz> |
| highway 1.4.0 (inside the recipe's FFmpeg) | Apache-2.0 OR BSD-3-Clause | <https://github.com/google/highway/archive/refs/tags/1.4.0.tar.gz> |
| brotli 1.2.0 (inside the recipe's FFmpeg) | MIT | <https://github.com/google/brotli/archive/refs/tags/v1.2.0.tar.gz> |
| lcms2 2.19.1 (inside the recipe's FFmpeg) | MIT | <https://github.com/mm2/Little-CMS/releases/download/lcms2.19.1/lcms2-2.19.1.tar.gz> |
| libjxl 0.12.0 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://github.com/libjxl/libjxl/archive/refs/tags/v0.12.0.tar.gz> |
| libopenmpt 0.8.11 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://lib.openmpt.org/files/libopenmpt/src/libopenmpt-0.8.11+release.autotools.tar.gz> |
| game-music-emu 0.6.6 (inside the recipe's FFmpeg) | LGPL-2.1-or-later | <https://github.com/libgme/game-music-emu/archive/refs/tags/0.6.6.tar.gz> |
| codec2 1.2.0 (inside the recipe's FFmpeg) | LGPL-2.1-only | <https://github.com/drowe67/codec2/archive/refs/tags/1.2.0.tar.gz> |
| zimg 3.0.6 (inside the recipe's FFmpeg) | WTFPL | <https://github.com/sekrit-twc/zimg/archive/refs/tags/release-3.0.6.tar.gz> |
| libogg 1.3.6 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://downloads.xiph.org/releases/ogg/libogg-1.3.6.tar.gz> |
| libvorbis 1.3.7 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://downloads.xiph.org/releases/vorbis/libvorbis-1.3.7.tar.gz> |
| opus 1.6.1 (inside the recipe's FFmpeg) | BSD-3-Clause | <https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz> |
| lame 4.1 (inside the recipe's FFmpeg) | LGPL-2.0-or-later | <https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz> |
| libdrm 2.4.134 (inside the recipe's FFmpeg) | MIT | <https://dri.freedesktop.org/libdrm/libdrm-2.4.134.tar.xz> |
| libva 2.24.1 (inside the recipe's FFmpeg) | MIT | <https://github.com/intel/libva/releases/download/2.24.1/libva-2.24.1.tar.bz2> |
| Vulkan-Headers 1.4.369 (inside the recipe's FFmpeg) | Apache-2.0 OR MIT | <https://github.com/KhronosGroup/Vulkan-Headers/archive/refs/tags/v1.4.369.tar.gz> |
| x264 b35605ace3dd (inside the recipe's FFmpeg) | GPL-2.0-or-later | <https://code.videolan.org/videolan/x264.git> |
| x265 4.2 (inside the recipe's FFmpeg) | GPL-2.0-or-later | <https://bitbucket.org/multicoreware/x265_git/downloads/x265_4.2.tar.gz> |
| SVT-AV1 4.3.0 (inside the recipe's FFmpeg) | BSD-3-Clause-Clear AND AOM Patent License 1.0 | <https://gitlab.com/AOMediaCodec/SVT-AV1/-/archive/v4.3.0/SVT-AV1-v4.3.0.tar.gz> |
| mbedtls 3.6.8 (inside the recipe's FFmpeg) | Apache-2.0 OR GPL-2.0-or-later | <https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.8/mbedtls-3.6.8.tar.bz2> |
| srt 1.5.7 (inside the recipe's FFmpeg) | MPL-2.0 | <https://github.com/Haivision/srt/archive/refs/tags/v1.5.7.tar.gz> |
| nv-codec-headers 13.0.19.1 (inside the recipe's FFmpeg) | MIT | <https://github.com/FFmpeg/nv-codec-headers/archive/refs/tags/n13.0.19.1.tar.gz> |
| amf-headers 1.5.3 (inside the recipe's FFmpeg) | MIT | <https://github.com/GPUOpen-LibrariesAndSDKs/AMF/releases/download/v1.5.3/AMF-headers-v1.5.3.tar.gz> |
| libvpl 2023.4.0 (inside the recipe's FFmpeg) | MIT | <https://github.com/intel/libvpl/archive/refs/tags/v2023.4.0.tar.gz> |
| GCC runtime libraries, inside the recipe's FFmpeg | GPL-3.0 with the GCC Runtime Library Exception | <https://gcc.gnu.org> |
| Mesa VA-API drivers (Docker image, amd64) | MIT | AMD hardware transcoding. From Debian's `mesa-va-drivers`. <https://mesa3d.org> |
| Intel media driver, with its encoding kernels (Docker image, amd64) | MIT; the kernels are redistributable binaries without source | Intel hardware transcoding, Broadwell and newer. From Debian's `intel-media-va-driver-non-free`, in its non-free section. <https://github.com/intel/media-driver> |
| i965 VA-API driver and its shaders (Docker image, amd64) | MIT | Older Intel graphics. From Debian's `i965-va-driver-shaders`. <https://github.com/intel/intel-vaapi-driver> |
| Intel oneVPL GPU runtime (Docker image, amd64) | MIT | Quick Sync. From Debian's `libmfx-gen1.2`. <https://github.com/intel/vpl-gpu-rt> |
| vainfo (Docker image, amd64) | MIT | For checking the graphics by hand. <https://github.com/intel/libva-utils> |

## Connected to, never included

| Component | Licence | Notes |
|---|---|---|
| **A separate transcode manager** (server and nodes) | Proprietary: its own licence terms | Not bundled, downloaded or run by this project. Library transcoding can connect to a copy someone installs themselves, over its HTTP API, if they turn that on. Whoever installs it agrees to its terms. No code or plugin from it (its plugins are GPL-3.0) is included. See [docs/LIBRARY-TRANSCODING.md](docs/LIBRARY-TRANSCODING.md). |

## Fonts

| Component | Licence | Notes |
|---|---|---|
| **Inter** 4.1 (`web/public/fonts`, `crates/witty-icons/fonts`) | SIL Open Font License 1.1 (`web/public/fonts/Inter-OFL.txt`) | The web client's font, served by the server, and the outlines `crates/witty-icons` draws the brand name and other words in pictures with. Copyright (c) 2016 The Inter Project Authors. <https://github.com/rsms/inter> |
| **Nunito**, **Source Sans 3**, **Source Serif 4**, **JetBrains Mono** (variable, Latin subset, `web/public/fonts`) | SIL Open Font License 1.1 (`Nunito-OFL.txt`, `SourceSans3-OFL.txt`, `SourceSerif4-OFL.txt`, `JetBrainsMono-OFL.txt` beside the fonts) | The type sets of the looks (rounded, humanist, serif, mono), served by the server so a look never depends on a font being installed. Taken from the Fontsource packages of each project. Copyright the Nunito Project Authors, Adobe (Source Sans and Source Serif), and the JetBrains Mono Project Authors. |
| **Witty Narrow**, **Witty Mono**, **Witty Serif** (`web/public/fonts`) | SIL Open Font License 1.1 (`Witty-guide-OFL.txt` beside the fonts) | The fonts of the TV guide's looks, made from the Noto fonts. Copyright the Noto Project Authors. |

## Rust libraries (statically linked)

Every Rust crate in the programs, with its version, licence and licence text, is in
`crates/wms-diag/data/libraries.json`; **Settings, About** shows it. `deny.toml` says which licences are allowed.

## SID and AdLib tunes

| Library | Licence | Source |
|---|---|---|
| **resid-rs** (a port of reSID) and its Sun square root routine | GPL-3.0; Sun's permissive notice (see `NOTICE`) | <https://github.com/binaryfields/resid-rs> |
| **mos6510** | MIT or Apache-2.0 | <https://github.com/aovestdipaperino/mos6510> |
| **opal_nrp** | MIT | <https://github.com/nrp-foundry/opal_nrp> |

A program with resid-rs in it is under version 3 of the AGPL exactly. It is left out with `default-features = false` on
`wms-tunes` in `Cargo.toml`; SID tunes then aren't played.

## Peer-to-peer connections

When turned on, [private connections](docs/P2P.md) talk to other people's computers: public nodes and relays. They are
not part of this software and nothing of theirs is bundled. [docs/REMOTE.md](docs/REMOTE.md#private-connections) says
what they see.

## Modules

No module's code is in the server. Each one is passed on by itself, and carries the licenses of the libraries in its
programs in `THIRD-PARTY-NOTICES.txt`, which the server shows at `GET /api/modules/{id}/notices`.

## Game PCs

None of these is in the server's release, and no code from them is in WittyMediaServer. See `docs/GAME-RIGS.md`.

| Program | License | How it's used |
|---|---|---|
| **WittyCouch Host** | **AGPL-3.0-or-later**, with Moonlight-derived parts under **GPL-3.0** | A separate program, installed separately, that the server starts and talks to over pipes. Built from the WittyCouchHost repository, with its complete source offered beside each release |
| [moonlight-common-c](https://github.com/moonlight-stream/moonlight-common-c) | GPL-3.0 | Moonlight's streaming core, inside WittyCouch Host |
| [ENet](https://github.com/cgutman/enet), [nanors](https://github.com/sleepybishop/nanors) | MIT | Inside moonlight-common-c |
| [Mbed TLS](https://github.com/Mbed-TLS/mbedtls) | Apache-2.0 (it's dual-licensed; this is the license chosen) | Inside WittyCouch Host |
| [Sunshine](https://github.com/LizardByte/Sunshine) | GPL-3.0 | Installed by whoever owns the PC. Reached over its network protocols only |
| [Moonlight's apps](https://moonlight-stream.org) | GPL-3.0 | Installed by each person on their device, as a fallback. Started as a separate program where the device allows that |

## Games

Libretro cores are **not bundled**. An administrator installs each one on request from the libretro
project's build server, and it stays a separate file, loaded only by the separate runner. Each core's
licence is shown before it is installed; they include GPL-2.0, GPL-3.0, AGPL-3.0, MPL-2.0, MIT and Zlib.
Cores with non-commercial licences are never offered. RetroArch (GPL-3.0) is not bundled, and its
cores folder is read if present. See `docs/GAMING.md` and `docs/WITTYRETROARCH.md`.

No game or BIOS files are bundled, downloaded or linked.

### Game metadata

None of this is in the repository or in a release. Each server fetches it for itself while it runs, from the sources its owner leaves on,
and each game's page credits what it shows.

| Source | Terms | Notes |
|---|---|---|
| [libretro database](https://github.com/libretro/libretro-database) | CC BY-SA 4.0 | Lists downloaded to the server's cache. Built by its contributors from No-Intro, Redump, GameTDB and others |
| [libretro thumbnails](https://github.com/libretro-thumbnails/libretro-thumbnails) | No licence stated | Pictures are their publishers'. Fetched to the owner's own server only, on by default, with its own switch |
| [Wikidata](https://www.wikidata.org) | CC0 | |
| [Wikipedia](https://www.wikipedia.org) | CC BY-SA 4.0 | Summaries, linked to their articles |
| [IGDB](https://www.igdb.com) | IGDB and Twitch terms | With the owner's own key |
| [ScreenScraper](https://www.screenscraper.fr) | CC BY-NC-SA 4.0 | With the owner's own account. For free software only |
| [RAWG](https://rawg.io) | RAWG API terms | With the owner's own key. Linked on every page showing its data |
| [TheGamesDB](https://thegamesdb.net) | No written terms | With the owner's own key |

The reader for the libretro database's files is our own, written from its published format.

## Internet radio

Station details come from [Radio Browser](https://www.radio-browser.info/), a free community database reached through
its public API, which its operators offer for free use without guarantee. Nothing from it is bundled: an administrator's
search reads it at the time. Its server software is AGPL-3.0 and is not used or included here. Station names and logos
belong to their stations.

## Web client (bundled into the binary)

| Package | Licence |
|---|---|
| React, React DOM | MIT |
| react-router-dom | MIT |
| hls.js | Apache-2.0 |
| Ruffle (@ruffle-rs/ruffle; the Flash player, loaded only when a Flash movie is played) | MIT OR Apache-2.0 |
| Some interface icons in `web/src/icons.tsx` follow the shapes of Material Icons | Apache-2.0 |
| The map's outline of the world's land (`web/public/world-land.txt`, loaded only when the photo map is opened), made from [Natural Earth](https://www.naturalearthdata.com) 1:110m land via world-atlas (ISC) | Public domain |
| pdf.js (pdfjs-dist; loaded only when a PDF is opened) | Apache-2.0 |
| pdf.js's image decoders and colour profile, fetched only when a PDF needs them: OpenJPEG (BSD-2-Clause), PDFium's JBIG2 (BSD-3-Clause), qcms (MIT), CGATS001Compat ICC profile (CC0) | As listed |
| Vite, Rolldown, TypeScript (build only) | MIT / Apache-2.0 |

## Metadata services

**The Movie Database (TMDB)** — optional. "This product uses the TMDB API but
is not endorsed or certified by TMDB." <https://www.themoviedb.org>

Audio CDs are identified with [MusicBrainz](https://musicbrainz.org), whose core data is CC0, and their covers come from the
[Cover Art Archive](https://coverartarchive.org); the pictures belong to their owners. Only a disc's table of contents is sent.

## Audio CDs

WittyCD is an original implementation with no third-party code. It contains no code from libcdio, cdparanoia,
cdrdao or any other GPL library, and its FLAC and LZMA code is its own, written from the published formats.
**TheTVDB** — optional. Metadata provided by TheTVDB. <https://thetvdb.com>

**TVmaze** — on by default. CC BY-SA 4.0. <https://www.tvmaze.com>

**AniList** — for Anime libraries. <https://anilist.co>

**Free Dictionary API** — when someone presses Define in a reader. It publishes no terms.
<https://dictionaryapi.dev>

**Apple Podcasts directory** — when an administrator searches for a podcast.

None of these is associated with, or endorses, WittyMediaServer. Their terms apply to their data.
*Settings → Legal → Privacy* in the app says what each one receives.

## DVD-Video

The DVD navigator, IFO parser, command VM and sub-picture decoder are original
implementations written from the publicly documented DVD-Video structure. No
code from libdvdnav/libdvdread or any proprietary player is included, and no
CSS decryption is performed.

## WittyMediaPlayer (a separate desktop app, in its own repository)

Its release is its own folder, with the full texts in its `licenses/` folder. It's not part of the server's
archives or Docker image.

| Component | Licence | Notes |
|---|---|---|
| **Qt 6.10** (Core, Gui, Widgets, Multimedia) | LGPL-3.0 | Shared libraries beside the program, so they can be replaced. Source: <https://download.qt.io/official_releases/qt/6.10/>. |
| **FFmpeg 8.1** (avcodec, avformat, avfilter, avutil, swresample, swscale) | LGPL-3.0-or-later | Shared libraries, built by its `scripts/setup-toolchain.sh` with no GPL or non-free parts, no network code, and no `libbluray`, `libdvdread` or `libdvdnav`. Source: <https://ffmpeg.org/releases/ffmpeg-8.1.tar.xz>, with a copy to go beside each release. |
| zlib 1.3.1 (inside FFmpeg) | Zlib | <https://zlib.net> |
| LAME 3.100 (inside FFmpeg) | LGPL-2.0-or-later | Writes MP3 when copying CDs. Source goes with each release. <https://lame.sourceforge.io> |
| Opus 1.5.2, libvorbis 1.3.7, libogg 1.3.5 (inside FFmpeg) | BSD-3-Clause | Write Opus and Ogg Vorbis when copying CDs. <https://xiph.org> |
| GCC runtime libraries | GPL-3.0 with the GCC Runtime Library Exception | Allowed to ship with programs under any licence. |
| mingw-w64 winpthreads | MIT and BSD | |
| Go standard library (in the helper) | BSD-3-Clause | |

**VLC and libVLC** (VideoLAN and the VLC contributors, LGPL-2.1-or-later, <https://www.videolan.org>) are an option in its
Settings. It loads them at run time from a VLC already on the computer, and no part of VLC ships with it.

**MusicBrainz and the Cover Art Archive** supply CD names and covers, only when someone presses **Look up names**. Their data
isn't shipped.

**LRCLIB** (<https://lrclib.net>, its server is MIT licensed) supplies timed lyrics, and **Musixmatch** does with your own key, only if the owner
turns online lyrics on. **Wikipedia** and **Wikimedia Commons** supply artist biographies (CC BY-SA 4.0, credited on the artist's page) and photos
(each with its own licence, linked from its article), only if the owner turns online music information on. None of it is shipped, and lyrics belong to their
writers.

Not shipped, used only for building or testing it: MinGW GCC, CMake, Ninja and NASM, and a general LGPL FFmpeg
that makes the tests' short clips.

## Optional programs, not included

These aren't part of this server or its packages. If one is installed on the same machine, the server uses it.

| Program | License | What for |
|---|---|---|
| DjVuLibre (`ddjvu`, `djvused`) | GPL-2.0 | Drawing the pages of DjVu books. Without it they're listed and can be downloaded. |
