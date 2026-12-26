#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Turns a testing build into the nightly of the same commit, once it is known not to break the server on any platform
offered.

    git fetch origin --tags
    python3 scripts/promote-nightly.py --new-results 2026.12.31-testing.1 > results.json
    python3 scripts/promote-nightly.py 2026.12.31-testing.1 --results results.json
    python3 scripts/promote-nightly.py 2026.12.31-testing.1 --results results.json --go 2026.12.31-nightly.1

The second only says what it would do. Only --go, with the nightly's name typed out, does anything: it starts the
Release workflow (.github/workflows/tag.yml), which tags the commit, and the build that follows waits for the owner's
approval before it signs and publishes. The nightly keeps the testing build's date and number, so a server can tell
which of two builds has the later code (crates/wms-update/src/release.rs).

The results file has an entry for each platform offered: the commit whose packages were run there, the result, and what
was run. When one is red, missing or of another commit, or anything besides the channel and the version would differ
from the testing build, this says why and stops, and the last good nightly stays what it is.
"""
from __future__ import annotations

import argparse
import io
import json
import pathlib
import re
import subprocess
import sys
import tarfile
import tempfile

# What is offered, so what has to have been run. A platform joins when somebody has run the server there.
PLATFORMS = {
    "windows-amd64": "Windows x64 (.msi)",
    "macos-arm64": "macOS with an Apple chip (.pkg)",
    "linux-amd64-deb": "Linux x64, .deb",
    "linux-amd64-rpm": "Linux x64, .rpm",
    "linux-amd64-archive": "Linux x64, .tar.gz",
    "docker-amd64": "Docker x64",
}
PASSED = "passed"
BRANCH = "origin/testing"
REPO = "wittywilla/WittyMediaServer"
DATED = re.compile(r"([1-9]\d{3})\.([1-9]\d?)\.([1-9]\d?)-(testing|nightly)\.([1-9]\d*)")
# The two files that say the version (scripts/set-version.sh).
VERSION_FILES = ("Cargo.toml", "Cargo.lock")


class Refused(Exception):
    """Why there is no nightly. One reason a line."""


def git(repo: pathlib.Path, *args: str) -> str | None:
    """What git says, or None when it fails."""
    run = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True, check=False)
    return run.stdout.strip() if run.returncode == 0 else None


def of_tag(tag: str) -> str | None:
    """The dated version a tag is of: build-2026.12.31-testing.1. A date after v is no build of ours, as the last Go
    servers would take it for their newest release (docs/PUBLISHING.md, "Version tags")."""
    version = tag[len("build-"):]
    return version if tag.startswith("build-") and DATED.fullmatch(version) else None


def made(version: str) -> tuple[int, int, int, int]:
    """A build's date and number, which say how late its code is."""
    year, month, day, _, number = DATED.fullmatch(version).groups()
    return int(year), int(month), int(day), int(number)


def nightly_of(testing: str) -> str:
    match = DATED.fullmatch(testing)
    if not match or match[4] != "testing":
        raise Refused(f"{testing} isn't a testing build's name, such as 2026.12.31-testing.1")
    return testing.replace("-testing.", "-nightly.")


def commit_of(repo: pathlib.Path, testing: str) -> str:
    commit = git(repo, "rev-parse", "--verify", "--quiet", f"refs/tags/build-{testing}^{{commit}}")
    if not commit:
        raise Refused(f"there is no testing build {testing}: no tag build-{testing} here (git fetch origin --tags)")
    return commit


def one_of_each(pairs: list[tuple[str, object]]) -> dict:
    """JSON keeps the last of two entries with one name, which could hide a red one."""
    found: dict = {}
    for key, value in pairs:
        if key in found:
            raise ValueError(f"{key!r} is in it twice")
        found[key] = value
    return found


