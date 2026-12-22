#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Measures the Rust server against its budgets (budgets.json beside this file).

Idling well costs no feature, so the idle budgets fail the build. The rest are alarms: going over one warns, and the
pull request that needs more raises the budget with a reason. No feature is dropped, shrunk or put off to fit a number
(the owner, 2026-12-19).

  cargo build --release -p wms-server -p wittymediaserver-connect
  python3 scripts/rust/budgets.py target/release/wittymediaserver [target/release/wittymediaserver-connect]

With the second program it also measures the peer to peer helper's memory and processor time once it listens with
nothing connected (no address book and no relay, so that a test never needs the internet).

CI runs it on one processor core with 256 MB of memory. It starts its own server, on a free port and in a new
folder. Memory is measured on Linux and macOS.
"""
import concurrent.futures
import http.client
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import threading
import time

PASSWORD = "correct-horse-battery"


def memory_mb(pid):
    """The memory the process holds of its own now, with what the system has swapped out. The program's code and
    other mapped files aren't counted: they're shared, and the system drops them when memory is short (file_mb)."""
    status = pathlib.Path(f"/proc/{pid}/status")
    if status.exists():
        lines = (l.split() for l in status.read_text().splitlines())
        return sum(int(l[1]) for l in lines if l and l[0] in ("RssAnon:", "RssShmem:", "VmSwap:")) / 1024
    report = subprocess.check_output(["footprint", "-f", "bytes", "-p", str(pid)], text=True)
    return int(re.search(r"Footprint: (\d+) B", report)[1]) / 1024 / 1024


def file_mb(pid):
    """The program's code and other mapped files held in memory: shared, and dropped first when memory is short."""
    status = pathlib.Path(f"/proc/{pid}/status")
    if not status.exists():
        return 0.0
    return sum(int(l.split()[1]) for l in status.read_text().splitlines() if l.startswith("RssFile:")) / 1024


def cpu_seconds(pid):
    """Processor time used so far."""
    stat = pathlib.Path(f"/proc/{pid}/stat")
    if stat.exists():
        fields = stat.read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    parts = subprocess.check_output(["ps", "-o", "time=", "-p", str(pid)], text=True).strip().split(":")
    return sum(float(p) * 60**i for i, p in enumerate(reversed(parts)))


class Peak:
    """The most memory held while it's open."""

    def __init__(self, pid):
        self.pid, self.mb, self.done = pid, 0, threading.Event()
        self.thread = threading.Thread(target=self.watch)

    def watch(self):
        while not self.done.wait(0.02):
            self.mb = max(self.mb, memory_mb(self.pid))

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.done.set()
        self.thread.join()


def call(connection, method, path, body=None, token=None):
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    if body is not None:
        headers["Content-Type"] = "application/json"
    connection.request(method, f"/api/v2{path}", json.dumps(body) if body is not None else None, headers)
    answer = connection.getresponse()
    return answer.status, answer.read()


