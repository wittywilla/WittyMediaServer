# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""What a scan found, as the item pages show it."""
from harness.scenario import scenario


@scenario("items", owner="library", needs=["libraries"], summary="Item lists and item pages from the scanned media")
def items(t):
    media = t.ctx.media

    def lib(kind):
        return t.wants("libraries")[kind]

    @t.step(["RT1-146", "LIB-014"], "the films library lists both test films, with their year and length")
    def _():
        t.wants("scanned", "the scan didn't finish")
        page = t.shared["adult"].get(f"/items?library={lib('movies')}&sort=title", what="listing titles").json
        titles = {i["title"]: i for i in page["items"]}
        for name in media["filmTitles"]:
            assert name in titles, f"{name} not found in {sorted(titles)}"
        one = titles[media["filmTitles"][0]]
        assert one["kind"] == "movie" and one.get("year") == 2001, one
        assert 7000 <= one.get("runtimeMs", 0) <= 9000, f"runtime from the probe: {one}"
        t.provides("film", one)
        t.provides("film2", titles[media["filmTitles"][1]])

    @t.step(["RT1-147", "WEB-029"], "an item page answers the title, for whoever may see it")
    def _():
        film = t.wants("film")
        got = t.shared["adult"].get(f"/items/{film['id']}").json
        assert got["id"] == film["id"] and got["title"] == film["title"], got
        assert t.server.client().raw("GET", f"/items/{film['id']}").status == 401

    @t.step(["LIB-026", "RT1-146"], "the show is a show with a season of two numbered episodes")
    def _():
        t.wants("scanned", "the scan didn't finish")
        c = t.shared["adult"]
        shows = c.get(f"/items?library={lib('shows')}").json["items"]
        show = next((s for s in shows if s["title"] == media["show"]), None)
        assert show and show["kind"] == "show", shows
        seasons = c.get(f"/items?parent={show['id']}").json["items"]
        assert [s["kind"] for s in seasons] == ["season"] and seasons[0].get("index") == 1, seasons
        eps = c.get(f"/items?parent={seasons[0]['id']}").json["items"]
        assert sorted(e.get("index") for e in eps) == [1, 2] and all(e["kind"] == "episode" for e in eps), eps
        t.provides("episode", sorted(eps, key=lambda e: e["index"])[0])

    @t.step(["LIB-074"], "music is grouped by artist and album", alone=True)
    def _():
        t.wants("scanned", "the scan didn't finish")
        found = t.shared["adult"].get(f"/items?library={lib('music')}").json["items"]
        kinds = {i["kind"] for i in found}
        assert kinds & {"artist", "album", "track"}, found

    @t.step(["RT1-146"], "search finds a film by a word of its title", alone=True)
    def _():
        t.wants("film")
        page = t.shared["adult"].get("/items?search=Two").json
        assert any(i["title"] == media["filmTitles"][1] for i in page["items"]), page

    @t.step(["RT1-172", "LIB2-017"], "progress is kept per account and shows on the item", alone=True)
    def _():
        film, c = t.wants("film"), t.shared["adult"]
        c.put(f"/items/{film['id']}/progress", {"positionMs": 3000})
        got = c.get(f"/items/{film['id']}").json
        assert got.get("progress", {}).get("positionMs") == 3000, got
        other = t.admin.get(f"/items/{film['id']}").json
        assert (other.get("progress") or {}).get("positionMs", 0) == 0, f"progress leaked to another account: {other}"
        c.put(f"/items/{film['id']}/progress", {"positionMs": 0, "watched": True})
        assert c.get(f"/items/{film['id']}").json["progress"]["watched"] is True
