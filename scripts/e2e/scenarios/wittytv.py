# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""WittyTV makes a channel from a library and serves its guide."""
import datetime

from harness.api import Pending
from harness.scenario import scenario

NAME = "Witty Test Channel"


@scenario("wittytv", owner="wittytv", needs=["modules", "libraries"], summary="A library channel and its guide")
def wittytv(t):
    def tv():
        mods = t.wants("modules", "no modules were installed")
        if "wittytv" not in mods:
            why = next((p["why"] for p in (t.ctx.packages or {}).get("pending", []) if p["id"] == "wittytv"), None)
            raise Pending(why or "WittyTV's package wasn't built or didn't install")

    @t.step(["BIM-001", "BIM-026"], "an administrator makes a channel from the films library")
    def _():
        tv()
        lib = t.wants("libraries")["movies"]
        body = {"name": NAME, "number": "101", "enabled": True,
                "definition": {"rules": {"libraries": [int(lib) if str(lib).isdigit() else lib]}, "alignMin": 30}}
        ch = t.admin.post("/modules/wittytv/channels", body).json
        assert ch.get("id") is not None, ch
        t.provides("channel", ch)

    @t.step(["BIM-014"], "people see the channel in brief; only the administrator sees its definition or makes one")
    def _():
        t.wants("channel")
        brief = t.shared["adult"].get("/modules/wittytv/channels").json
        assert any(c["name"] == NAME for c in brief), brief
        assert all("definition" not in c for c in brief), brief
        assert t.shared["adult"].raw("POST", "/modules/wittytv/channels", {"name": "x"}).status == 403

    @t.step(["BIM-011", "BIM-012"], "the guide has the channel's programmes for the next hours, from the test films")
    def _():
        t.wants("channel")
        now = datetime.datetime.now(datetime.timezone.utc)
        frm = now.strftime("%Y-%m-%dT%H:%M:%SZ")
        to = (now + datetime.timedelta(hours=3)).strftime("%Y-%m-%dT%H:%M:%SZ")
        g = t.shared["adult"].get(f"/modules/wittytv/guide?from={frm}&to={to}").json
        chans = g.get("channels", []) if isinstance(g, dict) else g
        ours = next((c for c in chans if c.get("name") == NAME), None)
        assert ours, f"the channel isn't in the guide: {str(g)[:400]}"
        progs = ours.get("programmes") or ours.get("programs") or []
        assert progs, f"no programmes: {ours}"
        titles = {p.get("title") for p in progs}
        assert titles & set(t.ctx.media["filmTitles"]), titles

    @t.step(["BIM-005"], "deleting the channel takes it away", alone=True)
    def _():
        ch = t.wants("channel")
        t.admin.delete(f"/modules/wittytv/channels/{ch['id']}")
        assert t.admin.raw("GET", f"/modules/wittytv/channels/{ch['id']}").status == 404
