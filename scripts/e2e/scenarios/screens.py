# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Pages the server draws (SDUI) as the apps ask for them: Home, the main menu, a library and a title page, the
commands a page offers, a person's own arrangement, and the pages modules add. Every app draws what these answer,
so each step goes through the API exactly as an app does."""
import json
import zipfile

from harness.api import Pending
from harness.scenario import scenario

WEB = {"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100, "locale": "en-GB"}
TV = {"platform": "tvos", "formFactor": "tv", "width": 1920, "height": 1080, "scalePercent": 200, "locale": "en-GB"}


def planned(a, what):
    if a.status == 501:
        raise Pending(f"{what} is planned (501) in this build (RS5: #1166 wms-screens)")
    return a


def page(c, screen, params=None, device=WEB, headers=None):
    body = dict(device, **({"params": params} if params else {}))
    return planned(c.raw("POST", f"/screens/{screen}", body, headers=headers), f"renderScreen {screen}")


def menu(c, device=WEB):
    return planned(c.raw("POST", "/menu", device), "renderMenu")


def commands(doc, into=None):
    """Every command a page or menu offers, as an app finds them: actions of type command, wherever they are."""
    into = [] if into is None else into
    if isinstance(doc, dict):
        if doc.get("type") == "command" and isinstance(doc.get("op"), str):
            into.append(doc["op"])
        for v in doc.values():
            commands(v, into)
    elif isinstance(doc, list):
        for v in doc:
            commands(v, into)
    return into


def texts(doc):
    """Every string in a document, to look for a title on it."""
    if isinstance(doc, dict):
        for v in doc.values():
            yield from texts(v)
    elif isinstance(doc, list):
        for v in doc:
            yield from texts(v)
    elif isinstance(doc, str):
        yield doc


def nodes(n):
    """Every section and part of a drawn page."""
    if isinstance(n, dict):
        yield n
        for child in n.get("children") or []:
            yield from nodes(child)


def module_screens(t, mods):
    """What each installed module's package brings to the pages: its screens files joined into one, by module."""
    p, out = t.ctx.packages or {"built": []}, {}
    for b in p["built"]:
        if b["id"] not in mods:
            continue
        with zipfile.ZipFile(p["folder"] / b["file"]) as z:
            names = (mods[b["id"]][1].get("ui") or {}).get("documents") or ["screens.json"]
            joined = {"pages": [], "navigation": []}
            for name in names:
                if name in z.namelist():
                    ui = json.loads(z.read(name))
                    for key in joined:
                        joined[key] += ui.get(key) or []
            out[b["id"]] = joined
    return out


def entries(m):
    """The menu's entries, the overflow's too."""
    out = []
    for key in ("items", "overflow", "entries"):
        v = m.get(key)
        if isinstance(v, list):
            out += [e for e in v if isinstance(e, dict)]
    return out


