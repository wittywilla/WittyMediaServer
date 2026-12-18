# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Starts the real server on a new data folder and a free port, and stops it.

It is given a config file of its own, so a config.toml beside the program, in the user's folders or the system's is
never read: the owner's server and its port (9797) are never touched.
"""
import os
import pathlib
import queue
import shutil
import subprocess
import threading
import time

from .api import Client

FORBIDDEN_PORT = 9797


class Server:
    def __init__(self, binary, folder, ffmpeg=None, ffprobe=None, extra=()):
        self.binary = pathlib.Path(binary).resolve()
        self.folder = pathlib.Path(folder)
        self.data = self.folder / "data"
        self.data.mkdir(parents=True, exist_ok=True)
        self.config = self.folder / "config.toml"
        self.config.write_text("# The end-to-end run's own config: nothing from this computer's server is read.\n")
        self.log = self.folder / "server.log"
        self.ffmpeg = ffmpeg or shutil.which("ffmpeg")
        self.ffprobe = ffprobe or shutil.which("ffprobe")
        self.extra = list(extra)
        self.process = None
        self.port = None
        self.lines = queue.Queue()

    def command(self):
        c = [
            str(self.binary),
            "--config", str(self.config),
            "--data", str(self.data),
            "--listen", "127.0.0.1:0",
            "--log", "info",
            "--open-browser=false",
        ]
        if self.ffmpeg:
            c += ["--ffmpeg", self.ffmpeg]
        if self.ffprobe:
            c += ["--ffprobe", self.ffprobe]
        return c + self.extra

    def start(self, timeout=120):
        env = {k: v for k, v in os.environ.items() if not k.startswith("WITTY_")}
        env["WITTY_NO_BROWSER"] = "1"
        log = open(self.log, "a", encoding="utf-8")
        self.process = subprocess.Popen(
            self.command(), stdout=subprocess.PIPE, stderr=log, stdin=subprocess.DEVNULL, text=True, env=env
        )

        def read():
            for line in self.process.stdout:
                log.write(line)
                log.flush()
                self.lines.put(line)

        threading.Thread(target=read, daemon=True).start()
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if self.process.poll() is not None:
                raise RuntimeError(f"the server stopped at start (exit {self.process.returncode}); see {self.log}")
            try:
                line = self.lines.get(timeout=0.5)
            except queue.Empty:
                continue
            if line.startswith("Listening on "):
                self.port = int(line.strip().rsplit(":", 1)[1])
                break
        if not self.port:
            raise RuntimeError(f"the server never said where it listens; see {self.log}")
        if self.port == FORBIDDEN_PORT:
            self.stop()
            raise RuntimeError("the server took port 9797, which is the owner's: stopped")
        while time.monotonic() < end:
            try:
                if Client(self.port).raw("GET", "/health").status == 200:
                    return self
            except OSError:
                pass
            time.sleep(0.2)
        raise RuntimeError("the server never answered /health")

    def restart(self, clients=()):
        """The same server on the same data, started again: what it keeps only in memory, such as the count of
        wrong sign-in tries from this address, starts afresh. Clients given follow it to its new port."""
        self.stop()
        self.port, self.lines = None, queue.Queue()
        self.start()
        for c in clients:
            c.port = self.port
        return self

    def client(self, token=None):
        return Client(self.port, token)

    def alive(self):
        return self.process is not None and self.process.poll() is None

    def stop(self):
        if not self.process or self.process.poll() is not None:
            return
        self.process.terminate()
        try:
            self.process.wait(20)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait(10)
