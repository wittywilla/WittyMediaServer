# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Scenarios and their steps.

A scenario is a flow a person goes through, in steps. Each step names the parity rows it proves and the area that
owns it. A step passes, fails, is pending (what it needs isn't in this build: a planned route, a module that isn't
built) or is blocked (an earlier step it needs didn't pass). Nothing is skipped without saying why.

    @scenario("libraries", owner="library", needs=["accounts"])
    def libraries(t):
        @t.step(["RT2-004"], "an administrator adds a library")
        def _():
            ...
"""
import time
import traceback

from .api import Pending

SCENARIOS = []


class Scenario:
    def __init__(self, name, fn, owner, needs, summary):
        self.name, self.fn, self.owner, self.needs, self.summary = name, fn, owner, needs, summary


def scenario(name, owner, needs=(), summary=""):
    def add(fn):
        SCENARIOS.append(Scenario(name, fn, owner, list(needs), summary or (fn.__doc__ or "").strip().split("\n")[0]))
        return fn

    return add


class Step:
    def __init__(self, scenario, rows, what, owner, gating=True):
        self.scenario, self.rows, self.what, self.owner, self.gating = scenario, rows, what, owner, gating
        self.outcome, self.detail, self.seconds = None, "", 0.0

    def as_json(self):
        return {
            "scenario": self.scenario, "rows": self.rows, "what": self.what, "owner": self.owner,
            "outcome": self.outcome, "detail": self.detail, "seconds": round(self.seconds, 2), "gating": self.gating,
        }


class Blocked(Exception):
    pass


class Run:
    """What one scenario does, step by step. Shared state between scenarios goes in `shared`."""

    def __init__(self, sc, ctx, shared, rows, blocked_by=None):
        self.sc, self.ctx, self.shared, self.known = sc, ctx, shared, rows
        self.steps = []
        self.broken = blocked_by  # why the rest of the steps can't run
        self.whole = blocked_by  # the whole scenario can't run

    @property
    def server(self):
        return self.ctx.server

    @property
    def admin(self):
        if "admin" not in self.shared:
            raise Blocked("no administrator: first-time setup didn't pass")
        return self.shared["admin"]

    def need(self, condition, why):
        """Inside a step: what it needs isn't in this build."""
        if not condition:
            raise Pending(why)

    def step(self, rows, what, owner=None, chain=False, gating=True):
        """Runs the function at once. A step that needs something from an earlier one asks for it with wants(), and
        is blocked when it isn't there. With chain=True it is also blocked when any earlier step didn't pass.
        gating=False: a failure is reported and sent to its owner but doesn't fail the run (a module's own pin that
        doesn't build is that module's failure, not this server's)."""
        rows = [rows] if isinstance(rows, str) else list(rows)
        for r in rows:
            if r not in self.known:
                raise SystemExit(f"{self.sc.name}: step {what!r} names {r}, which no parity page has")

        def run(fn):
            s = Step(self.sc.name, rows, what, owner or self.sc.owner, gating)
            self.steps.append(s)
            if self.whole or (self.broken and chain):
                s.outcome, s.detail = "blocked", self.whole or self.broken
                self.say(s)
                return fn
            begin = time.monotonic()
            try:
                fn()
                s.outcome = "passed"
            except Pending as e:
                s.outcome, s.detail = "pending", str(e)
                self.broken = f"needs {what!r}, which is pending"
            except Blocked as e:
                s.outcome, s.detail = "blocked", str(e)
                self.broken = f"needs {what!r}, which is blocked"
            except AssertionError as e:
                s.outcome, s.detail = "failed", str(e) or traceback.format_exc(limit=2)
                self.broken = f"needs {what!r}, which failed"
            except Exception as e:  # noqa: BLE001 - a crash in a step is that step failing, with how
                s.outcome = "failed"
                s.detail = f"{type(e).__name__}: {e}\n{traceback.format_exc(limit=3)}"
                self.broken = f"needs {what!r}, which failed"
            s.seconds = time.monotonic() - begin
            self.say(s)
            return fn

        return run

    def say(self, s):
        if self.ctx.verbose:
            mark = {"passed": "ok  ", "failed": "FAIL", "pending": "pend", "blocked": "blk "}[s.outcome]
            first = s.detail.splitlines()[0][:200] if s.detail else ""
            print(f"  {mark} {s.what}" + (f"\n         {first}" if first else ""), flush=True)

    def provides(self, key, value):
        self.shared[key] = value

    def wants(self, key, why=None):
        if key not in self.shared:
            raise Blocked(why or f"an earlier step didn't provide {key}")
        return self.shared[key]


def wait(what, check, timeout=60, every=0.5):
    """Polls until check() gives something true, and returns it."""
    end = time.monotonic() + timeout
    last = None
    while time.monotonic() < end:
        last = check()
        if last:
            return last
        time.sleep(every)
    raise AssertionError(f"timed out after {timeout}s waiting for {what} (last: {last!r})")
