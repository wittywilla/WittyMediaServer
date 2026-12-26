#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Builds named by their date: how they are named in the source and in packages, and how a testing build becomes the
nightly (scripts/promote-nightly.py): python3 -m unittest discover -s scripts/rust -p 'test_*.py'

The order of packages is asked of dpkg, rpm and PowerShell themselves, each where it is installed."""

import contextlib
import importlib.util
import io
import json
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("promote_nightly", ROOT / "scripts/promote-nightly.py")
promote = importlib.util.module_from_spec(spec)
spec.loader.exec_module(promote)

# Oldest first, as a package manager has to see them.
IN_ORDER = [
    "0.8.0-alpha", "0.9.4-alpha", "0.9.5-alpha", "0.10.0-alpha", "0.10.0-alpha.2", "0.10.0-beta", "0.10.0",
    "2026.9.30-testing.12", "2026.12.9-testing.1", "2026.12.26-testing.1", "2026.12.26-nightly.1",
    "2026.12.26-testing.2", "2026.12.26-testing.9", "2026.12.26-nightly.9", "2026.12.26-testing.10",
    "2026.12.31-nightly.1", "2027.1.1-testing.1", "2027.1.1-nightly.1",
]


def run(*command: str, **more) -> subprocess.CompletedProcess:
    return subprocess.run(command, capture_output=True, text=True, check=False, **more)


def package_version(version: str) -> str:
    return run("sh", str(ROOT / "packaging/linux/package-version.sh"), version).stdout.strip()


class Names(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)
        for name in promote.VERSION_FILES:
            shutil.copy(ROOT / name, self.folder)

    def set(self, version: str) -> subprocess.CompletedProcess:
        return run("sh", str(ROOT / "scripts/set-version.sh"), version, str(self.folder))

    def test_a_name_is_written_for_every_crate_and_nothing_else_changes(self):
        was = {n: (self.folder / n).read_text() for n in promote.VERSION_FILES}
        old = re.search(r'\[workspace\.package\]\nversion = "([^"]+)"', was["Cargo.toml"])[1]
        crates = len([b for b in was["Cargo.lock"].split("[[package]]")[1:] if "\nsource = " not in b])
        self.assertEqual(self.set("2026.12.31-testing.1").returncode, 0)
        now = {n: (self.folder / n).read_text() for n in promote.VERSION_FILES}
        self.assertEqual(now["Cargo.toml"].count("2026.12.31-testing.1"), 1)
        self.assertEqual(now["Cargo.lock"].count("2026.12.31-testing.1"), crates)
        self.assertEqual({n: t.replace("2026.12.31-testing.1", old) for n, t in now.items()}, was)
        self.assertEqual(self.set(old).returncode, 0)
        self.assertEqual({n: (self.folder / n).read_text() for n in promote.VERSION_FILES}, was)

    def test_another_package_with_the_same_number_keeps_it(self):
        lock = self.folder / "Cargo.lock"
        old = re.search(r'\nversion = "([^"]+)"', (self.folder / "Cargo.toml").read_text())[1]
        other = f'\n[[package]]\nname = "zz"\nversion = "{old}"\nsource = "registry"\n'
        lock.write_text(lock.read_text() + other)
        self.set("2026.12.31-nightly.1")
        self.assertTrue(lock.read_text().endswith(other))

    def test_what_a_server_could_not_read_is_refused(self):
        was = (self.folder / "Cargo.toml").read_text()
        for bad in ["2026.12.31-testing", "2026.12.31-testing.0", "2026.12.31-testing.01", "2026.02.01-testing.1",
                    "2026.2.29-nightly.1", "2026.13.1-nightly.1", "2026.12.31-canary.1", "26.12.31-testing.1",
                    "2026.12.31-testing.1.2", "1.2", "1.2.3-", "1.2.3-rc.1", "x"]:
            self.assertEqual(self.set(bad).returncode, 2, bad)
        self.assertEqual((self.folder / "Cargo.toml").read_text(), was)


class PackageOrder(unittest.TestCase):
    def test_the_words(self):
        for version, package in [("0.10.0-alpha", "0.10.0~alpha"), ("0.10.0", "0.10.0"),
                                 ("2026.12.31-testing.1", "2026.12.31.1~testing"),
                                 ("2026.12.31-nightly.12", "2026.12.31.12+nightly")]:
            self.assertEqual(package_version(version), package)

    @unittest.skipUnless(shutil.which("dpkg"), "no dpkg here")
    def test_deb(self):
        for older, newer in zip(IN_ORDER, IN_ORDER[1:]):
            compared = run("dpkg", "--compare-versions", package_version(older), "lt", package_version(newer))
            self.assertEqual(compared.returncode, 0, f"{older} < {newer}: {compared.stderr}")

    @unittest.skipUnless(shutil.which("rpm"), "no rpm here")
    def test_rpm(self):
        for older, newer in zip(IN_ORDER, IN_ORDER[1:]):
            asked = f'%{{lua:print(rpm.vercmp("{package_version(older)}", "{package_version(newer)}"))}}'
            self.assertEqual(run("rpm", "--eval", asked).stdout.strip(), "-1", f"{older} < {newer}")

    @unittest.skipUnless(shutil.which("pwsh"), "no PowerShell here")
    def test_msi(self):
        script = ROOT / "packaging/windows/msi-version.ps1"

        def ask(version: str) -> str:
            code = f"$v = & '{script}' -Version '{version}'; \"$($v.Version) $($v.KindEnd)\""
            return run("pwsh", "-NoProfile", "-Command", code).stdout.strip()

        self.assertEqual(ask("2026.12.31-testing.1"), "26.12.31001 120.0.0")
        self.assertEqual(ask("2026.12.31-nightly.1"), "126.12.31001 255.255.65535")
        self.assertEqual(ask("0.9.5-alpha"), "0.9.5 20.0.0")
        for bad in ["2026.12.31-testing.1000", "2026.12.31-testing.0", "2026.13.1-testing.1", "2100.1.1-nightly.1",
                    "20.0.0"]:
            self.assertEqual(ask(bad), "", bad)
        last = {}
        for version in [*IN_ORDER, "2099.12.31-testing.999", "2099.12.31-nightly.999"]:
            numbers, end = (tuple(map(int, part.split("."))) for part in ask(version).split())
            self.assertTrue(numbers[0] <= 255 and numbers[1] <= 255 and numbers[2] <= 65535, version)
            self.assertLess(numbers, end, version)
            kind = version.split("-")[1].split(".")[0] if version[:2] == "20" else "numbered"
            # Windows Installer has no words for alpha and beta: 0.10.0-alpha and 0.10.0 are one number to it.
            (self.assertLessEqual if kind == "numbered" else self.assertLess)(last.get(kind, (-1,)), numbers, version)
            last[kind] = numbers


def go_reads(tag: str) -> bool:
    """Whether the published Go servers (0.8 and 0.9) take a tag for a version: parseVersion of wittymodule 0.5 and 0.6."""
    text = re.sub(r"^v", "", re.sub(r"^v", "", tag).strip())
    core, dash, pre = text.split("+")[0].partition("-")
    return bool(re.fullmatch(r"[0-9A-Za-z.+-]*", text) and re.fullmatch(r"\d+\.\d+\.\d+", core)
                and (not dash or all(pre.split("."))))


class Tags(unittest.TestCase):
    def test_a_dated_build_is_tagged_so_that_the_go_servers_skip_it(self):
        self.assertTrue(go_reads("v0.10.0-alpha") and go_reads("v2026.12.31-testing.1"))
        for tag in ["build-2026.12.31-testing.1", "build-2026.12.31-nightly.12", "withdrawals"]:
            self.assertFalse(go_reads(tag), tag)
        self.assertEqual(promote.of_tag("build-2026.12.31-testing.1"), "2026.12.31-testing.1")
        for tag in ["v2026.12.31-testing.1", "2026.12.31-testing.1", "build-0.10.0-alpha", "build-", "withdrawals"]:
            self.assertIsNone(promote.of_tag(tag), tag)

    def test_the_workflows_make_and_take_that_tag(self):
        def workflow(name: str) -> str:
            return (ROOT / ".github/workflows" / name).read_text()

        self.assertIn("tag=build-$VERSION", workflow("tag.yml"))
        for name in ["release.yml", "go-left.yml"]:
            self.assertIn('tags: ["v*", "build-*"]', workflow(name))
        text = workflow("release.yml")
        gate = text.split("- name: The tag is one the servers read as they should\n        run: |\n")[1].split("      - name:")[0]
        for tag, good in [("v0.10.0-alpha", True), ("v0.10.0", True), ("v0.10.0-beta.2", True),
                          ("build-2026.12.31-testing.1", True), ("build-2026.12.31-nightly.12", True),
                          ("v2026.12.31-testing.1", False), ("v2026.12.31", False), ("build-0.10.0-alpha", False),
                          ("build-2026.12.31", False)]:
            env = {"PATH": "/usr/bin:/bin", "GITHUB_REF_TYPE": "tag", "GITHUB_REF_NAME": tag}
            self.assertEqual(run("bash", "-e", "-c", gate, env=env).returncode == 0, good, tag)
        # Whoever takes the v off a tag takes build- off too.
        for name in ["release.yml", "build.yml"]:
            lines = workflow(name).splitlines()
            for line, after in zip(lines, [*lines[1:], ""]):
                if "REF_NAME#v}" in line:
                    self.assertIn("VERSION#build-", line + after)
                self.assertNotIn("'^v'", line)


class Promote(unittest.TestCase):
    """In a small repository of its own, with an origin beside it."""

    TESTING = "2026.12.31-testing.2"
    NIGHTLY = "2026.12.31-nightly.2"

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.origin, self.repo = pathlib.Path(folder.name, "origin"), pathlib.Path(folder.name, "repo")
        self.results = pathlib.Path(folder.name, "results.json")
        self.assertEqual(run("git", "init", "-q", "--bare", str(self.origin)).returncode, 0)
        self.assertEqual(run("git", "init", "-q", str(self.repo)).returncode, 0)
        self.git("remote", "add", "origin", str(self.origin))
        (self.repo / "scripts").mkdir()
        for name in [*promote.VERSION_FILES, "scripts/set-version.sh"]:
            shutil.copy(ROOT / name, self.repo / name)
        self.first = self.commit("first")
        self.commit("second")
        self.tag(self.TESTING)
        self.sha = self.git("rev-parse", "HEAD")
        self.publish()

    def git(self, *args: str) -> str:
        who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c",
               "tag.gpgsign=false", "-c", "core.hooksPath=/dev/null"]
        done = run("git", "-C", str(self.repo), *who, *args)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.strip()

    def commit(self, words: str) -> str:
        (self.repo / "work.txt").write_text(words)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", words)
        return self.git("rev-parse", "HEAD")

    def tag(self, version: str, at: str = "HEAD"):
        self.git("tag", "-a", f"build-{version}", "-m", version, at)

    def publish(self):
        self.git("push", "-q", "origin", "HEAD:refs/heads/testing", "--tags")
        self.git("fetch", "-q", "origin")

    def good(self) -> dict:
        return {"version": self.TESTING, "platforms": {
            p: {"commit": self.sha, "result": "passed", "ran": ["installed, started, updated, removed"]}
            for p in promote.PLATFORMS}}

    def main(self, *args: str, results=None, testing=None) -> tuple[int, str]:
        self.results.write_text(results if isinstance(results, str) else json.dumps(results or self.good()))
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            code = promote.main([testing or self.TESTING, "--results", str(self.results), *args], self.repo)
        return code, said.getvalue()

    def refused(self, *why: str, **more):
        started = []
        real = subprocess.run

        def watched(command, **options):
            if command[0] == "gh":
                started.append(command)
                return subprocess.CompletedProcess(command, 0)
            return real(command, **options)

        with mock.patch.object(promote.subprocess, "run", watched):
            code, said = self.main("--go", self.NIGHTLY, **more)
        self.assertEqual((code, started), (1, []), said)
        for words in why:
            self.assertIn(words, said)
        self.assertIn("The last good nightly stays.", said)

    def test_left_alone_it_only_says_what_it_would_do(self):
        tags = self.git("tag")
        with mock.patch.object(promote, "check_fresh", side_effect=AssertionError("it asked GitHub")):
            code, said = self.main()
        self.assertEqual(code, 0, said)
        self.assertIn("nothing was changed", said)
        self.assertIn(f"{self.NIGHTLY}, of the same commit, {self.sha}", said)
        self.assertEqual((self.git("tag"), self.git("status", "--porcelain")), (tags, ""))

    def test_the_owners_go_starts_the_release_of_that_commit(self):
        real, started = subprocess.run, []

        def watched(command, **options):
            if command[0] != "gh":
                return real(command, **options)
            started.append(command)
            return subprocess.CompletedProcess(command, 0)

        with mock.patch.object(promote.subprocess, "run", watched):
            code, said = self.main("--go", self.NIGHTLY)
            self.assertEqual(code, 0, said)
            self.assertEqual(started, [promote.release_command(self.NIGHTLY, self.sha)])
            self.assertEqual(self.main("--go", "2026.12.31-nightly.1")[0], 1, "another name than the one shown")
            self.assertEqual(self.main("--go", "")[0], 1)
        self.assertEqual(len(started), 1)

    def test_a_red_one_a_missing_one_and_one_of_another_commit(self):
        red, missing, other, silent = (self.good() for _ in range(4))
        red["platforms"]["linux-amd64-rpm"]["result"] = "failed"
        self.refused("Linux x64, .rpm: red", results=red)
        del missing["platforms"]["docker-amd64"]
        self.refused("Docker x64: missing", results=missing)
        other["platforms"]["macos-arm64"]["commit"] = self.first
        self.refused("macOS with an Apple chip (.pkg): run on another commit", results=other)
        other["platforms"]["macos-arm64"]["commit"] = self.sha[:12]
        self.refused("run on another commit", results=other)
        silent["platforms"]["windows-amd64"]["ran"] = [" "]
        self.refused("Windows x64 (.msi): it doesn't say what was run", results=silent)

    def test_results_that_are_not_what_they_seem(self):
        odd = self.good()
        odd["platforms"]["linux-arm64"] = odd["platforms"]["docker-amd64"]
        self.refused("linux-arm64: not a platform that is offered", results=odd)
        twice = json.dumps(self.good()).replace('"docker-amd64":', '"windows-amd64":')
        self.refused("'windows-amd64' is in it twice", results=twice)
        self.refused("are of 2026.12.31-testing.1", results={**self.good(), "version": "2026.12.31-testing.1"})
        for text in ["", "[]", '{"platforms": []}']:
            self.refused("the results file", results=text or " ")
        fresh = io.StringIO()
        with contextlib.redirect_stdout(fresh):
            self.assertEqual(promote.main([self.TESTING, "--new-results"], self.repo), 0)
        self.refused("red, the result is 'not run'", results=fresh.getvalue())

    def test_only_a_testing_build_that_is_there(self):
        self.refused("isn't a testing build's name", testing=self.NIGHTLY)
        self.refused("isn't a testing build's name", testing="0.10.0-alpha")
        self.refused("there is no testing build 2026.12.31-testing.3", testing="2026.12.31-testing.3")

    def test_a_commit_that_is_not_on_testing(self):
        self.git("checkout", "-q", "--detach", self.first)
        self.sha = self.commit("somewhere else")
        self.git("tag", "-d", f"build-{self.TESTING}")
        self.tag(self.TESTING)
        self.refused(f"commit {self.sha} isn't on testing")

    def test_a_build_that_would_differ_in_more_than_its_name(self):
        def again(script: str):
            (self.repo / "scripts/set-version.sh").write_text(script)
            self.git("tag", "-d", f"build-{self.TESTING}")
            self.sha = self.commit(script)
            self.tag(self.TESTING)
            self.git("push", "-q", "origin", "HEAD:refs/heads/testing")
            self.git("fetch", "-q", "origin")

        proper = (ROOT / "scripts/set-version.sh").read_text()
        again(proper + '\ncase "$VERSION" in *nightly*) echo "# faster" >> Cargo.toml ;; esac\n')
        self.refused("Cargo.toml would differ in more than the version")
        again(proper + '\necho more > extra.txt\n')
        self.refused("changes more than its version: ", "extra.txt")

    def test_a_nightly_never_goes_back(self):
        self.tag(self.NIGHTLY)
        self.refused(f"{self.NIGHTLY} is already there")
        self.git("tag", "-d", f"build-{self.NIGHTLY}")
        self.tag("2027.1.1-nightly.1")
        self.refused("the last nightly, 2027.1.1-nightly.1, is later")
        self.git("tag", "-d", "build-2027.1.1-nightly.1")
        self.commit("later work")
        self.tag("2026.12.31-nightly.1")
        self.refused("has work that isn't in this commit")
        self.git("tag", "-d", "build-2026.12.31-nightly.1")
        self.tag("2026.12.30-nightly.10", self.first)
        self.assertEqual(self.main()[0], 0)

    def test_builds_that_are_only_on_github_are_fetched_first(self):
        self.tag("2027.1.1-nightly.1")
        self.publish()
        self.git("tag", "-d", "build-2027.1.1-nightly.1")
        self.refused("build-2027.1.1-nightly.1", "git fetch origin --tags")


if __name__ == "__main__":
    unittest.main()
