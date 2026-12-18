# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Screen time: a kids profile outside its hours can't start, and one whose allowance runs out is stopped mid-play."""
import datetime
import time

from harness.scenario import scenario
from scenarios.playback import HLS_ONLY, absolute, fetch, join, playlist_uris


def hhmm(dt):
    return dt.strftime("%H:%M")


@scenario("screen-time", owner="core", needs=["accounts"], summary="Hours and allowance refuse and stop playing")
def screen_time(t):
    def kid_id():
        return t.wants("accounts")["kit"]

    def state():
        return t.admin.get(f"/accounts/{kid_id()}/screen-time").json

    @t.step(["LIB-136", "LIB-137", "RT2-097"], "before its first hour a kids profile may not play, and is told why")
    def _():
        now = datetime.datetime.now()
        t.need(now.hour < 20, "the hours check needs a first hour later today; it runs before 20:00 server time")
        t.admin.put(f"/accounts/{kid_id()}/limits", {"time": {"from": hhmm(now + datetime.timedelta(hours=3))}})
        s = t.wants("kid").get(f"/accounts/{kid_id()}/screen-time").json
        assert s["allowed"] is False and s.get("reason") == "early", s
        assert s.get("nextAt"), f"no time it may play again: {s}"

    @t.step(["LIB-137", "RT1-168"], "starting to play then is refused", owner="library")
    def _():
        film = t.wants("film", "no film was scanned")
        t.need(not state()["allowed"], "the hours limit isn't in force (the step before didn't set it)")
        a = t.wants("kid").raw("POST", f"/items/{film['id']}/playback", {"device": HLS_ONLY})
        t.need(a.status != 501, "startPlayback is planned (501)")
        assert a.status in (403, 429), f"a kid outside its hours started playing: {a!r}"

    @t.step(["LIB-135"], "a one-minute allowance lets it play, with the time left")
    def _():
        t.admin.put(f"/accounts/{kid_id()}/limits", {"time": {"schoolDayMinutes": 1, "weekendMinutes": 1}})
        s = state()
        assert s["allowed"] is True and 0 < s.get("remainingSeconds", 0) <= 60, s

    @t.step(["LIB-134", "LIB-135", "LIB-137"], "playing uses the allowance up and the server stops the stream",
            owner="library")
    def _():
        film, kid = t.wants("film2", "no film was scanned"), t.wants("kid")
        p = kid.post(f"/items/{film['id']}/playback", {"device": HLS_ONLY}, expect=201, what="starting playback").json
        url = absolute(p["url"])
        begin = time.monotonic()
        stopped = None
        while time.monotonic() - begin < 180:
            a = fetch(kid, url)
            if a.status != 200:
                stopped = a
                break
            text = a.body.decode(errors="replace")
            if "#EXT-X-STREAM-INF" in text:
                url = join(url, playlist_uris(text)[0])
                continue
            for ref in playlist_uris(text)[:1]:
                s = fetch(kid, join(url, ref))
                if s.status != 200:
                    stopped = s
            if stopped:
                break
            time.sleep(2)
        took = time.monotonic() - begin
        assert stopped is not None, "three minutes of playing on a one-minute allowance, and the stream went on"
        assert stopped.status in (403, 404, 410, 429), stopped
        assert took >= 40, f"stopped after {took:.0f}s, well before the minute was used"
        s = state()
        assert s["allowed"] is False and s.get("reason") == "allowance", s
        assert s["usedSeconds"] >= 50, s

    @t.step(["RT4-146", "LIB-135"], "a parent gives five more minutes, and it may play again")
    def _():
        t.admin.post(f"/accounts/{kid_id()}/screen-time/extra", {"minutes": 5})
        s = state()
        assert s["allowed"] is True and s["extraSeconds"] == 300, s
        film = t.wants("film2")
        p = t.wants("kid").post(f"/items/{film['id']}/playback", {"device": HLS_ONLY}, expect=201).json
        t.wants("kid").delete(f"/playbacks/{p['id']}")

    @t.step(["LIB-134", "LIB-135"], "what was played today and the extra minutes are kept when the server starts again")
    def _():
        before = state()
        t.need(before.get("usedSeconds", 0) >= 50, "nothing was played today (playing didn't run)")
        from harness.api import Client
        from scenarios.client import clients
        t.server.restart(clients(t.shared, Client))
        after = state()
        assert after["usedSeconds"] >= before["usedSeconds"] - 1, f"played time forgotten: {before} then {after}"
        assert after["extraSeconds"] == before["extraSeconds"], f"extra minutes forgotten: {before} then {after}"

    @t.step(["LIB-135"], "taking the limits off lets it play freely again")
    def _():
        t.admin.put(f"/accounts/{kid_id()}/limits", {})
        assert state()["allowed"] is True
