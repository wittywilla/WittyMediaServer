#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The networks and cases of p2p-networks.sh. Run through that script: it makes the namespace this needs."""

import json, os, queue, signal, socket, subprocess, sys, tempfile, threading, time, urllib.parse

SIZE = 200 * 1024 * 1024
KEY = "lab-access-key-0123456789"
NFT = os.environ.get("NFT", "nft")
STALL = 6  # how long a player waits for bytes before it asks again


def sh(command, ns=None, stdin=None):
    args = (["ip", "netns", "exec", ns] if ns else []) + command.split()
    subprocess.run(args, check=True, input=stdin, text=True)


# ---------------------------------------------------------------- the networks

ROUTERS = {"homer": 10, "wifir": 20, "cellr": 30}
LANS = {"homer": ("192.168.1", "2a10:1::"), "wifir": ("10.20.0", "2a10:2::"), "cellr": ("10.30.0", "2a10:3::")}


def link(ns_a, a, ns_b, b):
    sh(f"ip link add {a} netns {ns_a} type veth peer name {b} netns {ns_b}")


def address(ns, dev, addr):
    sh(f"ip -n {ns} addr add {addr} dev {dev}" + (" nodad" if ":" in addr else ""))


def shape(ns, dev):
    sh(f"tc -n {ns} qdisc add dev {dev} root netem delay 10ms rate 200mbit limit 4000")


class Net:
    """home: how the home router treats connections ('open' or 'strict'), phone: the same for the phone's two
    networks; home_ip / phone_ip: which of 4 and 6 each side has."""

    def __init__(self, home="open", phone="open", home_ip=(4,), phone_ip=(4,)):
        self.names = ["inet", "relay", "home", "phone", *ROUTERS]
        for ns in self.names:
            sh(f"ip netns add {ns}")
            sh(f"ip -n {ns} link set lo up")
        sh("ip -n inet link add br0 type bridge")
        sh("ip -n inet link set br0 up")
        for n, ns in enumerate(["relay", *ROUTERS]):
            link(ns, "wan", "inet", f"p{n}")
            sh(f"ip -n inet link set p{n} master br0 up")
            sh(f"ip -n {ns} link set wan up")
            host = ROUTERS.get(ns, 2)
            address(ns, "wan", f"11.0.0.{host}/24")
            address(ns, "wan", f"2a10:ff::{host}/64")
        shape("relay", "wan")
        for router, kind in (("homer", home), ("wifir", phone), ("cellr", phone)):
            v4, v6 = LANS[router]
            device, dev = ("home", "eth") if router == "homer" else ("phone", "wifi" if router == "wifir" else "cell")
            link(router, "lan", device, dev)
            sh(f"ip -n {router} link set lan up")
            address(router, "lan", f"{v4}.1/24")
            address(router, "lan", f"{v6}1/64")
            sh("sysctl -qw net.ipv4.ip_forward=1 net.ipv6.conf.all.forwarding=1", router)
            random = " fully-random" if kind == "strict" else ""
            sh(f"{NFT} -f -", router, f"""
                table ip nat {{
                  chain out {{
                    type nat hook postrouting priority 100;
                    oifname "wan" masquerade{random}
                  }}
                }}
                table inet fw {{
                  chain forward {{
                    type filter hook forward priority 0; policy drop;
                    ct state established,related accept
                    iifname "lan" accept
                  }}
                  chain input {{
                    type filter hook input priority 0; policy accept;
                    meta l4proto ipv6-icmp accept
                    iifname "wan" ct state new drop
                  }}
                }}
                """)
            shape(router, "wan")
        for other, (_, v6) in LANS.items():
            sh(f"ip -n relay route add {v6}/64 via 2a10:ff::{ROUTERS[other]}")
            for router in ROUTERS:
                if router != other:
                    sh(f"ip -n {router} route add {v6}/64 via 2a10:ff::{ROUTERS[other]}")
        self.home_ip, self.phone_ip = home_ip, phone_ip
        self.join("home", "eth", "homer", home_ip)
        self.join("phone", "wifi", "wifir", phone_ip)

    def join(self, ns, dev, router, families):
        v4, v6 = LANS[router]
        sh(f"ip -n {ns} link set {dev} up")
        if 4 in families:
            address(ns, dev, f"{v4}.2/24")
            sh(f"ip -n {ns} route add default via {v4}.1")
        if 6 in families:
            address(ns, dev, f"{v6}2/64")
            sh(f"ip -n {ns} -6 route add default via {v6}1")

    def move_phone(self):
        """From Wi-Fi to mobile data: the old address goes, a new one on another network comes."""
        sh("ip -n phone addr flush dev wifi scope global")
        sh("ip -n phone link set wifi down")
        self.join("phone", "cell", "cellr", self.phone_ip)

    def close(self):
        for ns in self.names:
            subprocess.run(["ip", "netns", "del", ns], check=False)