@scenario("screens", owner="core", needs=["accounts"], summary="Pages, the menu and commands, drawn by the server")
def screens(t):
    seen = {}

    @t.step(["LAY-103", "LAY-093", "RT4-003"], "Home is drawn for this person and kept by its tag (304 when unchanged)")
    def _():
        c = t.wants("adult")
        a = page(c, "home")
        assert a.status == 200 and isinstance(a.json, dict), f"POST /screens/home: {a!r}"
        assert a.headers.get("cache-control") == "private, no-cache", a.headers
        tag = a.headers.get("etag")
        assert tag, f"no ETag on the page: {a.headers}"
        again = page(c, "home", headers={"If-None-Match": tag})
        assert again.status == 304 and not again.body, f"the same page again with its tag: {again!r}"
        seen["home"] = a.json
        if t.shared.get("scanned"):
            film = t.shared.get("film")
            if film:
                assert film["title"] in set(texts(a.json)), f"{film['title']} isn't on Home after the scan"

    @t.step(["LAY-103"], "a page is only for someone signed in, and has to exist")
    def _():
        signed_out = page(t.server.client(), "home")
        assert signed_out.status == 401, f"signed out: {signed_out!r}"
        none = page(t.wants("adult"), "no-such-page")
        assert none.status == 404, f"a page that doesn't exist: {none!r}"
        hidden = page(t.wants("adult"), "library", {"library": "999999"})
        assert hidden.status == 404, f"a library page for a library this person can't see: {hidden!r}"

    @t.step(["LAY-113", "LAY-075"], "the main menu fits each device and always has Settings")
    def _():
        c = t.wants("adult")
        for device in (WEB, TV):
            a = menu(c, device)
            assert a.status == 200 and isinstance(a.json, dict), f"POST /menu ({device['formFactor']}): {a!r}"
            assert a.headers.get("etag"), a.headers
            m = a.json
            assert m.get("formFactor") == device["formFactor"], f"a {device['formFactor']} menu said {m.get('formFactor')}"
            assert any(e.get("screen") == "settings" for e in entries(m)), f"no Settings in the menu: {a.text(600)}"
            assert b"/api/v1/" not in a.body, "the menu points at old routes"
            seen.setdefault("menus", {})[device["formFactor"]] = m

    @t.step(["LAY-113"], "the menu lists each library the person can see", owner="core")
    def _():
        t.wants("libraries", "no library was added")
        m = seen.get("menus", {}).get("web")
        t.need(m, "the menu wasn't drawn")
        listed = set(texts(entries(m)))
        names = [lib["name"] for lib in t.wants("adult").get("/libraries").json["libraries"]]
        missing = [name for name in names if name not in listed]
        assert not missing, f"the menu doesn't name these libraries: {missing}"

    @t.step(["LAY-106", "LAY-107", "LAY-109"], "each library has its page, drawn for its kind", owner="core")
    def _():
        libs = t.wants("libraries", "no library was added")
        c = t.wants("adult")
        problems = []
        for kind, lid in libs.items():
            a = page(c, "library", {"library": str(lid)})
            if a.status != 200 or not isinstance(a.json, dict):
                problems.append(f"{kind} ({lid}): {a!r}")
        assert not problems, "\n".join(problems)

    @t.step(["LAY-111"], "a title's page is drawn, with the title on it")
    def _():
        film = t.wants("film", "no scanned film")
        a = page(t.wants("adult"), "detail", {"item": str(film["id"])})
        assert a.status == 200, f"the page of {film['title']}: {a!r}"
        assert film["title"] in set(texts(a.json)), f"{film['title']} isn't on its own page"

    @t.step(["SDK-079"], "a command runs only when a page offered it to this person")
    def _():
        c = t.wants("adult")
        ask = {"screen": "home"}
        fresh = t.server.client().raw("POST", "/commands/refresh", ask)
        assert fresh.status == 401, f"signed out: {fresh!r}"
        bad = planned(c.raw("POST", "/commands/a%20b", ask), "runCommand")
        assert bad.status == 404, f"a command name that can't exist: {bad!r}"
        # A command no page has offered to this session is refused, even a real one.
        other = t.wants("kid")
        refused = planned(other.raw("POST", "/commands/refresh", ask), "runCommand")
        assert refused.status == 403 and refused.code == "not_offered", f"nothing was offered to this session: {refused!r}"

    @t.step(["SDK-079", "LAY-093"], "a command Home offers runs and answers what the app does next")
    def _():
        home = seen.get("home")
        t.need(home, "Home wasn't drawn")
        offered = set(commands(home)) | set(commands(seen.get("menus", {}).get("web") or {}))
        t.need(offered, "neither Home nor the menu offers a command to this person yet")
        # Only refresh is run: it changes nothing. Others (session.end signs this person out) are proven on their own.
        t.need("refresh" in offered, f"Home and the menu don't offer refresh; they offer {sorted(offered)}")
        a = t.wants("adult").raw("POST", "/commands/refresh", {"screen": "home", "params": {}})
        planned(a, "runCommand refresh")
        assert a.status == 200 and isinstance(a.json, dict), f"refresh: {a!r}"

    @t.step(["LAY-101", "LAY-095"], "a person's own arrangement of Home is read and put back")
    def _():
        c = t.wants("adult")
        a = c.raw("GET", "/screens/home/personal?for=me")
        if a.status == 501:
            raise Pending("getPagePersonal is planned (501)")
        assert a.status == 200 and isinstance(a.json, dict), f"GET personal: {a!r}"
        reset = c.raw("DELETE", "/screens/home/personal?for=me")
        assert reset.status in (204, 501), f"DELETE personal: {reset!r}"
        if reset.status == 501:
            raise Pending("resetPagePersonal is planned (501)")
        for_everyone = c.raw("DELETE", "/screens/home/personal?for=everyone")
        assert for_everyone.status == 403, f"a person who isn't an administrator reset Home for everyone: {for_everyone!r}"

    @t.step(["SDK-026", "SDK-073"], "every page the real modules add is drawn, and its menu entries are there", owner="sdk")
    def _():
        mods = t.shared.get("modules")
        t.need(mods, "no module is installed")
        brought = module_screens(t, mods)
        t.need(any(ui.get("pages") for ui in brought.values()), "no installed module adds pages")
        c, problems = t.wants("adult"), []
        a = menu(c)
        assert a.status == 200, f"the menu: {a!r}"
        listed = {e.get("id") for e in entries(a.json)}
        for mid, ui in brought.items():
            for e in ui.get("navigation", []):
                # One with a condition is there for some people and devices only.
                if not e.get("when") and e.get("placement", {}).get("web") != "hidden" and e["id"] not in listed:
                    problems.append(f"{mid}: its menu entry {e['id']} isn't in the menu")
            for p in ui.get("pages", []):
                # A page for a kind of library or title is drawn for one of those, under "library" or "detail".
                if p.get("kind") in ("library", "detail"):
                    continue
                a = page(c, p["id"])
                if a.status != 200:
                    problems.append(f"{mid}: its page {p['id']}: {a!r}")
                    continue
                failed = [n.get("id") for n in nodes(a.json.get("root")) if n.get("state") == "error"]
                if failed:
                    problems.append(f"{mid}: on its page {p['id']}, these sections didn't answer: {failed}")
        assert not problems, "\n".join(problems)

    @t.step(["PLAY-677"], "with games off, the real games modules are gone for that person", owner="core")
    def _():
        mods = t.shared.get("modules")
        t.need(mods, "no module is installed")
        brought = module_screens(t, mods)
        games = {mid for mid, ui in brought.items() if mods[mid][1].get("categories") == ["games"] and ui["pages"]}
        t.need(games, "no installed module is about games")
        c = t.wants("adult")
        me = c.get("/me").json["id"]
        before = t.admin.get(f"/accounts/{me}/limits").json
        t.admin.put(f"/accounts/{me}/limits", {"off": ["games"]})
        try:
            listed = {e.get("id") for e in entries(menu(c).json)}
            problems = [f"{mid}: {e['id']} is still in the menu" for mid in games
                        for e in brought[mid]["navigation"] if e["id"] in listed]
            for mid in games:
                for p in brought[mid]["pages"]:
                    a = page(c, p["id"])
                    if p.get("kind") not in ("library", "detail") and (a.status, a.code) != (403, "feature_off"):
                        problems.append(f"{mid}: its page {p['id']} answered {a!r}")
        finally:
            t.admin.put(f"/accounts/{me}/limits", before)
        assert not problems, "\n".join(problems)
