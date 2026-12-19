# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Adding libraries over the generated media and scanning them."""
import time

from harness.api import Pending
from harness.scenario import scenario, wait


def scan(t, lid, what, timeout=180):
    """Starts a full scan (startScan) and follows it with getScan until the library is idle again; answers the last
    ScanStatus. A scan that found problems still ends, and they are in its answer."""
    started = t.admin.post(f"/libraries/{lid}/scan", {"mode": "full"}, expect=202, what="scanning").json
    if started["outcome"] == "waitingForModule":
        # A module-scanned kind whose module declares the hook, before the host hands libraries to it.
        raise Pending(f"{started.get('module')}'s {started.get('hook', 'library.scan')} hook isn't connected to the "
                      "host's scan yet (the library's ScanModules glue)")
    assert started["outcome"] in ("started", "alreadyRunning"), f"the scan didn't start: {started}"
    time.sleep(0.2)

    def check():
        got = t.admin.get(f"/libraries/{lid}/scan").json
        # Idle with a result: this scan ran and ended (idle without one is before it was picked up).
        return got if not got["scanning"] and got["state"] == "idle" and got.get("result") else None

    return wait(what, check, timeout=timeout)


def scan_ok(status):
    """A scan that ended without a problem the scan itself names."""
    return not status.get("problems"), status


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
        libs = t.wants("adult").get("/libraries").json["libraries"]
        assert {lib["name"] for lib in libs} >= {"Films", "Shows", "Music"}, libs
        assert all("folders" not in lib for lib in libs), f"folders shown to a non-administrator: {libs}"
        a = t.wants("adult").raw("POST", "/libraries", {"name": "X", "kind": "movies", "folders": [media["films"]]})
        assert a.status == 403, a

    @t.step(["RT2-007"], "the administrator renames a library", owner="core")
    def _():
        lid = t.wants("libraries")["music"]
        lib = t.admin.put(f"/libraries/{lid}", {"name": "Songs", "kind": "music", "folders": [media["music"]]}).json
        assert lib["name"] == "Songs", lib

    @t.step(["RT2-014", "LIB-001", "RT4-078"], "a scan of each library runs to the end as a task")
    def _():
        for kind, lid in t.wants("libraries").items():
            ok, done = scan_ok(scan(t, lid, f"the {kind} scan"))
            assert ok, f"the {kind} scan found problems: {done}"
        t.provides("scanned", True)

    @t.step(["RT2-006"], "a library that's removed is gone, and so is what it held", owner="core")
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
