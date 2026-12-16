#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# The live A/V suite's test broadcasts (README.md). Each is a test card whose middle flashes white while a 1 kHz tone
# beeps, at the same instant about every 1.7 s (not a whole second, so an error of a whole period can't pass for in step),
# with a frame counter, made like a broadcaster's: long groups of pictures, interlaced where TV is, and multiplexed
# with the picture sent ahead of its sound (bcast mux). The break is a commercial as a splice brings one in: another
# size, frame rate and sound layout, other PIDs, and no sound for its first half second.
#
#   scripts/test/liveav/broadcasts.sh <ffmpeg> <bcast> <out folder> [all]     (without "all": the two the pull request check uses)
set -euo pipefail
ff=${1:?ffmpeg} bc=${2:?bcast} out=${3:?out folder} set=${4:-fast}
mkdir -p "$out"
font=
for f in /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf /System/Library/Fonts/Supplemental/Arial.ttf C:/Windows/Fonts/arial.ttf; do [ -f "$f" ] && font=$f && break; done
SECS=${LIVEAV_SECS:-150}

# The period is a whole number of pictures at the broadcast's rate (1.7 s, to the nearest picture), and the flash starts
# with a picture, so each beep starts exactly when the picture with the flash starts. A period of 1.7 s on the dot
# would start each flash on the first picture after its beep: up to a picture late (33 ms at 29.97), creeping 1.7 ms
# further each period until it wraps, which read as sound up to 33 ms ahead that no player had made.
# frames <rate> <seconds>: that many seconds in pictures, to the nearest one (at least one).
frames() { awk -v r="$1" -v s="$2" 'BEGIN { split(r, a, "/"); f = a[1] / (a[2] ? a[2] : 1); n = int(s * f + 0.5); print (n < 1 ? 1 : n) }'; }
# period <rate>: the period in seconds, as an expression FFmpeg works out (102*1001/60000 at 59.94).
period() { local num=${1%/*} den=1; [[ $1 == */* ]] && den=${1#*/}; echo "$(frames "$1" 1.7)*$den/$num"; }

# card <w> <h> <rate>: the picture, flashing for the period's first 80 ms (to the nearest picture); tone <layout>
# <rate>: the sound, beeping for the period's first 50 ms.
card() {
  local w=$1 h=$2 r=$3 text=
  [ -n "$font" ] && text=",drawtext=fontfile='$(printf %s "$font" | sed 's/:/\\:/g')':text='%{n}':x=w/40:y=h/20:fontsize=h/8:fontcolor=yellow:box=1:boxcolor=black"
  echo "testsrc2=size=${w}x${h}:rate=$r,drawbox=x=iw/3:y=ih*0.28:w=iw/3:h=ih*0.44:color=black:t=fill,drawbox=x=iw/3:y=ih*0.28:w=iw/3:h=ih*0.44:color=white:t=fill:enable='lt(mod(n\,$(frames "$r" 1.7))\,$(frames "$r" 0.08))'$text"
}
tone() { echo "aevalsrc='if(lt(mod(t\,$(period "$2"))\,0.05)\,0.8*sin(2*PI*1000*t)\,0)':s=48000:c=$1"; }

# make <name> <lead s> <video and audio arguments...>: encode, then send the picture ahead.
make() {
  local name=$1 lead=$2; shift 2
  [ -s "$out/$name.ts" ] && return
  "$ff" -hide_banner -loglevel error -y "$@" -f mpegts -muxdelay 0.7 "$out/$name.raw.ts"
  "$bc" mux -lead "$lead" "$out/$name.raw.ts" "$out/$name.ts"
  rm -f "$out/$name.raw.ts"
  echo "$name.ts"
}

# 720p at 59.94, H.264 with a 2 s group of pictures, AAC 5.1 (the break's stereo is a change of layout), the picture a
# second ahead.
make h264-720p5994 1.0 -f lavfi -i "$(card 1280 720 60000/1001)" -f lavfi -i "$(tone 5.1 60000/1001)" -t "$SECS" \
  -c:v libx264 -preset veryfast -b:v 3M -maxrate 4M -bufsize 4M -g 120 -keyint_min 120 -sc_threshold 0 -bf 2 -pix_fmt yuv420p \
  -c:a aac -b:a 128k -mpegts_service_id 1
# 1080i at 29.97, MPEG-2 with a 2 s group, AC-3 5.1, the picture 0.8 s ahead (an ATSC 1.0 station).
make mpeg2-1080i2997 0.8 -f lavfi -i "$(card 1920 1080 30000/1001)" -f lavfi -i "$(tone 5.1 30000/1001)" -t "$SECS" \
  -c:v mpeg2video -b:v 8M -maxrate 10M -bufsize 4M -g 60 -bf 2 -flags +ildct+ilme -field_order tt -pix_fmt yuv420p \
  -c:a ac3 -b:a 384k -mpegts_service_id 1
if [ "$set" = all ]; then
  # 576i at 25, H.264 with a 5 s group, MP2 stereo, the picture 1.5 s ahead (a DVB-T station).
  make h264-576i25 1.5 -f lavfi -i "$(card 720 576 25)" -f lavfi -i "$(tone stereo 25)" -t "$SECS" \
    -c:v libx264 -preset veryfast -b:v 2M -g 125 -keyint_min 125 -sc_threshold 0 -bf 2 -flags +ildct+ilme -x264opts tff=1 -pix_fmt yuv420p \
    -c:a mp2 -b:a 192k -mpegts_service_id 1
  # 720p at 50, H.264 with a 3 s group, AAC 5.1, the picture half a second ahead.
  make h264-720p50 0.5 -f lavfi -i "$(card 1280 720 50)" -f lavfi -i "$(tone 5.1 50)" -t "$SECS" \
    -c:v libx264 -preset veryfast -b:v 3M -g 150 -keyint_min 150 -sc_threshold 0 -bf 2 -pix_fmt yuv420p \
    -c:a aac -b:a 192k -mpegts_service_id 1
fi
# The commercial break: 480p at 29.97, stereo, other PIDs, sound from half a second in.
make break-480p2997 1.0 -f lavfi -i "$(card 854 480 30000/1001)" -f lavfi -i "$(tone stereo 30000/1001)" -t 30 -af atrim=start=0.5 \
  -c:v libx264 -preset veryfast -b:v 1500k -g 60 -sc_threshold 0 -bf 2 -pix_fmt yuv420p \
  -c:a aac -b:a 96k -mpegts_service_id 7 -mpegts_pmt_start_pid 0x0400 -mpegts_start_pid 0x0300
# The reference clip: the same card and tone as a plain file, played as it is: the measuring path's own delay.
if [ ! -s "$out/ref.mp4" ]; then
  "$ff" -hide_banner -loglevel error -y -f lavfi -i "$(card 1280 720 60000/1001)" -f lavfi -i "$(tone stereo 60000/1001)" -t 40 \
    -c:v libx264 -preset veryfast -g 60 -pix_fmt yuv420p -c:a aac -movflags +faststart "$out/ref.mp4"
  echo ref.mp4
fi
