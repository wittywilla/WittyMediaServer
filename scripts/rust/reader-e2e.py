#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Opens books and comics through a real server with the real reader modules.

Starts the server on a free port (never 9797) with a temporary data folder, installs the given
module packages, scans a small library of invented files and reads them as a signed-in person, then
checks that someone without access is refused. Every server it starts, it stops.

    python3 scripts/rust/reader-e2e.py --server target/debug/wittymediaserver \
        --module WittyEbook.wmod --module WittyComics.wmod --split-comic <folder with book.cb7.001..>
"""

import argparse
import io
import json
import os
import pathlib
import re
import secrets
import shutil
import socket
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
import zlib

FAILED = []


def check(name, ok, got=""):
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f": {str(got)[:400]}"), flush=True)
    if not ok:
        FAILED.append(name)
    return ok


def png(shade):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + bytes([shade]) * 60 for _ in range(90))
    head = struct.pack(">IIBBBBB", 60, 90, 8, 0, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def rar(path, files):
    """A RAR that keeps its files as they are: the marker, the archive's header, one for each file, the end."""
    def block(kind, flags, rest):
        body = struct.pack("<BHH", kind, flags, 7 + len(rest)) + rest
        return struct.pack("<H", zlib.crc32(body) & 0xFFFF) + body

    out = b"Rar!\x1a\x07\x00" + block(0x73, 0, bytes(6))
    for name, data in files:
        head = struct.pack("<IIBIIBBHI", len(data), len(data), 3, zlib.crc32(data), 0x58210000, 29, 0x30,
                           len(name), 0o100644)
        out += block(0x74, 0x8000, head + name.encode()) + data
    path.write_bytes(out + block(0x7B, 0x4000, b""))


def pdf(path):
    objects = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
               b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>"]
    out, at = b"%PDF-1.4\n", []
    for n, body in enumerate(objects, 1):
        at.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    table = len(out)
    out += b"xref\n0 4\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % a for a in at)
    path.write_bytes(out + b"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % table
                     + b"% " + b"made up " * 400)