# ---------------------------------------------------------------- the programs

class Program:
    """A program in a namespace whose output lines are read with the time each came."""

    def __init__(self, ns, args, env=None, log=None):
        self.log = open(log, "a") if log else subprocess.DEVNULL
        self.p = subprocess.Popen(["ip", "netns", "exec", ns, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=self.log, text=True, env={**os.environ, **(env or {})})
        self.lines = queue.Queue()
        self.seen = []
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.p.stdout:
            self.seen.append((time.monotonic(), line.rstrip()))
            if self.log != subprocess.DEVNULL:
                print(f"{time.monotonic():.2f} {line.rstrip()}", file=self.log, flush=True)
            self.lines.put(line.rstrip())

    def say(self, line):
        self.p.stdin.write(line + "\n")
        self.p.stdin.flush()

    def wait(self, want, seconds):
        end = time.monotonic() + seconds
        while (left := end - time.monotonic()) > 0:
            try:
                line = self.lines.get(timeout=left)
            except queue.Empty:
                break
            if (got := want(line)) is not None:
                return got
        return None

    def stop(self):
        if self.p.poll() is None:
            self.p.send_signal(signal.SIGCONT)
            self.p.kill()
            self.p.wait()


class Relay:
    def __init__(self, folder):
        self.folder = folder
        public = [f"/ip4/11.0.0.2/{t}" for t in ("udp/4001/quic-v1", "tcp/4001")]
        public += [f"/ip6/2a10:ff::2/{t}" for t in ("udp/4001/quic-v1", "tcp/4001")]
        self.env = {"WITTYRELAY_DATA_DIR": f"{folder}/relay", "WITTYRELAY_KEYS": KEY, "WITTYRELAY_KBPS": "40000",
                    "WITTYRELAY_TOTAL_KBPS": "0", "WITTYRELAY_ANNOUNCE": ",".join(public)}
        out = subprocess.run([os.environ["RELAY"], "id"], env={**os.environ, **self.env}, capture_output=True,
                             text=True, check=True)
        self.address = f"{public[0]}/p2p/{out.stdout.strip()}"
        self.program = None
        self.start()

    def start(self):
        self.program = Program("relay", [os.environ["RELAY"]], self.env, f"{self.folder}/relay.log")

    def stop(self):
        self.program.stop()


class Home:
    def __init__(self, folder, relay):
        self.program = Program("home", [os.environ["HOME_END"], f"{folder}/home", os.environ["HELPER"],
                                        relay.address, KEY], log=f"{folder}/home.log")

    def ask(self, word, seconds=10):
        self.program.say(word)
        start = word.split()[0].replace("remove", "removed")
        return self.program.wait(lambda l: l[len(start) + 1:] if l.startswith(start + " ") else None, seconds)

    def status(self):
        return json.loads(self.ask("status") or "{}")

    def invite(self):
        """An invite, once the relay holds a place for the home."""
        end = time.monotonic() + 40
        while time.monotonic() < end:
            status = self.status()
            if status.get("relays") == ["ok"] and any("p2p-circuit" in a for a in status.get("addrs", [])):
                return self.ask("invite")
            time.sleep(1)
        raise RuntimeError(f"the home never got a place on the relay: {self.status()}")


class Phone:
    """The app's node, run the way the apps run it."""

    def __init__(self, folder, link):
        url = urllib.parse.urlsplit(link)
        query = urllib.parse.parse_qs(url.query)
        key = json.loads(subprocess.run([os.environ["HELPER"], "keygen"], capture_output=True, text=True,
                                        check=True).stdout)
        self.key, self.id = key["key"], key["deviceId"]
        self.path, self.reason, self.port, self.secret, self.enrolled = "", "", 0, "", None
        self.changes = []
        self.started = time.monotonic()
        self.program = Program("phone", [os.environ["HELPER"]], log=f"{folder}/phone.log")
        self.program.say(json.dumps({"key": self.key, "server": url.path.strip("/"), "addrs": query.get("a", [])}))
        self.program.say(json.dumps({"type": "enrol", "secret": query["s"][0], "name": "Phone", "platform": "lab"}))
        threading.Thread(target=self._follow, daemon=True).start()

    def _follow(self):
        at = 0
        while self.program.p.poll() is None:
            for when, line in self.program.seen[at:]:
                at += 1
                said = json.loads(line)
                if said["type"] == "ready":
                    self.port, self.secret = said["port"], said["secret"]
                elif said["type"] == "state":
                    self.path, self.reason = said["path"], said.get("reason") or said.get("error", "")
                    self.changes.append((when, self.path))
                elif said["type"] == "enrol":
                    self.enrolled = said
            time.sleep(0.05)

    def connected(self, seconds=60):
        """Waits until the server took the invite; says how long until a way through, or None."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            first = next((w for w, p in self.changes if p in ("direct", "relayed", "local")), None)
            if first and self.enrolled and self.enrolled.get("ok"):
                return first - self.started
            time.sleep(0.1)
        return None

    def changed_network(self):
        self.program.say(json.dumps({"type": "networkChanged"}))


class Transfer:
    """The large file through the app's local port, resumed as a player resumes it."""

    def __init__(self, phone):
        self.program = Program("phone", [sys.executable, __file__, "fetch", str(phone.port), phone.secret])
        self.done = None

    def reach(self, bytes_, seconds=120):
        return self.program.wait(
            lambda l: True if l.startswith("at ") and int(l[3:]) >= bytes_ else None, seconds)

    def result(self, seconds=600):
        got = self.program.wait(lambda l: l[5:] if l.startswith("done ") else None, seconds)
        return json.loads(got) if got else None


def fetch(port, secret):
    have, asks, gap, last, start = 0, 0, 0.0, time.monotonic(), time.monotonic()
    told = 0
    while have < SIZE and time.monotonic() - start < 300:
        asks += 1
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=STALL) as s:
                s.sendall(f"GET /big HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nx-witty-connect: {secret}\r\n"
                          f"Range: bytes={have}-\r\nConnection: close\r\n\r\n".encode())
                head = b""
                while b"\r\n\r\n" not in head:
                    if not (more := s.recv(4096)):
                        raise OSError("closed")
                    head += more
                if head.split(b" ")[1] not in (b"200", b"206"):
                    raise OSError("refused")
                body = head.split(b"\r\n\r\n", 1)[1]
                while True:
                    if body:
                        now = time.monotonic()
                        gap, last = max(gap, now - last), now
                        have += len(body)
                        if have - told >= 5 << 20:
                            told = have
                            print("at", have, flush=True)
                    if have >= SIZE or not (body := s.recv(1 << 16)):
                        break
        except OSError:
            time.sleep(0.3)
    took = time.monotonic() - start
    print("done", json.dumps({"bytes": have, "secs": took, "asks": asks, "gap": gap}), flush=True)


