# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Who to tell when a step fails: the area that owns it. The report groups failures by these keys."""

OWNERS = {
    "core": "Server core (accounts, sessions, limits, screen time, module host, HTTP)",
    "library": "Library and playing (scan, items, HLS, transcoding)",
    "system": "System (settings, tasks, network, health)",
    "sdk": "Module SDK (packages, Host API, bridge)",
    "sdui": "SDUI (screens, menu, web renderer)",
    "client": "Apps (web app shell, Rust client)",
    "wittytv": "WittyTV",
    "discs": "Discs (WittyDVD, WittyBluray, WittyCD, WittyDisc)",
    "wittyplay": "WittyPlay",
    "small": "Small modules (Tuner, Couch, Rigs, FileBrowser, Stats, Visualizer)",
    "e2e": "This harness",
}
