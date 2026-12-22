# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Playing: direct play of a file the device opens, and HLS for one it can't. Segments are checked with ffprobe,
never played: nothing is heard."""
import json
import subprocess
import urllib.parse

from harness.scenario import scenario

# A device that opens only HLS: everything goes to it as HLS.
HLS_ONLY = {
    "containers": [{"name": "mpegts"}],
    "video": [{"codec": "h264"}],
    "audio": [{"codec": "aac"}],
    "subtitles": [{"format": "webvtt"}],
    "hls": True,
}
# A device that plays FLAC files as they are (a music player).
FLAC_DEVICE = {
    "containers": [{"name": "flac"}],
    "video": [],
    "audio": [{"codec": "flac"}],
    "subtitles": [],
    "hls": False,
}
# A device that opens MP4 files with H.264 and AAC.
MP4_DEVICE = {
    "containers": [{"name": "mp4"}, {"name": "mov"}],
    "video": [{"codec": "h264"}],
    "audio": [{"codec": "aac"}],
    "subtitles": [],
    "hls": True,
}


def absolute(url):
    """A playback url is relative to the server's own address: its path and query."""
    if url.startswith("http"):
        u = urllib.parse.urlsplit(url)
        return u.path + ("?" + u.query if u.query else "")
    return url


def fetch(client, url, headers=None):
    """A GET with no Authorization: a system player has only the url."""
    return client.signed(None).raw("GET", absolute(url), base="", headers=headers)


def playlist_uris(text):
    return [line.strip() for line in text.splitlines() if line.strip() and not line.startswith("#")]


def join(base, ref):
    return urllib.parse.urljoin(base, ref)


def probe(t, data, name):
    """What ffprobe makes of bytes the server sent."""
    folder = t.ctx.work / "playback"
    folder.mkdir(exist_ok=True)
    path = folder / name
    path.write_bytes(data)
    out = subprocess.run(
        [t.ctx.ffprobe, "-v", "error", "-show_streams", "-of", "json", str(path)], capture_output=True, text=True
    )
    assert out.returncode == 0, f"ffprobe refused {name}: {out.stderr[:300]}"
    return json.loads(out.stdout)["streams"]


def start(c, item, device, **extra):
    return c.post(f"/items/{item['id']}/playback", {"device": device, **extra}, expect=201, what="starting playback").json


def walk_hls(t, c, url, segments=2):
    """The master or media playlist, its first segments, each one decodable. Returns the codecs seen."""
    master = fetch(c, url)
    assert master.status == 200, f"playlist: {master!r}"
    text = master.body.decode()
    assert text.startswith("#EXTM3U"), text[:200]
    media_url = absolute(url)
    if "#EXT-X-STREAM-INF" in text:
        media_url = join(media_url, playlist_uris(text)[0])
        media = fetch(c, media_url)
        assert media.status == 200, f"media playlist: {media!r}"
        text = media.body.decode()
    uris = playlist_uris(text)
    assert uris, f"no segments in {text[:300]}"
    seen = set()
    init = next((line.split('URI="')[1].split('"')[0] for line in text.splitlines() if line.startswith("#EXT-X-MAP")),
                None)
    head = b""
    if init:
        a = fetch(c, join(media_url, init))
        assert a.status == 200, f"init segment: {a!r}"
        head = a.body
    for n, ref in enumerate(uris[:segments]):
        a = fetch(c, join(media_url, ref))
        assert a.status == 200, f"segment {n}: {a!r}"
        for s in probe(t, head + a.body, f"seg{n}.{'mp4' if init else 'ts'}"):
            seen.add((s["codec_type"], s["codec_name"]))
    return seen, media_url


@scenario("playback", owner="library", needs=["items"], summary="Direct play and HLS, checked with ffprobe")
def playback(t):
    @t.step(["RT1-168", "LIB2-001", "LIB2-003"], "an MP4 a device opens plays direct, with range requests")
    def _():
        film, c = t.wants("film"), t.wants("adult")
        p = start(c, film, MP4_DEVICE)
        assert p["method"] == "direct" and p["reasons"] == [], p
        assert p.get("hasVideo") is True, f"a film plays with a picture: {p}"
        a = fetch(c, p["url"], headers={"Range": "bytes=0-1023"})
        assert a.status == 206 and len(a.body) == 1024, a
        c.delete(f"/playbacks/{p['id']}")

    @t.step(["RT1-168", "RT1-138", "RT1-139", "RT1-141", "LIB2-030", "LIB2-041", "LIB2-042", "LIB2-007"],
            "a Matroska file plays as HLS to a device that can't open it; segments decode as H.264 and AAC")
    def _():
        film, c = t.wants("film2"), t.wants("adult")
        p = start(c, film, HLS_ONLY)
        assert p["mimeType"] == "application/vnd.apple.mpegurl", p
        assert p["method"] in ("remux", "transcode") and p["reasons"], p
        seen, media_url = walk_hls(t, c, p["url"])
        assert ("video", "h264") in seen and ("audio", "aac") in seen, seen
        t.provides("hls", (p, media_url))

    @t.step(["RT1-137"], "stopping the playback ends its addresses")
    def _():
        p, media_url = t.wants("hls")
        c = t.wants("adult")
        c.delete(f"/playbacks/{p['id']}")
        a = fetch(c, media_url)
        assert a.status in (403, 404, 410), f"the playlist still answers after stop: {a!r}"

    @t.step(["RT1-168"], "an episode starts where this account got to")
    def _():
        ep, c = t.wants("episode"), t.wants("adult")
        def begin(saved, **asked):
            c.put(f"/items/{ep['id']}/progress", {"positionMs": saved}, what="saving progress")
            p = start(c, ep, HLS_ONLY, **asked)
            c.delete(f"/playbacks/{p['id']}")
            return p["positionMs"]

        # The first episode is 90 s: a place counts from 60 s in, until 92% is watched.
        assert begin(65000) == 65000, "it didn't start where this account got to"
        assert begin(2000) == 0, "a place under a minute in starts from the beginning"
        assert begin(2000, positionMs=2000) == 2000, "a player that asks for a place starts there"

    @t.step(["RT1-168", "LIB2-001"], "a song plays as sound alone, sent as it is to a player that opens FLAC")
    def _():
        t.wants("scanned", "the scan didn't finish")
        c = t.wants("adult")
        found = c.get("/items?search=" + urllib.parse.quote(t.ctx.media.get("songTitle", "Witty Test Song"))).json
        song = next((i for i in found["items"] if i["kind"] in ("track", "song")), None)
        assert song, f"the test song isn't found: {found['items']}"
        p = start(c, song, FLAC_DEVICE)
        assert p.get("hasVideo") is False, f"a song has no picture: {p}"
        assert p["method"] == "direct", p
        a = fetch(c, p["url"])
        assert a.status in (200, 206), a
        streams = probe(t, a.body, "song.flac")
        assert [s["codec_name"] for s in streams if s["codec_type"] == "audio"] == ["flac"], streams
        c.delete(f"/playbacks/{p['id']}")

    @t.step(["RT1-168"], "playing needs someone signed in")
    def _():
        film = t.wants("film")
        a = t.server.client().raw("POST", f"/items/{film['id']}/playback", {"device": HLS_ONLY})
        assert a.status == 401, a
