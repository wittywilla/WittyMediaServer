# Live A/V suite

Checks live TV the way a viewer meets it: what the picture and the sound actually do when someone tunes in, changes
channel, sits through a commercial break, pauses. It was written for #1034, where every earlier test passed while the
picture stood still with the sound running on screen. Those tests checked code; this one measures the output.

## What it runs

| Part | What it is |
|---|---|
| `broadcasts.sh` | Test broadcasts made with FFmpeg the way broadcasters make them: long groups of pictures (2–5 s), interlaced where TV is, H.264 and MPEG-2, AAC, AC-3 and MP2, 5.1 and stereo, 25 to 59.94 frames a second. The picture is sent 0.5–1.5 s ahead of its sound, as a broadcaster's multiplex does. The middle of the picture flashes and a 1 kHz tone beeps at the same instant about every 1.7 s. That isn't a whole second, so being out by one whole period can't look like being in step. The period is a whole number of pictures at each broadcast's rate, so every beep starts exactly with the picture that flashes. There is a commercial break too: another size, frame rate and sound layout, other PIDs, and no sound for its first half second. Plus a reference clip. |
| `bcast` | Stands in for the broadcast and the network tuner that receives it. It answers the network tuner API that WittyTuner's network driver uses, so everything from "add a tuner" on is the real code. A channel is joined where it is by the wall clock, part way through a group of pictures, as a real tuner joins. A channel with breaks splices to the break and back. `bcast mux` re-orders a stream so the picture goes ahead of its sound. |
| `meter.js` | Put into every page. Reads every picture the browser shows through `requestVideoFrameCallback`, the compositor's own list, so it is what reaches the screen: when it was shown, the flash, and whether the picture moved. Reads the sound through Web Audio at the moment it comes out: the beeps, and when sound starts. Logs the clock, buffers, seeks, rate and muted changes with the code that made them. |
| `rig.mjs` | Drives a real browser: Chromium or Edge over the DevTools protocol, Firefox over WebDriver BiDi. It runs with a window unless `--headless`, with sound playing and crash reporters off. A plan of steps runs: the reference clip, a cold tune-in, channel up and down, a pause. Options: a 5 Mbit/s, 50 ms link (`--throttle`), a phone's screen and touch (`--phone`). |
| `analyse.mjs` | Holds each step to what a person notices (below). `analyse.test.mjs` tests the rules: `node --test scripts/test/liveav/analyse.test.mjs`. |
| `run.sh` | All of it: broadcasts, tuner, a server with WittyTuner from the build's catalogue, the browsers, and a verdict. |

## The rules (`analyse.mjs`)

- No picture stands still while the sound plays for more than **200 ms**, at tune-in or after.
- The sound is within **45 ms ahead / 125 ms behind** the picture (EBU R37's detectability), measured from each flash
  and its beep, as the median of every three flashes in a row, after taking off the reference clip's offset (the
  measuring path's own delay, in the same browser; the clip starts only once the meter is listening, as a channel does).
- No stall (no new picture) of **1 s** or more once playing. The first picture comes within **2 s** of the stream
  arriving.

## Running it

```bash
bash scripts/smoke/build.sh /tmp/wms-build
```

```bash
scripts/test/liveav/run.sh /tmp/wms-build fast
```

`fast` is the pull request check: Chromium and Firefox; a cold tune-in held through a commercial break, channel up and
down, a pause; and the MPEG-2 1080i channel. `all` adds the throttled link, a phone's screen and every broadcast.
Without a display it runs headless. On a Linux desktop, give it an Xvfb display so no window appears. The results go to
`$SMOKE_OUT/liveav.txt`, with each run's full recording beside it.

Against a server you already run, use the rig by itself (WMS_URL and WMS_TOKEN set):

```bash
node scripts/test/liveav/rig.mjs firefox out.json --ref ref.mp4 --plan ref@20,tun-1@75,up@30,down@30
```