def check_results(text: str, testing: str, commit: str) -> list[str]:
    """Everything wrong with a results file; nothing when every platform passed."""
    try:
        results = json.loads(text, object_pairs_hook=one_of_each)
    except ValueError as why:
        return [f"the results file can't be read: {why}"]
    if not isinstance(results, dict) or not isinstance(results.get("platforms"), dict):
        return ["the results file has no platforms in it"]
    wrong = []
    if results.get("version") != testing:
        wrong.append(f"the results are of {results.get('version')}, not of {testing}")
    entries = results["platforms"]
    for name in entries:
        if name not in PLATFORMS:
            wrong.append(f"{name}: not a platform that is offered ({', '.join(PLATFORMS)})")
    for name, label in PLATFORMS.items():
        entry = entries.get(name)
        if not isinstance(entry, dict):
            wrong.append(f"{label}: missing, there is no result for {name}")
            continue
        if entry.get("commit") != commit:
            wrong.append(f"{label}: run on another commit, {entry.get('commit')}")
        if entry.get("result") != PASSED:
            wrong.append(f"{label}: red, the result is {entry.get('result')!r} and not {PASSED!r}")
        ran = entry.get("ran")
        if not isinstance(ran, list) or not ran or not all(isinstance(r, str) and r.strip() for r in ran):
            wrong.append(f"{label}: it doesn't say what was run")
    return wrong


def named(repo: pathlib.Path, commit: str, version: str) -> dict[str, str]:
    """The files the build writes its version into, as they are in a build of `commit` with that name. Written by the
    commit's own scripts/set-version.sh, as the build does it. Every other file is the commit's."""
    archive = subprocess.run(["git", "-C", str(repo), "archive", commit, "scripts", *VERSION_FILES],
                             capture_output=True, check=False)
    if archive.returncode != 0:
        raise Refused("the commit doesn't have the files a dated build is named with")
    with tempfile.TemporaryDirectory() as folder:
        with tarfile.open(fileobj=io.BytesIO(archive.stdout)) as files:
            files.extractall(folder)
        before = read_all(folder)
        script = pathlib.Path(folder, "scripts/set-version.sh")
        if not script.is_file():
            raise Refused("the commit has no scripts/set-version.sh, so it can't be built under another name")
        run = subprocess.run(["sh", str(script), version, folder], capture_output=True, text=True, check=False)
        if run.returncode != 0:
            raise Refused(f"the commit can't be named {version}: {run.stderr.strip()}")
        after = read_all(folder)
    changed = sorted(p for p in before.keys() | after.keys() if before.get(p) != after.get(p))
    if any(p not in VERSION_FILES for p in changed):
        raise Refused(f"naming the build {version} changes more than its version: {', '.join(changed)}")
    return {p: after[p].decode() for p in VERSION_FILES}


def read_all(folder: str) -> dict[str, bytes]:
    root = pathlib.Path(folder)
    return {p.relative_to(root).as_posix(): p.read_bytes() for p in root.rglob("*") if p.is_file()}


def check_same(repo: pathlib.Path, commit: str, testing: str, nightly: str) -> list[str]:
    """The two builds are of one commit, so only what is written into it while it builds can differ."""
    a, b = named(repo, commit, testing), named(repo, commit, nightly)
    return [f"{path} would differ in more than the version" for path in VERSION_FILES
            if testing not in a[path] or a[path].replace(testing, nightly) != b[path]]


def check_order(repo: pathlib.Path, commit: str, nightly: str) -> list[str]:
    """A nightly server is only ever given later code: an older server can't open its database."""
    tags = (git(repo, "tag", "--list", "build-*-nightly.*") or "").split()
    before = sorted((v for t in tags if (v := of_tag(t))), key=made)
    if nightly in before:
        return [f"{nightly} is already there, and a published build is never made again"]
    if not before:
        return []
    last = before[-1]
    if made(last) > made(nightly):
        return [f"the last nightly, {last}, is later than {nightly}"]
    if git(repo, "merge-base", "--is-ancestor", f"refs/tags/build-{last}^{{commit}}", commit) is None:
        return [f"the last nightly, {last}, has work that isn't in this commit"]
    return []


