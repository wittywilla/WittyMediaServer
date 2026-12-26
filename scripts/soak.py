#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""A long soak run: hours of ordinary use, watching for slow leaks and slow answers.

Starts a test server with its own data folder and the demo media, keeps it busy the way a
household would (music with lyrics, a 1080p transcode, a scan every 30 minutes, the web
app's pages and screens in a loop from several clients), and records every minute: the
process's memory, threads, open files, FFmpeg processes, and how long /api/v2/health and a
library page take to answer. It fails when any
of them keeps rising, an answer takes longer than its limit, or the server stops, and writes
a short report with a graph.

Linux first (open files and processes come from /proc); runs in WSL. Python 3, nothing to
install. Nothing goes online: lyrics come from a stand-in this script runs, which answers
quickly, slowly, with nothing, or not at all, the way real services do (issue #17).

    cargo build --release -p wms-server
    python3 scripts/soak.py --binary target/release/wittymediaserver --media /mnt/d/WittyDemoMedia --hours 4

See scripts/README.md. Exit code 0 is a pass, 1 a failure, 2 a run that couldn't start.
"""

import argparse
import http.client
import http.server
import json
import os
import random
import re
import secrets
import signal
import socketserver
import statistics
import subprocess
import sys
import threading
import time
import urllib.parse

API = "/api/v2"

# ---------------------------------------------------------------- settings

def parse_args():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--binary", required=True, help="the wittymediaserver to run")
    p.add_argument("--media", default=os.environ.get("WMS_SOAK_MEDIA", "/mnt/d/WittyDemoMedia"), help="the demo media folder")
    p.add_argument("--make-media", action="store_true", help="make a small library with FFmpeg in <out>/media instead (for CI)")
    p.add_argument("--out", default="soak-out", help="where the data folder, log, samples and report go")
    p.add_argument("--hours", type=float, default=4.0)
    p.add_argument("--minutes", type=float, default=0, help="instead of --hours, for a short try")
    p.add_argument("--port", type=int, default=19780)
    p.add_argument("--ffmpeg", default="", help="FFmpeg for the server; its own search if empty")
    p.add_argument("--clients", type=int, default=4, help="web app clients fetching pages")
    p.add_argument("--sample", type=float, default=60, help="seconds between samples")
    p.add_argument("--scan-every", type=float, default=30, help="minutes between library scans")
    p.add_argument("--max-health", type=float, default=2.0, help="seconds /api/v2/health may take")
    p.add_argument("--max-page", type=float, default=5.0, help="seconds a library page may take")
    p.add_argument("--growth", type=float, default=0.25, help="how much a measure may rise, start to end, as a fraction")
    p.add_argument("--warmup", type=float, default=20, help="minutes left out of the trend: caches filling is not a leak")
    return p.parse_args()

# ---------------------------------------------------------------- talking to the server

class Server:
    def __init__(self, port):
        self.host, self.port, self.token = "127.0.0.1", port, ""
        self.base_host = "soak.localhost:%d" % port

    def headers(self):
        h = {"Host": self.base_host, "Origin": "http://" + self.base_host, "User-Agent": "wms-soak"}
        if self.token:
            h["Authorization"] = "Bearer " + self.token
        return h

    def call(self, method, path, body=None, timeout=60, raw=False, limit=None):
        """One request. raw reads the answer through (up to limit bytes) and gives its size."""
        c = http.client.HTTPConnection(self.host, self.port, timeout=timeout)
        h = self.headers()
        data = None
        if body is not None:
            data = json.dumps(body)
            h["Content-Type"] = "application/json"
        try:
            c.request(method, path, body=data, headers=h)
            r = c.getresponse()
            if raw:
                n = 0
                while True:
                    chunk = r.read(65536)
                    if not chunk:
                        break
                    n += len(chunk)
                    if limit and n >= limit:
                        break
                return r.status, n
            b = r.read()
            try:
                return r.status, json.loads(b) if b else None
            except ValueError:
                return r.status, b.decode(errors="replace")
        finally:
            c.close()

    def timed(self, path, timeout=60):
        t = time.monotonic()
        try:
            st, _ = self.call("GET", path, timeout=timeout)
        except Exception as e:  # noqa: BLE001 - any failure is a failed answer
            return time.monotonic() - t, str(e)
        return time.monotonic() - t, None if st == 200 else "answered %d" % st

# ---------------------------------------------------------------- a lyrics service that misbehaves

class Lyrics(http.server.BaseHTTPRequestHandler):
    """LRCLIB's routes. Most answers are quick; some slow, some empty, some never."""

    def do_GET(self):
        roll = random.random()
        if roll < 0.10:
            time.sleep(60)  # takes the call and never answers in time
            return
        if roll < 0.25:
            time.sleep(5)
        if roll < 0.45 or not self.path.startswith("/api/"):
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        q = urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query)
        title = (q.get("track_name") or q.get("q") or ["Song"])[0]
        rec = {"id": random.randint(1, 10**6), "trackName": title, "artistName": "Artist", "albumName": "", "duration": 0,
               "instrumental": False, "plainLyrics": "la la la\nla la", "syncedLyrics": "[00:01.00]la la la\n[00:03.00]la la"}
        body = json.dumps([rec] if self.path.startswith("/api/search") else rec).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *a):
        pass

