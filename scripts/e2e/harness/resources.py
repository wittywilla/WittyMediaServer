# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""What the server costs while it does real work: its program size, its memory and processor time when idle after
setup, and the most memory it held in each scenario. The headline memory is budgets.py's own measure, what the process
holds of its own (anonymous and shared memory, and what is swapped out), so it compares with budgets.json like with
like. Beside it, per scenario: the program's code and other mapped files in memory (shared, and dropped first when
memory is short), the full resident size, and from smaps_rollup how much of that is private or shared pages.

Nothing here fails the run. The owner's rule: low-end hardware matters, but not more than what the server has to do,
so only budgets.py's idle checks fail CI; this run only reports, and says where a number is over its budget."""
import json
import os
import pathlib
import threading
import time

BUDGETS = pathlib.Path(__file__).resolve().parents[2] / "rust" / "budgets.json"


def _kb(path, keys):
    lines = (l.split() for l in pathlib.Path(path).read_text().splitlines())
    return {l[0].rstrip(":"): int(l[1]) for l in lines if len(l) > 1 and l[0].rstrip(":") in keys}


def memory(pid):
    """The process's memory now, in MB (Linux; None elsewhere):
    own      what it holds of its own: RssAnon + RssShmem + VmSwap, exactly as scripts/rust/budgets.py counts it;
    files    its code and other mapped files in memory (RssFile): shared, and dropped first when memory is short;
    rss      everything resident (VmRSS), as top shows it;
    private, shared  smaps_rollup's private and shared pages, of everything resident."""
    try:
        s = _kb(f"/proc/{pid}/status", {"RssAnon", "RssShmem", "VmSwap", "RssFile", "VmRSS"})
        r = _kb(f"/proc/{pid}/smaps_rollup", {"Private_Clean", "Private_Dirty", "Shared_Clean", "Shared_Dirty"})
    except (OSError, ValueError):
        return None
    return {"own": (s.get("RssAnon", 0) + s.get("RssShmem", 0) + s.get("VmSwap", 0)) / 1024,
            "files": s.get("RssFile", 0) / 1024, "rss": s.get("VmRSS", 0) / 1024,
            "private": (r.get("Private_Clean", 0) + r.get("Private_Dirty", 0)) / 1024,
            "shared": (r.get("Shared_Clean", 0) + r.get("Shared_Dirty", 0)) / 1024}


def memory_mb(pid):
    """budgets.py's measure: what the process holds of its own."""
    m = memory(pid)
    return m and m["own"]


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
        self.cpu, self.idle, self.idle_detail = {}, {}, {}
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
            mem, cpu = memory(pid), cpu_seconds(pid)
            if mem is not None and self.current:
                peak = self.peaks.setdefault(self.current, {})
                for k, v in mem.items():
                    peak[k] = max(peak.get(k, 0), v)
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
        mem, before = memory(pid), cpu_seconds(pid)
        self.idle["idleMB"] = mem["own"]
        self.idle_detail = mem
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
            out["busyMB"] = round(max(p["own"] for p in self.peaks.values()), 1)
        out["cpuSeconds"] = round(sum(self.cpu.values()), 1)
        return {
            "build": "release" if self.release else "debug",
            "measured": out,
            "budgets": {k: budgets[k] for k in out if isinstance(budgets.get(k), (int, float))},
            "idleDetail": {k: round(v, 1) for k, v in self.idle_detail.items()},
            "peakByScenario": {s: {k: round(v, 1) for k, v in p.items()} for s, p in self.peaks.items()},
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
    L += ["", "idleMB and busyMB are what the server holds of its own (anonymous and shared memory, and swap), as "
          "budgets.py counts it. The program's code and other mapped files are shared and dropped first when memory "
          "is short, so they're shown apart."]
    rows = ([("idle", res["idleDetail"])] if res.get("idleDetail") else []) + list(res["peakByScenario"].items())
    if rows:
        L += ["", "| When (MB, the most held) | Its own | Code and files | Full RSS | Private pages | Shared pages |",
              "|---|---|---|---|---|---|"]
        L += [f"| {k} | {v.get('own')} | {v.get('files')} | {v.get('rss')} | {v.get('private')} | {v.get('shared')} |"
              for k, v in rows]
    return L + [""]
