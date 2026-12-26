# syntax=docker/dockerfile:1@sha256:4edf897a3ffa55b89f906fc8cc78afdb3f1834cc9c7083565e611a8a7d5fe99e
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Multi-stage build: web client -> the server (Rust, static) -> tiny runtime with FFmpeg.

# Build stages run on the build machine's own architecture and cross-compile,
# so multi-arch images (amd64, arm64, armv7) don't build under emulation.

# The app's WebAssembly, built here because the web stage has no Rust: the frame, from the WittyMediaSDK commit
# web/sdui-sdk.json pins, the visualizer and voice removal.
FROM --platform=$BUILDPLATFORM rust:1.100.1-slim-trixie@sha256:bdf548b9314415469f081d13981d641e7720fb716ca288af2006993cdf8fd819 AS frame
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git nodejs
WORKDIR /src/web
COPY web/sdui-sdk.json web/visualizer.json ./
COPY web/scripts/ ./scripts/
RUN node scripts/frame-wasm.mjs
# The music visualizer's WebAssembly, from the commit web/visualizer.json pins.
RUN node scripts/visualizer.mjs --wasm
# Voice removal for karaoke, from crates/witty-voice. Copied after the steps above, so a change to a crate doesn't
# build those again; cargo reads every crate of the workspace.
COPY Cargo.toml Cargo.lock rust-toolchain.toml /src/
COPY crates/ /src/crates/
COPY scripts/voice-wasm.mjs /src/scripts/
RUN node /src/scripts/voice-wasm.mjs
FROM --platform=$BUILDPLATFORM node:26-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json* ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY web/ ./
COPY --from=frame /src/web/.cache/wittyvisualizer/web/wasm ./.cache/wittyvisualizer/web/wasm
COPY --from=frame /src/web/.cache/wittyvisualizer/web/src ./.cache/wittyvisualizer/web/src
COPY --from=frame /src/web/.cache/wittyvisualizer/web/tsconfig.json ./.cache/wittyvisualizer/web/
COPY --from=frame /src/web/.cache/wittyvisualizer/dist ./.cache/wittyvisualizer/dist
COPY --from=frame /src/web/src/sdui/frame/pkg ./src/sdui/frame/pkg
COPY --from=frame /src/web/.cache/wittyvoice ./.cache/wittyvoice
# What it was built from: the build checks that the copy above is of these sources.
COPY Cargo.lock rust-toolchain.toml /src/
COPY crates/witty-voice/ /src/crates/witty-voice/
COPY crates/witty-voice-wasm/ /src/crates/witty-voice-wasm/
COPY scripts/voice-wasm.mjs /src/scripts/
# The legal notices' wording, shared with the server.
COPY internal/legal/ /src/internal/legal/
COPY crates/wms-diag/data/legal.json /src/crates/wms-diag/data/
# The guides become the in-app help.
COPY docs/ /src/docs/
COPY CHANGELOG.md SECURITY.md /src/
# The web build keeps only the changelog's newest releases for Help (web/vite.config.ts).
COPY scripts/changelog.mjs /src/scripts/
RUN npm run build:app

FROM --platform=$BUILDPLATFORM rust:1.100.1-slim-trixie@sha256:bdf548b9314415469f081d13981d641e7720fb716ca288af2006993cdf8fd819 AS build
ARG TARGETARCH TARGETVARIANT
# Zig is the C compiler and linker for whichever processor the image is for (SQLite and the cryptography are C).
RUN apt-get update && apt-get install -y --no-install-recommends python3-venv \
    && python3 -m venv /opt/zig && /opt/zig/bin/pip install --no-cache-dir ziglang==0.15.2 cargo-zigbuild==0.25.1
ENV PATH=/opt/zig/bin:$PATH
WORKDIR /src
COPY . .
COPY --from=web /src/web/dist-app ./web/dist-app
ARG VERSION=dev
# A build named by its date says so itself (scripts/set-version.sh).
RUN set -eu; \
    case "$VERSION" in *-testing.*|*-nightly.*) scripts/set-version.sh "${VERSION#v}" ;; esac; \
    case "$TARGETARCH${TARGETVARIANT:-}" in \
      amd64*) target=x86_64-unknown-linux-musl ;; \
      arm64*) target=aarch64-unknown-linux-musl ;; \
      armv7) target=armv7-unknown-linux-musleabihf ;; \
      *) echo "no image for $TARGETARCH${TARGETVARIANT:-}" >&2; exit 1 ;; \
    esac; \
    rustup target add "$target"; \
    mkdir /out; \
    for p in wms-server:wittymediaserver wittymediaserver-connect:wittymediaserver-connect; do \
      cargo zigbuild --release --locked --target "$target" -p "${p%:*}" --bin "${p#*:}"; \
      cp "target/$target/release/${p#*:}" /out/; \
    done

# FFmpeg from the shared recipe (scripts/ffmpeg/recipe.lock says for which images; an empty folder for the others,
# which then take Debian's). Built on the image's own Debian, so it needs nothing newer than the image has. The recipe
# brings its own Meson, as Debian's is too old for its libraries.
FROM debian:trixie-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2 AS ffmpeg
ARG TARGETARCH
COPY scripts/ffmpeg/ /src/scripts/ffmpeg/
RUN set -eux; \
    if grep '^RECIPE_FOR=' /src/scripts/ffmpeg/recipe.lock | grep -q "docker-linux-$TARGETARCH[ \"]"; then \
      apt-get update; \
      apt-get install -y --no-install-recommends build-essential clang nasm git curl ca-certificates xz-utils \
        pkg-config python3 cmake ninja-build autoconf automake libtool gperf m4; \
    fi; \
    FFMPEG_WORK=/tmp/ffmpeg /src/scripts/ffmpeg/recipe.sh /out --for "docker-linux-$TARGETARCH"

