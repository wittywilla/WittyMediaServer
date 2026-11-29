#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Makes the codec matrix's samples into a folder, for a library of its own (a "videos" library for the films,
# a "commercials" library for the short ones), from FFmpeg's test picture and tone: the kinds the CI test
# (internal/server/codec_matrix_test.go) plays, which came from a scan of a real library. Nothing else is
# touched. A kind this FFmpeg can't make is left out, and said so.
#
#   scripts/codec-matrix/make-samples.sh <folder> [seconds]
#   FFMPEG="docker run --rm -v <folder>:<folder> --entrypoint ffmpeg <image>" scripts/codec-matrix/make-samples.sh <folder>
set -u
OUT=${1:?usage: make-samples.sh <folder> [seconds]}
SECS=${2:-90}
FF=${FFMPEG:-ffmpeg}
mkdir -p "$OUT/films" "$OUT/commercials"
OUT=$(cd "$OUT" && pwd)
made=0 skipped=0
# mk <films|commercials> <name> <ext> <size> <rate> <seconds> <output options...>
mk() {
  local where=$1 name=$2 ext=$3 size=$4 rate=$5 secs=$6; shift 6
  local dir="$OUT/$where"
  [ "$where" = films ] && dir="$OUT/films/$name (2020)" && mkdir -p "$dir"
  local p="$dir/$name.$ext"
  [ "$where" = films ] && p="$dir/$name (2020).$ext"
  # shellcheck disable=SC2086
  if $FF -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=$size:rate=$rate:duration=$secs" \
      -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=$secs" "$@" -t "$secs" "$p" </dev/null; then
    made=$((made + 1)); echo "made $where/$name"
  else
    skipped=$((skipped + 1)); rm -f "$p"; echo "skipped $name: this FFmpeg can't make it"
  fi
}
AV=(-map 0:v -map 1:a)
X264=(-c:v libx264 -preset veryfast)
X265=(-c:v libx265 -preset ultrafast -x265-params log-level=error:keyint=60)
S=$SECS
mk films h264-high-mp4-aac mp4 1920x1080 30 "$S" "${AV[@]}" "${X264[@]}" -profile:v high -pix_fmt yuv420p -c:a aac
mk films h264-opengop-mkv-eac3-51 mkv 1920x1080 24000/1001 "$S" "${AV[@]}" -c:v libx264 -preset veryfast -x264-params open-gop=1:keyint=48:min-keyint=48:scenecut=0 -pix_fmt yuv420p -ac 6 -c:a eac3
mk films h264-longgop-mkv-ac3 mkv 1920x1080 24000/1001 "$S" "${AV[@]}" "${X264[@]}" -g 360 -keyint_min 360 -sc_threshold 0 -pix_fmt yuv420p -ac 1 -c:a ac3
mk films h264-sd-anamorphic-mp4-ac3 mp4 720x480 30000/1001 "$S" "${AV[@]}" "${X264[@]}" -vf setsar=32/27 -pix_fmt yuv420p -ac 6 -c:a ac3
mk films h264-interlaced-ts-mp2 ts 1920x1080 30000/1001 "$S" "${AV[@]}" "${X264[@]}" -flags +ilme+ildct -x264-params tff=1 -g 15 -pix_fmt yuv420p -c:a mp2
mk films h264-high10-mkv mkv 1280x720 24 "$S" "${AV[@]}" "${X264[@]}" -pix_fmt yuv420p10le -c:a aac
mk films h264-noaudio-mp4 mp4 1280x720 30 "$S" -map 0:v "${X264[@]}" -pix_fmt yuv420p
mk films h264-multiaudio-mkv mkv 1920x1080 25 "$S" -map 0:v -map 1:a -map 1:a "${X264[@]}" -pix_fmt yuv420p -c:a:0 aac -c:a:1 ac3 -ac:a:1 6
mk films hevc-main10-mkv-aac mkv 1920x1080 24000/1001 "$S" "${AV[@]}" "${X265[@]}" -pix_fmt yuv420p10le -c:a aac
mk films hevc-main10-mkv-ac3-51-48fps mkv 1920x1080 48 "$S" "${AV[@]}" "${X265[@]}" -pix_fmt yuv420p10le -ac 6 -c:a ac3
mk films hevc-hdr10-mkv-eac3 mkv 1920x1080 24000/1001 "$S" "${AV[@]}" -c:v libx265 -preset ultrafast \
  -x265-params "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:hdr10=1:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400" \
  -pix_fmt yuv420p10le -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -c:a eac3 -ac 6
mk films hevc-4k-main10-mkv mkv 3840x2160 24 "$S" "${AV[@]}" "${X265[@]}" -pix_fmt yuv420p10le -c:a aac
mk films mpeg2-mkv-ac3 mkv 720x480 30000/1001 "$S" "${AV[@]}" -c:v mpeg2video -q:v 4 -g 15 -c:a ac3
mk films mpeg4-xvid-avi-mp3 avi 640x360 25 "$S" "${AV[@]}" -c:v mpeg4 -vtag XVID -q:v 4 -c:a libmp3lame
mk films vp9-webm-opus webm 1280x720 30 "$S" "${AV[@]}" -c:v libvpx-vp9 -b:v 2M -deadline realtime -cpu-used 8 -c:a libopus
mk films av1-mkv-opus mkv 1280x720 24 "$S" "${AV[@]}" -c:v libsvtav1 -preset 12 -c:a libopus
# Commercial-length, in the shapes of a real commercials folder.
mk commercials hevc-main-mp4-hvc1-cra mp4 720x480 30000/1001 30 "${AV[@]}" "${X265[@]}" -tag:v hvc1 -pix_fmt yuv420p -c:a aac
mk commercials hevc-main-mp4-hev1 mp4 1280x720 24000/1001 30 "${AV[@]}" "${X265[@]}" -tag:v hev1 -pix_fmt yuv420p -c:a aac -ac 6
mk commercials h264-vfr-mp4 mp4 1280x720 30 30 "${AV[@]}" "${X264[@]}" -vf "select='not(mod(n\,3))'" -fps_mode vfr -pix_fmt yuv420p -c:a aac
mk commercials h264-720p30-mp4-aac mp4 1280x720 30 15 "${AV[@]}" "${X264[@]}" -pix_fmt yuv420p -c:a aac
mk commercials vp8-webm-vorbis webm 640x360 24000/1001 30 "${AV[@]}" -c:v libvpx -b:v 1M -deadline realtime -c:a libvorbis
mk commercials theora-ogv-vorbis ogv 1280x720 25 30 "${AV[@]}" -c:v libtheora -q:v 6 -c:a libvorbis
mk commercials mpeg4-avi-mp3-44k avi 640x480 25 30 "${AV[@]}" -c:v mpeg4 -vtag XVID -q:v 4 -c:a libmp3lame -ar 44100
chmod -R a+rX "$OUT"
echo "$made made, $skipped skipped, in $OUT (films: a videos library; commercials: a commercials library)"
