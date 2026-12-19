#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Measures the Rust server against its budgets (budgets.json beside this file), and fails when one is broken.

  cargo build --release -p wms-server -p wittymediaserver-connect
  python3 scripts/rust/budgets.py target/release/wittymediaserver [target/release/wittymediaserver-connect]

With the second program it also measures the peer to peer helper: its size, and its memory once it listens with nothing
connected (no address book and no relay, so that a test never needs the internet).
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
    """The memory the process holds now, with what the system has compressed or swapped out."""
    status = pathlib.Path(f"/proc/{pid}/status")
    if status.exists():
        lines = (l.split() for l in status.read_text().splitlines())
        return sum(int(l[1]) for l in lines if l and l[0] in ("VmRSS:", "VmSwap:")) / 1024
    report = subprocess.check_output(["footprint", "-f", "bytes", "-p", str(pid)], text=True)
    return int(re.search(r"Footprint: (\d+) B", report)[1]) / 1024 / 1024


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


def measure_connect(binary):
    """The helper's size, and its memory and processor time once it is up and nothing is connected."""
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
    connect = pathlib.Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
    budgets = json.loads(pathlib.Path(__file__).with_name("budgets.json").read_text())
    budgets.pop("areas", None)  # areas.py measures those
    found = {"binaryMB": binary.stat().st_size / 1e6}
    if connect:
        found["connectBinaryMB"] = connect.stat().st_size / 1e6
        found["connectIdleMB"], helper_cpu = measure_connect(connect)
        print(f"the helper used {helper_cpu:.2f}% of a core while idle")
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
            time.sleep(7)  # Threads that were only needed for a moment go after five seconds.
            found["idleMB"], before = memory_mb(server.pid), cpu_seconds(server.pid)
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
            time.sleep(7)
            found["listeningMB"], before = memory_mb(server.pid), cpu_seconds(server.pid)
            time.sleep(10)
            found["listeningCpuPercent"] = (cpu_seconds(server.pid) - before) * 10
            for connection, answer in listening:
                answer.close()
                connection.close()

            def browse(_):
                connection, times = connect(), []
                for path in ["/me", "/libraries", "/server", "/sessions"] * 50:
                    start = time.perf_counter()
                    status, body = call(connection, "GET", path, token=token)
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
        finally:
            server.terminate()
            assert server.wait(20) == 0, "the server didn't stop cleanly"

    broken = [name for name, limit in budgets.items() if found[name] > limit]
    for name, limit in budgets.items():
        print(f"{'BROKEN' if name in broken else 'ok':7}{name:16}{found[name]:10.2f}  budget {limit}")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as f:
            f.write("| Budget | Measured | Limit |\n|---|---|---|\n")
            f.writelines(f"| {'❌ ' if n in broken else ''}{n} | {found[n]:.2f} | {b} |\n" for n, b in budgets.items())
    sys.exit(bool(broken))


main()