# Debian, as game cores are prebuilt for glibc: on Alpine the game runner can't even
# start, and a compatibility layer leaves several cores unable to load. libgl1 is
# linked by a few software-rendered cores that never use it.
FROM debian:trixie-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2
ARG TARGETARCH VERSION=dev
LABEL org.opencontainers.image.title="WittyMediaServer" \
      org.opencontainers.image.description="Your own media server: films, TV, music, photos, books, DVD and Blu-ray menus, and games" \
      org.opencontainers.image.source="https://github.com/wittywilla/WittyMediaServer" \
      org.opencontainers.image.documentation="https://github.com/wittywilla/WittyMediaServer/blob/master/docs/DOCKER.md" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later" \
      org.opencontainers.image.version="${VERSION}"
# Manuals, translations of programs' messages and changelogs are no use here. Each
# package's copyright file stays, as its licence asks.
RUN printf '%s\n' 'path-exclude /usr/share/doc/*' 'path-include /usr/share/doc/*/copyright' \
      'path-exclude /usr/share/man/*' 'path-exclude /usr/share/info/*' 'path-exclude /usr/share/lintian/*' \
      'path-exclude /usr/share/locale/*' 'path-include /usr/share/locale/locale.alias' \
      > /etc/dpkg/dpkg.cfg.d/wms-slim
# FFmpeg is the recipe's, or Debian's where recipe.lock doesn't name the image. Both have
# VA-API, Quick Sync and NVENC built in, but not the drivers they load. On amd64 (Intel and AMD graphics):
# mesa-va-drivers for AMD, Intel's media driver for 5th generation (Broadwell) and newer
# with its encoding kernels from non-free, i965 with its shaders for older chips, and
# the oneVPL runtime for Quick Sync. vainfo is for checking by hand. NVIDIA's libraries
# come from the host through the NVIDIA Container Toolkit, when the container starts.
# Games draw through Mesa, on every architecture: EGL and OpenGL (iris for Intel, radeonsi
# for AMD, panfrost and others on ARM boards, llvmpipe on the processor where there's no
# card) and Vulkan (anv, radv, lavapipe). Without libEGL, WittyPlay found no card at all,
# even with /dev/dri passed in, and GameCube and Wii couldn't use the processor's OpenGL.
COPY --from=ffmpeg /out/ /usr/local/lib/witty-ffmpeg/
# The recipe's FFmpeg brings no fonts with it, as Debian's package does: subtitles drawn into the picture need them.
RUN set -eux; \
    gpu=""; \
    if [ -x /usr/local/lib/witty-ffmpeg/ffmpeg ]; then \
      ffmpeg="fontconfig-config fonts-dejavu-core"; \
      ln -s ../lib/witty-ffmpeg/ffmpeg ../lib/witty-ffmpeg/ffprobe /usr/local/bin/; \
    else \
      ffmpeg="ffmpeg"; \
    fi; \
    mesa="libegl1 libegl-mesa0 libgles2 libgl1-mesa-dri libgbm1 mesa-vulkan-drivers"; \
    if [ "$TARGETARCH" = amd64 ]; then \
      sed -i 's/^Components: main$/Components: main non-free/' /etc/apt/sources.list.d/debian.sources; \
      gpu="mesa-va-drivers intel-media-va-driver-non-free i965-va-driver-shaders libmfx-gen1.2 vainfo"; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends $ffmpeg ca-certificates tzdata tini libgl1 $mesa $gpu; \
    rm -rf /var/lib/apt/lists/* /var/cache/debconf/*-old /var/log/apt /var/log/dpkg.log; \
    groupadd -g 1000 wms && useradd -u 1000 -g wms -m wms; \
    mkdir -p /config /media && chown wms:wms /config && chmod 0777 /config
COPY --from=build /out/ /usr/local/bin/
# It runs as 1000:1000, and any other user works (user: in compose): nothing needs a
# name in /etc/passwd, and /config is open to whoever runs it, so a new named volume
# works for any user too. The server makes its own folders inside it private.
# The graphics drivers keep a cache under XDG_CACHE_HOME, which has to be writable by
# that user, with a read-only root too.
ENV WITTY_DOCKER=1 \
    WITTY_DATA_DIR=/config \
    WITTY_LISTEN=:9797 \
    WITTY_P2P_PORT=9796 \
    WITTY_TRANSCODE_DIR=/config/transcode \
    XDG_CACHE_HOME=/config/cache/xdg \
    NVIDIA_DRIVER_CAPABILITIES=compute,video,utility,graphics
# 9796 is peer to peer (Settings → Remote Access), UDP and TCP: a fixed port, so compose files can publish it.
EXPOSE 9797 9796/tcp 9796/udp
VOLUME ["/config"]
USER wms
# The server checks itself, on the port in WITTY_LISTEN, so the image needs no HTTP client.
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 CMD ["wittymediaserver", "health"]
ENTRYPOINT ["/usr/bin/tini", "--", "wittymediaserver"]
CMD ["serve"]
