#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# The clips the NAS playback checks play (nas-playback.sh on every pull request, nas-rig.sh at night), made
# with the image's own FFmpeg under <folder>/Movies. Sourced:  . scripts/test/nas-clips.sh; nas_clips <image> <folder>
#
#   NAS Test   MPEG-2 720p + AC-3, 90 s (converted)
#   Kilo       H.264 + AAC in MP4, 180 s, flash and beep every 2 s (direct)
#   Lima       MPEG-2 + AC-3 in Matroska, 180 s, flash and beep (converted)
#   Mike       open-GOP H.264 + E-AC-3 5.1, 24 fps, 90 s
#   Nova       HEVC 10-bit + E-AC-3 5.1, 90 s (converted for a browser without HEVC)
#   Oslo       H.264 + AC-3 5.1, sound from 0.5 s, 90 s (remux)
#   Pluto      HEVC 10-bit HDR10, 90 s (converted and tone-mapped)
nas_clips() {
  local img=${1:?image} media_dir=${2:?folder} clip title ext opts sync_v sync_a start_v x265
  # A clip no browser plays as it is (MPEG-2 in Matroska, AC-3 sound), so the server converts it:
  # 90 seconds of 720p, made with the image's own FFmpeg.
  mkdir -p "$media_dir/Movies/NAS Test (2024)"
  chmod -R a+rwx "$media_dir"
  docker run --rm --entrypoint ffmpeg -v "$media_dir/Movies/NAS Test (2024)":/out "$img" -v error -y \
    -f lavfi -i testsrc2=size=1280x720:rate=25 -f lavfi -i sine=frequency=440:sample_rate=48000 -t 90 \
    -c:v mpeg2video -q:v 4 -g 12 -c:a ac3 -b:a 192k "/out/NAS Test (2024).mkv" || { echo "FAIL: could not make the clip"; return 1; }
  # Two A/V sync clips: the middle of the picture flashes white and a 1 kHz tone beeps at the same instant
  # every 2 s. One the browser plays as it is (H.264 and AAC in MP4), one the server converts (MPEG-2, AC-3).
  sync_v="testsrc2=s=1280x720:r=30,drawbox=x=320:y=180:w=640:h=360:color=black:t=fill,drawbox=x=320:y=180:w=640:h=360:color=white:t=fill:enable='lt(mod(t,2),0.1)'"
  sync_a="aevalsrc='if(lt(mod(t,2),0.05),0.8*sin(2*PI*1000*t),0)':s=48000:c=stereo"
  for clip in "Kilo (2020)|mp4|-c:v libx264 -preset veryfast -g 60 -pix_fmt yuv420p -c:a aac -b:a 160k -movflags +faststart" "Lima (2020)|mkv|-c:v mpeg2video -q:v 3 -g 15 -c:a ac3 -b:a 192k"; do
    IFS='|' read -r title ext opts <<<"$clip"
    mkdir -p "$media_dir/Movies/$title" && chmod a+rwx "$media_dir/Movies/$title"
    # shellcheck disable=SC2086
    docker run --rm --entrypoint ffmpeg -v "$media_dir/Movies/$title":/out "$img" -v error -y -f lavfi -i "$sync_v" -f lavfi -i "$sync_a" -t 180 $opts "/out/$title.$ext" || { echo "FAIL: could not make $title"; return 1; }
  done
  # The same at 24 fps (each flash on a frame) in the shapes real libraries have, for the start test:
  # open-GOP H.264 with E-AC-3 5.1 (Blu-ray style), HEVC 10-bit, sound that starts 0.5 s after the
  # picture, and HEVC 10-bit HDR10, which is tone-mapped (0.8.5 mapped it through Vulkan in software,
  # and HDR films never started on a NAS).
  start_v="testsrc2=s=1280x720:r=24,drawbox=x=320:y=180:w=640:h=360:color=black:t=fill,drawbox=x=320:y=180:w=640:h=360:color=white:t=fill:enable='lt(mod(t,2),0.1)'"
  x265="-c:v libx265 -preset ultrafast -x265-params log-level=error:keyint=96"
  for clip in "Mike (2020)|mkv|-c:v libx264 -preset veryfast -x264-params open-gop=1:keyint=48:min-keyint=48:bluray-compat=1 -pix_fmt yuv420p -ac 6 -c:a eac3 -b:a 384k" \
    "Nova (2020)|mkv|$x265 -pix_fmt yuv420p10le -ac 6 -c:a eac3 -b:a 384k" \
    "Oslo (2020)|mkv|-c:v libx264 -preset veryfast -g 48 -pix_fmt yuv420p -ac 6 -c:a ac3 -b:a 384k -af atrim=start=0.5,asetpts=PTS-STARTPTS+0.5/TB" \
    "Pluto (2020)|mkv|$x265:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:hdr10=1:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400 -pix_fmt yuv420p10le -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -c:a aac -b:a 160k"; do
    IFS='|' read -r title ext opts <<<"$clip"
    mkdir -p "$media_dir/Movies/$title" && chmod a+rwx "$media_dir/Movies/$title"
    # shellcheck disable=SC2086
    docker run --rm --entrypoint ffmpeg -v "$media_dir/Movies/$title":/out "$img" -v error -y -f lavfi -i "$start_v" -f lavfi -i "$sync_a" -t 90 $opts "/out/$title.$ext" || { echo "FAIL: could not make $title"; return 1; }
  done
}
