# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""WittyPlay as a person uses it: the consoles page and the Games home, a game they keep notes on and favourite,
their own player settings and controller profiles, friends and who a Kids profile may have, and what only an
administrator may reach. Nothing is played: the one start asked for has to be refused, and nothing makes a sound. The only game is a file of
zeros with a console's header, made for the run, so the scan has something to find.

Routes are WittyPlay's own (its api.json at the pinned commit), called through the server at
/modules/wittyplay/<path>. The module's contract has no response schemas (every 200 is an empty object), so the
shapes asserted here are the ones the module's handlers build.
"""
import re
import urllib.parse

from harness.api import Pending
from harness.scenario import scenario
from scenarios.libraries import scan, scan_ok
from scenarios.modules import HOST_OPS, host_gaps
from scenarios.playback import HLS_ONLY

MOD = "/modules/wittyplay"
GAME = "Witty Test Game"
# Host operations WittyPlay asks of the server that scenarios.modules doesn't know about yet.
HOST_OPS = {**HOST_OPS, "listUsers": "RS5b: the Host API's accounts side (friends and Kids profiles' friends)"}


def waiting_on(t, a):
    """Host operations the module asked for and the server doesn't answer (WM3001 "nothing answers X"), from the
    answer and the server's log."""
    gaps = set(host_gaps(t).get("wittyplay", set()))
    said = re.search(r"nothing answers (\w+)", a.text(2000))
    if said:
        gaps.add(said.group(1))
    if "profiles can't be read right now" in a.text(2000):  # PLAY502: its listUsers call failed
        gaps.add("listUsers")
    return gaps


def hit(t, who, method, path, body=None, expect=(200,), **kw):
    """One call to a WittyPlay route. A 501 or a failure that is only a host callback the server doesn't answer
    is Pending, naming it; any other status that isn't expected is a failure."""
    a = who.raw(method, MOD + path, body, **kw)
    where = f"{method} {MOD}{path}"
    if a.status == 501:
        raise Pending(f"{where} answers 501 ({a.code or 'planned'})")
    if a.status == 404 and a.code == "WM5004":
        raise Pending(f"WittyPlay isn't answering ({where}: {a.code}): it isn't turned on")
    if a.status >= 500:
        gaps = waiting_on(t, a)
        if gaps:
            why = "; ".join(sorted(f"{op} ({HOST_OPS.get(op, 'not in the module host yet')})" for op in gaps))
            raise Pending(f"{where} waits for host callbacks the module host doesn't answer yet: {why}")
        raise AssertionError(f"{where}: {a!r}")
    want = expect if isinstance(expect, tuple) else (expect,)
    assert a.status in want, f"{where}: expected {'/'.join(map(str, want))}, got {a!r}"
    return a


def make_game(t):
    """A games folder with one file that has a Nintendo Entertainment System header and nothing else in it."""
    import pathlib
    folder = pathlib.Path(t.ctx.media["root"]) / "games" / "nes"
    rom = folder / f"{GAME}.nes"
    if not rom.exists():
        folder.mkdir(parents=True, exist_ok=True)
        # "NES" 1A, one 16 KB program bank, one 8 KB picture bank, flags 0, then zeros.
        rom.write_bytes(b"NES\x1a" + bytes([1, 1, 0, 0]) + bytes(8) + bytes(16384 + 8192))
    return str(folder.parent)


@scenario("wittyplay", owner="wittyplay", needs=["modules", "libraries"],
          summary="WittyPlay: consoles, a game's notes, settings, controller profiles, friends, Kids limits")
