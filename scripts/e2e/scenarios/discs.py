# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Disc libraries. A synthetic DVD (WittyDVD's own test disc), a synthetic Blu-ray (WittyBluray's own synthetic BDMV
folder) and a synthetic audio CD (a cue sheet and one raw audio file, written here) are each found, and each opens
through its own module's routes. None of them has a picture, and no sound is ever played: the CD's audio is only
read as bytes. The disc, the Blu-ray and the CD journeys each have a library of their own, so one's items never
stand in for another's."""
import array
import math
import pathlib
import subprocess

from harness.api import Pending
from harness.scenario import scenario
from scenarios.libraries import scan, scan_ok
from scenarios.modules import HOST_OPS, host_gaps

DISC = "Witty Test Disc (2004)"


def make_disc(t):
    root = pathlib.Path(t.ctx.media["discs"])
    folder = root / DISC
    if not (folder / "VIDEO_TS" / "VIDEO_TS.IFO").exists():
        maker = (t.ctx.packages or {}).get("discMaker")
        if not maker:
            raise Pending("no synthetic disc maker was built (build-modules.py builds scripts/e2e/disc-maker)")
        subprocess.run([str(t.ctx.packages["folder"] / maker), str(folder)], check=True)
    return root


BLURAY = "Witty Test Disc (2008)"
BLURAY_ROOT = "discs-bluray"
CD_ROOT = "discs-cd"
CD_TRACKS, CD_SECTORS = 3, 600  # three tracks at 0, 2 and 4 seconds (cue time is minutes:seconds:frames of 1/75 s) over 600 sectors (8 s)
CUE = (
    'PERFORMER "Witty Test Artist"\nTITLE "Witty Test Disc"\nFILE "Witty Test Disc.bin" BINARY\n'
    '  TRACK 01 AUDIO\n    TITLE "One"\n    INDEX 01 00:00:00\n'
    '  TRACK 02 AUDIO\n    TITLE "Two"\n    INDEX 01 00:02:00\n'
    '  TRACK 03 AUDIO\n    TITLE "Three"\n    INDEX 01 00:04:00\n'
)


def module_installed(t, mid, name):
    mods = t.wants("modules", "no modules were installed")
    if mid not in mods:
        raise Pending(f"{name}'s package wasn't built or didn't install")


def module_call(t, mid, client, method, path, body=None, what="", **kw):
    """A call to a module's route. A 501 (planned) or a host callback nothing answers (WM3001, from the server's log)
    is Pending, naming the host operation it waits for; any other answer is returned for the step to judge."""
    a = client.raw(method, path, body, **kw)
    if a.status == 501:
        raise Pending(f"{method} {path} answers 501 ({a.code or 'planned'}): {what or 'not built yet'}")
    if a.status >= 500 and (a.code == "WM3001" or "WM3001" in a.text(2000) or host_gaps(t).get(mid)):
        gaps = sorted(host_gaps(t).get(mid, set()))
        why = ", ".join(f"{op} ({HOST_OPS.get(op, 'not in the module host yet')})" for op in gaps)
        raise Pending(f"{method} {path} needs a host operation nothing answers yet (WM3001): {why or a.text(200)}")
    return a


def make_bluray(t):
    """A synthetic Blu-ray, a BDMV folder, from WittyBluray's own synthetic disc builder (its `synth` feature)."""
    root = pathlib.Path(t.ctx.media["root"]) / BLURAY_ROOT
    folder = root / BLURAY
    if not (folder / "BDMV" / "index.bdmv").exists():
        maker = (t.ctx.packages or {}).get("blurayMaker")
        if not maker:
            raise Pending(
                "no synthetic Blu-ray maker was built: WittyBluray's repo ships one (witty_bluray::synth, feature "
                "`synth`) but the end-to-end disc maker doesn't call it yet (build-modules.py builds "
                "scripts/e2e/disc-maker; it needs e2e-bluray-maker, see the report), and a BDMV folder's binary "
                "index, movie object, playlist and clip files aren't written by hand")
        subprocess.run([str(t.ctx.packages["folder"] / maker), str(folder)], check=True)
    return root


def make_cd(t):
    """A synthetic audio CD: a cue sheet of three tracks over one raw 16-bit 44.1 kHz stereo file of a quiet tone (so
    it isn't silence). It is only ever read as bytes."""
    root = pathlib.Path(t.ctx.media["root"]) / CD_ROOT
    root.mkdir(parents=True, exist_ok=True)
    (root / "Witty Test Disc.cue").write_text(CUE)
    binary = root / "Witty Test Disc.bin"
    if not binary.exists() or binary.stat().st_size != CD_SECTORS * 2352:
        samples = array.array("h")
        for n in range(CD_SECTORS * 588):
            v = int(6000 * math.sin(2 * math.pi * 440 * n / 44100))
            samples.extend((v, v))
        if samples.itemsize != 2:
            raise Pending("this machine's array('h') isn't 16-bit")
        binary.write_bytes(samples.tobytes() if _little() else _swapped(samples))
    return root


