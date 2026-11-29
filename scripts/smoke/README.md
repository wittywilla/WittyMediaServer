# Smoke tests

End-to-end checks that a real server, built from the change being tested, does what people use it for. They run on every pull request into a release branch (`v0.*`) in `.github/workflows/smoke.yml`, and each failure leaves a log and a picture per step in the run's artifacts (`smoke-web`, `smoke-remote`).

They exist because broken features reached people while every unit test passed. Each test below names what it would have caught.

## What runs here (server repository)

| Job | What it does | Would have caught |
|---|---|---|
| `build` | The server with its web app (built with the `updatetest` tag, so it trusts a throwaway catalogue key), Wittyconnect, WittyRelay, and a catalogue holding WittyPlay and WittyTuner from their release branches | A server, module or relay that doesn't build together |
| `web` | Sets up a new server the way an owner would (administrator, a film, an album, a Game Boy game, WittyPlay, WittyTuner's demo tuner), then in a headless browser: **sign in** with the form, **play the film** (its clock moves and a frame has a picture), **play music**, **watch a demo tuner channel**, **start a WittyPlay game and see its frame fill the screen**, **open settings** | Any of those pages or players broken by a change |
| `web`, game stream | `game-stream.mjs`: a game started through the API, and on its WebSocket a button press and a keyframe request arrive **before the hello**, as from a phone whose socket was slow to open; pictures must still come | WittyPlay 0.7.12 refusing such a phone ("the first message must be the hello, as text"), so games never started from away |
| `web`, Connect a device | `web/scripts/test-connect.mjs` (the remote-access work's own test): Settings → Remote Access, the code and its QR code, More options, the administrator's password, a code really signing a device in, the link spent with it | 0.8.2's QR code never drawn, as the link was too long for it |
| `web`, Karaoke | `web/scripts/test-karaoke.mjs`: three songs made of tones (a "voice" in the middle, "music" at the sides), so the test hears whether the voice is in or out. The voice must drop within its budget when karaoke opens, for a song with nothing made and for one with separated parts beside it; the song must never pause, stall or jump (on opening, when the parts take over, on a seek, into the next song); Voice Off, Guide and On must sound as they say; a mono song says the quick version has nothing to take out; a phone's bar has no small buttons. The separator itself isn't installed here, and the script says so | A minute's wait for the voice to drop on a song's first karaoke; a key lost after the controls stepped aside |
| `catalog-all` | A catalogue of every first-party module, from each module's branch of this release, signed with the throwaway key (`build.sh` with `SMOKE_MODULES=all SMOKE_ONLY_CATALOG=1`). A module with a build of its own beyond Go (CMake) is skipped and named in the log | A module that doesn't build against this server |
| `layout` (7 shards) | A server per shard with **every first-party module installed** (`server.sh` with `SMOKE_CATALOG` and `SMOKE_ALL_MODULES=1`), then one group of sizes of a layout check: `test-layout.mjs` (Settings, You and every page modules add to Settings) at computer, tablet and phone, and TV; `test-layout-pages.mjs` (every other page, under the floating glass bar too) at computer, tablet and phone, and TV; and the pages as the phone app shows them. Each shard is its own check, so the release branch can require them all | Anything under the top bar, sideways scroll, mixed alignment, a title said twice, TV targets under 48, and a module's CSS restyling the app (WittyPlay 0.7.18's copy of the settings stylesheet) |
| `remote` | Two homes behind routers that change ports for every connection, and a WittyRelay on a pretend internet between them, all in network namespaces. The server uses its own WittyRelay; Connect a device makes an invite link; the real connector (as the apps run it) enrols with the link at home, the cable is unplugged, and the server must answer **through the relay**: sign-in, the API, and a web page with the connector's cookie (what a web view such as WittyPlay's games frame sends). Then the device is removed, and must be shut out. Then a device that has never been at home joins with a new link alone, through the relay, and a used link and a made-up one list nobody | Remote access that only works at home; the relay not carrying a listed device; a web page refused from away; a removed device still getting in; a link from away refused when the server's own relay is the only way in (#614) |
| `remote`, the homelab | A third home: the server in a container on Docker's bridge network with only its web port published, as the image runs it (`WMS_DOCKER`, `WMS_P2P_PORT`), a phone on the same network, and an ordinary public relay on the internet (`p2p-netsim public-relay`), which carries an invite but not a film. Connect a device, opened at the host's address, must give that address at home and put it and the code in the QR code, and `webjoin.py` (what an app does with a code) signs the phone in with them. With only the public relay, the invite gets through and the connector must say why nothing else does. With the peer-to-peer port published too, the phone connects peer to peer at home | 0.8.4's homelab phone: listed by invite, "last connected never", and the app saying only "Couldn't reach your server from away" (#683) |

The client apps' repository runs the Android phone and TV, and desktop app, smoke tests against this branch's server: see its `scripts/smoke/README.md`.

## Tiny media

`media.sh` makes everything with FFmpeg except the game: a 20-second film (padded to 6.5 MB, because a film library leaves anything under 5 MiB out as a sample), three 4-second tracks, and three songs of tones to sing along to (one with timed words, one with its voice and music beside it as parts, one mono). The game is **Adjustris** by tbsp (CC0 1.0), downloaded from its own release and checked against its SHA-256. The Game Boy core (Gambatte) comes from the libretro build server once, then from the job's cache.

FFmpeg is the static Linux build `scripts/ffmpeg.lock` names (the one releases bundle), checked against its SHA-256 and cached, by `ffmpeg.sh`; `apt-get`, with a time limit, only if that download fails. A stalled Ubuntu mirror once held the job until its time limit.

## Running them on your own machine

On Linux or WSL, with Go, Node, FFmpeg and a Chromium-based browser:

```bash
scripts/smoke/build.sh /tmp/smoke-build            # clones the module repositories it needs beside it
scripts/smoke/media.sh /tmp/smoke-media
SMOKE_OUT=/tmp/smoke-out scripts/smoke/server.sh /tmp/smoke-build /tmp/smoke-media 19780
set -a; . /tmp/smoke-out/server.env; set +a
node scripts/smoke/web.mjs /tmp/smoke-out          # or name steps: ... /tmp/smoke-out film game
SMOKE_OUT=/tmp/smoke-out scripts/smoke/stop.sh
go build -o /tmp/smoke-build/bin/p2p-netsim ./scripts/p2p-netsim
sudo env "PATH=$PATH" SMOKE_OUT=/tmp/smoke-remote scripts/smoke/remote.sh /tmp/smoke-build
```

`SMOKE_MODULE_REF=v0.8.3-alpha` picks the modules' branch; `WV_BROWSER` names the browser. The web test only needs `WMS_URL`, so it can run on Windows against a server in WSL. `stop.sh` stops only the server and catalogue that `server.sh` started, by their PIDs.

## Reading a failure

The job's summary names the step that failed. In the artifact, `NN-<step>.log` has what the step did and, for the web, the page's console and any server error; `NN-web-<step>.png` is the screen when it ended; `data/logs` is the server's own log.
