# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The web app, as a person uses it, in headless Chromium with every sound muted: it loads, signs in through its
form, and draws Home from the server's screens (SDUI)."""
import json
import shutil
import subprocess

from harness.api import Pending
from harness.scenario import scenario
from scenarios.accounts import PASSWORD

SCREEN = {"platform": "web", "formFactor": "desktop", "width": 1600, "height": 900, "scalePercent": 100,
          "locale": "en-GB"}


@scenario("web", owner="client", needs=["accounts"], summary="The web app loads, signs in and draws Home through SDUI")
def web(t):
    seen = {}

    @t.step(["WEB-105", "WEB-107", "WEB-111"], "the web app loads in Chromium and the administrator signs in")
    def _():
        folder = t.ctx.web
        if folder is None:
            raise Pending("the web check was left out (--no-web)")
        node = shutil.which("node")
        if not node or not (folder / "node_modules" / "playwright").exists():
            raise Pending("node or Playwright isn't installed for scripts/e2e/web (npm ci there, then "
                          "npx playwright install chromium)")
        index = t.server.client().raw("GET", "/", base="")
        t.need(index.status != 404 and b"<html" in index.body.lower(),
               f"this server was built without the web app (GET / answers {index.status}; build web/ first)")
        args = {"url": t.server.client().url("/", base=""), "name": "owner", "password": PASSWORD,
                "titles": t.ctx.media["filmTitles"], "out": str(t.ctx.report_dir / "web")}
        out = subprocess.run([node, str(folder / "check.mjs"), json.dumps(args)], capture_output=True, text=True,
                             timeout=300, cwd=folder)
        assert out.returncode == 0 and out.stdout, f"the check crashed: {out.stderr[-800:]}"
        seen.update(json.loads(out.stdout))
        assert not seen.get("error"), f"{seen['error']} (steps: {seen['steps']})"
        assert seen["loaded"], seen["steps"]
        assert seen["signedIn"], seen["steps"]
        assert seen.get("unmuted", 0) == 0, "a media element on the page wasn't muted"

    @t.step(["WEB-001", "RT4-003"], "Home is drawn from the server's home screen, with the scanned titles on it",
            owner="sdui")
    def _():
        home = t.admin.raw("POST", "/screens/home", SCREEN)
        t.need(home.status != 501, "the server's renderScreen is planned (501): Home can't come from SDUI yet")
        assert home.status == 200, f"POST /screens/home: {home!r}"
        assert seen.get("screens"), (
            "the server renders screens, but the web app never asked for one (nothing under /api/v2/screens/)")
        assert all(s["status"] == 200 for s in seen["screens"]), seen["screens"]
        if "scanned" in t.shared:
            assert seen["titles"], "no scanned title is on Home"

    @t.step(["WEB-001"], "the page logs no errors and the server answers it no 5xx")
    def _():
        t.need(seen, "the web check didn't run")
        assert not seen.get("failed"), seen["failed"]
        assert not seen.get("consoleErrors"), {"console": seen["consoleErrors"][:10], "404": seen.get("missing", [])[:10]}
