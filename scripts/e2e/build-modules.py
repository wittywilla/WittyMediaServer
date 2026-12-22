#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Builds the modules the end-to-end run installs, from the commits scripts/e2e/modules.json pins, and signs each
package with a key made for this run only. (The server installs a package signed by any key; only a store's key is
ever trusted for updates, and this key is thrown away with the run.)

  python3 scripts/e2e/build-modules.py --out ../e2e-packages [--only wittydvd] [--local wittytv=../WittyTV]
  python3 scripts/e2e/build-modules.py --bump          # move every pin to its branch's head, and write them down

Writes <out>/<id>.wmod, the disc maker, and <out>/packages.json: what was built, what failed to build (with the end
of its log) and what is pending. A module that doesn't build doesn't stop the others: the run reports it.
"""
import argparse
import json
import os
import platform
import pathlib
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
EXE = ".exe" if os.name == "nt" else ""


def run(cmd, cwd=None, env=None, log=None):
    r = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    if log is not None:
        log.write(f"$ {' '.join(map(str, cmd))}\n{r.stdout}\n{r.stderr}\n")
        log.flush()
    if r.returncode != 0:
        raise RuntimeError(f"{' '.join(map(str, cmd[:4]))} … failed:\n{(r.stdout + r.stderr)[-3000:]}")
    return r.stdout


def fetch(repo, rev, into):
    """Exactly one commit of a repository, without its history."""
    if (into / ".git").exists():
        try:
            if run(["git", "-C", str(into), "rev-parse", "HEAD"]).strip() == rev:
                return
        except RuntimeError:
            pass
    shutil.rmtree(into, ignore_errors=True)
    into.mkdir(parents=True)
    run(["git", "init", "-q"], cwd=into)
    run(["git", "remote", "add", "origin", f"https://github.com/{repo}"], cwd=into)
    run(["git", "fetch", "-q", "--depth", "1", "origin", rev], cwd=into)
    run(["git", "checkout", "-q", "FETCH_HEAD"], cwd=into)


def toolchain(folder, env, log):
    """The compiler the module asks for, always named explicitly (RUSTUP_TOOLCHAIN): its rust-toolchain file's
    channel, else the rust-version its Cargo.toml declares, else stable. Never a toolchain file found further up, such
    as this repository's when the module is fetched inside it. Linux packages are static (musl): that target too."""
    if not shutil.which("rustup"):
        return
    chosen = None
    for name in ("rust-toolchain.toml", "rust-toolchain"):
        f = folder / name
        if f.exists():
            text = f.read_text()
            found = re.search(r'^\s*channel\s*=\s*"([^"]+)"', text, re.M)
            chosen = found.group(1) if found else text.strip().splitlines()[0].strip()
            break
    if not chosen and (folder / "Cargo.toml").exists():
        found = re.search(r'^rust-version\s*=\s*"([0-9.]+)"', (folder / "Cargo.toml").read_text(), re.M)
        chosen = found.group(1) if found else None
    env["RUSTUP_TOOLCHAIN"] = chosen or "stable"
    # One that is there is used as it is: other builds on this machine may be using it.
    have = subprocess.run(["rustup", "run", env["RUSTUP_TOOLCHAIN"], "rustc", "--version"], capture_output=True)
    if have.returncode != 0:
        run(["rustup", "toolchain", "install", "--profile", "minimal", env["RUSTUP_TOOLCHAIN"]], cwd=folder, env=env,
            log=log)
    if sys.platform.startswith("linux"):
        run(["rustup", "target", "add", f"{platform.machine()}-unknown-linux-musl"], cwd=folder, env=env, log=log)


def prepare(folder, env, log):
    """What a module makes before `witty pack` checks its files, as its own CI does: the web parts its
    package.json builds (web/dist/...), and what its build scripts write (views, contracts)."""
    package = folder / "package.json"
    if package.exists() and json.loads(package.read_text()).get("scripts", {}).get("build"):
        npm = shutil.which("npm")
        if not npm:
            raise RuntimeError("this module builds web parts with npm, and node isn't installed here")
        run([npm, "ci", "--no-audit", "--no-fund"], cwd=folder, env=env, log=log)
        run([npm, "run", "build"], cwd=folder, env=env, log=log)
    if (folder / "Cargo.toml").exists():
        run(["cargo", "check", "--locked", "--quiet"], cwd=folder, env=env, log=log)