def _little():
    import sys
    return sys.byteorder == "little"


def _swapped(samples):
    samples.byteswap()
    return samples.tobytes()


def scan_disc_library(t, name, root, key):
    lib = t.admin.post("/libraries", {"name": name, "kind": "discs", "folders": [str(root)]}, expect=201).json
    ok, done = scan_ok(scan(t, lib["id"], f"the {name} scan", timeout=120))
    assert ok, f"the {name} scan found problems: {done}"
    items = t.admin.get(f"/items?library={lib['id']}", what="listing titles").json["items"]
    assert items, f"the {name} item wasn't found"
    t.provides(key, items[0])
    return items


def player_steps(t, mid, name, key, page_rows):
    """The disc player's journey through a module with sessions (WittyDVD, WittyBluray): the play route on the item,
    the disc's page and a session open, the session answers and takes an action, and closing it ends it."""
    base = f"/modules/{mid}"
    skey = key + "Session"

    @t.step(["DSC-026"], f"{name} gives the disc its play route, and the item carries it", owner="discs", gating=False)
    def _():
        disc = t.wants(key)
        item = t.wants("adult").get(f"/items/{disc['id']}").json
        t.need("playRoute" in item, "Item has no playRoute in the client contract yet (RS5b: setPlayRoute)")
        assert item["playRoute"] == f"/play/disc/{mid}/{disc['id']}", item

    @t.step(page_rows, f"the disc's page and a player session open through {name}'s routes", owner="discs", gating=False)
    def _():
        disc, c = t.wants(key), t.wants("adult")
        page = module_call(t, mid, c, "GET", f"{base}/discs/{disc['id']}")
        assert page.status == 200 and page.json, f"{name}'s disc page: {page!r}"
        a = module_call(t, mid, c, "POST", f"{base}/discs/{disc['id']}/sessions", {})
        assert a.status in (200, 201), f"opening the disc: {a!r}"
        s = a.json or {}
        sid = s.get("sessionId") or s.get("session") or s.get("id") or s.get("sid")
        assert sid, f"no session in {s}"
        t.provides(skey, sid)

    @t.step(["RT1-116", "RT1-117"], f"the {name} session answers its presentation and takes a remote-control action",
            owner="discs", gating=False)
    def _():
        sid, c = t.wants(skey), t.wants("adult")
        got = module_call(t, mid, c, "GET", f"{base}/sessions/{sid}")
        assert got.status == 200 and got.json, f"the session's answer: {got!r}"
        assert "presentation" in got.json, f"the answer has no presentation: {got.json}"
        a = module_call(t, mid, c, "POST", f"{base}/sessions/{sid}/action", {"type": "menu"})
        assert a.status in (200, 204), f"the menu action: {a!r}"

    @t.step(["RT1-115"], f"another account can't touch the {name} session; closing it ends it", owner="discs",
            gating=False)
    def _():
        sid = t.wants(skey)
        other = t.wants("kid").raw("DELETE", f"{base}/sessions/{sid}")
        assert other.status == 404, f"another account's request reached the session: {other!r}"
        t.wants("adult").delete(f"{base}/sessions/{sid}")
        assert t.wants("adult").raw("GET", f"{base}/sessions/{sid}").status == 404


@scenario("discs", owner="discs", needs=["modules", "libraries"], summary="A disc item opens the disc player")
def discs(t):
    def dvd():
        module_installed(t, "wittydvd", "WittyDVD")

    @t.step(["LIB-148", "RT2-014"], "a discs library over a DVD folder is scanned", owner="library")
    def _():
        dvd()
        root = make_disc(t)
        scan_disc_library(t, "Discs", root, "disc")

    player_steps(t, "wittydvd", "WittyDVD", "disc", ["RT1-160", "DVD-001"])


@scenario("discs-bluray", owner="discs", needs=["modules", "libraries"],
          summary="A Blu-ray folder opens WittyBluray's disc player")
