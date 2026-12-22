#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""GATE-009: how fast a library is scanned and how much memory that takes, how long a converted stream takes to start,
and how long the pages take, against library-budgets.json beside this file. Budgets.py covers the idle server.

    cargo build --release -p wms-server
    python3 scripts/rust/library-budgets.py target/release/wittymediaserver [--ffmpeg ffmpeg] [--films 500]

It makes its own media with FFmpeg, starts its own server on a free port in a new folder, and fails over a budget.
Linux (it reads the process's memory). Allocations and database statements per page are not measured: the server
doesn't count them.
"""
import argparse
import http.client
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.parse

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from budgets import PASSWORD, Peak, call  # noqa: E402

SCREEN = {"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100, "locale": "en-GB"}


def make_media(root: pathlib.Path, ffmpeg: str, films: int) -> None:
    """`films` small films (one clip, under as many names) and one that no browser plays as it is."""
    def ff(*args):
        subprocess.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", *args], check=True)

    clip = root / "clip.mkv"
    ff("-f", "lavfi", "-t", "10", "-i", "testsrc2=s=640x360:r=24", "-f", "lavfi", "-t", "10", "-i", "sine=f=440",
       "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", "-shortest", str(clip))
    for n in range(films):
        name = f"Budget Film {n:04d} (2001)"
        (root / "Movies" / name).mkdir(parents=True)
        os.link(clip, root / "Movies" / name / f"{name}.mkv")
    folder = root / "Movies" / "Convert Me (2002)"
    folder.mkdir()
    ff("-f", "lavfi", "-t", "60", "-i", "testsrc2=s=1280x720:r=25", "-f", "lavfi", "-t", "60", "-i", "sine=f=440",
       "-c:v", "mpeg2video", "-q:v", "4", "-c:a", "ac3", "-shortest", str(folder / "Convert Me (2002).mkv"))


def first_segment(connection, url: str, token: str) -> int:
    """Follows an HLS address to its first segment, and answers that segment's size."""
    def get(address):
        connection.request("GET", address, headers={"Authorization": f"Bearer {token}"})
        answer = connection.getresponse()
        body = answer.read()
        assert answer.status == 200, (address, answer.status, body[:200])
        return body

    for _ in range(3):  # a master playlist, a media playlist, the segment
        body = get(url)
        if not body.startswith(b"#EXTM3U"):
            return len(body)
        lines = [l for l in body.decode().splitlines() if l and not l.startswith("#")]
        assert lines, f"nothing in {url}"
        url = urllib.parse.urljoin(url, lines[0])
    raise AssertionError("no segment at the end of the playlists")


def measure(binary: pathlib.Path, ffmpeg: str, films: int) -> dict:
    found = {}
    with tempfile.TemporaryDirectory() as folder:
        root = pathlib.Path(folder)
        make_media(root, ffmpeg, films)
        env = {k: v for k, v in os.environ.items() if not k.startswith("WITTY_")}
        server = subprocess.Popen(
            [binary, "--data", root / "data", "--listen", "127.0.0.1:0", "--log", "warn", "--ffmpeg", ffmpeg],
            stdout=subprocess.PIPE, stdin=subprocess.DEVNULL, text=True, env={**env, "WITTY_NO_BROWSER": "1"},
        )
        try:
            port = int(next(l for l in server.stdout if l.startswith("Listening on ")).rsplit(":", 1)[1])
            connect = lambda: http.client.HTTPConnection("127.0.0.1", port, timeout=120)
            status, body = call(connect(), "POST", "/setup/account",
                                {"name": "owner", "password": PASSWORD, "device": "budgets"})
            assert status == 201, body
            token = json.loads(body)["token"]

            def ask(method, path, sent=None, want=(200, 201)):
                status, body = call(connect(), method, path, sent, token=token)
                assert status in want, (method, path, status, body[:300])
                return json.loads(body) if body else None

            # Nothing is looked up online, and nothing is written beside the media.
            ask("PATCH", "/settings", {"saveMetadata": False, "updateCheck": False,
                                       "values": {"tvmaze": False, "wikidata": False, "musicbrainz": False}})
            library = ask("POST", "/libraries", {"name": "Movies", "kind": "movies", "folders": [str(root / "Movies")]})
            with Peak(server.pid) as peak:
                begin = time.perf_counter()
                call(connect(), "POST", f"/libraries/{library['id']}/scan", token=token)  # 409: already running
                while True:
                    time.sleep(0.2)
                    scan = ask("GET", f"/libraries/{library['id']}/scan")
                    if not scan.get("scanning"):
                        break
                    assert time.perf_counter() - begin < 1800, "the scan didn't finish"
                seconds = time.perf_counter() - begin
            found["scanFilesPerSecond"], found["scanPeakMB"] = (films + 1) / seconds, peak.mb

            items = ask("GET", "/items?" + urllib.parse.urlencode({"library": library["id"], "search": "Convert Me"}))
            film = items["items"][0]["id"]
            device = next(p["device"] for p in ask("GET", "/playback/profiles")["profiles"] if p["id"] == "web")
            with Peak(server.pid) as peak:
                begin = time.perf_counter()
                play = ask("POST", f"/items/{film}/playback", {"device": device, "forceTranscode": True, "positionMs": 0})
                assert play["method"] == "transcode", play["method"]
                assert first_segment(connect(), play["url"], token) > 0
                found["transcodeStartMs"] = (time.perf_counter() - begin) * 1000
            found["transcodePeakMB"] = peak.mb
            ask("DELETE", f"/playbacks/{play['id']}", want=(200, 204))

            pages = {
                "homeP95Ms": ("POST", "/screens/home", SCREEN),
                "menuP95Ms": ("POST", "/menu", SCREEN),
                "libraryPageP95Ms": ("GET", f"/items?library={library['id']}&limit=60", None),
            }
            for name, (method, path, sent) in pages.items():
                times = []
                for _ in range(100):
                    begin = time.perf_counter()
                    ask(method, path, sent)
                    times.append((time.perf_counter() - begin) * 1000)
                found[name] = sorted(times)[94]
        finally:
            server.terminate()
            server.wait(30)
    return found


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("server", help="the server program")
    p.add_argument("--ffmpeg", default=shutil.which("ffmpeg"))
    p.add_argument("--films", type=int, default=500)
    a = p.parse_args()
    if not a.ffmpeg:
        p.error("FFmpeg is needed")
    budgets = json.loads((HERE / "library-budgets.json").read_text())
    found = measure(pathlib.Path(a.server).resolve(), a.ffmpeg, a.films)
    # "atLeast" are floors, "atMost" ceilings.
    rows = [(n, found[n], f">= {v}", found[n] < v) for n, v in budgets["atLeast"].items()]
    rows += [(n, found[n], f"<= {v}", found[n] > v) for n, v in budgets["atMost"].items()]
    for name, value, limit, over in rows:
        print(f"{'BROKEN' if over else 'ok':7}{name:20}{value:10.1f}  budget {limit}")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as f:
            f.write("| Library budget | Measured | Limit |\n|---|---|---|\n")
            f.writelines(f"| {'❌ ' if over else ''}{n} | {v:.1f} | {l} |\n" for n, v, l, over in rows)
    return 1 if any(r[3] for r in rows) else 0


if __name__ == "__main__":
    sys.exit(main())
