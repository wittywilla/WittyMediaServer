# Codec matrix

Every kind of video a library holds, played the three ways people meet it: in **normal playback**, as a
**programme** on a WittyTV channel, and as the **commercial in a channel's break**. Each check plays in a
real browser for a while and passes only if the picture comes, nothing stands still or goes black, the
sound plays, and the player shows no error.

The kinds came from a scan of a real library of 2,953 files (91 combinations of container, codec,
profile, bit depth, HDR, GOP, frame rate, interlacing, sound and odd streams). Two forms:

- **CI** (`internal/server/codec_matrix_test.go`, `TestCodecMatrix`): small samples FFmpeg makes, each
  scanned, played in normal playback as a browser with no HEVC takes it, and run through a real live
  channel from its start, joined part way and between runs of a host. Every live segment must decode as
  H.264 with stereo AAC at 48 kHz. `WMS_MATRIX=hevc` runs only some.
- **Against a running server** (`codec-matrix.mjs`): any server, its own libraries or a library of the
  samples `make-samples.sh` makes. It only reads media, and the channels it makes are removed at the end.

## Against a server (an RC image at NAS size)

```bash
# A server held to what a small NAS has: 2 processors, 2 GB, no graphics device.
docker run -d --name wms-rc --cpus 2 --memory 2g --memory-swap 2g -p 127.0.0.1:19797:9797 \
  -v wms-rc:/config -v /path/to/samples:/media/samples:ro ghcr.io/wittywilla/wittymediaserver:<rc>

# Samples made with the image's own FFmpeg (90 s films, 15 to 30 s commercials):
FFMPEG="docker run --rm -v /path/to/samples:/path/to/samples --entrypoint ffmpeg ghcr.io/wittywilla/wittymediaserver:<rc>" \
  scripts/codec-matrix/make-samples.sh /path/to/samples
```

Add `/media/samples/films` as a **Home videos** library and `/media/samples/commercials` as a
**Commercials** library (or point the script at the libraries you have), then:

```bash
WMS_SERVER=http://127.0.0.1:19797 WMS_USER=owner WMS_PASSWORD=… node scripts/codec-matrix/codec-matrix.mjs --browser firefox
WMS_SERVER=http://127.0.0.1:19797 WMS_TOKEN=… node scripts/codec-matrix/codec-matrix.mjs --library "Films" --library "Commercials" --out results.json
```

Options: `--library NAME` (repeat; default every video library), `--modes normal,programme,break`,
`--browser chrome|firefox` (Firefox has no HEVC, so it checks the server's conversions; Chrome and Edge
with a graphics chip play HEVC as it is), `--seconds 30`, `--max N`, `--out file.json`. It prints a
table, one row a kind, and exits 1 when anything failed.

A kind is a commercial in a break when it comes from a Commercials library; a title from any other
library plays as the programme after a host programme instead. Titles under 30 seconds are never a
channel's programme, so that check says n/a for them.
