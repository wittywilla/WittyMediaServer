#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The pairing lab's phone: the apps' own connection program (wittymediaserver-connect), driven the way an app
drives it when someone pairs from away, with every step written down with its time. It never retries a step: the lab
asks whether pairing works on the first try.

  link      reads the invite, starts the connection, shows the invite at once, waits for a path (45 s), checks the
            server's identity and signs in with the code the server's answer held
  code      shows a code, waits for someone to type it into the server, then connects and signs in the same way
  webcode   at home: a code made in the server's settings, typed in, answered through the web port

Then, as on the app's next launch, the connection is closed and opened again from what was kept (25 s), and the
server is asked again.

What the phone carries before pairing (--state): fresh, nothing; upgrade, an older app's key, local port and
addresses this server no longer has; previous, a pairing with another server whose connection is still open.

Each step is one JSON line in --steps: {"t":ms,"side":"phone","step":"…","ok":…,"detail":…}. Exit 0: paired.
"""
import argparse
import base64
import json
import os
import queue
import re
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

JOIN_WAIT = 45
AWAY_WAIT = 25
CODE_WAIT = 180
CONNECTED = ("local", "direct", "relayed")
A = None


class Failed(Exception):
    """Pairing didn't work, and why."""


def now():
    return time.time() * 1000


def step(name, ok, detail=None):
    line = {"t": int(now() - A.t0), "at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "side": "phone",
            "step": name, "ok": bool(ok), "detail": detail}
    with open(A.steps, "a", encoding="utf-8") as f:
        f.write(json.dumps(line) + "\n")


def since(t):
    return int(now() - t)


def hidden(answer):
    return {k: ("…" if k in ("code", "secret", "key") and v else v) for k, v in answer.items()}


