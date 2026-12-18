# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""First-time setup, signing in and out, accounts and profiles."""
from harness.scenario import scenario

PASSWORD = "e2e-correct-horse-battery"
ADULT_PASSWORD = "e2e-adult-staple-battery"
DEVICE = "e2e harness"


@scenario("accounts", owner="core", summary="First-time setup, accounts, profiles and sessions")
def accounts(t):
    anon = t.server.client()

    @t.step(["RT4-027"], "first-time setup makes the administrator and signs it in")
    def _():
        a = anon.post("/setup/account", {"name": "owner", "password": PASSWORD, "device": DEVICE}, expect=201)
        assert a.json["account"]["role"] == "admin", a
        t.provides("admin", t.server.client(a.json["token"]))
        t.provides("adminId", a.json["account"]["id"])

    @t.step(["RT4-027"], "setup can't be done twice")
    def _():
        a = anon.raw("POST", "/setup/account", {"name": "intruder", "password": PASSWORD, "device": DEVICE})
        assert a.status in (403, 409), f"a second first account was allowed: {a!r}"

    @t.step(["RT2-080"], "the administrator's own account")
    def _():
        me = t.admin.get("/me").json
        assert me["name"] == "owner" and me["role"] == "admin", me

    @t.step(["RT2-041"], "a wrong password is refused, the right one signs in")
    def _():
        bad = anon.raw("POST", "/sessions", {"name": "owner", "password": "not-the-password", "device": DEVICE})
        assert bad.status == 401, bad
        good = anon.post("/sessions", {"name": "owner", "password": PASSWORD, "device": "second device"}, expect=201)
        t.provides("adminSecond", t.server.client(good.json["token"]))

    @t.step(["RT4-140", "SYS-010"], "the administrator makes an adult, a kids and a guest profile, with pictures")
    def _():
        made = {}
        for name, role, pw, pic in [
            ("robin", "adult", ADULT_PASSWORD, {"shape": "star", "colour": "teal"}),
            ("kit", "kids", None, {"shape": "rocket", "colour": "orange"}),
            ("visitor", "guest", None, None),
        ]:
            body = {"name": name, "role": role}
            if pw:
                body["password"] = pw
            if pic:
                body["picture"] = pic
            a = t.admin.post("/accounts", body, expect=201).json
            assert a["role"] == role, a
            if pic:
                assert a.get("picture") == pic, a
            made[name] = a["id"]
        t.provides("accounts", made)

    @t.step(["RT4-139"], "the accounts list holds all four")
    def _():
        names = {a["name"] for a in t.admin.get("/accounts").json["accounts"]}
        assert {"owner", "robin", "kit", "visitor"} <= names, names

    @t.step(["RT3-080", "RT3-078"], "the sign-in screen shows the profiles; kids sign in with a tap at home")
    def _():
        p = anon.get("/profiles").json
        by = {x["name"]: x for x in p["profiles"]}
        assert {"owner", "robin", "kit"} <= set(by), p
        assert by["kit"]["needsPassword"] is False, by["kit"]
        assert by["owner"]["needsPassword"] is True, by["owner"]

    @t.step(["RT2-041"], "the kids profile signs in with a tap, the adult with its password")
    def _():
        kid = anon.post("/sessions", {"name": "kit", "device": "kids tablet"}, expect=201).json
        assert kid["account"]["role"] == "kids", kid
        t.provides("kid", t.server.client(kid["token"]))
        adult = anon.post("/sessions", {"name": "robin", "password": ADULT_PASSWORD, "device": "phone"}, expect=201)
        t.provides("adult", t.server.client(adult.json["token"]))
        nopw = anon.raw("POST", "/sessions", {"name": "robin", "device": "phone"})
        assert nopw.status in (400, 401), f"an adult signed in without a password: {nopw!r}"

    @t.step(["RT3-079"], "a device switches from the administrator to the kids profile")
    def _():
        s = t.shared["adminSecond"].post("/sessions/switch", {"name": "kit", "device": "second device"}).json
        me = t.server.client(s["token"]).get("/me").json
        assert me["name"] == "kit", me

    @t.step(["RT4-139", "RT4-140"], "only the administrator manages accounts")
    def _():
        for who in ("kid", "adult"):
            for method, path, body in [("GET", "/accounts", None), ("POST", "/accounts", {"name": "x", "role": "guest"})]:
                a = t.shared[who].raw(method, path, body)
                assert a.status == 403, f"{who} {method} {path}: {a!r}"
        assert anon.raw("GET", "/accounts").status == 401

    @t.step(["RT4-144"], "the administrator renames a profile and changes its picture")
    def _():
        kid_id = t.shared["accounts"]["kit"]
        a = t.admin.put(f"/accounts/{kid_id}", {"name": "kit", "displayName": "Kit the Kid",
                                                 "picture": {"shape": "planet", "colour": "purple"}}).json
        assert a["displayName"] == "Kit the Kid" and a["picture"]["shape"] == "planet", a

    @t.step(["RT4-145", "RT4-024"], "a new password works, the old one doesn't")
    def _():
        robin = t.shared["adult"]
        robin.put("/me/password", {"current": ADULT_PASSWORD, "new": ADULT_PASSWORD + "-2"})
        old = anon.raw("POST", "/sessions", {"name": "robin", "password": ADULT_PASSWORD, "device": "x"})
        assert old.status == 401, old
        new = anon.post("/sessions", {"name": "robin", "password": ADULT_PASSWORD + "-2", "device": "phone"}, expect=201)
        t.provides("adult", t.server.client(new.json["token"]))

    @t.step(["RT4-023", "RT2-056"], "signing out ends that session's token and no other")
    def _():
        sessions = t.admin.get("/sessions").json["sessions"]
        assert any(s["current"] for s in sessions), sessions
        extra = anon.post("/sessions", {"name": "owner", "password": PASSWORD, "device": "to sign out"}, expect=201)
        c = t.server.client(extra.json["token"])
        mine = next(s for s in c.get("/sessions").json["sessions"] if s["current"])
        c.delete(f"/sessions/{mine['id']}")
        assert c.raw("GET", "/me").status == 401, "the token still works after signing out"
        assert t.admin.get("/me").status == 200

    @t.step(["RT4-141"], "the administrator removes the guest, and it can't sign in")
    def _():
        gid = t.shared["accounts"]["visitor"]
        t.admin.delete(f"/accounts/{gid}")
        a = anon.raw("POST", "/sessions", {"name": "visitor", "device": "x"})
        assert a.status in (401, 404), a