class Threaded(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True

# ---------------------------------------------------------------- media for a run without the demo media

def make_media(root, ffmpeg):
    """A small library made with FFmpeg's own test pictures and tones: three five-minute 1080p films, an
    album of songs with tags, and a show. Enough to soak on a machine without the demo media."""
    def ff(*a):
        subprocess.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin", "-y", *a], check=True)
    films = os.path.join(root, "Movies")
    for i, (name, src) in enumerate([("Test Pattern (2001)", "testsrc2"), ("Moving Colours (2002)", "smptehdbars"), ("Colour Bars (2003)", "pal100bars")]):
        d = os.path.join(films, name)
        os.makedirs(d, exist_ok=True)
        out = os.path.join(d, name + ".mkv")
        if not os.path.exists(out):
            ff("-f", "lavfi", "-t", "300", "-i", "%s=s=1920x1080:r=24" % src, "-f", "lavfi", "-t", "300", "-i", "sine=f=%d" % (220 + 110 * i),
               "-c:v", "libx264", "-preset", "ultrafast", "-crf", "30", "-c:a", "aac", "-shortest", out)
    album = os.path.join(root, "Music", "Test Artist", "Test Album")
    os.makedirs(album, exist_ok=True)
    for i in range(1, 25):
        out = os.path.join(album, "%02d Tone %d.mp3" % (i, i))
        if not os.path.exists(out):
            ff("-f", "lavfi", "-t", "120", "-i", "sine=f=%d" % (200 + 20 * i), "-c:a", "libmp3lame", "-b:a", "96k",
               "-metadata", "title=Tone %d" % i, "-metadata", "artist=Test Artist", "-metadata", "album=Test Album", "-metadata", "track=%d" % i, out)
    show = os.path.join(root, "TV", "Test Show", "Season 01")
    os.makedirs(show, exist_ok=True)
    for i in range(1, 7):
        out = os.path.join(show, "Test Show - S01E%02d.mkv" % i)
        if not os.path.exists(out):
            ff("-f", "lavfi", "-t", "120", "-i", "testsrc=s=1280x720:r=24", "-f", "lavfi", "-t", "120", "-i", "sine=f=%d" % (300 + 50 * i),
               "-c:v", "libx264", "-preset", "ultrafast", "-crf", "32", "-c:a", "aac", "-shortest", out)

# ---------------------------------------------------------------- what is happening

class Run:
    def __init__(self):
        self.stop = threading.Event()
        self.lock = threading.Lock()
        self.counts = {}  # activity -> [done, failed]
        self.notes = []  # things the report should say

    def did(self, what, ok=True):
        with self.lock:
            c = self.counts.setdefault(what, [0, 0])
            c[0 if ok else 1] += 1

    def note(self, text):
        with self.lock:
            if text in self.notes or len(self.notes) > 200:
                return
            self.notes.append(text)
        print("note:", text, flush=True)

    def sleep(self, sec):
        """Waits, and says whether the run has ended meanwhile."""
        return self.stop.wait(sec)

def loop(run, name, fn):
    """Runs one activity until the run ends. A failure is counted, and it carries on."""
    def go():
        while not run.stop.is_set():
            try:
                fn()
            except Exception as e:  # noqa: BLE001
                run.did(name, False)
                run.note("%s: %s" % (name, str(e)[:160]))
                run.sleep(10)
    t = threading.Thread(target=go, name=name, daemon=True)
    t.start()
    return t

# ---------------------------------------------------------------- setting up

def setup(srv, run, media, lyrics_port, data):
    # Asked under a name, the server takes this for another computer, which needs its setup code.
    with open(os.path.join(data, "setup-code.txt"), encoding="utf-8") as f:
        code = f.readline().strip()
    st, out = srv.call("POST", API + "/setup/account", {
        "name": "soak", "password": secrets.token_urlsafe(18), "device": "soak", "acknowledgedLegal": True, "setupCode": code})
    if st != 201:
        raise RuntimeError("setup answered %d: %s" % (st, out))
    srv.token = out["token"]
    st, out = srv.call("PATCH", API + "/settings", {
        "saveMetadata": False, "updateCheck": False, "lyricsOnline": True,
        "values": {"moduleUpdateCheck": "0", "tvmaze": False, "wikidata": False, "musicbrainz": False,
                   "lyricsLrclib": False, "lyricsMirror": "http://127.0.0.1:%d" % lyrics_port}})
    if st != 200:
        raise RuntimeError("settings answered %d: %s" % (st, out))
    libs = {}
    for name, kind, folder in [("Music", "music", "Music"), ("Movies", "movies", "Movies"), ("TV", "shows", "TV")]:
        path = os.path.join(media, folder)
        if not os.path.isdir(path):
            run.note("no %s folder in the media: %s is left out" % (folder, name))
            continue
        st, lib = srv.call("POST", API + "/libraries", {"name": name, "kind": kind, "folders": [os.path.abspath(path)]})
        if st != 201:
            raise RuntimeError("library %s answered %d: %s" % (name, st, lib))
        libs[name] = lib["id"]
        srv.call("POST", API + "/libraries/%s/scan" % lib["id"])  # already being scanned is fine too
    if not libs:
        raise RuntimeError("no media in %s" % media)
    # The first scans: the soak is about what comes after them.
    deadline = time.time() + 60 * 60
    while time.time() < deadline:
        time.sleep(3)
        if not any((srv.call("GET", API + "/libraries/%s/scan" % lid)[1] or {}).get("scanning") for lid in libs.values()):
            break
    return libs

def items(srv, lib, kind):
    st, out = srv.call("GET", API + "/items?" + urllib.parse.urlencode({"library": lib, "kind": kind, "limit": 200}))
    return out["items"] if st == 200 else []

def web_device(srv):
    """What the web app says it can play, as the server itself describes it."""
    st, out = srv.call("GET", API + "/playback/profiles")
    if st != 200:
        raise RuntimeError("the playback profiles answered %d" % st)
    return next(p["device"] for p in out["profiles"] if p["id"] == "web")

# ---------------------------------------------------------------- the activities

def music(srv, run, lib, device):
    songs = items(srv, lib, "track")
    if not songs:
        raise RuntimeError("the scan found no songs")

    def one():
        s = random.choice(songs)
        st, play = srv.call("POST", API + "/items/%s/playback" % s["id"], {"device": device, "positionMs": 0})
        run.did("music: play", st == 201)
        if st == 201:
            st, _ = srv.call("GET", play["url"], raw=True, limit=4 << 20, timeout=120)
            run.did("music: stream", st in (200, 206))
        t = time.monotonic()
        st, _ = srv.call("GET", API + "/items/%s/lyrics" % s["id"], timeout=90)
        run.did("music: lyrics", st in (200, 404))  # 404: nobody has words for it
        if time.monotonic() - t > 25:
            run.note("a lyrics request took %.0f s" % (time.monotonic() - t))
        if random.random() < 0.2:  # skipping through an album with the lyrics open
            for s2 in random.sample(songs, min(6, len(songs))):
                c = http.client.HTTPConnection(srv.host, srv.port, timeout=5)
                c.request("GET", API + "/items/%s/lyrics" % s2["id"], headers=srv.headers())
                time.sleep(0.3)
                c.close()  # moved on: the player gives the look-up up
            run.did("music: skip")
        run.sleep(random.uniform(20, 40))
        if play and "id" in play:
            srv.call("DELETE", API + "/playbacks/%s" % play["id"])
    loop(run, "music", one)

def hls(srv, run, url, seconds):
    """Plays an HLS address for a while: the playlist, then its segments, at about real time."""
    st, text = srv.call("GET", url)
    if st != 200 or not isinstance(text, str):
        return False
    if "#EXT-X-STREAM-INF" in text:
        url = urllib.parse.urljoin(url, next(l for l in text.splitlines() if l and not l.startswith("#")))
    seen, end = set(), time.time() + seconds
    while time.time() < end and not run.stop.is_set():
        st, pl = srv.call("GET", url, timeout=60)
        if st != 200 or not isinstance(pl, str):
            run.did("segments", False)
            run.sleep(2)
            continue
        fresh = [l for l in pl.splitlines() if l and not l.startswith("#") and l not in seen]
        for name in fresh[:3]:
            seen.add(name)
            st, _ = srv.call("GET", urllib.parse.urljoin(url, name), raw=True, timeout=120)
            run.did("segments", st == 200)
        run.sleep(4)
    return True

def transcode(srv, run, lib, device):
    films = items(srv, lib, "movie")
    if not films:
        raise RuntimeError("the scan found no films")

    def one():
        f = random.choice(films)
        st, play = srv.call("POST", API + "/items/%s/playback" % f["id"],
                            {"device": device, "forceTranscode": True, "positionMs": random.randint(0, 100) * 1000})
        run.did("transcode: play", st == 201 and play["method"] == "transcode")
        if st == 201:
            try:
                run.did("transcode: playlist", hls(srv, run, play["url"], 180))
            finally:
                srv.call("DELETE", API + "/playbacks/%s" % play["id"])
        run.sleep(random.uniform(20, 60))
    loop(run, "transcode", one)

def pages(srv, run, libs, n):
    window = {"platform": "web", "formFactor": "web", "width": 1440, "height": 900, "scalePercent": 100, "locale": "en"}
    asks = [("GET", "/", None), ("GET", API + "/server", None), ("GET", API + "/libraries", None),
            ("POST", API + "/menu", window), ("POST", API + "/screens/home", window),
            ("POST", API + "/screens/admin%2Ftasks", window)]
    for lid in libs.values():
        asks += [("GET", API + "/items?library=%s&limit=60" % lid, None), ("GET", API + "/items?library=%s&limit=60&sort=added" % lid, None)]

    def one():
        method, path, body = random.choice(asks)
        st, _ = srv.call(method, path, body)
        run.did("pages", st == 200)
        if st != 200:
            run.note("%s answered %d" % (path, st))
        run.sleep(random.uniform(1, 4))
    for _ in range(n):
        loop(run, "pages", one)

def scans(srv, run, libs, every_min):
    def one():
        if run.sleep(every_min * 60):
            return
        for lid in libs.values():
            st, _ = srv.call("POST", API + "/libraries/%s/scan" % lid)
            run.did("scan", st in (200, 202, 204, 409))  # 409: one is running
    loop(run, "scan", one)

# ---------------------------------------------------------------- measuring

def descendants(pid):
    """The names of every process started by pid, and by those."""
    kids = {}
    if not os.path.isdir("/proc"):
        return []  # not Linux: FFmpeg processes aren't counted
    for d in os.listdir("/proc"):
        if not d.isdigit():
            continue
        try:
            with open("/proc/%s/stat" % d) as f:
                stat = f.read()
        except OSError:
            continue
        m = re.match(r"\d+ \((.*)\) \S (\d+)", stat)
        if m:
            kids.setdefault(int(m.group(2)), []).append((int(d), m.group(1)))
    out, todo = [], [pid]
    while todo:
        for c, name in kids.get(todo.pop(), []):
            out.append(name)
            todo.append(c)
    return out

def sample(srv, pid, library_page):
    row = {"t": time.time()}
    try:
        st, m = srv.call("GET", API + "/system/metrics/now", timeout=30)
    except Exception:  # noqa: BLE001 - the answer times below say why
        st, m = 0, None
    proc = (m.get("process") or {}) if isinstance(m, dict) else {}
    row["rss_mb"] = (proc.get("rss") or 0) / 2**20
    row["threads"] = proc.get("threads") or 0
    try:
        row["open_files"] = len(os.listdir("/proc/%d/fd" % pid))
    except OSError:
        row["open_files"] = proc.get("handles") or 0
    row["ffmpeg"] = sum(1 for n in descendants(pid) if n.startswith(("ffmpeg", "ffprobe")))
    row["health_s"], err = srv.timed(API + "/health", timeout=30)
    if err:
        row["health_err"] = err
    row["page_s"], err = srv.timed(library_page, timeout=60)
    if err:
        row["page_err"] = err
    return row

MEASURES = [("rss_mb", "Process memory (MB)"), ("threads", "Threads"),
            ("open_files", "Open files"), ("ffmpeg", "FFmpeg processes"), ("health_s", "/api/v2/health (s)"), ("page_s", "Library page (s)")]
# What may not keep rising, and by how much at least before it counts.
RISING = {"rss_mb": 8, "threads": 8, "open_files": 20}

def judge(rows, args, counts=None):
    """Says what failed. A measure fails when the median of its last third is above its first
    third by more than --growth and an amount that matters, with the middle third in between:
    rising, not one spike."""
    fails = []
    if not rows:
        return ["no samples were taken"]
    start = rows[0]["t"] + args.warmup * 60
    steady = [r for r in rows if r["t"] >= start and not r.get("idle")]
    if len(steady) >= 9:
        third = len(steady) // 3
        for key, floor in RISING.items():
            a = statistics.median(r[key] for r in steady[:third])
            b = statistics.median(r[key] for r in steady[third:2 * third])
            c = statistics.median(r[key] for r in steady[-third:])
            if c > a * (1 + args.growth) and c - a >= floor and b >= a:
                fails.append("%s keeps rising: %.0f, then %.0f, then %.0f" % (key, a, b, c))
    else:
        fails.append("too few samples after the warm-up to judge a trend (%d)" % len(steady))
    for r in rows:
        when = time.strftime("%H:%M", time.localtime(r["t"]))
        if r.get("health_err") or r["health_s"] > args.max_health:
            fails.append("%s: /api/v2/health took %.1f s %s" % (when, r["health_s"], r.get("health_err", "")))
        if r.get("page_err") or r["page_s"] > args.max_page:
            fails.append("%s: the library page took %.1f s %s" % (when, r["page_s"], r.get("page_err", "")))
    for what, (ok, bad) in sorted((counts or {}).items()):
        if bad >= 5 and bad > (ok + bad) * 0.05:
            fails.append("%s failed %d times out of %d" % (what, bad, ok + bad))
    idle = [r for r in rows if r.get("idle")]
    if idle and idle[-1]["ffmpeg"] > 0:
        fails.append("%d FFmpeg processes still running after everyone left" % idle[-1]["ffmpeg"])
    return fails

# ---------------------------------------------------------------- the report

def svg(rows):
    """Small line charts, one a measure: no plotting library to install."""
    w, h, cols = 360, 150, 2
    W, H = cols * (w + 20) + 20, ((len(MEASURES) + 1) // cols) * (h + 50) + 20
    out = ['<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="%d" font-family="sans-serif" font-size="11">' % (W, H),
           '<rect width="100%" height="100%" fill="#fff"/>']
    t0 = rows[0]["t"] if rows else 0
    span = max(rows[-1]["t"] - t0, 1) if rows else 1
    for i, (key, label) in enumerate(MEASURES):
        x0, y0 = 20 + (i % cols) * (w + 20), 20 + (i // cols) * (h + 50)
        vals = [r.get(key, 0) for r in rows]
        top = max(vals + [1e-9]) * 1.1
        out.append('<text x="%d" y="%d" fill="#222">%s, highest %.2f</text>' % (x0, y0 + 10, label, max(vals + [0])))
        out.append('<rect x="%d" y="%d" width="%d" height="%d" fill="none" stroke="#bbb"/>' % (x0, y0 + 16, w, h))
        pts = " ".join("%.1f,%.1f" % (x0 + (r["t"] - t0) / span * w, y0 + 16 + h - r.get(key, 0) / top * h) for r in rows)
        out.append('<polyline points="%s" fill="none" stroke="#5b3cc4" stroke-width="1.5"/>' % pts)
        out.append('<text x="%d" y="%d" fill="#666">%.0f min</text>' % (x0 + w - 44, y0 + h + 30, span / 60))
    out.append("</svg>")
    return "\n".join(out)

def span(hours):
    return "%.1f hours" % hours if hours >= 1 else "%.0f minutes" % (hours * 60)

def report(path, args, rows, fails, run, version, ended):
    busy = [r for r in rows if not r.get("idle")]
    lasted = (busy[-1]["t"] - busy[0]["t"]) / 3600 if busy else 0
    lines = ["# Soak run", "",
             "%s on %s, started %s." % (version, os.uname().sysname, time.strftime("%Y-%m-%d %H:%M", time.localtime(rows[0]["t"])) if rows else "?"),
             "Ran %s (asked for %s), %d samples, %d page clients. %s" % (span(lasted), span(args.hours), len(rows), args.clients, ended), "",
             "**%s**" % ("PASSED" if not fails else "FAILED"), ""]
    lines += ["- " + f for f in fails[:40]] + ([""] if fails else [])
    lines += ["![graph](graph.svg)", "", "| Measure | Start | Highest | End |", "|---|---|---|---|"]
    steady = [r for r in rows if not r.get("idle")] or rows
    for key, label in MEASURES:
        v = [r.get(key, 0) for r in steady]
        if v:
            lines.append("| %s | %.2f | %.2f | %.2f |" % (label, v[0], max(v), v[-1]))
    idle = [r for r in rows if r.get("idle")]
    if idle:
        lines += ["", "After everyone left: %d FFmpeg processes, %d threads, %.0f MB." % (idle[-1]["ffmpeg"], idle[-1]["threads"], idle[-1]["rss_mb"])]
    lines += ["", "| Activity | Done | Failed |", "|---|---|---|"]
    for k, (ok, bad) in sorted(run.counts.items()):
        lines.append("| %s | %d | %d |" % (k, ok, bad))
    if run.notes:
        lines += ["", "Notes:", ""] + ["- " + n for n in run.notes[:60]]
    with open(path, "w") as f:
        f.write("\n".join(lines) + "\n")

# ---------------------------------------------------------------- the run

def main():
    args = parse_args()
    if args.minutes:
        args.hours = args.minutes / 60
        args.warmup = min(args.warmup, args.minutes / 4)
    os.makedirs(args.out, exist_ok=True)
    data = os.path.join(args.out, "data")
    if os.path.exists(os.path.join(data, "server.db")):
        print("%s holds a data folder already: use a new --out" % args.out, file=sys.stderr)
        return 2
    if args.make_media:
        args.media = os.path.abspath(os.path.join(args.out, "media"))
        print("making a small library in %s" % args.media, flush=True)
        make_media(args.media, args.ffmpeg or "ffmpeg")
    run = Run()
    lyrics = Threaded(("127.0.0.1", 0), Lyrics)
    threading.Thread(target=lyrics.serve_forever, daemon=True).start()
    cmd = [args.binary, "--data", os.path.abspath(data), "--listen", "127.0.0.1:%d" % args.port]
    if args.ffmpeg:
        cmd += ["--ffmpeg", args.ffmpeg]
    log = open(os.path.join(args.out, "server.log"), "wb")
    proc = subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT, env=dict(os.environ, WITTY_NO_BROWSER="1"))
    srv = Server(args.port)
    for _ in range(300):
        if proc.poll() is not None:
            print("the server stopped as it started: see server.log", file=sys.stderr)
            return 2
        if srv.timed(API + "/health", timeout=5)[1] is None:
            break
        time.sleep(1)
    else:
        print("the server didn't answer within 5 minutes of starting", file=sys.stderr)
        proc.kill()
        return 2
    version = subprocess.run([args.binary, "version"], capture_output=True, text=True).stdout.strip().split("\n")[0] or "WittyMediaServer"
    print("%s is up; setting up libraries (the first scans can take a while)" % version, flush=True)
    try:
        libs = setup(srv, run, args.media, lyrics.server_address[1], data)
        device = web_device(srv)
        page = API + "/items?library=%s&limit=60" % (libs.get("Movies") or next(iter(libs.values())))
        if "Music" in libs:
            music(srv, run, libs["Music"], device)
        if "Movies" in libs:
            transcode(srv, run, libs["Movies"], device)
    except Exception as e:  # noqa: BLE001
        print("setting up failed: %s" % e, file=sys.stderr)
        proc.kill()
        return 2
    pages(srv, run, libs, args.clients)
    scans(srv, run, libs, args.scan_every)

    rows, ended = [], "It ran to the end."
    csv = open(os.path.join(args.out, "samples.csv"), "w")
    csv.write("time," + ",".join(k for k, _ in MEASURES) + ",idle\n")
    stop_now = threading.Event()
    signal.signal(signal.SIGINT, lambda *_: stop_now.set())
    signal.signal(signal.SIGTERM, lambda *_: stop_now.set())

    def take(idle=False):
        r = sample(srv, proc.pid, page)
        r["idle"] = idle
        rows.append(r)
        csv.write("%d,%s,%d\n" % (r["t"], ",".join("%.3f" % r.get(k, 0) for k, _ in MEASURES), idle))
        csv.flush()
        print(time.strftime("%H:%M"), " ".join("%s=%.2f" % (k, r.get(k, 0)) for k, _ in MEASURES), flush=True)

    end = time.time() + args.hours * 3600
    while time.time() < end and not stop_now.is_set():
        if proc.poll() is not None:
            ended = "The server stopped by itself (exit %s)." % proc.returncode
            break
        take()
        stop_now.wait(args.sample)
    if stop_now.is_set():
        ended = "Stopped early by hand."
    run.stop.set()
    fails = []
    if proc.poll() is None:
        # Everyone leaves. Streams pause after 90 seconds without requests: by then, no FFmpeg.
        print("everyone has left; waiting for the server to tidy up", flush=True)
        time.sleep(150)
        take(idle=True)
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(60)
        except subprocess.TimeoutExpired:
            fails.append("the server didn't stop within 60 seconds of being asked")
            proc.kill()
    else:
        fails.append(ended)
    csv.close()
    log.close()
    with open(os.path.join(args.out, "server.log"), errors="replace") as f:
        text = f.read()
    for bad in ("panicked at", "stack overflow", "memory allocation of"):
        n = text.count(bad)
        if n:
            fails.append("the server's log says %r %d times" % (bad, n))
    fails = judge(rows, args, run.counts) + fails
    with open(os.path.join(args.out, "graph.svg"), "w") as f:
        f.write(svg(rows))
    report(os.path.join(args.out, "report.md"), args, rows, fails, run, version, ended)
    print("\n".join(["PASSED" if not fails else "FAILED"] + fails[:20]))
    print("report: %s" % os.path.join(args.out, "report.md"))
    return 1 if fails else 0

if __name__ == "__main__":
    sys.exit(main())
