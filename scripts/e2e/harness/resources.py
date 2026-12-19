# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""What the server costs while it does real work: its program size, its memory and processor time when idle after
setup, and the most memory it held in each scenario. Measured with the same rules as scripts/rust/budgets.py
(memory is what the process holds, with what is swapped out) and compared with budgets.json there.

Nothing here fails the run. The owner's rule: low-end hardware matters, but not more than what the server has to do,
so only budgets.py's idle checks fail CI; this run only reports, and says where a number is over its budget."""
import json
import os
import pathlib
import threading
import time

BUDGETS = pathlib.Path(__file__).resolve().parents[2] / "rust" / "budgets.json"


def memory_mb(pid):
    """The memory the process holds now, with what is swapped out (Linux; None elsewhere)."""
    try:
        lines = (l.split() for l in pathlib.Path(f"/proc/{pid}/status").read_text().splitlines())
        return sum(int(l[1]) for l in lines if l and l[0] in ("VmRSS:", "VmSwap:")) / 1024
    except (OSError, ValueError):
        return None


def cpu_seconds(pid):
    try:
        fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
    except (OSError, ValueError, IndexError):
        return None


class Watch:
    """Samples the server's memory a few times a second, following it across restarts, and keeps the peak per
    scenario. Processor time is added up per server process."""

    def __init__(self, server, binary, release=False):
        self.server, self.binary, self.release = server, pathlib.Path(binary), release
        self.peaks, self.current = {}, None
        self.cpu, self.idle = {}, {}
        self.done = threading.Event()
        self.thread = threading.Thread(target=self.run, daemon=True)

    def pid(self):
        p = self.server.process
        return p.pid if p is not None and p.poll() is None else None

    def run(self):
        while not self.done.wait(0.2):
            pid = self.pid()
            if pid is None:
                continue
            mb, cpu = memory_mb(pid), cpu_seconds(pid)
            if mb is not None and self.current:
                self.peaks[self.current] = max(self.peaks.get(self.current, 0), mb)
            if cpu is not None:
                self.cpu[pid] = cpu

    def start(self):
        if memory_mb(os.getpid()) is not None:
            self.thread.start()
        return self

    def scenario(self, name):
        self.current = name

    def measure_idle(self):
        """Once, after setup: memory and processor use while nothing is asked of the server (as budgets.py does)."""
        pid = self.pid()
        if pid is None or memory_mb(pid) is None or self.idle:
            return
        time.sleep(7)  # Threads that were only needed for a moment go after five seconds.
        self.idle["idleMB"], before = memory_mb(pid), cpu_seconds(pid)
        time.sleep(10)
        self.idle["idleCpuPercent"] = (cpu_seconds(pid) - before) * 10

    def stop(self):
        self.done.set()
        if self.thread.is_alive():
            self.thread.join()

    def summary(self):
        budgets = json.loads(BUDGETS.read_text()) if BUDGETS.exists() else {}
        out = {"binaryMB": round(self.binary.stat().st_size / 1e6, 2), **{k: round(v, 2) for k, v in self.idle.items()}}
        if self.peaks:
            out["busyMB"] = round(max(self.peaks.values()), 1)
        out["cpuSeconds"] = round(sum(self.cpu.values()), 1)
        return {
            "build": "release" if self.release else "debug",
            "measured": out,
            "budgets": {k: budgets[k] for k in out if isinstance(budgets.get(k), (int, float))},
            "peakByScenario": {k: round(v, 1) for k, v in self.peaks.items()},
        }


def markdown(res):
    """The numbers, for the report and the run's summary."""
    if not res:
        return []
    m, b = res["measured"], res["budgets"]
    release = res.get("build") == "release"
    L = ["## What the server cost", "",
         f"A {res.get('build', 'debug')} build, measured and never failing (scripts/rust/budgets.py holds the idle "
         "checks). Real media, real modules." + ("" if release else " The budgets are for the release build, so a "
                                                  "debug build is only compared with itself from run to run."), "",
         "| Measure | Measured | Budget |", "|---|---|---|"]
    for k, v in m.items():
        over = release and k in b and v > b[k]
        L.append(f"| {'⚠️ ' if over else ''}{k} | {v} | {b.get(k, '') if release else ''} |")
    if res["peakByScenario"]:
        L += ["", "Most memory held, by scenario (MB): " +
              ", ".join(f"{k} {v}" for k, v in res["peakByScenario"].items()) + "."]
    return L + [""]
