# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""A disc library: a synthetic DVD (WittyDVD's own test disc, no picture or sound in it) is found, takes WittyDVD's
play route, and its player opens through the module's routes."""
import pathlib
import subprocess

from harness.api import Pending
from harness.scenario import scenario
from scenarios.libraries import scan, scan_ok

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


@scenario("discs", owner="discs", needs=["modules", "libraries"], summary="A disc item opens the disc player")
def discs(t):
    def dvd():
        mods = t.wants("modules", "no modules were installed")
        if "wittydvd" not in mods:
            raise Pending("WittyDVD's package wasn't built or didn't install")

    @t.step(["LIB-148", "RT2-014"], "a discs library over a DVD folder is scanned", owner="library")
    def _():
        dvd()
        root = make_disc(t)
        lib = t.admin.post("/libraries", {"name": "Discs", "kind": "discs", "folders": [str(root)]}, expect=201).json
        ok, done = scan_ok(scan(t, lib["id"], "the discs scan", timeout=120))
        assert ok, f"the discs scan found problems: {done}"
        items = t.admin.get(f"/items?library={lib['id']}", what="listing titles").json["items"]
        assert items, "the disc wasn't found"
        t.provides("disc", items[0])

    @t.step(["DSC-026"], "WittyDVD gives the disc its play route, and the item carries it")
    def _():
        disc = t.wants("disc")
        item = t.wants("adult").get(f"/items/{disc['id']}").json
        t.need("playRoute" in item, "Item has no playRoute in the client contract yet (RS5b: setPlayRoute)")
        assert item["playRoute"] == f"/play/disc/wittydvd/{disc['id']}", item

    @t.step(["RT1-160", "DVD-001"], "the disc's page and a player session open through WittyDVD's routes")
    def _():
        disc = t.wants("disc")
        c = t.wants("adult")
        page = c.get(f"/modules/wittydvd/discs/{disc['id']}").json
        assert page, page
        s = c.post(f"/modules/wittydvd/discs/{disc['id']}/sessions", {}).json
        sid = s.get("session") or s.get("id") or s.get("sid")
        assert sid, f"no session in {s}"
        t.provides("discSession", sid)

    @t.step(["RT1-116", "RT1-117"], "the session answers its presentation and takes a remote-control action")
    def _():
        sid, c = t.wants("discSession"), t.wants("adult")
        assert c.get(f"/modules/wittydvd/sessions/{sid}").json
        c.post(f"/modules/wittydvd/sessions/{sid}/action", {"action": "menu"}, expect=(200, 204))

    @t.step(["RT1-115"], "another account can't touch the session; closing it ends it")
    def _():
        sid = t.wants("discSession")
        other = t.wants("kid").raw("DELETE", f"/modules/wittydvd/sessions/{sid}")
        assert other.status == 404, f"another account's request reached the session: {other!r}"
        t.wants("adult").delete(f"/modules/wittydvd/sessions/{sid}")
        assert t.wants("adult").raw("GET", f"/modules/wittydvd/sessions/{sid}").status == 404