# ---------------------------------------------------------------- the cases

def sleep_and_wake(program, seconds=60):
    program.p.send_signal(signal.SIGSTOP)
    time.sleep(seconds)
    program.p.send_signal(signal.SIGCONT)


def during(event):
    """A case with something happening a quarter of the way through the transfer."""
    def act(world, transfer):
        transfer.reach(SIZE // 4)
        event(world)
    return act


def relay_out(world):
    world.relay.stop()


def relay_back_later(world):
    world.relay.stop()
    time.sleep(20)
    world.relay.start()


CASES = {
    "ordinary": ("both behind ordinary routers", {}, None),
    "strict": ("both behind strict routers", {"home": "strict", "phone": "strict"}, None),
    "v6-phone": ("phone on IPv6 only, home on IPv4 only", {"phone_ip": (6,)}, None),
    "v6-both": ("phone on IPv6 only, home has both", {"phone_ip": (6,), "home_ip": (4, 6)}, None),
    "roam": ("phone changes network (the app says so)", {},
             during(lambda w: (w.net.move_phone(), w.phone.changed_network()))),
    "roam-quiet": ("phone changes network (nothing says so)", {}, during(lambda w: w.net.move_phone())),
    "roam-strict": ("changes network while relayed", {"home": "strict", "phone": "strict"},
                    during(lambda w: w.net.move_phone())),
    "relay-gone-direct": ("relay stops while direct", {}, during(relay_out)),
    "relay-back": ("relay stops 20 s while relayed", {"home": "strict", "phone": "strict"}, during(relay_back_later)),
    "sleep-phone": ("phone sleeps 60 s", {}, during(lambda w: sleep_and_wake(w.phone.program))),
    "sleep-home": ("home sleeps 60 s while relayed", {"home": "strict", "phone": "strict"},
                   during(lambda w: sleep_and_wake(w.helper_of_home()))),
    "removed": ("a device taken off the list gets nothing", {}, None),
}


class World:
    def helper_of_home(self):
        """The home's two processes, stopped and woken together as a sleeping machine stops them."""
        pids = subprocess.run(["ip", "netns", "pids", "home"], capture_output=True, text=True).stdout.split()

        class Both:
            class p:
                @staticmethod
                def send_signal(s):
                    for pid in pids:
                        os.kill(int(pid), s)
        return Both


def run(name, folder):
    title, shape_, event = CASES[name]
    world = World()
    world.net = Net(**shape_)
    row = {"case": name, "what": title}
    programs = []
    try:
        world.relay = Relay(folder)
        programs.append(world.relay)
        world.home = Home(folder, world.relay)
        programs.append(world.home.program)
        link = world.home.invite()
        world.phone = Phone(folder, link)
        programs.append(world.phone.program)
        took = world.phone.connected()
        if took is None:
            row.update(connects="no", path=world.phone.path, why=world.phone.reason or str(world.phone.enrolled))
            return row
        time.sleep(3)  # a relayed connection turns direct in this time, when it can
        row.update(connects="yes", secs=round(took, 1), path=world.phone.path)
        if name == "removed":
            world.home.ask(f"remove {world.phone.id}")
            time.sleep(3)
            transfer = Transfer(world.phone)
            programs.append(transfer.program)
            got = transfer.reach(1, 20)
            row.update(mbit="LET IN" if got else "refused", after=world.phone.path)
            return row
        transfer = Transfer(world.phone)
        programs.append(transfer.program)
        if event:
            event(world, transfer)
        done = transfer.result()
        if done and done["bytes"] >= SIZE:
            row.update(mbit=round(SIZE * 8 / done["secs"] / 1e6), gap=round(done["gap"], 1), asks=done["asks"])
        else:
            row.update(mbit="unfinished", why=str(done))
        time.sleep(3)
        row.update(after=world.phone.path, why=row.get("why") or world.phone.reason,
                   server=[(d["path"], d["why"]) for d in world.home.status().get("devices", [])])
        return row
    except Exception as error:
        row.update(connects=row.get("connects", "no"), why=f"{type(error).__name__}: {error}")
        return row
    finally:
        for program in reversed(programs):
            program.stop()
        for pid in [p for ns in world.net.names for p in subprocess.run(
                ["ip", "netns", "pids", ns], capture_output=True, text=True).stdout.split()]:
            os.kill(int(pid), signal.SIGKILL)
        world.net.close()


def main():
    sh("mount -t tmpfs lab /run")
    names = sys.argv[1:] or list(CASES)
    logs = os.environ.get("P2P_LOGS") or tempfile.mkdtemp(prefix="p2p-lab-", dir=os.environ.get("TMPDIR"))
    print("logs:", logs, flush=True)
    rows = []
    for name in names:
        folder = f"{logs}/{name}"
        os.makedirs(folder, exist_ok=True)
        row = run(name, folder)
        rows.append(row)
        print(json.dumps(row), flush=True)
    print(f"\n{'case':<18} {'connects':<8} {'after s':<8} {'path':<9} {'Mbit/s':<8} {'longest pause s':<15} at the end")
    for r in rows:
        print(f"{r['case']:<18} {r.get('connects', 'no'):<8} {r.get('secs', '-')!s:<8} {r.get('path', '-'):<9} "
              f"{r.get('mbit', '-')!s:<8} {r.get('gap', '-')!s:<15} {r.get('after', '-')}")
    good = all(r.get("connects") == "yes" and (r.get("mbit") == "refused" if r["case"] == "removed"
                                                else isinstance(r.get("mbit"), int)) for r in rows)
    sys.exit(0 if good else 1)


if __name__ == "__main__":
    if sys.argv[1:2] == ["fetch"]:
        fetch(int(sys.argv[2]), sys.argv[3])
    else:
        main()
