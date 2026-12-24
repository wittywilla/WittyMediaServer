# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""A DVD image on a TV channel: the feature and two extras of a self-made disc (plain colours, silence) each air as a
programme of their own, with the right length, and the stream is read back and looked at, never played.

Needs `dvdauthor` (or DVDAUTHOR naming it) and `mkisofs`; without them the steps are pending."""
import datetime
import os
import pathlib
import shutil
import subprocess
import time
import urllib.parse

from harness.api import Pending
from harness.scenario import scenario
from scenarios.libraries import scan, scan_ok

NAME = "Witty Extras Disc (2005)"
# Colour and seconds of each title, in the disc's order: the film, then two extras.
# Long enough that a day of them fits in the guide's limit on programmes a day.
TITLES = [("green", 70), ("blue", 45), ("red", 38)]


def make_iso(t):
    root = pathlib.Path(t.ctx.media["root"]) / "discs-channel"
    iso = root / f"{NAME}.iso"
    if iso.exists():
        return root
    author = os.environ.get("DVDAUTHOR") or shutil.which("dvdauthor")
    mkisofs = shutil.which("mkisofs")
    if not author or not mkisofs:
        raise Pending("dvdauthor and mkisofs aren't here")
    work = root.parent / "discs-channel-work"
    work.mkdir(parents=True, exist_ok=True)
    root.mkdir(parents=True, exist_ok=True)
    ffmpeg = t.server.ffmpeg
    pgcs = []
    for colour, seconds in TITLES:
        mpg = work / f"{colour}.mpg"
        subprocess.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
                        "-f", "lavfi", "-i", f"color=c={colour}:size=720x576:rate=25",
                        "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-t", str(seconds),
                        "-target", "pal-dvd", str(mpg)], check=True)
        pgcs.append(f'<pgc><vob file="{mpg}"/></pgc>')
    disc = work / "disc"
    shutil.rmtree(disc, ignore_errors=True)
    (work / "disc.xml").write_text(
        f'<dvdauthor dest="{disc}"><vmgm/><titleset><titles>{"".join(pgcs)}</titles></titleset></dvdauthor>')
    env = dict(os.environ, VIDEO_FORMAT="PAL")
    subprocess.run([author, "-x", str(work / "disc.xml")], check=True, env=env, capture_output=True)
    # Plain ISO 9660 is enough to be read as a DVD; xorriso, which stands in for mkisofs, writes no UDF.
    subprocess.run([mkisofs, "-quiet", "-iso-level", "2", "-o", str(iso), str(disc)], check=True)
    return root


def colour_of(ffmpeg, data, folder):
    f = folder / "segment"
    f.write_bytes(data)
    r = subprocess.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-i", str(f), "-an", "-frames:v", "1",
                        "-vf", "scale=1:1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True)
    if len(r.stdout) < 3:
        return "?"
    red, green, blue = r.stdout[0], r.stdout[1], r.stdout[2]
    if max(red, green, blue) < 60:
        return "dark"
    return max((red, "red"), (green, "green"), (blue, "blue"))[1]


def watch(t, client, channel, seconds, folder):
    """What a tuned channel sends for `seconds`: the runs of one colour and how long each is."""
    tuned = client.raw("GET", f"/modules/wittytv/tv/lib-{channel}/tune")
    assert tuned.status == 200, f"tune: {tuned!r}"
    url = tuned.json["url"]
    seen, runs, until = set(), [], time.time() + seconds
    while time.time() < until:
        got = client.raw("GET", url, base="")
        assert got.status == 200, f"playlist {url}: {got!r}"
        lines = got.body.decode().splitlines()
        number = next((int(x.split(":")[1]) for x in lines if x.startswith("#EXT-X-MEDIA-SEQUENCE")), 0)
        length, head = 0.0, b""
        for line in lines:
            if line.startswith("#EXT-X-MAP:"):
                init = client.raw("GET", urllib.parse.urljoin(url, line.split('URI="')[1].split('"')[0]), base="")
                assert init.status == 200, f"{line}: {init!r}"
                head = init.body
            elif line.startswith("#EXTINF:"):
                length = float(line[8:].split(",")[0])
            elif line and not line.startswith("#"):
                if number not in seen:
                    seen.add(number)
                    part = client.raw("GET", urllib.parse.urljoin(url, line), base="")
                    assert part.status == 200, f"segment {line}: {part!r}"
                    colour = colour_of(t.server.ffmpeg, head + part.body, folder)
                    if colour == "?" and not runs:
                        print("UNREADABLE", lines[:12], len(part.body), part.body[:12], flush=True)
                    if runs and runs[-1][0] == colour:
                        runs[-1][1] += length
                    else:
                        runs.append([colour, length])
                number += 1
        time.sleep(1)
    return [(c, round(n, 1)) for c, n in runs]


def guide(client, name):
    now = datetime.datetime.now(datetime.timezone.utc)
    frm = now.strftime("%Y-%m-%dT%H:%M:%SZ")
    to = (now + datetime.timedelta(minutes=4)).strftime("%Y-%m-%dT%H:%M:%SZ")
    g = client.get(f"/modules/wittytv/guide?from={frm}&to={to}").json
    chans = g.get("channels", []) if isinstance(g, dict) else g
    ours = next((c for c in chans if c.get("name") == name), None)
    assert ours, f"{name} isn't in the guide: {str(g)[:600]}"
    return ours.get("programmes") or ours.get("programs") or []


@scenario("disc-channel", owner="wittytv", needs=["modules"], summary="A disc image's film and extras air on a channel")
def disc_channel(t):
    @t.step(["LIB-148"], "a discs library over a self-made DVD image is scanned", owner="library")
    def _():
        root = make_iso(t)
        lib = t.admin.post("/libraries", {"name": "Channel discs", "kind": "discs", "folders": [str(root)]},
                           expect=201).json
        ok, done = scan_ok(scan(t, lib["id"], "the disc scan", timeout=180))
        assert ok, f"the scan found problems: {done}"
        items = t.admin.get(f"/items?library={lib['id']}").json["items"]
        assert items, "the disc wasn't found"
        item = t.admin.get(f"/items/{items[0]['id']}").json
        print("ITEM", {k: item.get(k) for k in ("id", "title", "kind", "module", "moduleKind", "source", "disc",
                                                "runtime")}, flush=True)
        t.provides("extrasDisc", (lib["id"], item))

    def channel(name, number, rules):
        body = {"name": name, "number": number, "enabled": True, "definition": {"mode": "rules", "rules": rules}}
        ch = t.admin.post("/modules/wittytv/channels", body).json
        assert ch.get("id") is not None, ch
        return ch["id"]

    @t.step(["BIM-001"], "a channel of whole discs airs the image's main feature, its own length", owner="wittytv")
    def _():
        lib, item = t.wants("extrasDisc")
        ch = channel("Whole Discs", "201", {"libraries": [int(lib)], "kinds": ["discs"]})
        progs = guide(t.admin, "Whole Discs")
        print("GUIDE whole", [(p.get("title"), p.get("subtitle") or p.get("sub"), p.get("start"), p.get("end"))
                              for p in progs][:4], flush=True)
        folder = pathlib.Path(t.ctx.media["root"]) / "discs-channel-work"
        runs = watch(t, t.admin, ch, 110, folder)
        print("AIRED whole", runs, flush=True)
        assert any(c == "green" for c, _ in runs) and not any(c in ("blue", "red", "?") for c, _ in runs), runs
        # Past a programme's end the film is on again, not only the card between.
        assert max(n for c, n in runs if c == "green") >= 20 or sum(c == "green" for c, _ in runs) > 1, runs

    @t.step(["BIM-011"], "a channel of the disc's titles airs the film and each extra as its own programme",
            owner="wittytv")
    def _():
        _, item = t.wants("extrasDisc")
        # The test disc's titles, in the order it was authored: the film is 1, the extras 2 and 3.
        others = [2, 3]
        clips = [{"item": int(item["id"]), "title": n} for n in [0] + others]
        ch = channel("Disc Titles", "202", {"clips": clips})
        progs = guide(t.admin, "Disc Titles")
        print("GUIDE titles", [(p.get("title"), p.get("subtitle") or p.get("sub"), p.get("start"), p.get("end"))
                               for p in progs][:8], flush=True)
        folder = pathlib.Path(t.ctx.media["root"]) / "discs-channel-work"
        runs = watch(t, t.admin, ch, 190, folder)
        print("AIRED titles", runs, flush=True)
        assert {"green", "blue", "red"} <= {c for c, _ in runs}, runs
        t.provides("titlesChannel", ch)

    @t.step(["BIM-014"], "what a kids profile gets of a channel of discs it may not see", owner="wittytv", gating=False)
    def _():
        _, item = t.wants("extrasDisc")
        ch, kid = t.wants("titlesChannel"), t.wants("kid")
        sees = kid.raw("GET", f"/items/{item['id']}").status
        tune = kid.raw("GET", f"/modules/wittytv/tv/lib-{ch}/tune")
        print("KID item", sees, "tune", tune.status, str(tune.json)[:300], flush=True)
        if sees != 200:
            assert tune.status != 200, "a channel of hidden titles was tuned"
