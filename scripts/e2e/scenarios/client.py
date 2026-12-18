# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The Rust client's own journey tests (WittyMediaClient, crates/witty-client/tests/journey.rs), run against this
server instead of the client's mock server.

What the client is told, as environment variables (also written to <work>/client.env for running them by hand):
  WITTY_SERVER                 the server's address, e.g. http://127.0.0.1:41234
  WITTY_DATA                   an empty folder of the client's own (sign-in is kept there)
  WITTY_E2E_ADMIN / _PASSWORD  the administrator
  WITTY_E2E_ADULT / _PASSWORD  an adult profile with a password
  WITTY_E2E_KIDS               a kids profile that signs in with a tap (no password)
  WITTY_E2E_FILMS              the test films' titles, one per line, when the films library was scanned
"""
import os
import pathlib
import shlex
import shutil
import subprocess
import tempfile

from harness.api import Pending
from harness.scenario import scenario
from scenarios.accounts import PASSWORD

# The client's own account: the scenarios' accounts change passwords and are removed as they go, so the client
# gets accounts nobody else touches.
ADMIN, ADULT, ADULT_PW, KIDS = "owner", "client-adult", "e2e-client-adult-battery", "client-kids"


def environment(t, data):
    env = {"WITTY_SERVER": t.server.client().url("", base="").rstrip("/"), "WITTY_DATA": str(data),
           "WITTY_E2E_ADMIN": ADMIN, "WITTY_E2E_ADMIN_PASSWORD": PASSWORD,
           "WITTY_E2E_ADULT": ADULT, "WITTY_E2E_ADULT_PASSWORD": ADULT_PW, "WITTY_E2E_KIDS": KIDS}
    if "scanned" in t.shared:
        env["WITTY_E2E_FILMS"] = "\n".join(t.ctx.media["filmTitles"])
    return env


@scenario("client", owner="client", needs=["accounts", "libraries"],
          summary="The Rust client's journey tests, against the real server")
def client(t):
    @t.step(["RT4-140"], "the client's own profiles are made: an adult with a password and a kids profile")
    def _():
        t.admin.post("/accounts", {"name": ADULT, "role": "adult", "password": ADULT_PW}, expect=201)
        t.admin.post("/accounts", {"name": KIDS, "role": "kids"}, expect=201)

    @t.step(["WEB-105", "WEB-107"], "the Rust client's journeys pass against this server")
    def _():
        folder = t.ctx.client
        if folder is None:
            raise Pending("no WittyMediaClient checkout was given (--client)")
        cargo = shutil.which("cargo")
        t.need(cargo, "cargo isn't installed")
        # The scenarios before this one made wrong sign-in tries on purpose, and the server slows an address down
        # after a few. The journeys make their own, so they start on a fresh count: the server is started again on
        # the same data (sessions and accounts are kept).
        from harness.api import Client
        t.server.restart(clients(t.shared, Client))
        data = pathlib.Path(tempfile.mkdtemp(prefix="client-data-", dir=t.ctx.work))
        env = environment(t, data)
        (t.ctx.work / "client.env").write_text("".join(f"export {k}={shlex.quote(v)}\n" for k, v in env.items()))
        out = subprocess.run([cargo, "test", "--locked", "-p", "witty-client", "--test", "journey", "--",
                              "--test-threads=1"], cwd=folder, capture_output=True, text=True, timeout=3600,
                             env={**os.environ, **env})
        t.ctx.report_dir.mkdir(parents=True, exist_ok=True)
        text = out.stdout + out.stderr
        (t.ctx.report_dir / "client-journeys.log").write_text(text)
        if out.returncode == 0:
            return
        failures = failed_journeys(text)
        # The client says "This server can't do that yet." for a 501; it is the screens' 501 only if the server
        # really answers renderScreen that way now.
        from scenarios.web import SCREEN
        screens_planned = t.admin.raw("POST", "/screens/home", SCREEN).status == 501
        waiting = [name for name, body in failures if screens_planned and waits_on_screens(body)]
        real = [(name, body) for name, body in failures if name not in waiting]
        assert failures and not real, f"{len(real)} journeys failed:\n" + "\n\n".join(
            f"{name}:\n{body.strip()[:600]}" for name, body in (real or [("cargo test", text[-3000:])])[:12])
        raise Pending(f"{len(waiting)} journeys wait for the server to render screens (POST /screens answers 501: "
                      f"renderScreen, RS5): {', '.join(waiting[:12])}")


def failed_journeys(text):
    """(name, output) of each failed test, from cargo test's "---- name stdout ----" blocks."""
    out, name, body = [], None, []
    for line in text.splitlines():
        if line.startswith("---- ") and line.endswith(" ----"):
            if name:
                out.append((name, "\n".join(body)))
            name, body = line[5:-5].replace(" stdout", "").strip(), []
        elif name:
            if line.strip() == "failures:" or line.startswith("test result:"):
                out.append((name, "\n".join(body)))
                name, body = None, []
            else:
                body.append(line)
    if name:
        out.append((name, "\n".join(body)))
    return out


def waits_on_screens(body):
    return ("501" in body and "/screens" in body) or "This server can't do that yet." in body


def clients(value, kind, seen=None):
    """Every client held in the scenarios' shared values, however deep, so all follow the server to its new port."""
    seen = set() if seen is None else seen
    if id(value) in seen:
        return []
    seen.add(id(value))
    if isinstance(value, kind):
        return [value]
    if isinstance(value, dict):
        value = list(value.values())
    elif hasattr(value, "__dict__") and not isinstance(value, type):
        value = list(vars(value).values())
    if isinstance(value, (list, tuple, set)):
        return [c for v in value for c in clients(v, kind, seen)]
    return []