def discs_bluray(t):
    @t.step(["LIB-148", "RT2-014", "BLU-028"], "a discs library over a synthetic Blu-ray folder is scanned",
            owner="library")
    def _():
        module_installed(t, "wittybluray", "WittyBluray")
        root = make_bluray(t)
        scan_disc_library(t, "Blu-ray discs", root, "bluray")

    player_steps(t, "wittybluray", "WittyBluray", "bluray", ["BLU-001", "BLU-058"])

    @t.step(["BLU-055", "BLU-056"], "the WittyBluray session takes a key and a title action too", owner="discs",
            gating=False)
    def _():
        # Opens a second session (the first was closed above) and presses a remote key, then a chapter, then closes it.
        disc, c = t.wants("bluray"), t.wants("adult")
        a = module_call(t, "wittybluray", c, "POST", f"/modules/wittybluray/discs/{disc['id']}/sessions", {})
        assert a.status in (200, 201), f"opening the disc again: {a!r}"
        sid = (a.json or {}).get("sessionId")
        assert sid, f"no session in {a.json}"
        try:
            for action in ({"type": "key", "key": "enter"}, {"type": "title", "ttn": 1}):
                r = module_call(t, "wittybluray", c, "POST", f"/modules/wittybluray/sessions/{sid}/action", action)
                assert r.status in (200, 204), f"{action}: {r!r}"
        finally:
            c.raw("DELETE", f"/modules/wittybluray/sessions/{sid}")


@scenario("discs-cd", owner="discs", needs=["modules", "libraries"],
          summary="An audio CD image is found and WittyCD serves it")
def discs_cd(t):
    base = "/modules/wittycd"

    @t.step(["LIB-148", "RT2-014", "CD-010", "CD-017"], "a discs library over a cue sheet and its audio is scanned",
            owner="library")
    def _():
        module_installed(t, "wittycd", "WittyCD")
        scan_disc_library(t, "CD discs", make_cd(t), "cd")

    @t.step(["CD-017"], "WittyCD claims the image as an audio CD, named from its sheet", owner="discs", gating=False)
    def _():
        cd = t.wants("cd")
        item = t.wants("adult").get(f"/items/{cd['id']}").json
        if "kind" in item:
            assert item["kind"] == "cd", f"the sheet's item isn't an audio CD: {item}"
        assert "Witty Test Disc" in (item.get("title") or cd.get("title") or ""), item

    @t.step(["CD-019", "CD-010"], "the disc's page lists its three tracks and how long it plays", owner="discs",
            gating=False)
    def _():
        cd, c = t.wants("cd"), t.wants("adult")
        a = module_call(t, "wittycd", c, "GET", f"{base}/cds/{cd['id']}")
        assert a.status == 200 and a.json, f"WittyCD's disc page: {a!r}"
        d = a.json
        assert d.get("format") == "cue", d.get("format")
        assert [x["number"] for x in d["tracks"]] == list(range(1, CD_TRACKS + 1)), d["tracks"]
        assert all(x["audio"] for x in d["tracks"]), d["tracks"]
        assert abs(d["durationSec"] - CD_SECTORS / 75) < 0.5, f"duration {d['durationSec']}"
        assert d["formats"], "no stream format on offer"
        t.provides("cdView", d)

    @t.step(["CD-028", "CD-033"], "a range of the disc's stream is served as a WAV, and track 2 on its own", owner="discs",
            gating=False)
    def _():
        cd, c = t.wants("cd"), t.wants("adult")
        whole = module_call(t, "wittycd", c, "GET", f"{base}/cds/{cd['id']}/stream?format=wav",
                            headers={"Range": "bytes=0-4095"})
        assert whole.status in (200, 206), f"the stream: {whole!r}"
        assert whole.body[:4] == b"RIFF" and whole.body[8:12] == b"WAVE", "the stream isn't a WAV"
        track = module_call(t, "wittycd", c, "GET", f"{base}/cds/{cd['id']}/stream?format=wav&tracks=2",
                            headers={"Range": "bytes=0-4095"})
        assert track.status in (200, 206) and track.body[:4] == b"RIFF", f"track 2: {track!r}"
        bad = module_call(t, "wittycd", c, "GET", f"{base}/cds/{cd['id']}/stream?format=ogg")
        assert bad.status == 400, f"an unknown format wasn't refused: {bad!r}"

    @t.step(["CD-025", "CD-027"], "an administrator checks the disc and another account can't", owner="discs",
            gating=False)
    def _():
        cd = t.wants("cd")
        a = module_call(t, "wittycd", t.admin, "POST", f"{base}/cds/{cd['id']}/check", {})
        assert a.status == 200 and a.json and "findings" in a.json and "ok" in a.json, f"the check: {a!r}"
        other = module_call(t, "wittycd", t.wants("kid"), "POST", f"{base}/cds/{cd['id']}/check", {})
        assert other.status == 403, f"a non-administrator's check: {other!r}"
