#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The end-to-end run: the real server, real modules and the web app together, in parity flows.

  cargo build -p wms-server
  python3 scripts/e2e/build-modules.py --out ../e2e-packages        # the modules, from their pinned commits
  python3 scripts/e2e/e2e.py --server target/debug/wittymediaserver --packages ../e2e-packages --report e2e-report

It starts its own server on a new data folder and a free port (never 9797), makes a tiny media set with FFmpeg
(test pictures and silence, made-up names), and goes through the scenarios in scripts/e2e/scenarios. Each step
names the parity rows it proves. The report (e2e-report.md and .json) says which rows are proven end to end, which
fail, which are pending because their piece isn't in this build, and who owns each failure.

Exit status: 0 when no gating step failed (pending is not failure; a module's own build failing is reported but not gating), 1 when one did, 2 when the run itself couldn't start.
"""
import argparse
import datetime
import json
import pathlib
import platform
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
sys.path.insert(0, str(HERE))

from harness import media, parity, report, resources  # noqa: E402
from harness.scenario import SCENARIOS, Run, Step  # noqa: E402
from harness.server import Server  # noqa: E402
import scenarios  # noqa: E402,F401 - registers them


class Context:
    pass


def commit():
    try:
        return subprocess.check_output(["git", "-C", str(REPO), "rev-parse", "--short=10", "HEAD"], text=True).strip()
    except (OSError, subprocess.CalledProcessError):
        return "?"


def list_steps():
    """Every step with its rows, without a server: a row id no parity page has stops it."""
    from harness.api import Client

    class NoServer:
        port = 0

        def client(self, token=None):
            return Client(0, token)

    ctx = Context()
    ctx.verbose, ctx.server, ctx.packages, ctx.media = False, NoServer(), None, {}
    ctx.client = None
    known, total = parity.load(REPO), set()
    for sc in SCENARIOS:
        run = Run(sc, ctx, {}, known, blocked_by="listing")
        sc.fn(run)
        print(f"{sc.name} ({sc.owner}): {sc.summary}")
        for s in run.steps:
            total.update(s.rows)
            print(f"  {s.what}  [{', '.join(s.rows)}]")
    print(f"{len(total)} rows named, every one on a parity page")
    return 0


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--server", required=True, help="the wittymediaserver program")
    p.add_argument("--release", action="store_true",
                   help="the server is a release build: compare what it costs with scripts/rust/budgets.json")
    p.add_argument("--packages", help="folder of module packages and packages.json, from build-modules.py")
    p.add_argument("--media", default=None, help="where the generated media is kept between runs")
    p.add_argument("--work", default=None, help="the run's folder (default: a new temporary one, removed after)")
    p.add_argument("--report", default="e2e-report", help="where the report goes")
    p.add_argument("--only", action="append", help="run only these scenarios (and what they need)")
    p.add_argument("--web", default=str(HERE / "web"), help="the web check's folder (needs node and Playwright)")
    p.add_argument("--no-web", action="store_true", help="leave out the web app check")
    p.add_argument("--preview", help="preview.py's account of the open branches merged into this build")
    p.add_argument("--client", help="a WittyMediaClient checkout: its journey tests run against this server")
    p.add_argument("-q", "--quiet", action="store_true")
    p.add_argument("--list", action="store_true", help="list the scenarios, steps and rows, and check every row exists")
    a = p.parse_args()
    if a.list:
        return list_steps()

    ffmpeg, ffprobe = shutil.which("ffmpeg"), shutil.which("ffprobe")
    if not ffmpeg or not ffprobe:
        print("ffmpeg and ffprobe are needed", file=sys.stderr)
        return 2
    known = parity.load(REPO)
    work = pathlib.Path(a.work) if a.work else pathlib.Path(tempfile.mkdtemp(prefix="wms-e2e-"))
    work.mkdir(parents=True, exist_ok=True)

    ctx = Context()
    ctx.verbose = not a.quiet
    ctx.work = work
    ctx.ffmpeg, ctx.ffprobe = ffmpeg, ffprobe
    ctx.media = media.make(pathlib.Path(a.media) if a.media else work / "media", ffmpeg)
    ctx.packages = None
    if a.packages:
        pk = pathlib.Path(a.packages).resolve()
        ctx.packages = {"folder": pk, **json.loads((pk / "packages.json").read_text())}
    ctx.web = None if a.no_web else pathlib.Path(a.web)
    ctx.client = pathlib.Path(a.client).resolve() if a.client else None
    ctx.report_dir = pathlib.Path(a.report).resolve()

    wanted = None
    if a.only:
        wanted, todo = set(), list(a.only)
        while todo:
            n = todo.pop()
            if n not in wanted:
                wanted.add(n)
                todo += next(s for s in SCENARIOS if s.name == n).needs

    if not pathlib.Path(a.server).is_file():
        print(f"No server program at {a.server}", file=sys.stderr)
        return 2
    server = Server(a.server, work / "server", ffmpeg, ffprobe)
    try:
        server.start()
    except RuntimeError as e:
        print(f"The server couldn't start: {e}", file=sys.stderr)
        return 2
    ctx.server = server
    watch = resources.Watch(server, a.server, release=a.release).start()
    if not a.quiet:
        print(f"Server on 127.0.0.1:{server.port}, data in {server.data}", flush=True)

    shared, steps, outcomes, down = {}, [], {}, None
    try:
        for sc in SCENARIOS:
            if wanted is not None and sc.name not in wanted:
                continue
            if not a.quiet:
                print(f"{sc.name}: {sc.summary}", flush=True)
            # After the server stops, every later step is still listed, blocked, so its rows show in the report.
            blocked = down or next((f"needs the {n} scenario, which didn't pass" for n in sc.needs
                                    if n == "accounts" and outcomes.get(n) is False and "admin" not in shared), None)
            run = Run(sc, ctx, shared, known, blocked_by=blocked)
            watch.scenario(sc.name)
            try:
                sc.fn(run)
            except SystemExit:
                raise
            except Exception as e:  # noqa: BLE001 - a scenario that crashes outside a step is the harness's fault
                s = Step(sc.name, [], "the scenario itself", "e2e")
                s.outcome, s.detail = "failed", f"{type(e).__name__}: {e}"
                run.steps.append(s)
            steps += run.steps
            outcomes[sc.name] = all(s.outcome == "passed" for s in run.steps)
            if sc.name == "accounts" and server.alive():
                watch.measure_idle()
            if not down and not server.alive():
                s = Step(sc.name, [], "the server stays up", "core")
                s.outcome, s.detail = "failed", f"exit {server.process.returncode}; see server.log"
                steps.append(s)
                down = f"the server stopped during the {sc.name} scenario"
                print("The server stopped during the run", file=sys.stderr)
    finally:
        watch.stop()
        server.stop()

    meta = {
        "server": pathlib.Path(a.server).name, "commit": commit(),
        "platform": f"{platform.system()} {platform.machine()}",
        "date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC"),
        "modules": ", ".join(f"{m['id']} {m.get('version', '')} ({m['rev'][:9]})"
                             for m in (ctx.packages or {}).get("built", [])),
    }
    meta["resources"] = watch.summary()
    if a.preview:
        meta["preview"] = json.loads(pathlib.Path(a.preview).read_text())
    _, text = report.write(ctx.report_dir, meta, steps, known)
    shutil.copy(server.log, ctx.report_dir / "server.log")
    if not a.quiet:
        print(f"\nReport: {ctx.report_dir / 'e2e-report.md'}")
        print("\n".join(text.splitlines()[4:5]))
    if not a.work:
        shutil.rmtree(work, ignore_errors=True)
    return 1 if any(s.outcome == "failed" and s.gating for s in steps) else 0


if __name__ == "__main__":
    sys.exit(main())
