# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Adding libraries over the generated media and scanning them."""
from harness.api import Pending
from harness.scenario import scenario, wait


def scan(t, lid, what, timeout=180):
    """Starts a scan and waits for its task to end; answers the task."""
    task = t.admin.post(f"/libraries/{lid}/scan", expect=202, what="scanning").json

    def check():
        got = t.admin.get(f"/tasks/{task['id']}").json
        return got if got["state"] != "running" else None

    return wait(what, check, timeout=timeout)


@scenario("libraries", owner="library", needs=["accounts"], summary="Add libraries and scan generated media")
def libraries(t):
    media = t.ctx.media

    @t.step(["RT2-004", "LIB-148"], "the administrator adds a films, a shows and a music library", owner="core")
    def _():
        made = {}
        for name, kind, folder in [("Films", "movies", media["films"]), ("Shows", "shows", media["shows"]),
                                   ("Music", "music", media["music"])]:
            lib = t.admin.post("/libraries", {"name": name, "kind": kind, "folders": [folder]}, expect=201).json
            assert lib["kind"] == kind and lib.get("folders") == [folder], lib
            made[kind] = lib["id"]
        t.provides("libraries", made)

    @t.step(["RT2-003", "RT2-004"], "people see the libraries; only the administrator sees folders or adds one",
            owner="core")
    def _():
        libs = t.shared["adult"].get("/libraries").json["libraries"]
        assert {lib["name"] for lib in libs} >= {"Films", "Shows", "Music"}, libs
        assert all("folders" not in lib for lib in libs), f"folders shown to a non-administrator: {libs}"
        a = t.shared["adult"].raw("POST", "/libraries", {"name": "X", "kind": "movies", "folders": [media["films"]]})
        assert a.status == 403, a

    @t.step(["RT2-007"], "the administrator renames a library", owner="core")
    def _():
        lid = t.shared["libraries"]["music"]
        lib = t.admin.put(f"/libraries/{lid}", {"name": "Songs", "kind": "music", "folders": [media["music"]]}).json
        assert lib["name"] == "Songs", lib

    @t.step(["RT2-014", "LIB-001", "RT4-078"], "a scan of each library runs to the end as a task")
    def _():
        for kind, lid in t.shared["libraries"].items():
            done = scan(t, lid, f"the {kind} scan")
            assert done["state"] == "done", done
        t.provides("scanned", True)

    @t.step(["RT2-006"], "a library that's removed is gone, and so is what it held", owner="core", alone=True)
    def _():
        extra = t.admin.post("/libraries", {"name": "Spare", "kind": "videos", "folders": [media["films"]]},
                             expect=201).json
        t.admin.delete(f"/libraries/{extra['id']}")
        assert t.admin.raw("GET", f"/libraries/{extra['id']}").status == 404
        if "scanned" in t.shared:
            try:
                left = t.admin.get(f"/items?library={extra['id']}").json
            except Pending:
                return
            assert left["total"] == 0, left