def witty_cli(repo, rev, tools, log=None, cwd=None, env=None):
    """The SDK's witty CLI at one commit, built once and kept in tools/. For a module's own pin, it is built with
    that module's toolchain (cwd and env), never this repository's."""
    exe = tools / f"witty-{rev[:12]}" / "bin" / f"witty{EXE}"
    if not exe.exists():
        print(f"Building the witty CLI at {rev[:9]}…", flush=True)
        env = dict(env or os.environ)
        env.pop("CARGO_TARGET_DIR", None)
        run(["cargo", "install", "--quiet", "--locked", "--git", f"https://github.com/{repo}", "--rev", rev,
             "witty-cli", "--root", str(exe.parent.parent)], cwd=cwd or tools, env=env, log=log)
    return exe


def sdk_rev(folder):
    """The SDK commit a module pins, from its Cargo.lock: its own CLI packs it, as in the module's CI."""
    lock = folder / "Cargo.lock"
    if not lock.exists():
        return None
    found = re.search(r'source = "git\+https://github\.com/wittywilla/Witty(?:MediaSDK|Module)[^"#]*#([0-9a-f]{40})"',
                      lock.read_text())
    return found.group(1) if found else None


def bump(pins):
    """Every pin to its branch's head. The disc makers follow WittyDVD and WittyBluray."""
    for m in pins["modules"]:
        if not m.get("branch"):
            continue
        line = run(["git", "ls-remote", f"https://github.com/{m['repo']}", f"refs/heads/{m['branch']}"]).split()
        if line and line[0] != m["rev"]:
            print(f"{m['id']}: {m['rev'][:9]} -> {line[0][:9]}")
            m["rev"] = line[0]
    text = json.dumps(pins, indent=2)
    (HERE / "modules.json").write_text(text + "\n")
    c = pins["client"]
    line = run(["git", "ls-remote", f"https://github.com/{c['repo']}", f"refs/heads/{c['branch']}"]).split()
    if line and line[0] != c["rev"]:
        print(f"client: {c['rev'][:9]} -> {line[0][:9]}")
        c["rev"] = line[0]
    (HERE / "modules.json").write_text(json.dumps(pins, indent=2) + "\n")
    preview = json.loads((HERE / "preview.json").read_text())
    for b in preview["branches"]:
        line = run(["git", "ls-remote", "https://github.com/wittywilla/WittyMediaServer", f"refs/heads/{b['branch']}"])
        if line.split() and line.split()[0] != b["rev"]:
            print(f"preview {b['branch']}: {b['rev'][:9]} -> {line.split()[0][:9]}")
            b["rev"] = line.split()[0]
    (HERE / "preview.json").write_text(json.dumps(preview, indent=2) + "\n")
    cargo = HERE / "disc-maker" / "Cargo.toml"
    text = cargo.read_text()
    for mid, repo in (("wittydvd", "WittyDVD"), ("wittybluray", "WittyBluray")):
        rev = next(m for m in pins["modules"] if m["id"] == mid)["rev"]
        text = re.sub(rf'({repo}", rev = ")[0-9a-f]+', rf"\g<1>{rev}", text)
    cargo.write_text(text)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--out")
    p.add_argument("--src", help="where module sources are fetched (default <out>/src)")
    p.add_argument("--witty", help="a witty CLI to use instead of building one")
    p.add_argument("--only", action="append", help="build only these module ids")
    p.add_argument("--local", action="append", default=[], help="id=folder: build a module from a local checkout")
    p.add_argument("--no-disc-maker", action="store_true")
    p.add_argument("--bump", action="store_true", help="move every pin to its branch's head")
    a = p.parse_args()

    pins = json.loads((HERE / "modules.json").read_text())
    if a.bump:
        bump(pins)
        return 0
    if not a.out:
        p.error("--out is needed")
    out = pathlib.Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    src = pathlib.Path(a.src).resolve() if a.src else out / "src"
    local = dict(x.split("=", 1) for x in a.local)
    tools = out / ".tools"
    tools.mkdir(parents=True, exist_ok=True)
    sdk = pins["sdk"]
    witty = pathlib.Path(a.witty) if a.witty else witty_cli(sdk["repo"], sdk["rev"], tools)
    keys = {}

    def key_for(cli, rev):
        """A key made by this CLI, so it is in the form this SDK reads (newer SDKs refuse the old PEM form, WM6007).
        Every key is made for this run only."""
        if rev not in keys:
            keys[rev] = out / f"e2e-key-{rev[:12]}"
            if not keys[rev].exists():
                run([str(cli), "keygen", str(keys[rev])])
        return keys[rev]

    result = {"built": [], "failed": [], "pending": [], "witty": pins["sdk"]["rev"]}
    logs = out / "logs"
    logs.mkdir(exist_ok=True)
    for m in pins["modules"]:
        if a.only and m["id"] not in a.only:
            continue
        if m.get("pending") and m["id"] not in local:
            result["pending"].append({"id": m["id"], "owner": m["owner"], "why": m["pending"], "rows": m.get("rows")})
            print(f"{m['id']}: pending ({m['pending']})", flush=True)
            continue
        print(f"{m['id']}: building…", flush=True)
        with open(logs / f"{m['id']}.log", "w") as log:
            try:
                if m["id"] in local:
                    root = pathlib.Path(local[m["id"]]).resolve()
                    rev = "local-" + run(["git", "-C", str(root), "rev-parse", "--short=9", "HEAD"]).strip()
                else:
                    root, rev = src / m["id"], m["rev"]
                    fetch(m["repo"], rev, root)
                folder = root / m.get("dir", ".")
                env = dict(os.environ)
                env.setdefault("CARGO_TARGET_DIR", str(out / ".target" / m["id"]))
                for old in (folder / "dist").glob("*.wmod"):
                    old.unlink()
                toolchain(folder, env, log)
                prepare(folder, env, log)
                rev_sdk = sdk_rev(folder) or sdk["rev"]
                cli = witty if rev_sdk == sdk["rev"] else witty_cli(sdk["repo"], rev_sdk, tools, log, folder, env)
                # From the module's folder, so the CLI sees the module's own toolchain.
                key = key_for(cli, rev_sdk)
                said = run([str(cli), "-C", str(folder), "--json", "pack", "--key", str(key)], cwd=folder, env=env,
                           log=log)
                made = json.loads(said)["packages"]
                assert len(made) == 1, f"expected one package, got {made}"
                file = f"{m['id']}.wmod"
                shutil.copy(folder / made[0] if not os.path.isabs(made[0]) else made[0], out / file)
                version = json.loads((folder / "witty.json").read_text())["version"]
                result["built"].append({"id": m["id"], "repo": m["repo"], "rev": rev, "file": file,
                                        "version": version, "owner": m["owner"], "sdk": rev_sdk})
                print(f"{m['id']}: {version} packed", flush=True)
            except Exception as e:  # noqa: BLE001 - one module failing doesn't stop the others
                result["failed"].append({"id": m["id"], "repo": m["repo"], "rev": m.get("rev"), "owner": m["owner"],
                                         "why": str(e)[-3000:]})
                print(f"{m['id']}: FAILED to build (logs/{m['id']}.log)\n{str(e)[-2000:]}", flush=True)

    if not a.no_disc_maker:
        try:
            env = dict(os.environ)
            env.setdefault("CARGO_TARGET_DIR", str(out / ".target" / "disc-maker"))
            run(["cargo", "build", "--release", "--quiet"], cwd=HERE / "disc-maker", env=env)
            for key, name in (("discMaker", "e2e-disc-maker"), ("blurayMaker", "e2e-bluray-maker")):
                shutil.copy(pathlib.Path(env["CARGO_TARGET_DIR"]) / "release" / f"{name}{EXE}", out / f"{name}{EXE}")
                result[key] = f"{name}{EXE}"
        except Exception as e:  # noqa: BLE001
            print(f"disc maker: FAILED ({e})", flush=True)

    (out / "packages.json").write_text(json.dumps(result, indent=2))
    print(f"{len(result['built'])} built, {len(result['failed'])} failed, {len(result['pending'])} pending")
    return 0


if __name__ == "__main__":
    sys.exit(main())
