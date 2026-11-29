#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Makes the smoke tests' media, as small as it can be: a 6-second film and three 4-second tracks
# made by FFmpeg, and one homebrew Game Boy game (Adjustris by tbsp, CC0 1.0, from its own
# release, checked against its SHA-256).
#   scripts/smoke/media.sh <folder>
set -euo pipefail
dir=${1:?where to make it}
mkdir -p "$dir/Movies/Smoke Film (2026)" "$dir/Music/Smoke Artist/Smoke Album" "$dir/Games/Game Boy"
ff() { ffmpeg -nostdin -hide_banner -loglevel error -y "$@"; }

film="$dir/Movies/Smoke Film (2026)/Smoke Film (2026).mp4"
# A film library takes anything under 5 MiB for a sample and leaves it out, so the picture is padded
# to a constant 2.5 Mbit/s: 20 seconds (long enough that a player's clock is still moving when a
# test looks twice), about 6.5 MB.
if [ "$(stat -c %s "$film" 2>/dev/null || echo 0)" -lt 5500000 ] || [ "$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$film" | cut -d. -f1)" -lt 20 ]; then
  ff -f lavfi -i testsrc2=size=640x360:rate=24:duration=20 -f lavfi -i sine=frequency=440:duration=20 \
    -c:v libx264 -preset ultrafast -pix_fmt yuv420p -b:v 2500k -minrate 2500k -maxrate 2500k -bufsize 1M -x264-params nal-hrd=cbr:filler=1 \
    -c:a aac -b:a 64k -movflags +faststart "$film"
fi

for i in 1 2 3; do
  t="$dir/Music/Smoke Artist/Smoke Album/0$i - Tone $i.mp3"
  [ -s "$t" ] || ff -f lavfi -i "sine=frequency=$((300 + i * 110)):duration=4" -c:a libmp3lame -b:a 64k \
    -metadata title="Tone $i" -metadata artist="Smoke Artist" -metadata album_artist="Smoke Artist" \
    -metadata album="Smoke Album" -metadata track="$i/3" -metadata date=2026 "$t"
done

# Songs to sing, for the karaoke test (web/scripts/test-karaoke.mjs). A "voice" at 1000 Hz in the middle, with 400 Hz on
# the left only and 600 Hz on the right only as the "music", so a test can hear whether the voice is in or out.
#   01 Middle Voice: nothing beside it, so karaoke has only the quick version, made as it plays.
#   02 With Parts: its voice and its music beside it as parts, which the server serves as the separated version.
#   03 One Side: mono, where the quick version has nothing to take out.
sing="$dir/Music/Smoke Singer/Sing Along"
mkdir -p "$sing"
song='[0:a]volume=0.25,asplit=2[v1][v2];[1:a]volume=0.25[l];[2:a]volume=0.25[r];[v1][l]amix=inputs=2:normalize=0[L];[v2][r]amix=inputs=2:normalize=0[R];[L][R]join=inputs=2:channel_layout=stereo'
tones() { echo -f lavfi -i "sine=frequency=1000:duration=$1" -f lavfi -i "sine=frequency=400:duration=$1" -f lavfi -i "sine=frequency=600:duration=$1"; }
[ -s "$sing/01 Middle Voice.flac" ] || ff $(tones 45) -filter_complex "$song" -c:a flac -metadata title="Middle Voice" -metadata artist="Smoke Singer" -metadata album_artist="Smoke Singer" -metadata album="Sing Along" -metadata track=1/3 "$sing/01 Middle Voice.flac"
[ -s "$sing/02 With Parts.flac" ] || ff $(tones 45) -filter_complex "$song" -c:a flac -metadata title="With Parts" -metadata artist="Smoke Singer" -metadata album_artist="Smoke Singer" -metadata album="Sing Along" -metadata track=2/3 "$sing/02 With Parts.flac"
[ -s "$sing/02 With Parts.vocals.flac" ] || ff -f lavfi -i "sine=frequency=1000:duration=45" -af "volume=0.25,pan=stereo|c0=c0|c1=c0" -c:a flac "$sing/02 With Parts.vocals.flac"
[ -s "$sing/02 With Parts.instrumental.flac" ] || ff -f lavfi -i "sine=frequency=400:duration=45" -f lavfi -i "sine=frequency=600:duration=45" -filter_complex "[0:a]volume=0.25[l];[1:a]volume=0.25[r];[l][r]join=inputs=2:channel_layout=stereo" -c:a flac "$sing/02 With Parts.instrumental.flac"
[ -s "$sing/03 One Side.flac" ] || ff -f lavfi -i "sine=frequency=1000:duration=30" -af volume=0.25 -ac 1 -c:a flac -metadata title="One Side" -metadata artist="Smoke Singer" -metadata album_artist="Smoke Singer" -metadata album="Sing Along" -metadata track=3/3 "$sing/03 One Side.flac"
# Words for the first, timed, so karaoke has lines to show (written for this test).
[ -s "$sing/01 Middle Voice.lrc" ] || printf '%s\n' '[00:01.00]One tone in the middle' '[00:06.00]One on either side' '[00:11.00]Take the middle out' '[00:16.00]And the sides abide' '[00:21.00]Bring it quietly back' '[00:26.00]A guide for the song' '[00:31.00]Bring it all the way back' '[00:36.00]And sing along' >"$sing/01 Middle Voice.lrc"

rom="$dir/Games/Game Boy/adjustris.gb"
sum=b6c8affe6d906419cfc99ff459718f33a1868af03254a2f65cea2a9430394712
if [ ! -s "$rom" ] || [ "$(sha256sum "$rom" | cut -d' ' -f1)" != $sum ]; then
  curl -fsSL --retry 4 -o "$rom.part" https://github.com/tbsp/Adjustris/releases/download/v1.1/adjustris.gb
  [ "$(sha256sum "$rom.part" | cut -d' ' -f1)" = $sum ] || { echo "adjustris.gb: not the expected file" >&2; exit 1; }
  mv "$rom.part" "$rom"
fi
find "$dir" -type f | sort
