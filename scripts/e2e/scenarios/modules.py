# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Real modules, built from their pinned commits: installed, turned on, and their routes, views and settings called."""
import pathlib
import json
import zipfile

from harness.api import Pending
from harness.scenario import scenario


def packages(t):
    p = t.ctx.packages
    if not p:
        raise Pending("no module packages were given (build-modules.py, then --packages)")
    return p


def manifest(path):
    with zipfile.ZipFile(path) as z:
        m = json.loads(z.read("witty.json"))
        names = z.namelist()
        routes = json.loads(z.read(m["routes"])) if m.get("routes") in names else {"paths": {}}
    return m, routes


def simple_gets(routes):
    """GET routes called with no parameters to fill in: the cheapest proof the module answers through the server."""
    for path, ops in routes.get("paths", {}).items():
        op = ops.get("get") if isinstance(ops, dict) else None
        if not op or "{" in path:
            continue
        required = [p for p in op.get("parameters", []) if p.get("required")]
        if required or op.get("x-witty-socket"):
            continue
        yield path, op.get("operationId", path), op.get("x-witty-auth", "user")


def contract_paths(t):
    return t.server.client().get("/openapi.json").json.get("paths", {})


@scenario("modules", owner="core", needs=["accounts"], summary="Install the real modules, turn them on, call them")
def modules(t):
    installed = {}

    @t.step(["RT2-162"], "the module host answers the module list")
    def _():
        a = t.admin.raw("GET", "/modules")
        t.need(a.status not in (404, 405, 501),
               f"the module host isn't in this build (GET /modules answers {a.status}; RS5a, #1129)")
        assert a.status == 200 and isinstance(a.json.get("modules"), list), a
        t.provides("moduleHost", True)

    @t.step(["RT2-175", "SDK-003", "SDK-006", "SDK-020", "SDK-021"],
            "every built package installs, turned off, with what it asks for")
    def _():
        t.wants("moduleHost", "the module host isn't in this build")
        p = packages(t)
        t.need(p["built"], "no module package was built")
        problems = []
        for b in p["built"]:
            path = p["folder"] / b["file"]
            a = t.admin.raw("POST", "/modules/install", path.read_bytes(),
                            headers={"Content-Type": "application/octet-stream"})
            if a.status not in (200, 201):
                problems.append(f"{b['id']} ({b['repo']}@{b['rev'][:9]}): {a!r}")
                continue
            m = a.json
            if m["id"] != b["id"] or m["enabled"] is not False:
                problems.append(f"{b['id']}: installed as {m}")
                continue
            installed[b["id"]] = (m, *manifest(path))
        t.provides("modules", installed)
        assert not problems, "these packages didn't install:\n" + "\n".join(problems)

    @t.step(["RT2-172", "SDK-022"], "each module turns on with what it asks for, and not without")
    def _():
        t.need(installed, "no module installed")
        problems = []
        for mid, (m, man, _) in installed.items():
            needed = [a["capability"] for a in m["asks"] if not a["optional"]]
            if needed:
                a = t.admin.raw("PUT", f"/modules/{mid}", {"enabled": True, "grants": []})
                if a.status != 400:
                    problems.append(f"{mid} turned on without {needed}: {a!r}")
            a = t.admin.raw("PUT", f"/modules/{mid}", {"enabled": True, "grants": [x["capability"] for x in m["asks"]]})
            if a.status != 200 or not (a.json or {}).get("enabled"):
                problems.append(f"{mid} didn't turn on: {a!r}")
        assert not problems, "\n".join(problems)

    @t.step(["SDK-032", "SDK-057"], "each module's own GET routes answer through the server, for whoever may call them",
            owner="sdk")
    def _():
        t.need(installed, "no module installed")
        problems, called = [], 0
        for mid, (m, man, routes) in installed.items():
            for path, op, auth in simple_gets(routes):
                who = t.admin if auth == "admin" else t.wants("adult")
                a = who.raw("GET", f"/modules/{mid}{path}")
                called += 1
                if a.status >= 500 or a.code == "WM5004" or (a.status == 404 and a.code is None):
                    problems.append(f"{mid} {op} GET {path}: {a!r}")
                if auth == "admin":
                    b = t.wants("adult").raw("GET", f"/modules/{mid}{path}")
                    if b.status != 403:
                        problems.append(f"{mid} {op} is for administrators, and a person got {b!r}")
                if auth != "public" and t.server.client().raw("GET", f"/modules/{mid}{path}").status != 401:
                    problems.append(f"{mid} {op} answered someone signed out")
        assert called, "no module has a GET route without parameters"
        # A module that calls back into the host for something the host doesn't answer yet (WM3001) fails its own
        # route through no fault of the route: those are pending on the host piece, with core's reasons.
        import re
        gaps = host_gaps(t)
        real, waiting = [], []
        for line in problems:
            mid = line.split(" ", 1)[0]
            said = re.search(r"nothing answers (\w+)", line)
            if said:
                gaps.setdefault(mid, set()).add(said.group(1))
            (waiting if (said or mid in gaps) and "HTTP 50" in line else real).append(line)
        assert not real, f"{len(real)} of {called} calls went wrong:\n" + "\n".join(real[:40])
        if waiting:
            why = sorted({f"{op} ({HOST_OPS.get(op, 'not in the module host yet')})" for m in gaps for op in gaps[m]})
            raise Pending(f"{len(waiting)} of {called} calls wait for host callbacks the module host doesn't answer yet: "
                          + "; ".join(why))

    @t.step(["SDK-034"], "each module's views are served to the apps")
    def _():
        with_views = {mid: man["views"] for mid, (_, man, _) in installed.items() if man.get("views")}
        t.need(with_views, "no installed module has views")
        served = [p for p in contract_paths(t) if "views" in p and "modules" in p]
        t.need(served, "the server doesn't serve module views yet (RS5c/RS5f: no views route in its contract)")
        problems = []
        for mid, views in with_views.items():
            for name in views:
                a = t.wants("adult").raw("GET", f"/modules/{mid}/views/{name}")
                if a.status != 200:
                    problems.append(f"{mid} view {name}: {a!r}")
        assert not problems, "\n".join(problems)

    @t.step(["SDK-064"], "each module's settings are read through the server")
    def _():
        t.need(installed, "no module installed")
        served = [p for p in contract_paths(t) if "settings" in p and "modules" in p]
        t.need(served, "the server doesn't serve module settings yet (RS5c: no module settings route in its contract)")
        problems = []
        for mid, (_, man, _) in installed.items():
            if man.get("settings"):
                a = t.admin.raw("GET", f"/modules/{mid}/settings")
                if a.status != 200:
                    problems.append(f"{mid}: {a!r}")
        assert not problems, "\n".join(problems)

    @t.step(["RT2-171"], "a module turned off stops answering, and on again it answers")
    def _():
        t.need(installed, "no module installed")
        mid, (m, man, routes) = next(iter(installed.items()))
        grants = [x["capability"] for x in m["asks"]]
        t.admin.put(f"/modules/{mid}", {"enabled": False, "grants": grants})
        a = t.admin.raw("GET", f"/modules/{mid}/anything")
        assert a.status == 404 and a.code == "WM5004", a
        t.admin.put(f"/modules/{mid}", {"enabled": True, "grants": grants})
        assert any(x["id"] == mid and x["enabled"] for x in t.admin.get("/modules").json["modules"])

    for x in (t.ctx.packages or {}).get("failed", []):
        @t.step(["RT2-175", "SDK-003"], f"{x['id']} builds and packs from {x['repo']}@{(x.get('rev') or '')[:9]}",
                owner=x["owner"], gating=False)
        def _(x=x):
            raise AssertionError(f"witty pack failed:\n{x['why']}")

    for x in (t.ctx.packages or {}).get("pending", []):
        @t.step(x.get("rows") or ["RT2-175"], f"{x['id']} is built and installed", owner=x.get("owner", "e2e"))
        def _(x=x):
            raise Pending(x["why"])


# Host API calls modules make back into the server, and the piece that answers each (from Server core).
HOST_OPS = {
    "getSettings": "RS5c: module settings, server and profile scope",
    "listLibraries": "RS5b: the Host API's library side",
    "listPlaces": "RS5b: the Host API's library side",
    "getStatsCatalog": "RS5b, from rust-system's hardware and diagnostics (#1128/#1147)",
    "getStatsNow": "RS5b, from rust-system's hardware and diagnostics (#1128/#1147)",
    "getStatsDrives": "RS5b, from rust-system's hardware and diagnostics (#1128/#1147)",
    "getStatsReport": "RS5b, from rust-system's hardware and diagnostics (#1128/#1147)",
    "getStore": "RS5f: the layout store",
}


def host_gaps(t):
    """Which host operations each module asked for and got "nothing answers" (WM3001), from the server's log."""
    import re
    gaps = {}
    try:
        text = pathlib.Path(t.server.log).read_text(errors="replace")
    except (OSError, AttributeError):
        return gaps
    for line in text.splitlines():
        m = re.search(r"nothing answers (\w+).*?module=\"?([\w-]+)", line)
        if m:
            gaps.setdefault(m.group(2), set()).add(m.group(1))
    return gaps