def plan(repo: pathlib.Path, testing: str, results: str) -> tuple[str, str]:
    """The nightly's name and its commit, or Refused with every reason."""
    nightly = nightly_of(testing)
    commit = commit_of(repo, testing)
    wrong = []
    if git(repo, "rev-parse", "--verify", "--quiet", BRANCH) is None:
        wrong.append(f"there is no {BRANCH} here to look for the commit on (git fetch origin)")
    elif git(repo, "merge-base", "--is-ancestor", commit, BRANCH) is None:
        wrong.append(f"commit {commit} isn't on testing")
    wrong += check_results(results, testing, commit)
    try:
        wrong += check_same(repo, commit, testing, nightly)
    except Refused as why:
        wrong.append(str(why))
    wrong += check_order(repo, commit, nightly)
    if wrong:
        raise Refused("\n".join(wrong))
    return nightly, commit


def check_fresh(repo: pathlib.Path) -> None:
    """Before anything is started: the tags looked at here are the ones GitHub has."""
    theirs = git(repo, "ls-remote", "--tags", "origin")
    if theirs is None:
        raise Refused("origin can't be asked which builds there are")
    # A tag with a message is listed twice, and the ^{} line has the commit.
    there: dict[str, str] = {}
    for line in theirs.splitlines():
        sha, _, ref = line.partition("\t")
        name = ref[len("refs/tags/"):]
        if name.endswith("^{}") or name not in there:
            there[name.replace("^{}", "")] = sha
    dated = {name: sha for name, sha in there.items() if of_tag(name)}
    here = {name: git(repo, "rev-parse", f"refs/tags/{name}^{{commit}}")
            for name in (git(repo, "tag", "--list") or "").split() if of_tag(name)}
    if dated != here:
        odd = sorted(n for n in dated.keys() | here.keys() if dated.get(n) != here.get(n))
        raise Refused(f"the builds here aren't the ones on GitHub ({', '.join(odd)}): git fetch origin --tags")


def release_command(nightly: str, commit: str) -> list[str]:
    return ["gh", "workflow", "run", "tag.yml", "--repo", REPO, "--ref", "testing", "-f", f"version={nightly}",
            "-f", "branch=testing", "-f", f"commit={commit}"]


def main(args: list[str] | None = None, repo: pathlib.Path = pathlib.Path(__file__).resolve().parents[1]) -> int:
    parser = argparse.ArgumentParser(description="Turns a testing build into the nightly of the same commit.")
    parser.add_argument("testing", help="the testing build, such as 2026.12.31-testing.1")
    parser.add_argument("--results", metavar="FILE", help="what was run on each platform")
    parser.add_argument("--new-results", action="store_true", help="print a results file to fill in")
    parser.add_argument("--go", metavar="NIGHTLY", help="start the release of this nightly; without it nothing is done")
    given = parser.parse_args(args)
    try:
        if given.new_results:
            nightly_of(given.testing)
            commit = commit_of(repo, given.testing)
            entry = {"commit": commit, "result": "not run", "ran": []}
            print(json.dumps({"version": given.testing, "platforms": {p: entry for p in PLATFORMS}}, indent=2))
            return 0
        if not given.results:
            parser.error("--results is needed")
        try:
            results = pathlib.Path(given.results).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as why:
            raise Refused(f"the results file can't be read: {why}") from why
        nightly, commit = plan(repo, given.testing, results)
        if given.go is not None and given.go != nightly:
            raise Refused(f"the nightly of {given.testing} is {nightly}, and --go says {given.go!r}")
        if given.go:
            check_fresh(repo)
    except Refused as why:
        print(f"No nightly from {given.testing}:")
        for line in str(why).splitlines():
            print(f"  - {line}")
        print("Nothing was changed. The last good nightly stays.")
        return 1
    print(f"{given.testing} passed on every platform: {', '.join(PLATFORMS.values())}.")
    print(f"Its nightly is {nightly}, of the same commit, {commit}. Only the channel and the version differ.")
    command = release_command(nightly, commit)
    if not given.go:
        print("This was a try: nothing was changed. With the owner's go,")
        print(f"  --go {nightly}")
        print(f"runs: {' '.join(command)}")
        return 0
    if subprocess.run(command, check=False).returncode != 0:
        print("The Release workflow didn't start. The last good nightly stays.")
        return 1
    print("The Release workflow was started. It tags the commit, and the build waits for the owner before it is signed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
