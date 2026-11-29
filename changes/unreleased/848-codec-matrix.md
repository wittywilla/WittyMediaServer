Added
- **The codec matrix** (#848). Every kind of video found in a real library of 2,953 files (91 combinations of
  container, codec, profile, bit depth, HDR, GOP, frame rate, interlacing, sound and odd streams), made small by
  FFmpeg, is played in normal playback and on a live channel as a programme, joined part way and between programmes
  in CI; `scripts/codec-matrix` plays a running server's own libraries the same way in a real browser.