def djvu(path):
    """One page of chequers, made with DjVuLibre's own encoder."""
    if not shutil.which("cjb2"):
        return False
    picture = path.with_suffix(".pbm")
    picture.write_bytes(b"P4\n320 480\n" + b"".join((b"\xff\x00" if y // 8 % 2 else b"\x00\xff") * 20 for y in range(480)))
    subprocess.run(["cjb2", str(picture), str(path)], check=True)
    picture.unlink()
    return True


def described_comic(path):
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("ComicInfo.xml", "<ComicInfo><Series>Paper Gulls</Series><Number>7</Number><Year>2003</Year>"
                   "<Writer>Ida Invented</Writer><Manga>YesAndRightToLeft</Manga></ComicInfo>")
        for n in range(1, 4):
            z.writestr(f"{n:03}.png", png(40 * n))


def epub(path):
    text = "<p>The keeper lit the lantern at dusk and wrote the hour in a ledger.</p>\n" * 40
    chapter = lambda n: (
        '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml">'
        f"<head><title>Part {n}</title></head><body><h1>Part {n}</h1>"
        f'<img src="lamp.png" alt="A lamp"/>{text}<script>never()</script></body></html>'
    )
    opf = (
        '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">'
        '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">invented-1</dc:identifier>'
        "<dc:title>The Lamp Keeper\'s Ledger</dc:title><dc:date>1998-03-02</dc:date><dc:creator>A. Invented</dc:creator><dc:language>en</dc:language></metadata>"
        '<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>'
        '<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>'
        '<item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/>'
        '<item id="p" href="lamp.png" media-type="image/png" properties="cover-image"/></manifest>'
        '<spine page-progression-direction="rtl"><itemref idref="c1"/><itemref idref="c2"/></spine></package>'
    )
    nav = (
        '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">'
        '<head><title>Contents</title></head><body><nav epub:type="toc"><ol><li><a href="c1.xhtml">Part 1</a></li>'
        '<li><a href="c2.xhtml">Part 2</a></li></ol></nav></body></html>'
    )
    container = (
        '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
        '<rootfiles><rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>'
    )
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/epub+zip")
        for name, data in [("META-INF/container.xml", container), ("OPS/book.opf", opf), ("OPS/nav.xhtml", nav),
                           ("OPS/c1.xhtml", chapter(1)), ("OPS/c2.xhtml", chapter(2))]:
            z.writestr(name, data, compress_type=zipfile.ZIP_DEFLATED)
        z.writestr("OPS/lamp.png", png(128))


def cbz(path):
    with zipfile.ZipFile(path, "w") as z:
        for n in range(1, 4):
            z.writestr(f"{n:03}.png", png(60 * n))


def cbt(path):
    with tarfile.open(path, "w") as t:
        for n in range(1, 4):
            data = png(50 * n)
            entry = tarfile.TarInfo(f"{n:03}.png")
            entry.size = len(data)
            t.addfile(entry, io.BytesIO(data))


class Api:
    def __init__(self, base, token=None):
        self.base, self.token = base, token

    def send(self, method, path, body=None, raw=None, headers=None):
        headers = dict(headers or {})
        if body is not None:
            raw = json.dumps(body).encode()
            headers["Content-Type"] = "application/json"
        if self.token:
            headers["Authorization"] = f"Bearer {self.token}"
        request = urllib.request.Request(self.base + path, data=raw, method=method, headers=headers)
        try:
            with urllib.request.urlopen(request, timeout=90) as answer:
                return answer.status, dict((k.lower(), v) for k, v in answer.headers.items()), answer.read()
        except urllib.error.HTTPError as e:
            return e.code, dict((k.lower(), v) for k, v in e.headers.items()), e.read()

    def json(self, method, path, body=None, **more):
        status, _, data = self.send(method, path, body, **more)
        try:
            return status, json.loads(data) if data else {}
        except ValueError:
            return status, {"text": data[:200].decode("utf-8", "replace")}


def free_port():
    while True:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        if port != 9797:
            return port


def until(seconds, what):
    for _ in range(seconds * 2):
        found = what()
        if found:
            return found
        time.sleep(0.5)
    return None


def described(owner, library):
    """What modules read inside the files reaches the library, after the scan and in their own time."""
    def listed(words=""):
        status, page = owner.json("GET", f"/items?library={library}{words}")
        return page.get("items", []) if status == 200 else []

    def titled(title):
        return lambda: next((i for i in listed() if i["title"] == title and (i.get("pictures") or {}).get("poster")), None)

    book = until(25, titled("The Lamp Keeper's Ledger"))
    if check("epub: its own title and cover in the library", book, listed()):
        check("epub: its year", book.get("year") == 1998, book)
        found = [i["id"] for i in listed("&search=Invented") if i["id"] == book["id"]]
        check("epub: found by its author", found, listed("&search=Invented"))
        said = owner.json("GET", f"/items/{book['id']}/reader")[1]
        check("epub: read right to left", said.get("direction") == "rtl", said)
    comic = until(25, titled("Paper Gulls 7"))
    if check("comic: its own title and cover in the library", comic, listed()):
        check("comic: its number and year", (comic.get("index"), comic.get("year")) == (7, 2003), comic)
        found = [i["id"] for i in listed("&search=Gulls") if i["id"] == comic["id"]]
        check("comic: found by its series", found, listed("&search=Gulls"))
        said = owner.json("GET", f"/items/{comic['id']}/reader")[1]
        check("comic: read right to left", said.get("direction") == "rtl", said)


def install(owner, package):
    status, module = owner.json("POST", "/modules/install", raw=pathlib.Path(package).read_bytes(),
                                headers={"Content-Type": "application/octet-stream"})
    if not check(f"install {pathlib.Path(package).name}", status == 200, (status, module)):
        return
    # WittyPDF can't be turned on without the network; the others are tried without it.
    grants = [a["capability"] for a in module["asks"] if a["capability"] != "network" or module["id"] == "wittypdf"]
    status, said = owner.json("PUT", f"/modules/{module['id']}", {"enabled": True, "grants": grants})
    check(f"turn on {module['id']}", status == 200 and said.get("enabled"), (status, said))


def scan(owner, library):
    status, said = owner.json("POST", f"/libraries/{library}/scan", {})
    check("the scan starts", status in (200, 202), (status, said))
    for _ in range(600):
        status, said = owner.json("GET", f"/libraries/{library}/scan")
        if status != 200 or not said.get("scanning"):
            break
        time.sleep(0.5)
    print("scan:", json.dumps(said)[:600], flush=True)


def read_epub(owner, item):
    base = f"/items/{item['id']}/reader"
    status, book = owner.json("GET", base)
    if not check("epub: /reader", status == 200 and book.get("module") == "wittyebook" and book.get("spine"), (status, book)):
        return
    path = urllib.parse.quote(book["spine"][0], safe="")
    status, headers, data = owner.send("GET", f"{base}/chapter?path={path}")
    check("epub: a chapter", status == 200 and b"lantern" in data and b"never()" not in data, (status, data[:300]))
    check("epub: the chapter is sandboxed", headers.get("content-security-policy", "").startswith("sandbox"), headers)
    status, found = owner.json("GET", f"{base}/search?q=ledger")
    check("epub: a search hit", status == 200 and found.get("hits"), (status, found))
    check("epub: /reader has the contents and the word counts",
          book.get("format") == "epub" and book.get("title") and book.get("toc") and sum(book.get("words") or []) > 100,
          book)
    named = re.search(rb"wkres:([^\"'\s)]+)", data)
    if check("epub: a chapter names its picture", named, data[:400]):
        inside = urllib.parse.quote(urllib.parse.unquote(named.group(1).decode()), safe="")
        status, headers, picture = owner.send("GET", f"{base}/chapter?path={inside}")
        check("epub: a file inside the book", status == 200 and headers.get("content-type") == "image/png"
              and picture.startswith(b"\x89PNG"), (status, headers, picture[:100]))
    for bad in ["..%2F..%2Fetc%2Fpasswd", "%2Fetc%2Fpasswd", "OPS%2Fnone.xhtml"]:
        status = owner.send("GET", f"{base}/chapter?path={bad}")[0]
        check(f"epub: no file {urllib.parse.unquote(bad)}", status in (400, 404), status)


def read_comic(owner, item, name):
    base = f"/items/{item['id']}/reader"
    status, book = owner.json("GET", base)
    if not check(f"{name}: /reader", status == 200 and book.get("module") == "wittycomics" and book.get("pages"), (status, book)):
        return
    status, headers, data = owner.send("GET", f"{base}/pages/0")
    ok = status == 200 and headers.get("content-type", "").startswith("image/") and len(data) > 40
    check(f"{name}: a page", ok, (status, headers, data[:200]))
    if ok:
        again = owner.send("GET", f"{base}/pages/0", headers={"If-None-Match": headers.get("etag", "")})
        check(f"{name}: a page already held is 304", again[0] == 304, again[0])
        status = owner.send("GET", f"{base}/pages/99")[0]
        check(f"{name}: no page past the end", status == 404, status)
        status, found = owner.json("GET", f"{base}/search?q=ledger")
        check(f"{name}: searching pictures finds nothing", status == 200 and found.get("hits") == [], (status, found))
        status = owner.send("GET", f"{base}/chapter?path=001.png")[0]
        check(f"{name}: has no chapters", 400 <= status < 500, status)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--server", required=True)
    p.add_argument("--module", action="append", required=True)
    p.add_argument("--split-comic", help="a folder holding book.cb7.001 and the later parts")
    p.add_argument("--keep-log", help="write the server's output here")
    args = p.parse_args()

    with tempfile.TemporaryDirectory(prefix="reader-e2e-") as tmp:
        tmp = pathlib.Path(tmp)
        shelf = tmp / "shelf"
        shelf.mkdir()
        epub(shelf / "The Lamp Keeper.epub")
        cbz(shelf / "Kite Stories 01.cbz")
        cbt(shelf / "Tidemark.cbt")
        cbz(shelf / "Owl Annual.cbr")  # a ZIP whose name says RAR
        described_comic(shelf / "Field Notes.cbz")
        rar(shelf / "Brass Atlas.cbr", [(f"{n:03}.png", png(45 * n)) for n in range(1, 4)])
        pdf(shelf / "Tide Tables.pdf")
        has_djvu = djvu(shelf / "Old Almanac.djvu")
        (shelf / "Torn Map.cbz").write_bytes(b"PK\x03\x04" + b"not an archive" * 400)
        if args.split_comic:
            whole = b"".join(p.read_bytes() for p in sorted(pathlib.Path(args.split_comic).glob("book.cb7.0*")))
            (shelf / "Mosaic.cb7").write_bytes(whole)
        if args.split_comic:
            for part in sorted(pathlib.Path(args.split_comic).glob("book.cb7.0*")):
                shutil.copy(part, shelf / part.name)

        port = free_port()
        base = f"http://127.0.0.1:{port}/api/v2"
        env = {k: v for k, v in os.environ.items() if not k.startswith("WITTY_")}
        env.update(WITTY_DATA_DIR=str(tmp / "data"), WITTY_LISTEN=f"127.0.0.1:{port}", WITTY_NO_BROWSER="1",
                   HOME=str(tmp), XDG_CONFIG_HOME=str(tmp / "config"), XDG_CACHE_HOME=str(tmp / "cache"))
        log = open(args.keep_log or tmp / "server.log", "wb")
        server = subprocess.Popen([args.server], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            anyone = Api(base)
            for _ in range(200):
                try:
                    if anyone.send("GET", "/health")[0] == 200:
                        break
                except OSError:
                    pass
                if server.poll() is not None:
                    break
                time.sleep(0.2)
            if not check("the server answers", server.poll() is None and anyone.send("GET", "/health")[0] == 200):
                return 1
            password = secrets.token_urlsafe(18)
            status, made = anyone.json("POST", "/setup/account", {"name": "owner", "password": password, "device": "e2e"})
            if not check("the first account", status == 201, (status, made)):
                return 1
            owner = Api(base, made["token"])
            for package in args.module:
                install(owner, package)
            status, library = owner.json("POST", "/libraries", {"name": "Shelf", "kind": "books", "folders": [str(shelf)]})
            if not check("a books library", status == 201, (status, library)):
                return 1
            scan(owner, library["id"])
            described(owner, library["id"])
            status, page = owner.json("GET", f"/items?library={library['id']}")
            items = page.get("items", [])
            print("items:", [(i["kind"], i["title"]) for i in items], flush=True)
            one = lambda word: next((i for i in items if word in i["title"].lower()), None)
            book, comic = one("lamp"), one("kite")
            split = one("book")
            if check("the scan found the epub", book, items):
                read_epub(owner, book)
            if check("the scan found the cbz", comic, items):
                read_comic(owner, comic, "cbz")
            if check("the scan found the pdf", one("tide tables"), items):
                status, said = owner.json("GET", f"/items/{one('tide tables')['id']}/reader")
                check("pdf: /reader", status == 200 and said.get("module") == "wittypdf", (status, said))
                status, said = owner.json("GET", f"/items/{one('tide tables')['id']}/reader/pages/0")
                check("pdf: is read from the file", status == 409 and said.get("code") == "WM4016", (status, said))
            if has_djvu and check("the scan found the djvu", one("almanac"), items):
                read_comic(owner, one("almanac"), "djvu")
            for word, name in [("tidemark", "cbt"), ("owl", "a ZIP named .cbr"), ("brass", "rar")]:
                if check(f"the scan found {name}", one(word), items):
                    read_comic(owner, one(word), name)
            if one("torn"):
                status, said = owner.json("GET", f"/items/{one('torn')['id']}/reader")
                check("a broken comic is 422", status == 422, (status, said))
            if args.split_comic:
                if check("the scan found the whole cb7", one("mosaic"), items):
                    read_comic(owner, one("mosaic"), "cb7")
                if check("the scan found the split cb7", split, items):
                    read_comic(owner, split, "split cb7")

            for item in filter(None, [book, comic]):
                place = f"/items/{item['id']}/progress"
                status, said = owner.json("PUT", place, {"positionMs": 1500})
                kept = owner.json("GET", place)[1]
                check(f"the place in a {item['kind']} is kept", status == 204 and kept.get("positionMs") == 1500,
                      (status, said, kept))

            # Someone who may open another library, and not this one.
            other_folder = tmp / "other"
            other_folder.mkdir()
            status, other = owner.json("POST", "/libraries", {"name": "Other", "kind": "books", "folders": [str(other_folder)]})
            status, account = owner.json("POST", "/accounts", {"name": "Sam", "password": password, "role": "adult"})
            check("a second account", status == 201, (status, account))
            status, said = owner.json("PUT", f"/accounts/{account.get('id')}/limits", {"libraryIds": [other.get("id")]})
            check("limited to the other library", status == 200, (status, said))
            status, signed = anyone.json("POST", "/sessions", {"name": "Sam", "password": password, "device": "e2e"})
            sam = Api(base, signed.get("token"))
            for item in filter(None, [book, comic]):
                for rest in ["", "/pages/0", "/chapter?path=OPS%2Fc1.xhtml", "/search?q=ledger"]:
                    path = f"/items/{item['id']}/reader{rest}"
                    refused, nobody = sam.send("GET", path)[0], anyone.send("GET", path)[0]
                    check(f"refused: {item['kind']} {rest or '/reader'}", (refused, nobody) == (404, 401), (refused, nobody))
                refused = sam.send("GET", f"/items/{item['id']}/progress")[0]
                check(f"refused: the place in a {item['kind']}", refused == 404, refused)
        finally:
            server.terminate()
            try:
                server.wait(timeout=30)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()
            log.close()
    print("FAILED: " + ", ".join(FAILED) if FAILED else "all passed", flush=True)
    return 1 if FAILED else 0


if __name__ == "__main__":
    sys.exit(main())