# The budgets that fail a build: an idle server uses next to no memory and no processor.
FAILING = {"idleMB", "idleCpuPercent", "listeningMB", "listeningCpuPercent", "connectIdleMB", "connectIdleCpuPercent"}
FAILING = {
    "idleMB", "idleCpuPercent", "listeningMB", "listeningCpuPercent", "idleAfterFloodMB", "connectIdleMB",
    "connectIdleCpuPercent",
}
def measure_connect(binary):
    """The helper's memory and processor time once it is up and nothing is connected."""
    import socket

    keygen = json.loads(subprocess.check_output([binary, "keygen"], text=True))
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    settings = {
        "type": "settings", "key": keygen["key"], "id": keygen["deviceId"], "name": "Budget", "port": port, "httpPort": 1,
        "layers": {"dht": False, "relay": False, "holePunch": False, "portMap": False, "ipv6": False},
        "devicesOnly": True, "relayKbps": 0, "relayForOthers": False, "shareKbps": 0, "shareMaxHeight": 0,
        "staticRelays": [], "ownRelays": [], "devices": [], "enrolIds": [], "joins": [],
        "limits": {"enrolSecs": 15, "joinSecs": 20, "enrolTriesPerKey": 5, "enrolTriesAll": 60,
                   "enrolTriesPerAddress": 10, "streamsPerDevice": 48, "relayDevices": 1024},
    }
    helper = subprocess.Popen([binary, "server"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    try:
        helper.stdin.write("budget-secret\n" + json.dumps(settings) + "\n")
        helper.stdin.flush()
        assert json.loads(helper.stdout.readline())["type"] in ("ready", "state", "addrs"), "the helper didn't start"
        time.sleep(7)
        idle, before = memory_mb(helper.pid), cpu_seconds(helper.pid)
        time.sleep(10)
        return idle, (cpu_seconds(helper.pid) - before) * 10
    finally:
        helper.stdin.close()
        try:
            helper.wait(10)
        except subprocess.TimeoutExpired:
            helper.kill()


def main():
    binary = pathlib.Path(sys.argv[1]).resolve()
    helper = pathlib.Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
    budgets = json.loads(pathlib.Path(__file__).with_name("budgets.json").read_text())
    size = binary.stat().st_size / 1e6  # measured, never a budget
    found = {}
    if helper:
        found["connectIdleMB"], found["connectIdleCpuPercent"] = measure_connect(helper)
    else:
        budgets = {k: v for k, v in budgets.items() if not k.startswith("connect")}
    with tempfile.TemporaryDirectory() as folder:
        begin = time.perf_counter()
        server = subprocess.Popen(
            [binary, "--data", folder, "--listen", "127.0.0.1:0", "--log", "warn"], stdout=subprocess.PIPE, text=True
        )
        try:
            line = next(l for l in server.stdout if l.startswith("Listening on "))
            port = int(line.rsplit(":", 1)[1])
            connect = lambda: http.client.HTTPConnection("127.0.0.1", port, timeout=60)
            assert call(connect(), "GET", "/health")[0] == 200
            found["startMs"] = (time.perf_counter() - begin) * 1000

            first = {"name": "owner", "password": PASSWORD, "device": "budgets"}
            status, body = call(connect(), "POST", "/setup/account", first)
            assert status == 201, body
            token = json.loads(body)["token"]
            # Threads only needed for a moment go: most after five seconds, the one that hashes passwords after ten.
            time.sleep(13)
            found["idleMB"], before = memory_mb(server.pid), cpu_seconds(server.pid)
            found["idleFileMB"] = file_mb(server.pid)
            time.sleep(10)
            found["idleCpuPercent"] = (cpu_seconds(server.pid) - before) * 10

            # Twenty devices listening for live events, as many as a big household has on at once.
            listening = []
            for n in range(20):
                if n % 5 == 0:  # One session may hold only a few.
                    status, body = call(connect(), "POST", "/sessions", first)
                    assert status == 201, body
                connection = connect()
                connection.request(
                    "GET", "/api/v2/events", headers={"Authorization": f"Bearer {json.loads(body)['token']}"}
                )
                answer = connection.getresponse()
                assert answer.status == 200
                listening.append((connection, answer))
            time.sleep(13)
            found["listeningMB"], before = memory_mb(server.pid), cpu_seconds(server.pid)
            time.sleep(10)
            found["listeningCpuPercent"] = (cpu_seconds(server.pid) - before) * 10
            for connection, answer in listening:
                answer.close()
                connection.close()

            def browse(_):
                connection, times = connect(), []
                # What a device does while someone browses: reads, and the pages and the menu.
                screen = {"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100, "locale": "en-GB"}
                asks = [("GET", p, None) for p in ["/me", "/libraries", "/server", "/sessions"]]
                asks += [("POST", "/screens/home", screen), ("POST", "/menu", screen)]
                for method, path, ask in asks * 34:
                    start = time.perf_counter()
                    status, body = call(connection, method, path, ask, token=token)
                    times.append((time.perf_counter() - start) * 1000)
                    assert status == 200, body
                return times

            with Peak(server.pid) as peak, concurrent.futures.ThreadPoolExecutor(8) as people:
                times = sorted(t for times in people.map(browse, range(16)) for t in times)
            found["busyMB"], found["requestP95Ms"] = peak.mb, times[int(len(times) * 0.95)]

            with Peak(server.pid) as peak, concurrent.futures.ThreadPoolExecutor(32) as crowd:
                tries = crowd.map(lambda n: call(connect(), "POST", "/sessions", {**first, "name": f"n{n}"}), range(64))
                assert all(status in (403, 429) for status, _ in tries)
            found["signInFloodMB"] = peak.mb
            # The thread that hashes passwords ends after ten idle seconds, and its memory goes with it.
            time.sleep(17)
            found["idleAfterFloodMB"] = memory_mb(server.pid)
        finally:
            server.terminate()
            assert server.wait(20) == 0, "the server didn't stop cleanly"

    print(f"{'size':7}{'programMB':16}{size:10.2f}  measured, not limited")
    if helper:
        print(f"{'size':7}{'connectMB':16}{helper.stat().st_size / 1e6:10.2f}  measured, not limited")
    print(f"{'files':7}{'idleFileMB':16}{found['idleFileMB']:10.2f}  the program's code held while idle: shown, not limited")
    over = [name for name, limit in budgets.items() if found[name] > limit]
    broken = [name for name in over if name in FAILING]
    for name, limit in budgets.items():
        said = "BROKEN" if name in broken else "OVER" if name in over else "ok"
        print(f"{said:7}{name:16}{found[name]:10.2f}  budget {limit}")
        if name in over and name not in broken:
            print(f"::warning::{name} is {found[name]:.2f}, over its budget of {limit}: raise it in budgets.json, with why")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as f:
            f.write("| Budget | Measured | Limit |\n|---|---|---|\n")
            mark = lambda n: "❌ " if n in broken else "⚠️ " if n in over else ""
            f.writelines(f"| {mark(n)}{n} | {found[n]:.2f} | {b} |\n" for n, b in budgets.items())
            f.write(f"| program size (MB) | {size:.2f} | measured, not limited |\n")
            f.write(f"| code and files held idle (MB) | {found['idleFileMB']:.2f} | shown, not limited |\n")
    sys.exit(bool(broken))


main()
