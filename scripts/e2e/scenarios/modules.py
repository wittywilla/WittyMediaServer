# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Real modules, built from their pinned commits: installed, turned on, and their routes, views and settings called."""
import pathlib
import json
import zipfile

from harness.api import Pending
from harness.scenario import scenario
from scenarios.accounts import PASSWORD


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
    """The paths this server answers: an operation marked `x-witty-status: planned` is in the contract but answers 501,
    so a path with only planned operations is left out, and a step that needs it stays pending until it's built."""
    paths = t.server.client().get("/openapi.json").json.get("paths", {})
    methods = {"get", "put", "post", "delete", "patch", "head", "options"}
    return {p: ops for p, ops in paths.items()
            if any(m in methods and isinstance(op, dict) and op.get("x-witty-status") != "planned"
                   for m, op in ops.items())}


def answered(t, a, what):
    """A planned operation answers 501: pending, not failing."""
    t.need(a.status != 501, f"{what} answers 501 ({a.code or 'planned'}): not built yet")
    return a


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
        # Taking a publisher the server doesn't know asks for the password again.
        t.admin.post("/me/confirm", {"password": PASSWORD}, expect=(200, 204))
        for b in p["built"]:
            path = p["folder"] / b["file"]
            # Each run signs with a key of its own, so its publisher is never one the server knows.
            a = t.admin.raw("POST", "/modules/install?accept=publisher", path.read_bytes(),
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
                a = t.admin.raw("PUT", f"/modules/{mid}", {"enabled": True, "grants": [], "version": m["version"]})
                if a.status != 400:
                    problems.append(f"{mid} turned on without {needed}: {a!r}")
            a = t.admin.raw("PUT", f"/modules/{mid}", {"enabled": True, "grants": [x["capability"] for x in m["asks"]],
                                                         "version": m["version"]})
            if a.status != 200 or not (a.json or {}).get("enabled"):
                problems.append(f"{mid} didn't turn on: {a!r}")
        assert not problems, "\n".join(problems)

    @t.step(["SDK-057"], "the server lets only the right people call each module's routes", owner="core")
    def _():
        t.need(installed, "no module installed")
        problems, called = [], 0
        for mid, (m, man, routes) in installed.items():
            for path, op, auth in simple_gets(routes):
                called += 1
                if auth == "admin":
                    b = t.wants("adult").raw("GET", f"/modules/{mid}{path}")
                    if b.status != 403:
                        problems.append(f"{mid} {op} is for administrators, and a person got {b!r}")
                if auth != "public" and t.server.client().raw("GET", f"/modules/{mid}{path}").status != 401:
                    problems.append(f"{mid} {op} answered someone signed out")
        assert called, "no module has a GET route without parameters"
        assert not problems, f"{len(problems)} of {called} routes let the wrong person in:\n" + "\n".join(problems[:40])

    # Each module's own answers are that module's: a route it declares and doesn't answer yet is reported to its
    # owner, and doesn't fail the server's run. A route that fails only because the module host doesn't answer a
    # callback yet (WM3001) is pending on that host piece.
    owners = {b["id"]: b.get("owner", "sdk") for b in (t.ctx.packages or {}).get("built", [])}
    for mid in sorted(installed):
        @t.step(["SDK-032"], f"{mid}'s own GET routes answer through the server", owner=owners.get(mid, "sdk"),
                gating=False)
        def _(mid=mid):
            import re
            m, man, routes = installed[mid]
            problems, called = [], 0
            for path, op, auth in simple_gets(routes):
                who = t.admin if auth == "admin" else t.wants("adult")
                a = who.raw("GET", f"/modules/{mid}{path}")
                called += 1
                if a.status >= 500 or a.code == "WM5004" or (a.status == 404 and a.code is None):
                    problems.append(f"{op} GET {path}: {a!r}")
            t.need(called, f"{mid} has no GET route without parameters")
            gaps = set(host_gaps(t).get(mid, set()))
            real, waiting = [], []
            for line in problems:
                said = re.search(r"nothing answers (\w+)", line)
                if said:
                    gaps.add(said.group(1))
                # A 501 is the module saying it can't offer this yet (a host callback it needs answers 501): pending.
                (waiting if ((said or gaps) and "HTTP 50" in line) or "HTTP 501" in line else real).append(line)
            assert not real, f"{len(real)} of {called} routes went wrong:\n" + "\n".join(real[:40])
            if waiting:
                why = sorted(f"{op} ({HOST_OPS.get(op, 'not in the module host yet')})" for op in gaps) or \
                    ["the module answers 501: a host callback it needs isn't answered yet"]
                raise Pending(f"{len(waiting)} of {called} routes wait for host callbacks the module host doesn't "
                              "answer yet: " + "; ".join(why))

    @t.step(["SDK-034"], "each module's views are served to the apps")
    def _():
        with_views = {mid: man["views"] for mid, (_, man, _) in installed.items() if man.get("views")}
        t.need(with_views, "no installed module has views")
        served = [p for p in contract_paths(t) if "views" in p and "modules" in p]
        t.need(served, "the server doesn't serve module views yet (RS5c/RS5f: no views route in its contract)")
        problems = []
        for mid, views in with_views.items():
            for name in views:
                a = answered(t, t.wants("adult").raw("GET", f"/modules/{mid}/views/{name}"), "GET /modules/{id}/views/{name}")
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
                a = answered(t, t.admin.raw("GET", f"/modules/{mid}/settings"), "GET /modules/{id}/settings")
                if a.status != 200:
                    problems.append(f"{mid}: {a!r}")
        assert not problems, "\n".join(problems)

    @t.step(["RT2-171"], "a module turned off stops answering, and on again it answers")
    def _():
        t.need(installed, "no module installed")
        mid, (m, man, routes) = next(iter(installed.items()))
        grants = [x["capability"] for x in m["asks"]]
        t.admin.put(f"/modules/{mid}", {"enabled": False, "grants": grants, "version": m["version"]})
        a = t.admin.raw("GET", f"/modules/{mid}/anything")
        assert a.status == 404 and a.code == "WM5004", a
        t.admin.put(f"/modules/{mid}", {"enabled": True, "grants": grants, "version": m["version"]})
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
        m = re.search(r"nothing answers (\w+)", line)
        if not m:
            continue
        # The module is named as module="id" or, in newer logs, by its crate: "target":"wittyphotos::model".
        who = re.search(r'module=\"?([\w-]+)', line) or re.search(r'"target":"([a-z0-9_]+)::', line)
        if who:
            gaps.setdefault(who.group(1).replace("_", ""), set()).add(m.group(1))
    return gaps