def wittyplay(t):
    def play():
        mods = t.wants("modules", "no modules were installed")
        if "wittyplay" not in mods:
            raise Pending("WittyPlay's package wasn't built or didn't install")
        return mods["wittyplay"]

    def ids():
        return t.wants("accounts")

    @t.step(["PLAY-551", "PLAY-372", "LIB-148"], "a games library over a folder is scanned and the game is found",
            gating=False)
    def _():
        play()
        root = make_game(t)
        lib = t.admin.post("/libraries", {"name": "Witty Test Games", "kind": "games", "folders": [root]},
                           expect=201).json
        ok, done = scan_ok(scan(t, lib["id"], "the games scan", timeout=120))
        assert ok, f"the games scan found problems: {done}"
        found = t.admin.get(f"/items?library={lib['id']}", what="listing games").json["items"]
        t.need(found, "the scan made no game item: WittyPlay's scan hook isn't answering through the server yet")
        assert (found[0].get("module"), found[0].get("moduleKind")) == ("wittyplay", "game"), found[0]
        assert found[0]["title"] == GAME, found[0]
        t.provides("game", found[0])
        t.provides("gamesLibrary", lib["id"])
        s = hit(t, t.wants("adult"), "GET", "/games/scanning").json
        assert isinstance(s, (dict, list)), s

    @t.step(["LIB-140"], "a profile with Games turned off can't list, search, open or play a game", owner="library")
    def _():
        game, me, account = t.wants("game"), t.wants("adult"), ids()["robin"]
        gid, lib = str(game["id"]), t.wants("gamesLibrary")

        def seen():
            """What this person can do with the game, by asking for it."""
            listed = me.raw("GET", f"/items?library={lib}")
            found = me.raw("GET", "/items?search=" + urllib.parse.quote(GAME))
            assert found.status == 200 and listed.status in (200, 403, 404), (listed, found)
            has = lambda a: a.status == 200 and gid in [str(i["id"]) for i in a.json["items"]]
            return {"lists": has(listed), "finds": has(found), "opens": me.raw("GET", f"/items/{gid}").status == 200}

        limits = f"/accounts/{account}/limits"
        before = t.admin.get(limits).json
        # Seen first, so that not seeing it afterwards is the switch's doing.
        assert "games" not in before.get("off", []), before
        assert seen() == {"lists": True, "finds": True, "opens": True}, "the game can't be seen with Games on"
        t.admin.put(limits, {**before, "off": [*before.get("off", []), "games"]})
        try:
            assert seen() == {"lists": False, "finds": False, "opens": False}, "a game is still seen with Games off"
            a = me.raw("POST", f"/items/{gid}/playback", {"device": HLS_ONLY})
            assert a.status in (403, 404), f"the server plays a game with Games off: {a!r}"
            hit(t, me, "POST", f"/games/{gid}/play", {}, expect=(403, 404))
        finally:
            t.admin.put(limits, before)
        assert seen() == {"lists": True, "finds": True, "opens": True}, "the game didn't come back with Games on again"

    # Not gating while the pinned WittyPlay only hides what the server hides: gating with the commit that reads the switch.
    @t.step(["LIB-140"], "WittyPlay itself refuses a profile with Games turned off, with or without a game named",
            gating=False)
    def _():
        play()
        game, me = t.wants("game"), t.wants("adult")
        limits = f"/accounts/{ids()['robin']}/limits"
        asked = ("/games/recent", f"/games/{game['id']}")
        before = t.admin.get(limits).json
        # Answered first, so that the refusal afterwards is the switch's doing.
        for path in asked:
            hit(t, me, "GET", path)
        t.admin.put(limits, {**before, "off": [*before.get("off", []), "games"]})
        try:
            hit(t, me, "GET", "/games/recent", expect=403)
            hit(t, me, "GET", f"/games/{game['id']}", expect=(403, 404))
            hit(t, me, "POST", f"/games/{game['id']}/play", {}, expect=403)
        finally:
            t.admin.put(limits, before)
        for path in asked:
            hit(t, me, "GET", path)

    @t.step(["PLAY-371", "PLAY-212", "PLAY-081", "PLAY-373"],
            "the consoles page lists every console, and says how a client can connect", gating=False)
    def _():
        play()
        c = t.wants("adult")
        consoles = hit(t, c, "GET", "/games/consoles").json
        assert isinstance(consoles, list) and consoles, consoles
        by = {x["id"]: x for x in consoles}
        assert {"nes", "snes", "gb", "gba"} <= set(by), sorted(by)
        nes = by["nes"]
        assert ".nes" in nes["extensions"] and isinstance(nes["installed"], list) and isinstance(nes["ready"], bool), nes
        assert all("customCores" not in x and "defaultCore" not in x for x in consoles), \
            "a person is shown what only an administrator sees"
        lib = t.shared.get("gamesLibrary")
        if lib:
            counted = hit(t, c, "GET", f"/games/consoles?library={lib}").json
            assert {x["id"]: x for x in counted}["nes"]["count"] >= 1, "the library's game wasn't counted for its console"
        modes = hit(t, c, "GET", "/games/modes?client=browser").json
        assert modes, modes
        assert t.server.client().raw("GET", f"{MOD}/games/consoles").status == 401

    @t.step(["PLAY-404", "PLAY-415"], "the Games home and a library's filters open", gating=False)
    def _():
        play()
        lib = t.wants("gamesLibrary")
        home = hit(t, t.wants("adult"), "GET", f"/games/home?library={lib}").json
        assert {"hero", "continue", "recent", "favourites", "shelves"} <= set(home), sorted(home)
        assert isinstance(home["shelves"], list), home
        hit(t, t.wants("kid"), "GET", "/games/home")
        facets = hit(t, t.wants("adult"), "GET", f"/games/facets?library={lib}").json
        assert isinstance(facets, dict), facets
        hit(t, t.wants("adult"), "GET", "/games/facets", expect=404)  # a library has to be named

    @t.step(["PLAY-343", "PLAY-344", "PLAY-345", "PLAY-346", "PLAY-047", "PLAY-001"],
            "a person changes their own player settings, sees where each value came from, and can put them back",
            gating=False)
    def _():
        play()
        me = t.wants("adult")
        schema = hit(t, me, "GET", "/games/settings/schema").json
        keys = {s["key"]: s for s in schema["settings"]}
        assert {"audio.volume", "display.scaling"} <= set(keys), sorted(keys)[:20]
        assert {"server", "person", "console", "game"} <= set(schema["levels"]) and schema["presets"], schema["levels"]
        first = hit(t, me, "GET", "/games/settings").json
        assert first["resolved"]["sources"]["audio.volume"] == "builtin", first["resolved"]["sources"]["audio.volume"]
        changed = hit(t, me, "PUT", "/games/settings", {
            "level": "person", "settings": {"audio.volume": 0.4, "display.scaling": "smooth", "no.such.setting": 1},
        }).json
        assert changed["resolved"]["values"]["audio.volume"] == 0.4, changed["resolved"]
        assert changed["resolved"]["sources"]["display.scaling"] == "person", changed["resolved"]["sources"]
        assert [i["path"] for i in changed["ignored"]] == ["no.such.setting"], changed["ignored"]
        again = hit(t, me, "GET", "/games/settings").json
        assert again["resolved"]["values"]["display.scaling"] == "smooth", again["resolved"]
        out_of_range = hit(t, me, "PUT", "/games/settings", {"level": "person", "settings": {"audio.volume": 9}}).json
        assert "audio.volume" in [i["path"] for i in out_of_range["ignored"]], out_of_range["ignored"]
        assert out_of_range["resolved"]["values"]["audio.volume"] == 0.4, "a value out of range replaced a good one"
        checked = hit(t, me, "POST", "/games/settings/validate", {"document": ""}, expect=(200, 422)).json
        assert "ok" in checked or "report" in checked, checked
        hit(t, me, "GET", "/games/settings?console=nowhere", expect=404)
        # Taking one value away (null) puts it back; a reset puts everything back.
        gone = hit(t, me, "PUT", "/games/settings", {"level": "person", "settings": {"audio.volume": None}}).json
        assert gone["resolved"]["sources"]["audio.volume"] == "builtin", gone["resolved"]["sources"]
        reset = hit(t, me, "PUT", "/games/settings", {"level": "person", "reset": True}).json
        assert reset["resolved"]["sources"]["display.scaling"] == "builtin", reset["resolved"]["sources"]

    @t.step(["PLAY-345", "PLAY-344", "PLAY-047"],
            "each profile's settings are its own; only an administrator changes what everyone starts with",
            gating=False)
    def _():
        play()
        adult, kid, owner = t.wants("adult"), t.wants("kid"), t.admin
        hit(t, adult, "PUT", "/games/settings", {"level": "person", "settings": {"audio.volume": 0.3}})
        kids = hit(t, kid, "GET", "/games/settings").json
        assert kids["resolved"]["sources"]["audio.volume"] != "person", "a profile saw another profile's setting"
        mine = hit(t, kid, "PUT", "/games/settings", {"level": "person", "settings": {"audio.volume": 0.6}}).json
        assert mine["resolved"]["values"]["audio.volume"] == 0.6, mine["resolved"]
        assert hit(t, adult, "GET", "/games/settings").json["resolved"]["values"]["audio.volume"] == 0.3
        for who in (adult, kid):
            hit(t, who, "PUT", "/games/settings", {"level": "server", "settings": {"display.scaling": "pixel"}},
                expect=403)
        hit(t, owner, "PUT", "/games/settings", {"level": "server", "settings": {"display.scaling": "pixel"}})
        try:
            seen = hit(t, kid, "GET", "/games/settings").json["resolved"]["sources"]["display.scaling"]
            assert seen == "server", f"what the administrator set for everyone didn't reach a Kids profile: {seen}"
        finally:
            hit(t, owner, "PUT", "/games/settings", {"level": "server", "reset": True})
            for who in (adult, kid):
                hit(t, who, "PUT", "/games/settings", {"level": "person", "reset": True})

    @t.step(["PLAY-349", "PLAY-350", "PLAY-351", "PLAY-352", "PLAY-348"],
            "a person favourites a game and keeps a note; it is theirs alone, and the favourites list shows it",
            gating=False)
    def _():
        play()
        game, me, kid = t.wants("game"), t.wants("adult"), t.wants("kid")
        gid = game["id"]
        fresh = hit(t, me, "GET", f"/games/{gid}/meta").json
        assert fresh["favourite"] is False and fresh["note"] == "", fresh
        kept = hit(t, me, "PUT", f"/games/{gid}/meta", {"favourite": True, "note": "Witty Test note"}).json
        assert kept["favourite"] is True and kept["note"] == "Witty Test note", kept
        assert hit(t, me, "GET", f"/games/{gid}/meta").json["note"] == "Witty Test note"
        hit(t, me, "PUT", f"/games/{gid}/meta", {"note": "x" * (8 << 10) + "y"}, expect=400)
        hit(t, me, "GET", "/games/99999999/meta", expect=404)
        favourites = hit(t, me, "GET", "/games/recent?favourites=1").json
        assert [str(x["item"]["id"]) for x in favourites] == [str(gid)], favourites
        assert favourites[0]["favourite"] is True, favourites
        assert not favourites[0]["item"].get("files"), "a game's place on disk was handed to a client"
        # The note is this person's: a Kids profile that may see the game starts with none, or can't see it at all.
        if kid.raw("GET", f"/items/{gid}").status == 200:
            assert hit(t, kid, "GET", f"/games/{gid}/meta").json["note"] == ""
            assert hit(t, kid, "GET", "/games/recent?favourites=1").json == []
        assert hit(t, me, "PUT", f"/games/{gid}/cheats", {"cheats": []}).json == []
        assert hit(t, me, "GET", f"/games/{gid}/cheats").json == []
        hit(t, me, "PUT", f"/games/{gid}/meta", {"favourite": False, "note": ""})

    profile = {"name": "Witty Test Pad", "kind": "gamepad", "console": "nes", "controller": "", "active": True,
               "map": {}, "options": {}}

    @t.step(["PLAY-287", "PLAY-288", "PLAY-289", "PLAY-293", "PLAY-294", "PLAY-296", "PLAY-297", "PLAY-290",
             "PLAY-510"], "a person makes a controller profile, renames it, copies it and chooses which one is used",
            gating=False)
    def _():
        play()
        me = t.wants("adult")
        known = hit(t, me, "GET", "/game-controllers").json
        assert known, "the server knows no controller models"
        made = hit(t, me, "POST", "/game-profiles", profile, expect=(200, 201)).json
        assert made["id"] > 0 and made["name"] == "Witty Test Pad" and made["active"] is True, made
        t.provides("profile", made)
        assert made["id"] in [p["id"] for p in hit(t, me, "GET", "/game-profiles?console=nes").json]
        assert hit(t, me, "GET", f"/game-profiles/{made['id']}").json["console"] == "nes"
        renamed = hit(t, me, "PUT", f"/game-profiles/{made['id']}", {**profile, "name": "Witty Test Pad 2"}).json
        assert renamed["id"] == made["id"] and renamed["name"] == "Witty Test Pad 2", renamed
        copy = hit(t, me, "POST", f"/game-profiles/{made['id']}/copy", expect=(200, 201)).json
        assert copy["id"] != made["id"] and copy["name"] == "Witty Test Pad 2 copy" and copy["active"] is False, copy
        t.provides("profileCopy", copy)
        # Of two profiles for one scope, one is in use: choosing the copy takes it from the first.
        chosen = hit(t, me, "POST", f"/game-profiles/{copy['id']}/active", {"active": True}).json
        assert chosen["active"] is True, chosen
        assert hit(t, me, "GET", f"/game-profiles/{made['id']}").json["active"] is False
        used = hit(t, me, "GET", "/game-profiles/resolve?console=nes&kind=gamepad").json
        assert used["profile"]["id"] == copy["id"] and "map" in used and "options" in used, used
        hit(t, me, "GET", "/game-profiles/resolve?console=nowhere", expect=404)
        hit(t, me, "POST", "/game-profiles", {**profile, "console": "nowhere"}, expect=400)
        hit(t, me, "POST", "/game-profiles", {**profile, "name": ""}, expect=400)
        hit(t, me, "POST", "/game-profiles", {**profile, "kind": "knob"}, expect=400)

    @t.step(["PLAY-291", "PLAY-292", "PLAY-295", "PLAY-286"],
            "profiles export and import, no one else can reach them, and deleting one removes it", gating=False)
    def _():
        play()
        me, kid = t.wants("adult"), t.wants("kid")
        made, copy = t.wants("profile"), t.wants("profileCopy")
        file = hit(t, me, "GET", "/game-profiles/export").json
        assert file["profiles"] and all(p["active"] is False and p["id"] == 0 for p in file["profiles"]), file
        done = hit(t, me, "POST", "/game-profiles/import", file).json
        assert done["imported"] and not done["rejected"], done
        hit(t, me, "POST", "/game-profiles/import", {"format": "not a profile file"}, expect=400)
        # They are this person's alone: another profile can neither read, change nor delete them.
        assert hit(t, kid, "GET", "/game-profiles").json == []
        for method, path in [("GET", ""), ("PUT", ""), ("DELETE", ""), ("POST", "/copy")]:
            hit(t, kid, method, f"/game-profiles/{made['id']}{path}", profile if method == "PUT" else None,
                expect=404)
        for p in [made, copy, *done["imported"]]:
            hit(t, me, "DELETE", f"/game-profiles/{p['id']}")
            hit(t, me, "GET", f"/game-profiles/{p['id']}", expect=404)
        assert hit(t, me, "GET", "/game-profiles").json == []

    @t.step(["PLAY-285", "PLAY-110", "PLAY-139"], "a console's controls are what a person draws and maps",
            gating=False)
    def _():
        play()
        me = t.wants("adult")
        nes = hit(t, me, "GET", "/consoles/nes/controls").json
        assert nes["console"] == "nes" and {"pad", "controls", "targets", "defaults"} <= set(nes), sorted(nes)
        assert nes["controls"] and nes["targets"], nes
        other = hit(t, me, "GET", "/consoles/wittytest/controls", expect=(200, 404))
        if other.status == 200:
            assert other.json["console"] == "wittytest"
        hit(t, me, "GET", "/consoles/nowhere/controls", expect=404)

    @t.step(["PLAY-298", "PLAY-299", "PLAY-300", "PLAY-512"],
            "a person sets the controller screen's background, and puts it back; others keep the default",
            gating=False)
    def _():
        play()
        me, kid = t.wants("adult"), t.wants("kid")
        default = hit(t, me, "GET", "/game-background").json
        assert default == {"version": 0, "fit": "cover", "x": 50, "y": 50, "dim": 50}, default
        set_to = {"fit": "contain", "x": 20, "y": 80, "dim": 30}
        got = hit(t, me, "PUT", "/game-background", set_to).json
        assert {k: got[k] for k in set_to} == set_to and got["version"] == 0, got
        assert hit(t, me, "GET", "/game-background").json["fit"] == "contain"
        assert hit(t, kid, "GET", "/game-background").json == default, "a background reached another profile"
        for bad in ({**set_to, "dim": 95}, {**set_to, "fit": "stretch"}, {**set_to, "x": 101}):
            hit(t, me, "PUT", "/game-background", bad, expect=400)
        hit(t, me, "DELETE", "/game-background", expect=(200, 204))
        assert hit(t, me, "GET", "/game-background").json == default

    @t.step(["PLAY-362", "PLAY-363", "PLAY-585"],
            "a person chooses what friends see: what they play, and whether they appear online", gating=False)
    def _():
        play()
        me = t.wants("adult")
        first = hit(t, me, "GET", "/games/online/me").json
        assert first == {"sharePlaying": True, "appearOnline": True, "canShare": True}, first
        off = hit(t, me, "PUT", "/games/online/me", {"appearOnline": False}).json
        assert off["appearOnline"] is False and off["sharePlaying"] is True, off
        assert hit(t, me, "GET", "/games/online/me").json["appearOnline"] is False
        hit(t, me, "PUT", "/games/online/me", {}, expect=400)
        hit(t, me, "PUT", "/games/online/me", {"sharePlaying": "yes"}, expect=400)
        on = hit(t, me, "PUT", "/games/online/me", {"appearOnline": True}).json
        assert on["appearOnline"] is True, on

    @t.step(["PLAY-364", "PLAY-365", "PLAY-366", "PLAY-587", "PLAY-586"],
            "a Kids profile has no friends until an administrator chooses them, and can't choose its own",
            gating=False)
    def _():
        play()
        adult, kid, owner = t.wants("adult"), t.wants("kid"), t.admin
        kit, robin = int(ids()["kit"]), int(ids()["robin"])
        # Each profile is seen by the module once it has asked for something.
        hit(t, adult, "GET", "/games/online/me")
        hit(t, kid, "GET", "/games/online/me")
        assert hit(t, kid, "GET", "/games/online/friends").json == [], "a Kids profile has friends nobody chose"
        before = {f["id"] for f in hit(t, adult, "GET", "/games/online/friends").json}
        assert kit not in before, "a Kids profile is a friend before it was given any"
        for who in (adult, kid):
            hit(t, who, "GET", f"/games/online/kids/{kit}", expect=403)
            hit(t, who, "PUT", f"/games/online/kids/{kit}", {"friends": [robin]}, expect=403)
        view = hit(t, owner, "GET", f"/games/online/kids/{kit}").json
        assert view["user"] == kit and view["friends"] == [], view
        assert kit not in {c["id"] for c in view["candidates"]} and robin in {c["id"] for c in view["candidates"]}, view
        hit(t, owner, "PUT", f"/games/online/kids/{kit}", {"friends": [999999]}, expect=400)
        try:
            chosen = hit(t, owner, "PUT", f"/games/online/kids/{kit}", {"friends": [robin, kit]}).json
            assert chosen["friends"] == [robin], f"a profile is never its own friend, or kept twice: {chosen}"
            assert {c["id"] for c in chosen["candidates"] if c["approved"]} == {robin}, chosen
            mine = hit(t, kid, "GET", "/games/online/friends").json
            assert {f["id"] for f in mine} == {robin}, f"a Kids profile sees more than was chosen for it: {mine}"
            assert all(f["state"] in ("playing", "online", "away", "offline") for f in mine), mine
            assert kit in {f["id"] for f in hit(t, adult, "GET", "/games/online/friends").json}
        finally:
            hit(t, owner, "PUT", f"/games/online/kids/{kit}", {"friends": []})
        assert hit(t, kid, "GET", "/games/online/friends").json == []

    @t.step(["PLAY-375", "PLAY-321", "PLAY-424", "PLAY-377", "PLAY-588"],
            "the games settings and emulator routes are for administrators; a Kids profile sees only what it may",
            gating=False)
    def _():
        play()
        adult, kid, owner = t.wants("adult"), t.wants("kid"), t.admin
        for who in (adult, kid):
            for method, path, body in [("GET", "/gaming", None), ("GET", "/gaming/settings", None),
                                       ("PUT", "/gaming/settings", {}), ("GET", "/docker/status", None),
                                       ("GET", "/gamemeta/sources", None)]:
                hit(t, who, method, path, body, expect=403)
        for path in ("/gaming", "/docker/status", "/gamemeta/sources"):
            assert hit(t, owner, "GET", path).json is not None, path
        # A Kids profile reaches a game only if the server lets it see the item.
        gid = t.wants("game")["id"]
        sees = kid.raw("GET", f"/items/{gid}").status == 200
        a = hit(t, kid, "GET", f"/games/{gid}/meta", expect=(200,) if sees else (404,))
        assert a.status == (200 if sees else 404)
        hit(t, kid, "GET", f"/games/{gid}/saves", expect=(200,) if sees else (404,))

    @t.step(["PLAY-320", "PLAY-457", "PLAY-306"], "nothing is playing: no game now, no saves, no session to open",
            gating=False)
    def _():
        play()
        me, other = t.wants("adult"), t.wants("kid")
        gid = t.wants("game")["id"]
        # The contract lists only 200 for this route; the module answers 204 when nothing is being played.
        now = hit(t, me, "GET", "/games/playing", expect=(200, 204))
        if now.status == 200:
            assert not now.json or "id" in now.json, now.json
        assert hit(t, me, "GET", f"/games/{gid}/saves").json == []
        for who in (me, other):
            hit(t, who, "GET", "/play/no-such-game", expect=404)
            hit(t, who, "DELETE", "/play/no-such-game", expect=404)