def write(path, text):
    with open(path + ".tmp", "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(path + ".tmp", path)


# ---------------------------------------------------------------- what the phone keeps
def kept_path():
    return os.path.join(A.statedir, "phone.json")


def load():
    try:
        with open(kept_path(), encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def save(kept):
    write(kept_path(), json.dumps(kept, indent=2))
    os.chmod(kept_path(), 0o600)


def usable(addrs):
    """The addresses worth keeping: each once, none of this phone's own, at most twelve."""
    out = []
    for a in addrs:
        a = a.strip()
        if re.match(r"/(ip4|ip6|dns|dns4|dns6)/", a) and not a.startswith(("/ip4/127.", "/ip6/::1/")) and a not in out:
            out.append(a)
    return out[:12]


# ---------------------------------------------------------------- the connection program
class Helper:
    """One run of the program: a line of JSON in, lines of JSON out."""

    def __init__(self, mode, hello):
        self.events = queue.Queue()
        self.log = open(os.path.join(A.statedir, "connect.log"), "ab")
        self.run = subprocess.Popen([A.connect] + ([mode] if mode else []), stdin=subprocess.PIPE,
                                    stdout=subprocess.PIPE, stderr=self.log)
        threading.Thread(target=self._read, daemon=True).start()
        self.send(hello)

    def _read(self):
        for line in self.run.stdout:
            try:
                self.events.put(json.loads(line))
            except ValueError:
                pass
        self.events.put({"type": "ended"})

    def send(self, message):
        try:
            self.run.stdin.write(json.dumps(message).encode() + b"\n")
            self.run.stdin.flush()
        except OSError:
            pass  # it has ended, which the next event says

    def next(self, seconds):
        try:
            return self.events.get(timeout=max(0.01, seconds))
        except queue.Empty:
            return None

    def close(self):
        try:
            self.run.stdin.close()
            self.run.wait(5)
        except (OSError, subprocess.TimeoutExpired):
            self.run.kill()
            self.run.wait()
        self.log.close()


class Connection:
    """The app's connection to one server."""

    def __init__(self, key, server, addrs, port, name):
        self.path, self.error, self.addrs, self.answer = "", "", [], None
        t = now()
        self.helper = Helper("", {"key": key, "server": server, "addrs": addrs, "port": port})
        ready = self._until(lambda e: e["type"] == "ready", 15)
        step(name, ready is not None, {"ms": since(t), "askedPort": port, "port": (ready or {}).get("port"),
                                       "error": self.error})
        if ready is None:
            self.close()
            raise Failed("the connection from away couldn't start: " + (self.error or "no answer"))
        self.port, self.secret = ready["port"], ready["secret"]

    def _until(self, wanted, seconds):
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            event = self.helper.next(left)
            if event is None:
                return None
            kind = event["type"]
            if kind == "state":
                self.path, self.error = event["path"], event.get("error", "")
                step("state", True, event)
            elif kind == "addrs":
                self.addrs = event["addrs"]
            elif kind == "enrol":
                self.answer = event
            elif kind == "error":
                self.error = event["message"]
            if wanted(event):
                return event
            if kind == "ended":
                return None
        return None

    def wait_connected(self, seconds):
        t = now()
        ok = self.path in CONNECTED or self._until(lambda _: self.path in CONNECTED, seconds) is not None
        step("connected", ok, {"ms": since(t), "path": self.path, "error": self.error})
        return ok

    def enrol(self, secret, name):
        t = now()
        self.helper.send({"type": "enrol", "secret": secret, "name": name, "platform": "android"})
        self._until(lambda e: e["type"] == "enrol", 90)
        answer = self.answer or {"ok": False, "error": "no answer"}
        step("enrol", answer["ok"], {"ms": since(t), "answer": hidden(answer)})
        if not answer["ok"]:
            raise Failed("the server didn't take the invite: %s %s" % (answer.get("reason", ""), answer.get("error", "")))
        return answer

    def known(self):
        self.helper.send({"type": "addrs"})
        self._until(lambda e: e["type"] == "addrs", 5)
        return self.addrs

    def call(self, method, path, body=None, token=""):
        return call("http://127.0.0.1:%d" % self.port, method, path, body, token, self.secret)

    def close(self):
        self.helper.close()


# ---------------------------------------------------------------- the server's API
def call(base, method, path, body=None, token="", secret=""):
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = "Bearer " + token
    if secret:
        headers["X-Witty-Connect"] = secret
    request = urllib.request.Request(base + "/api/v2" + path, method=method, headers=headers,
                                     data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(request, timeout=30) as r:
            return r.status, r.read(1 << 20)
    except urllib.error.HTTPError as e:
        return e.code, e.read(1 << 20)
    except OSError as e:
        return 0, str(e).encode()


def asked(name, ask, method, path, body=None, token=""):
    """One request, which must be answered well."""
    t = now()
    status, raw = ask(method, path, body, token)
    ok = 200 <= status < 300
    detail = {"ms": since(t), "status": status}
    if not ok:
        detail["body"] = raw[:300].decode("utf-8", "replace")
    step(name, ok, detail)
    if not ok:
        raise Failed("%s: HTTP %d %s" % (name, status, detail["body"]))
    return json.loads(raw) if raw else {}


def check_identity(ask, name, server=""):
    said = asked(name, ask, "POST", "/identity", {"nonce": base64.b64encode(os.urandom(24)).decode()})
    if not said.get("publicKey") or not said.get("signature"):
        raise Failed(name + ": the server didn't prove who it is")


def sign_in(ask, code):
    return asked("pair-redeem", ask, "POST", "/pairings/redeem",
                 {"code": code, "device": A.name, "platform": "android"})["token"]


def use(ask, name, token):
    asked(name, ask, "GET", "/me", token=token)
    asked(name + "-libraries", ask, "GET", "/libraries", token=token)


# ---------------------------------------------------------------- pairing
def at_home():
    def ask(method, path, body=None, token=""):
        return call(A.home.rstrip("/"), method, path, body, token)
    check_identity(ask, "identity")
    use(ask, "use-after-pairing", sign_in(ask, A.code))


def read_invite(link):
    url = urllib.parse.urlparse(link)
    query = urllib.parse.parse_qs(url.query)
    server, secret = url.path.strip("/"), (query.get("s") or [""])[0]
    ok = url.scheme == "wittymedia" and url.netloc == "p2p" and bool(server and secret)
    step("parse-invite", ok, {"serverId": server, "addrs": query.get("a", [])})
    if not ok:
        raise Failed("the link isn't an invite")
    return server, secret, usable(query.get("a", []))


def by_code(key):
    """Shows a code and waits for a server to take it. Answers the server, where it is and the sign-in code."""
    helper = Helper("join", {"key": key, "name": A.name, "platform": "android"})
    try:
        t, end = now(), time.monotonic() + CODE_WAIT
        while (left := end - time.monotonic()) > 0:
            event = helper.next(left) or {"type": "error", "message": "no server took the code in time"}
            if event["type"] == "code":
                step("join-code-shown", True, {"ms": since(t)})
                write(A.codefile, event["code"])
                t = now()
            elif event["type"] == "joined":
                step("join-answer", event["ok"], {"ms": since(t), "answer": hidden(event)})
                if not event["ok"]:
                    raise Failed("the server refused the code: %s %s" % (event["reason"], event["error"]))
                return event["serverId"], usable(event["addrs"]), event["code"]
            else:
                step("join-answer", False, {"ms": since(t), "error": event.get("message", "it ended")})
                raise Failed("nobody took the code: " + event.get("message", "the search ended"))
        raise Failed("nobody took the code in time")
    finally:
        helper.close()


def pair(link, state):
    kept = load()
    step("phone-state", True, {"state": state, "hasKey": bool(kept.get("key")), "port": kept.get("port", 0),
                               "servers": len(kept.get("servers", {})), "previous": kept.get("previous", "")})
    if state == "fresh":
        made = json.loads(subprocess.run([A.connect, "keygen"], check=True, capture_output=True).stdout)
        kept = {"key": made["key"], "port": 0, "servers": {}, "previous": ""}
        save(kept)  # kept from its first use, so a retry is the same device
        step("device-key", True, {"deviceId": made["deviceId"]})
    elif not kept.get("key"):
        raise Failed("lab error: nothing kept for " + state)
    old = connection = None
    try:
        if state == "previous" and kept["previous"]:
            before = kept["previous"]
            old = Connection(kept["key"], before, kept["servers"][before], kept["port"], "previous-server-open")
            old.wait_connected(5)
        if A.mode == "link":
            server, secret, addrs = read_invite(link)
            if state == "upgrade":
                addrs = usable(kept["servers"].get(server, []) + addrs)
        else:
            server, addrs, code = by_code(kept["key"])
        if old:
            old.close()
            old = None
            step("previous-server-shut", True)
        connection = Connection(kept["key"], server, addrs, kept["port"], "connector-start")
        if A.mode == "link":
            answer = connection.enrol(secret, A.name)
            code = answer["code"]
            addrs = usable(answer["addrs"] + addrs)
        if not connection.wait_connected(JOIN_WAIT):
            raise Failed("the server wasn't reached from away in %d s: %s" % (JOIN_WAIT, connection.error))
        check_identity(connection.call, "identity")
        token = sign_in(connection.call, code)
        use(connection.call, "use-after-pairing", token)
        kept["port"], kept["previous"] = connection.port, server
        # Two ways through a relay stay, whatever else was learnt: they are what works from anywhere.
        relayed = [a for a in addrs if "/p2p-circuit" in a][:2]
        kept["servers"][server] = usable(relayed + connection.known())
        save(kept)
        step("kept", True, {"addrs": len(kept["servers"][server]), "port": kept["port"]})
        connection.close()

        # The next launch.
        connection = Connection(kept["key"], server, kept["servers"][server], kept["port"], "reopen-start")
        if not connection.wait_connected(AWAY_WAIT):
            raise Failed("after pairing, the server wasn't reached again in %d s: %s" % (AWAY_WAIT, connection.error))
        check_identity(connection.call, "reopen-identity")
        use(connection.call, "reopen-use", token)
        if A.shutout:
            shut_out(connection, token)
    finally:
        for c in (old, connection):
            if c:
                c.close()


def shut_out(connection, token):
    """The lab takes this device off the server's list; from then on the server mustn't answer it."""
    write(A.shutout + ".ask", "1")
    end = time.monotonic() + 30
    while not os.path.exists(A.shutout):
        if time.monotonic() > end:
            raise Failed("lab error: the device wasn't taken off the list within 30 s")
        time.sleep(0.2)
    t = now()
    while now() - t < 60000:
        status, _ = connection.call("GET", "/me", None, token)
        if not 200 <= status < 300:
            step("shut-out", True, {"ms": since(t), "status": status})
            return
        time.sleep(1)
    step("shut-out", False, {"ms": since(t)})
    raise Failed("a device taken off the list was still answered after 60 s")


def again(first):
    """The person tries again at once: a new QR code, asked of the lab and scanned within 30 s."""
    step("first-try", False, str(first))
    write(A.retry + ".ask", "1")
    end = time.monotonic() + 30
    while time.monotonic() < end:
        if os.path.exists(A.retry):
            step("retry", True)
            with open(A.retry, encoding="utf-8") as f:
                pair(f.read().strip(), "retry")
            return
        time.sleep(0.2)
    raise Failed("lab error: no second QR code within 30 s (first try: %s)" % first)


def main():
    global A
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--connect", required=True, help="the wittymediaserver-connect program")
    p.add_argument("--mode", choices=["link", "code", "webcode"], default="link")
    p.add_argument("--link", default="", help="link: the invite")
    p.add_argument("--state", choices=["fresh", "upgrade", "previous"], default="fresh")
    p.add_argument("--steps", required=True, help="where the steps go")
    p.add_argument("--statedir", required=True, help="where the phone keeps its key, port and servers")
    p.add_argument("--codefile", default="", help="code: the shown code is written here, for the lab to type")
    p.add_argument("--home", default="", help="webcode: the server's web address at home")
    p.add_argument("--code", default="", help="webcode: the code to type")
    p.add_argument("--retry", default="", help="if the first try fails, ask for a new link (this file + .ask), once")
    p.add_argument("--shutout", default="", help="after pairing, ask to be taken off the list (this file + .ask)")
    p.add_argument("--name", default="Lab phone")
    p.add_argument("--t0", type=int, default=0, help="the case's start in Unix milliseconds, a clock both sides share")
    A = p.parse_args()
    A.t0 = A.t0 or int(now())
    try:
        if A.mode == "webcode":
            at_home()
        else:
            try:
                pair(A.link, A.state)
            except Failed as e:
                if not A.retry:
                    raise
                again(e)
    except Failed as e:
        step("result", False, str(e))
        print("FAILED:", e, file=sys.stderr)
        return 1
    step("result", True, "paired")
    return 0


if __name__ == "__main__":
    sys.exit(main())
