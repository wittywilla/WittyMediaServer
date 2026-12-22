#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Lists what the Rust server exposes, as JSON, so it can be matched entry by entry against the Go server's list.

    scripts/rust/rust-inventory.py                 prints the inventory
    scripts/rust/rust-inventory.py --out FILE      writes it to FILE
    scripts/rust/rust-inventory.py --module-src D  where the WittyMediaSDK checkout (witty-api) is, if it isn't in cargo's

Nothing is built or run: the source is read as text, with Python's standard library only. The shape:

    {"generatedFrom": "<HEAD sha>", "entries": [{"kind": K, "key": KEY, "where": "path:line", ...}],
     "counts": {K: n}, "misses": [{"kind": K, "where": W, "note": "..."}]}

Kinds and their keys:

    route     "METHOD /api/v2/path/{}"  from api/client/*.yaml (as merged into contract.generated.json), plus routes the
              Rust code registers outside the contract (marked "outsideContract": true)
    setting   the setting's name in the API; "config:<name>" for config.toml; "stored:<name>" for a key only kept in
              the settings table
    table     "table"
    column    "table.column"
    flag      "<binary> --name", or "<binary> <command> --name" for a flag of one command; a command itself is
              "<binary> <command>" with "subcommand": true
    env       the variable's name
    hostcall  the Host API operation's id, as on the wire (the operation's method and path are extras)
    job       a task kind or regular job, or "service:<name>" for a loop the server starts
    event     the live event's type string

Anything seen but not understood goes in "misses" so nothing is lost silently.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
from typing import Any, Dict, List, Optional, Tuple

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
CRATES = ROOT / "crates"

# The entries and the things that couldn't be read, filled in as the scanners run.
ENTRIES: List[Dict[str, Any]] = []
MISSES: List[Dict[str, str]] = []


# ---------------------------------------------------------------------------------------------------------------------
# Reading files
# ---------------------------------------------------------------------------------------------------------------------


def rel(path: pathlib.Path) -> str:
    """A path as the inventory writes it: from the repository's root, with slashes."""
    return path.relative_to(ROOT).as_posix()


def line_of(text: str, index: int) -> int:
    """The line (from 1) that a character offset is on."""
    return text.count("\n", 0, index) + 1


def add(kind: str, key: str, where: str, **extra: Any) -> Dict[str, Any]:
    """Adds one entry."""
    entry: Dict[str, Any] = {"kind": kind, "key": key, "where": where}
    entry.update(extra)
    ENTRIES.append(entry)
    return entry


def miss(kind: str, where: str, note: str) -> None:
    """Records something that was seen and couldn't be understood."""
    MISSES.append({"kind": kind, "where": where, "note": note})


# A module of tests at the end of a file: `#[cfg(test)] mod tests {`. Everything from there on is test code. Cutting the
# tail keeps the line numbers of what stays right.
TEST_MODULE = re.compile(r"^#\[cfg\(test\)\]\s*\n\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+", re.M)


def is_test_path(path: pathlib.Path) -> bool:
    parts = path.relative_to(ROOT).parts
    return "tests" in parts or "benches" in parts or "examples" in parts or path.name in ("tests.rs", "test.rs")


def without_tests(text: str) -> str:
    """The text of a Rust file without its test module."""
    found = TEST_MODULE.search(text)
    return text[: found.start()] if found else text


def rust_files(*, include_build: bool = True) -> List[Tuple[pathlib.Path, str]]:
    """Every Rust file under crates/ that isn't a test, with its text cut before its test module. Sorted by path."""
    out = []
    for path in sorted(CRATES.rglob("*.rs")):
        if "target" in path.relative_to(ROOT).parts or is_test_path(path):
            continue
        if path.name == "build.rs" and not include_build:
            continue
        out.append((path, without_tests(path.read_text(encoding="utf-8", errors="replace"))))
    return out


def code_only(text: str) -> str:
    """The text with `//` comment lines blanked (the lines stay, so numbers still match)."""
    return "\n".join("" if line.lstrip().startswith("//") else line for line in text.split("\n"))


def match_close(text: str, open_at: int) -> int:
    """The offset of the bracket that closes the one at `open_at`, skipping string literals. -1 when there is none."""
    pairs = {"(": ")", "[": "]", "{": "}"}
    stack = [pairs[text[open_at]]]
    i = open_at + 1
    while i < len(text):
        c = text[i]
        if c == '"':
            i += 1
            while i < len(text) and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
        elif c in pairs:
            stack.append(pairs[c])
        elif c == stack[-1]:
            stack.pop()
            if not stack:
                return i
        i += 1
    return -1


def split_top(text: str, sep: str = ",") -> List[str]:
    """Splits at a separator that is not inside brackets, angle brackets or a string."""
    out, depth, start, i = [], 0, 0, 0
    while i < len(text):
        c = text[i]
        if c == '"':
            i += 1
            while i < len(text) and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
        elif c in "([{<":
            depth += 1
        elif c in ")]}>" and not (c == ">" and text[i - 1] == "-"):
            depth -= 1
        elif c == sep and depth == 0:
            out.append(text[start:i])
            start = i + 1
        i += 1
    out.append(text[start:])
    return [p for p in (s.strip() for s in out) if p]


def kebab(name: str) -> str:
    """CamelCase or snake_case as clap spells it on the command line."""
    spaced = re.sub(r"(?<=[a-z0-9])(?=[A-Z])", "-", name)
    return spaced.replace("_", "-").lower()


def camel(name: str) -> str:
    """snake_case or SCREAMING_SNAKE as lowerCamelCase."""
    words = name.lower().split("_")
    return words[0] + "".join(w.capitalize() for w in words[1:])


# ---------------------------------------------------------------------------------------------------------------------
# The contract: routes, settings, events, jobs
# ---------------------------------------------------------------------------------------------------------------------

CONTRACT_JSON = CRATES / "wms-api/src/contract.generated.json"
YAML_DIR = ROOT / "api" / "client"
METHODS = ("get", "post", "put", "patch", "delete", "head", "options")


def yaml_lines() -> Dict[str, str]:
    """Where each operationId, and each top-level schema name, is written in api/client/*.yaml: `file:line`."""
    found: Dict[str, str] = {}
    for path in sorted(YAML_DIR.glob("*.yaml")):
        for number, line in enumerate(path.read_text(encoding="utf-8").split("\n"), 1):
            op = re.match(r"\s*operationId:\s*(\S+)", line)
            if op:
                found.setdefault("op:" + op.group(1), "%s:%d" % (rel(path), number))
            schema = re.match(r"^    ([A-Za-z][A-Za-z0-9]*):\s*(?:$|\{|#)", line)
            if schema:
                found.setdefault("schema:" + schema.group(1), "%s:%d" % (rel(path), number))
    return found


def normal_path(path: str) -> str:
    """Every `{name}` and `{*name}` is written `{}`, and there is no trailing slash."""
    path = re.sub(r"\{[^}]*\}", "{}", path)
    return path.rstrip("/") or "/"


def load_contract() -> Optional[Dict[str, Any]]:
    """The merged contract the server compiles in. It is made from api/client/*.yaml by `cargo run -p wms-contract`,
    which this checks has kept up: a stale file would mean the inventory is of an older API."""
    if not CONTRACT_JSON.is_file():
        miss("route", rel(CONTRACT_JSON), "the merged contract isn't there, so no contract routes were listed")
        return None
    contract = json.loads(CONTRACT_JSON.read_text(encoding="utf-8"))
    in_yaml = set()
    for path in YAML_DIR.glob("*.yaml"):
        in_yaml.update(re.findall(r"^\s*operationId:\s*(\S+)", path.read_text(encoding="utf-8"), re.M))
    in_json = {
        op.get("operationId")
        for item in contract["paths"].values()
        for m, op in item.items()
        if m in METHODS
    }
    if in_yaml != in_json:
        miss(
            "route",
            rel(CONTRACT_JSON),
            "the merged contract is out of date against api/client/*.yaml (only in yaml: %s; only in json: %s); "
            "run cargo run -p wms-contract" % (sorted(in_yaml - in_json), sorted(in_json - in_yaml)),
        )
    return contract


def served_base(contract: Dict[str, Any]) -> str:
    """Where the contract's paths are served. The contract says in `servers`; the code that mounts the router must
    agree (witty-client-api's BASE_PATH, which wms-http nests the API under)."""
    base = (contract.get("servers") or [{"url": ""}])[0]["url"].rstrip("/")
    lib = CRATES / "witty-client-api/src/lib.rs"
    text = lib.read_text(encoding="utf-8") if lib.is_file() else ""
    code = re.search(r'pub const BASE_PATH:\s*&str\s*=\s*"([^"]*)"', text)
    if code and code.group(1).rstrip("/") != base:
        miss("route", rel(lib), "BASE_PATH %r differs from the contract's server %r" % (code.group(1), base))
    return base


def scan_routes(contract: Dict[str, Any], base: str, lines: Dict[str, str]) -> None:
    for path, item in contract["paths"].items():
        for method in METHODS:
            op = item.get(method)
            if not isinstance(op, dict):
                continue
            op_id = op.get("operationId", "")
            extra: Dict[str, Any] = {"operationId": op_id}
            if op.get("x-witty-status"):
                extra["status"] = op["x-witty-status"]
            if op.get("x-witty-auth"):
                extra["auth"] = op["x-witty-auth"]
            where = lines.get("op:" + op_id, rel(CONTRACT_JSON))
            add("route", "%s %s" % (method.upper(), normal_path(base + path)), where, **extra)


# Routes the Rust code registers itself. A `.route("/path", routing::post(` call adds one; whatever `.nest(BASE_PATH, x)`
# wraps is served under the base.
ROUTE_CALL = re.compile(r'\.route\(\s*"([^"]+)"\s*,\s*(?:routing::)?(\w+)\(')
ROUTE_METHODS = {"get": "GET", "post": "POST", "put": "PUT", "patch": "PATCH", "delete": "DELETE", "any": "ANY"}


def scan_outside_routes(base: str) -> None:
    keys = {e["key"] for e in ENTRIES if e["kind"] == "route"}
    folders = [CRATES / "wms-http/src", CRATES / "wms-web/src", CRATES / "wms-server/src", CRATES / "wms-api/src"]
    for path, text in rust_files():
        if not any(folder in path.parents for folder in folders) or path.name.endswith(".generated.rs"):
            continue
        code = code_only(text)
        nested = re.search(r"\.nest\(\s*BASE_PATH\b", code)
        for m in ROUTE_CALL.finditer(code):
            verb = ROUTE_METHODS.get(m.group(2))
            if verb is None:
                miss("route", "%s:%d" % (rel(path), line_of(code, m.start())), "route with an unknown method helper " + m.group(2))
                continue
            # Routes written before the nest call are the API's own, under the base.
            under_base = bool(nested) and m.start() < nested.start()
            full = normal_path((base if under_base else "") + m.group(1))
            key = "%s %s" % (verb, full)
            if key in keys:
                continue
            keys.add(key)
            extra: Dict[str, Any] = {"outsideContract": True}
            if "{*" in m.group(1):
                extra["wildcard"] = True
            add("route", key, "%s:%d" % (rel(path), line_of(code, m.start())), **extra)
        # What answers every address that nothing else did: the web app's files and its index page.
        fallback = re.search(r"\.fallback\(\s*pages::answer\s*\)", code)
        if fallback:
            add(
                "route",
                "GET /{}",
                "%s:%d" % (rel(path), line_of(code, fallback.start())),
                outsideContract=True,
                wildcard=True,
                fallback=True,
                note="the web app's files, else its index page; HEAD too; /api/* that isn't a route is a 404 problem",
            )


def scan_events(contract: Dict[str, Any], lines: Dict[str, str]) -> None:
    """The live events: the contract's EventKind, and which core change each one comes from."""
    kinds = contract["components"]["schemas"]["EventKind"]["enum"]
    where = lines.get("schema:EventKind", rel(CONTRACT_JSON))
    # events.rs turns each `Change::X` into an `EventKind::Y`; the kinds are matched to changes by reading it.
    source = CRATES / "wms-http/src/events.rs"
    changes: Dict[str, List[str]] = {}
    if source.is_file():
        text = code_only(source.read_text(encoding="utf-8"))
        body = text[text.find("fn event(") :]
        parts = re.split(r"Change::", body)[1:]
        for part in parts:
            name = re.match(r"\w+", part)
            kind = re.search(r"EventKind::(\w+)", part)
            if name and kind:
                changes.setdefault(kind.group(1).lower(), []).append(name.group(0))
    else:
        miss("event", rel(source), "wms-http's events.rs isn't there")
    for kind in kinds:
        extra: Dict[str, Any] = {"stream": "GET /api/v2/events (server-sent events)"}
        if kind in changes:
            extra["fromChange"] = changes[kind]
        add("event", kind, where, **extra)
    for kind in changes:
        if kind not in kinds:
            miss("event", rel(source), "EventKind::%s is sent but isn't in the contract's list" % kind)


def scan_settings(contract: Dict[str, Any], lines: Dict[str, str]) -> None:
    """Settings as the API names them, then config.toml's keys, then keys only the settings table keeps."""
    schemas = contract["components"]["schemas"]
    settings = schemas["Settings"]["properties"]
    change = schemas.get("SettingsChange", {}).get("properties", {})

    # The names the settings table uses, from the constants in wms-core's settings.rs: `const SERVER_NAME: &str =
    # "server-name"`. Each is matched to the API name by turning SERVER_NAME into serverName.
    core = CRATES / "wms-core/src/settings.rs"
    text = core.read_text(encoding="utf-8")
    stored: Dict[str, Tuple[str, int]] = {}
    for m in re.finditer(r'^(?:pub(?:\([^)]*\))?\s+)?const\s+([A-Z][A-Z0-9_]*):\s*&str\s*=\s*"([^"]+)";', text, re.M):
        stored[camel(m.group(1))] = (m.group(2), line_of(text, m.start()))
    used = set()
    for name in sorted(set(settings) | set(change)):
        extra: Dict[str, Any] = {"readable": name in settings, "writable": name in change}
        prop = settings.get(name) or change.get(name) or {}
        if "$ref" in prop:
            extra["type"] = prop["$ref"].rsplit("/", 1)[-1]
        elif prop.get("type"):
            extra["type"] = prop["type"]
        if name in stored:
            extra["storedAs"] = stored[name][0]
            used.add(name)
        elif name == "parentsPin" and "parentsPin" not in stored and "parentsPin" in change:
            extra["storedAs"] = stored.get("parentsPin", ("parents-pin", 0))[0]
        add("setting", name, lines.get("schema:Settings", rel(CONTRACT_JSON)), scope="api", **extra)

    # config.toml: the fields of `struct File`, spelled kebab-case.
    config = CRATES / "wms-config/src/lib.rs"
    ctext = config.read_text(encoding="utf-8")
    found = re.search(r"#\[serde\(([^)]*)\)\]\s*struct File\s*\{", ctext)
    if found:
        end = match_close(ctext, found.end() - 1)
        rename = re.search(r'rename_all\s*=\s*"([^"]+)"', found.group(1))
        if not rename or rename.group(1) != "kebab-case":
            miss("setting", rel(config), "config.toml fields aren't kebab-case any more; names may be wrong")
        for m in re.finditer(r"^\s*(\w+):\s*Option<", ctext[found.end() : end], re.M):
            line = line_of(ctext, found.end() + m.start())
            add("setting", "config:" + kebab(m.group(1)), "%s:%d" % (rel(config), line), scope="config-file")
    else:
        miss("setting", rel(config), "couldn't find config.toml's `struct File`")

    # Keys only the settings table keeps: the leftover constants, and every `*_SETTING` constant of other crates.
    seen = set()
    for name, (key, number) in sorted(stored.items()):
        if name not in used and name not in ("parentsPin",) and key not in seen:
            seen.add(key)
            add("setting", "stored:" + key, "%s:%d" % (rel(core), number), scope="stored")
    if "parentsPin" in stored:
        add("setting", "stored:" + stored["parentsPin"][0], "%s:%d" % (rel(core), stored["parentsPin"][1]), scope="stored")
    for path, rtext in rust_files():
        code = code_only(rtext)
        for m in re.finditer(r'const\s+([A-Z_]*SETTING):\s*&str\s*=\s*"([^"]+)"', code):
            if "stored:" + m.group(2) not in {e["key"] for e in ENTRIES if e["kind"] == "setting"}:
                add("setting", "stored:" + m.group(2), "%s:%d" % (rel(path), line_of(code, m.start())), scope="stored")
        for m in re.finditer(r"INSERT (?:OR IGNORE )?INTO settings \(key, value\) VALUES \('([^']+)'", code):
            key = "stored:" + m.group(1)
            if key not in {e["key"] for e in ENTRIES if e["kind"] == "setting"}:
                add("setting", key, "%s:%d" % (rel(path), line_of(code, m.start())), scope="stored")


def scan_contract_jobs(contract: Dict[str, Any], lines: Dict[str, str]) -> None:
    job = contract["components"]["schemas"].get("Job", {})
    for name in job.get("enum", []):
        add("job", name, lines.get("schema:Job", rel(CONTRACT_JSON)), sources=["contract Job (POST /tasks)"])


# ---------------------------------------------------------------------------------------------------------------------
# The database: tables and columns
# ---------------------------------------------------------------------------------------------------------------------


def unquote(name: str) -> str:
    return name.strip().strip('"`[]\'')


def strip_sql_comments(sql: str) -> str:
    """Takes out `-- ...` comments but leaves the newlines, so statement lines stay right."""
    return re.sub(r"--[^\n]*", "", sql)


def sql_statements(sql: str) -> List[Tuple[int, str]]:
    """(line of the first character, statement) for each `;`-ended statement."""
    out, start, depth, i, quote = [], 0, 0, 0, None
    while i < len(sql):
        c = sql[i]
        if quote:
            if c == quote:
                quote = None
        elif c in "'\"":
            quote = c
        elif c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        elif c == ";" and depth == 0:
            out.append((start, sql[start:i]))
            start = i + 1
        i += 1
    if sql[start:].strip():
        out.append((start, sql[start:]))
    result = []
    for begin, statement in out:
        stripped = statement.lstrip()
        offset = begin + (len(statement) - len(stripped))
        result.append((line_of(sql, offset), stripped.strip()))
    return result


CONSTRAINT_WORDS = ("PRIMARY", "UNIQUE", "CHECK", "FOREIGN", "CONSTRAINT")


class Schema:
    """The tables as the migrations leave them, applied in order."""

    def __init__(self) -> None:
        # name -> {"where": str, "columns": {name: (type, where, definition)}, "virtual": bool}
        self.tables: Dict[str, Dict[str, Any]] = {}

    def apply(self, file_label: str, line0: int, statement: str, base_line: int) -> None:
        where = "%s:%d" % (file_label, base_line + line0 - 1)
        create = re.match(
            r"CREATE\s+(VIRTUAL\s+|TEMP\s+|TEMPORARY\s+)?TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?([\w\".`\[\]]+)\s*(USING\s+(\w+)\s*)?\(",
            statement,
            re.I | re.S,
        )
        if create:
            name = unquote(create.group(2))
            open_at = create.end() - 1
            close = match_close(statement, open_at)
            body = statement[open_at + 1 : close]
            table: Dict[str, Any] = {
                "where": where,
                "columns": {},
                "virtual": bool(create.group(1) and "VIRTUAL" in create.group(1).upper()),
                "temporary": bool(create.group(1) and "TEMP" in create.group(1).upper()),
            }
            if create.group(4):
                table["using"] = create.group(4).lower()
            for part in split_top(body):
                first = re.match(r"[^\s(]+", part)
                if not first:
                    continue
                word = first.group(0)
                if word.upper() in CONSTRAINT_WORDS:
                    continue
                if table["virtual"] and ("=" in part.split()[0] or "=" in part and "(" not in part.split()[0] and " " not in part.strip()):
                    # An fts5 option such as content='' is not a column.
                    continue
                kind = re.match(r"\S+\s+([A-Za-z]+)", part)
                table["columns"][unquote(word)] = (kind.group(1).upper() if kind else "", where, " ".join(part.split()))
            self.tables[name] = table
            return
        alter = re.match(r"ALTER\s+TABLE\s+([\w\".`\[\]]+)\s+(.*)$", statement, re.I | re.S)
        if alter:
            name, rest = unquote(alter.group(1)), alter.group(2).strip()
            table = self.tables.get(name)
            if table is None:
                miss("table", where, "ALTER TABLE on %s, which was not created earlier in the scanned files" % name)
                return
            added = re.match(r"ADD\s+(?:COLUMN\s+)?([\w\"`\[\]]+)\s*(.*)$", rest, re.I | re.S)
            dropped = re.match(r"DROP\s+(?:COLUMN\s+)?([\w\"`\[\]]+)", rest, re.I)
            renamed = re.match(r"RENAME\s+COLUMN\s+([\w\"`\[\]]+)\s+TO\s+([\w\"`\[\]]+)", rest, re.I)
            retable = re.match(r"RENAME\s+TO\s+([\w\"`\[\]]+)", rest, re.I)
            if added:
                kind = re.match(r"([A-Za-z]+)", added.group(2))
                table["columns"][unquote(added.group(1))] = (
                    kind.group(1).upper() if kind else "",
                    where,
                    " ".join((added.group(1) + " " + added.group(2)).split()),
                )
            elif renamed:
                old, new = unquote(renamed.group(1)), unquote(renamed.group(2))
                if old in table["columns"]:
                    table["columns"][new] = table["columns"].pop(old)
            elif dropped and not rest.upper().startswith("DROP CONSTRAINT"):
                table["columns"].pop(unquote(dropped.group(1)), None)
            elif retable:
                self.tables[unquote(retable.group(1))] = self.tables.pop(name)
            else:
                miss("table", where, "an ALTER TABLE form that isn't read: " + " ".join(statement.split())[:100])
            return
        drop = re.match(r"DROP\s+TABLE\s+(?:IF\s+EXISTS\s+)?([\w\".`\[\]]+)", statement, re.I)
        if drop:
            self.tables.pop(unquote(drop.group(1)), None)


def scan_database() -> None:
    schema = Schema()
    # Each crate keeps its own migrations folder, applied in file-name order. Folders go in crate order, which is how
    # they're independent: a crate only alters tables of the core's, and the core's go first.
    folders = sorted(CRATES.glob("*/migrations"), key=lambda p: (p.parent.name != "wms-db", p.parent.name))
    for folder in folders:
        for path in sorted(folder.glob("*.sql")):
            text = strip_sql_comments(path.read_text(encoding="utf-8"))
            for line, statement in sql_statements(text):
                schema.apply(rel(path), line, statement, 1)
    # Tables a crate makes from SQL inside its Rust code (the diagnostics area's STEPS, for one).
    for path, text in rust_files():
        for m in re.finditer(r'"((?:[^"\\]|\\.)*?CREATE\s+(?:VIRTUAL\s+)?TABLE(?:[^"\\]|\\.)*)"', text, re.S | re.I):
            sql = strip_sql_comments(m.group(1).replace('\\"', '"').replace("\\n", "\n"))
            base = line_of(text, m.start(1))
            for line, statement in sql_statements(sql):
                if re.match(r"CREATE|ALTER|DROP", statement, re.I):
                    schema.apply(rel(path), line, statement, base)
    for name, table in sorted(schema.tables.items()):
        extra: Dict[str, Any] = {}
        for flag in ("virtual", "temporary"):
            if table[flag]:
                extra[flag] = True
        if "using" in table:
            extra["using"] = table["using"]
        add("table", name, table["where"], **extra)
        for column, (kind, where, definition) in table["columns"].items():
            add("column", "%s.%s" % (name, column), where, type=kind, definition=definition)


# ---------------------------------------------------------------------------------------------------------------------
# Command line: clap derives read from the source, and the few flags that are read by hand
# ---------------------------------------------------------------------------------------------------------------------


class Item:
    """A struct or enum that derives one of clap's traits."""

    def __init__(self, kind: str, name: str, crate: str, path: pathlib.Path, text: str, line: int, attrs: str, body: str,
                 derives: str = ""):
        self.kind, self.name, self.crate, self.path, self.line = kind, name, crate, path, line
        self.derives = derives
        self.text, self.attrs, self.body = text, attrs, body


def parse_attrs(text: str, at: int) -> Tuple[List[Tuple[str, str]], int]:
    """Reads `#[name(args)]` attributes (and skips doc comments) from `at`. Returns them and where they ended."""
    attrs: List[Tuple[str, str]] = []
    i = at
    while True:
        m = re.compile(r"\s*(?://[^\n]*\n\s*)*").match(text, i)
        i = m.end() if m else i
        if text.startswith("#[", i):
            end = match_close(text, i + 1)
            if end < 0:
                break
            inner = text[i + 2 : end]
            head = re.match(r"(\w+)\s*(?:\((.*)\))?\s*$", inner, re.S)
            if head:
                attrs.append((head.group(1), head.group(2) or ""))
            i = end + 1
        else:
            break
    return attrs, i


def attr_args(args: str) -> Dict[str, Any]:
    """`long = "x", env = "Y", hide` as {"long": "x", "env": "Y", "hide": True}."""
    out: Dict[str, Any] = {}
    for part in split_top(args):
        key, eq, value = part.partition("=")
        key = key.strip()
        out[key] = value.strip().strip("\"'") if eq else True
    return out


def clap_items() -> Dict[str, List[Item]]:
    """Every clap struct or enum, by name (a name can be in several crates)."""
    items: Dict[str, List[Item]] = {}
    for path, text in rust_files():
        crate = path.relative_to(CRATES).parts[0]
        for derive in re.finditer(r"#\[derive\(([^\]]*)\)\]", text):
            if not re.search(r"\b(?:clap::)?(Parser|Args|Subcommand)\b", derive.group(1)):
                continue
            attrs, at = parse_attrs(text, derive.end())
            head = re.compile(r"(?:pub(?:\([^)]*\))?\s+)?(struct|enum)\s+(\w+)\s*(?:<[^>]*>)?\s*\{").match(text, at)
            if not head:
                continue
            end = match_close(text, head.end() - 1)
            # Attributes between the derive and the item, such as #[command(name = "...")], are the item's own.
            joined = " ".join("%s(%s)" % a for a in attrs)
            items.setdefault(head.group(2), []).append(
                Item(head.group(1), head.group(2), crate, path, text, line_of(text, derive.start()), joined, text[head.end() : end], derive.group(1))
            )
    return items


class Member:
    """One field of a struct, or one variant of an enum, with its attributes."""

    def __init__(self, name: str, ty: str, attrs: List[Tuple[str, str]], line: int, inline: Optional[str] = None):
        self.name, self.ty, self.attrs, self.line, self.inline = name, ty, attrs, line, inline
        self.arg: Dict[str, Any] = {}
        self.command: Dict[str, Any] = {}
        for attr, args in attrs:
            if attr == "arg":
                self.arg.update(attr_args(args))
            elif attr in ("command", "clap"):
                self.command.update(attr_args(args))


def members(item: Item, body: Optional[str] = None, body_offset: Optional[int] = None) -> List[Member]:
    """The fields (struct) or variants (enum) of a body, in order."""
    text = item.body if body is None else body
    base_line = line_of(item.text, item.text.find(item.body)) if body_offset is None else body_offset
    out: List[Member] = []
    i = 0
    while i < len(text):
        attrs, i = parse_attrs(text, i)
        if i >= len(text):
            break
        # One declaration runs to the next comma outside brackets.
        depth, j = 0, i
        while j < len(text):
            c = text[j]
            if c == '"':
                j += 1
                while j < len(text) and text[j] != '"':
                    j += 2 if text[j] == "\\" else 1
            elif c in "([{<":
                depth += 1
            elif c in ")]}>" and not (c == ">" and text[j - 1] == "-"):
                depth -= 1
            elif c == "," and depth == 0:
                break
            j += 1
        decl = text[i:j].strip()
        line = base_line + text.count("\n", 0, i)
        i = j + 1
        if not decl:
            continue
        if item.kind == "struct":
            field = re.match(r"(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*(.+)$", decl, re.S)
            if field:
                out.append(Member(field.group(1), field.group(2).strip(), attrs, line))
        else:
            variant = re.match(r"(\w+)\s*(.*)$", decl, re.S)
            if variant:
                rest = variant.group(2).strip()
                if rest.startswith("("):
                    out.append(Member(variant.group(1), rest[1:-1].strip(), attrs, line))
                elif rest.startswith("{"):
                    out.append(Member(variant.group(1), "", attrs, line, inline=rest[1:-1]))
                else:
                    out.append(Member(variant.group(1), "", attrs, line))
    return out


def type_name(ty: str) -> Tuple[str, str]:
    """(crate hint, name) of the type inside Box<>, Option<> and Vec<>: `Box<wms_diag::doctor::DoctorArgs>` is
    ("wms-diag", "DoctorArgs")."""
    ty = ty.strip()
    while True:
        wrap = re.match(r"(?:Box|Option|Vec)\s*<(.*)>$", ty, re.S)
        if not wrap:
            break
        ty = wrap.group(1).strip()
    parts = ty.split("::")
    hint = parts[0].replace("_", "-") if len(parts) > 1 and parts[0].startswith("wms_") else ""
    return hint, parts[-1].strip()


class Cli:
    """Walks the clap types from a binary's root and lists its flags and commands."""

    def __init__(self, binary: str, items: Dict[str, List[Item]], emit_extra: Dict[str, Any]):
        self.binary, self.items, self.extra = binary, items, emit_extra
        self.seen: set = set()
        self.global_flags: set = set()

    def find(self, ty: str, home: str) -> Optional[Item]:
        hint, name = type_name(ty)
        candidates = self.items.get(name, [])
        for want in (hint, home):
            for c in candidates:
                if want and c.crate == want:
                    return c
        return candidates[0] if len(candidates) == 1 else None

    def emit(self, key: str, where: str, **extra: Any) -> None:
        if key in self.seen:
            return
        self.seen.add(key)
        entry_extra = dict(self.extra)
        entry_extra.update(extra)
        add("flag", key, where, **entry_extra)

    def flag_of(self, m: Member, path: List[str], item: Item) -> None:
        """One field that is a flag (it has `long` or `short`); anything else is a positional argument."""
        arg = m.arg
        long_name = arg.get("long")
        if long_name is True:
            long_name = kebab(m.name).lstrip("-")
        short = arg.get("short")
        if short is True:
            short = m.name[0]
        where = "%s:%d" % (rel(item.path), m.line)
        if long_name:
            is_global = bool(arg.get("global"))
            if not path and is_global:
                self.global_flags.add(long_name)
            elif path and long_name in self.global_flags:
                return  # The same global flag again, flattened into a command.
            key = " ".join([self.binary] + path + ["--" + long_name])
            extra: Dict[str, Any] = {"flag": "--" + long_name}
            if path:
                extra["command"] = " ".join(path)
            if short:
                extra["short"] = "-" + short
            if arg.get("env") and arg["env"] is not True:
                extra["env"] = arg["env"]
            if arg.get("hide"):
                extra["hidden"] = True
            if is_global:
                extra["global"] = True
            extra["value"] = "none" if re.match(r"bool$", m.ty.strip()) else m.ty.strip()
            self.emit(key, where, **extra)
        elif short:
            key = " ".join([self.binary] + path + ["-" + short])
            self.emit(key, where, flag="-" + short, command=" ".join(path) if path else None)

    def walk_struct(self, item: Item, path: List[str], mems: Optional[List[Member]] = None) -> None:
        for m in mems if mems is not None else members(item):
            if "skip" in m.arg:
                continue
            if m.command.get("flatten"):
                inner = self.find(m.ty, item.crate)
                if inner:
                    self.walk_struct(inner, path)
                else:
                    miss("flag", "%s:%d" % (rel(item.path), m.line), "flattened type %s wasn't found" % m.ty)
            elif m.command.get("subcommand"):
                inner = self.find(m.ty, item.crate)
                if inner:
                    self.walk_enum(inner, path)
                else:
                    miss("flag", "%s:%d" % (rel(item.path), m.line), "subcommand type %s wasn't found" % m.ty)
            elif "long" in m.arg or "short" in m.arg:
                self.flag_of(m, path, item)

    def walk_enum(self, item: Item, path: List[str]) -> None:
        for v in members(item):
            name = v.command.get("name")
            name = name if isinstance(name, str) else kebab(v.name)
            sub = path + [name]
            extra: Dict[str, Any] = {"subcommand": True, "command": " ".join(sub)}
            if v.command.get("hide"):
                extra["hidden"] = True
            self.emit(" ".join([self.binary] + sub), "%s:%d" % (rel(item.path), v.line), **extra)
            if v.inline is not None:
                # `Name { #[arg(...)] field: Type, ... }`: its fields are read like a struct's.
                fields = Item("struct", v.name, item.crate, item.path, item.text, v.line, "", v.inline)
                self.walk_struct(fields, sub, members(fields, v.inline, v.line))
            elif v.ty:
                inner = self.find(v.ty, item.crate)
                if inner is None:
                    miss("flag", "%s:%d" % (rel(item.path), v.line), "type %s of command %s wasn't found" % (v.ty, name))
                elif v.command.get("subcommand") or inner.kind == "enum":
                    self.walk_enum(inner, sub)
                else:
                    self.walk_struct(inner, sub)

    def walk_root(self, root: Item) -> None:
        name = re.search(r'name\s*=\s*"([^"]+)"', root.attrs)
        if name and name.group(1) != self.binary:
            miss("flag", rel(root.path), "the clap name %r differs from the binary %r" % (name.group(1), self.binary))
        # `#[command(version)]` gives -V and --version.
        if re.search(r"\bversion\b", root.attrs) and "disable_version_flag" not in root.attrs:
            self.emit(self.binary + " --version", "%s:%d" % (rel(root.path), root.line), flag="--version", short="-V")
        self.walk_struct(root, [])


def hand_arms(path: pathlib.Path, function: str) -> List[Tuple[List[str], int]]:
    """The string literals of each `"a" | "b" =>` arm of a hand-written parser, with the line. Used where flags are
    read without clap."""
    text = path.read_text(encoding="utf-8")
    found = re.search(r"fn\s+%s\b[^{]*\{" % re.escape(function), text)
    if not found:
        miss("flag", rel(path), "hand-written parser `%s` wasn't found" % function)
        return []
    body_start = found.end() - 1
    body = text[body_start : match_close(text, body_start) + 1]
    arms = []
    for m in re.finditer(r'^\s*((?:"[^"\n]+"\s*\|\s*)*"[^"\n]+")\s*(?:=>|if\b)', body, re.M):
        names = re.findall(r'"([^"\n]+)"', m.group(1))
        arms.append((names, line_of(text, body_start + m.start())))
    for m in re.finditer(r'starts_with\("(\w[\w-]*)"\)', body):
        arms.append(([m.group(1)], line_of(text, body_start + m.start())))
    return arms


def scan_hand_flags(items: Dict[str, List[Item]]) -> None:
    """Flags that are read by hand: the uninstaller's, setup's and the ones the program takes before clap."""

    def dash(name: str) -> str:
        if name.startswith(("-", "/")):
            return name
        return ("-" if len(name) == 1 else "--") + name

    def put(binary: str, command: str, names: List[str], where: str, source: str) -> None:
        """One flag with its spellings: the one with a hyphen first, the rest are aliases."""
        flags = [dash(n) for n in names]
        main = next((f for f in flags if "-" in f[2:] and f.startswith("--")), flags[0])
        aliases = [f for f in flags if f != main]
        key = " ".join(x for x in (binary, command, main) if x)
        if any(e["key"] == key for e in ENTRIES):
            return
        extra: Dict[str, Any] = {"flag": main, "handParsed": True, "parser": source}
        if command:
            extra["command"] = command
        if aliases:
            extra["aliases"] = aliases
        add("flag", key, where, **extra)

    cli = CRATES / "wms-update/src/uninstall/cli.rs"
    if cli.is_file():
        # `wittymediaserver-uninstall`, and `wittymediaserver uninstall` which is the same code.
        for names, line in hand_arms(cli, "parse_args"):
            if names == ["uninstall"]:
                continue
            for binary, command in (("wittymediaserver-uninstall", ""), ("wittymediaserver", "uninstall")):
                put(binary, command, names, "%s:%d" % (rel(cli), line), "uninstall::parse_args")
        for names, line in hand_arms(cli, "intercept"):
            command = [n for n in names if n.strip("-/") == "uninstall"]
            if command:
                key = "wittymediaserver uninstall"
                if not any(e["key"] == key for e in ENTRIES):
                    add("flag", key, "%s:%d" % (rel(cli), line), subcommand=True, command="uninstall", aliases=[n for n in names if n != "uninstall"], handParsed=True)
            else:
                put("wittymediaserver", "", names, "%s:%d" % (rel(cli), line), "uninstall::intercept")
    post = CRATES / "wms-update/src/post_update.rs"
    if post.is_file():
        # `wittymediaserver setup ...`: its arguments are handed to this parser as they are.
        for names, line in hand_arms(post, "parse_setup"):
            put("wittymediaserver", "setup", names, "%s:%d" % (rel(post), line), "post_update::parse_setup")
    # The flag the media code gives the program when it starts itself as a helper for a child process.
    proc = CRATES / "wms-media/src/proc.rs"
    if proc.is_file():
        m = re.search(r'pub const FLAG:\s*&str\s*=\s*"(--[\w-]+)"', proc.read_text(encoding="utf-8"))
        if m:
            text = proc.read_text(encoding="utf-8")
            put("wittymediaserver", "", [m.group(1)], "%s:%d" % (rel(proc), line_of(text, m.start())), "wms_media::child_shim")
    # The contract generator is a developer tool: its one flag is read from `std::env::args()`.
    gen = CRATES / "wms-contract/src/main.rs"
    if gen.is_file():
        text = gen.read_text(encoding="utf-8")
        for m in re.finditer(r'args\(\)\.any\(\|\w+\|\s*\w+\s*==\s*"(--[\w-]+)"\)', text):
            add("flag", "wms-contract " + m.group(1), "%s:%d" % (rel(gen), line_of(text, m.start())), flag=m.group(1), handParsed=True, devTool=True)


def binaries() -> List[Tuple[str, pathlib.Path]]:
    """(binary name, source file) of every program: `[[bin]]` tables, and src/main.rs and src/bin/*.rs of a crate."""
    found: Dict[str, pathlib.Path] = {}
    for manifest in sorted(CRATES.glob("*/Cargo.toml")):
        crate = manifest.parent
        text = manifest.read_text(encoding="utf-8")
        for m in re.finditer(r'\[\[bin\]\]\s*\nname\s*=\s*"([^"]+)"(?:\s*\npath\s*=\s*"([^"]+)")?', text):
            found[m.group(1)] = crate / (m.group(2) or "src/main.rs")
        pkg = re.search(r'^\[package\]\s*\nname\s*=\s*"([^"]+)"', text, re.M)
        if pkg and (crate / "src/main.rs").is_file() and not any(p == crate / "src/main.rs" for p in found.values()):
            found[pkg.group(1)] = crate / "src/main.rs"
        for extra in sorted((crate / "src/bin").glob("*.rs")) if (crate / "src/bin").is_dir() else []:
            if not any(p == extra for p in found.values()):
                found[extra.stem] = extra
    return sorted(found.items())


def scan_flags() -> None:
    items = clap_items()
    for binary, source in binaries():
        text = source.read_text(encoding="utf-8")
        # The root is the type that derives `Parser`: in the binary's own file, else in its crate (the tray keeps its
        # in driver.rs).
        crate = source.relative_to(CRATES).parts[0]
        parsers = [c for cs in items.values() for c in cs if c.crate == crate and re.search(r"\bParser\b", c.derives)]
        root = next((c for c in parsers if c.path == source), parsers[0] if len(parsers) == 1 else None)
        if root is None:
            # A binary with no clap parser; its flags are the hand-written ones, found below.
            continue
        Cli(binary, items, {}).walk_root(root)
    scan_hand_flags(items)


# ---------------------------------------------------------------------------------------------------------------------
# Environment variables
# ---------------------------------------------------------------------------------------------------------------------

ENV_NAME = r'"([A-Za-z][A-Za-z0-9_]*)"'
# The ways the code reads a variable: std::env::var("X"), var_os("X"), a lookup closure var("X"), the config crate's
# Environment (env.var("X"), is_on, path), and clap's env = "X".
READS = [
    ("clap env", re.compile(r'\benv\s*=\s*"([A-Z][A-Z0-9_]*)"')),
    ("var", re.compile(r'\bvar(?:_os)?\(\s*"([A-Za-z][A-Za-z0-9_]*)"')),
    ("environment", re.compile(r'\.(?:is_on|path|contains_key)\(\s*"([A-Z][A-Z0-9_]+)"')),
]
SETS = re.compile(r'\.env\(\s*"([A-Z][A-Z0-9_]+)"')
# `var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })`
CFG_VAR = re.compile(r'\bvar(?:_os)?\(\s*if\s+cfg!\([^)]*\)\s*\{\s*"(\w+)"\s*\}\s*else\s*\{\s*"(\w+)"\s*\}')
# `either("HTTP_PROXY", "http_proxy")` looks up two spellings.
EITHER = re.compile(r'\beither\(\s*"(\w+)"\s*,\s*"(\w+)"')
LOOP_VARS = re.compile(r'for\s+var\s+in\s*\[([^\]]*)\]')
CONST_NAME = re.compile(r'\bconst\s+(\w+):\s*&str\s*=\s*"((?:WITTY|WMS)_[A-Z0-9_]+)"')
# Variables cargo itself gives a build, which are not the server's.
BUILD_ONLY = ("CARGO_", "OUT_DIR", "RUSTC")


def scan_env() -> None:
    seen: Dict[str, Dict[str, Any]] = {}

    def note(name: str, where: str, how: str, direction: str = "read") -> None:
        if name.startswith(BUILD_ONLY):
            return
        entry = seen.get(name)
        if entry is None:
            seen[name] = {"where": where, "via": [how], "direction": direction}
        else:
            if how not in entry["via"]:
                entry["via"].append(how)
            if direction == "read":
                entry["direction"] = "read"

    for path, text in rust_files():
        code = code_only(text)
        label = rel(path)
        at = lambda m, i=0: "%s:%d" % (label, line_of(code, m.start(i)))  # noqa: E731
        consts = {m.group(1): m.group(2) for m in CONST_NAME.finditer(code)}
        for how, pattern in READS:
            for m in pattern.finditer(code):
                note(m.group(1), at(m, 1), how)
        for m in CFG_VAR.finditer(code):
            for g in (1, 2):
                note(m.group(g), at(m, g), "var")
        for m in EITHER.finditer(code):
            for g in (1, 2):
                note(m.group(g), at(m, g), "var")
        for m in LOOP_VARS.finditer(code):
            for name in re.findall(r'"(\w+)"', m.group(1)):
                note(name, at(m), "var in a loop")
        for m in SETS.finditer(code):
            note(m.group(1), at(m, 1), "set for a child", "set")
        # A variable named by a constant: `const VARIABLE: &str = "WITTY_PROFILE"` and `var(VARIABLE)`.
        for m in re.finditer(r"\bvar(?:_os)?\(\s*([A-Z][A-Z0-9_]*)\s*\)", code):
            if m.group(1) in consts:
                note(consts[m.group(1)], at(m, 1), "var through a constant")
        # Any other WITTY_/WMS_ name that is only mentioned in code is listed, so no setting is lost.
        for m in CONST_NAME.finditer(code):
            note(m.group(2), at(m, 2), "constant", "mentioned")
    for name in sorted(seen):
        entry = seen[name]
        extra: Dict[str, Any] = {}
        if entry["where"].split(":")[0].endswith("build.rs"):
            extra["buildTime"] = True  # read when the program is built, not when it runs
        add("env", name, entry["where"], via=sorted(entry["via"]), direction=entry["direction"], **extra)


# ---------------------------------------------------------------------------------------------------------------------
# Module Host API
# ---------------------------------------------------------------------------------------------------------------------


def find_witty_api(given: Optional[str]) -> Optional[pathlib.Path]:
    """The checkout of the WittyMediaSDK repository at the revision the workspace pins, which has witty-api's host.rs."""
    if given:
        p = pathlib.Path(given)
        for candidate in (p / "crates/witty-api/src/host.rs", p / "host.rs", p):
            if candidate.is_file():
                return candidate
        return None
    rev = re.search(r'witty-api\s*=\s*\{[^}]*rev\s*=\s*"([0-9a-f]+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    if not rev:
        return None
    home = pathlib.Path(os.environ.get("CARGO_HOME", pathlib.Path.home() / ".cargo"))
    for checkout in sorted((home / "git" / "checkouts").glob("wittymediasdk-*")):
        for short in (rev.group(1)[:7], rev.group(1)):
            host = checkout / short / "crates/witty-api/src/host.rs"
            if host.is_file():
                return host
    # Not built here (CI's ledger check builds nothing): fetch that one file at the commit Cargo.lock pins, so the
    # inventory is the same wherever it runs.
    lock = re.search(r"git\+https://github\.com/wittywilla/WittyMediaSDK[^\"#]*#([0-9a-f]{40})",
                     (ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    if not lock:
        return None
    import tempfile
    import urllib.request
    target = pathlib.Path(tempfile.gettempdir()) / f"witty-api-host-{lock.group(1)}.rs"
    if not target.is_file():
        url = f"https://raw.githubusercontent.com/wittywilla/WittyMediaSDK/{lock.group(1)}/crates/witty-api/src/host.rs"
        try:
            with urllib.request.urlopen(url, timeout=30) as answer:
                target.write_bytes(answer.read())
        except OSError:
            return None
    return target


def scan_hostcalls(given: Optional[str]) -> None:
    host = find_witty_api(given)
    if host is None:
        miss(
            "hostcall",
            "Cargo.toml",
            "the WittyMediaSDK source at the pinned revision is neither in cargo's git cache nor reachable on GitHub, so "
            "no Host API operations were listed; pass --module-src",
        )
        return
    text = host.read_text(encoding="utf-8")
    # The operations: `pub const NAME: Operation = Operation { id: "hello", method: "GET", path: "/v1/hello", ... }`.
    ops: Dict[str, Dict[str, Any]] = {}
    for m in re.finditer(r"pub const (\w+): Operation = Operation \{(.*?)\};", text, re.S):
        fields = dict(re.findall(r'(\w+):\s*"([^"]*)"', m.group(2)))
        status = re.search(r"status:\s*(\d+)", m.group(2))
        if "id" in fields:
            ops[fields["id"]] = {
                "method": fields.get("method", ""),
                "path": fields.get("path", ""),
                "capability": fields.get("capability", ""),
                "since": fields.get("since", ""),
                "status": int(status.group(1)) if status else None,
                "line": line_of(text, m.start()),
            }
    listed = re.search(r"pub const OPERATIONS:[^=]*=\s*&\[(.*?)\];", text, re.S)
    if listed:
        const_ids = {m.group(1): re.search(r'id:\s*"(\w+)"', m.group(2)).group(1)  # type: ignore[union-attr]
                     for m in re.finditer(r"pub const (\w+): Operation = Operation \{(.*?)\};", text, re.S)}
        in_list = {const_ids.get(c) for c in re.findall(r"&(\w+)", listed.group(1))}
        for op in ops:
            if op not in in_list:
                miss("hostcall", "%s:%d" % (host, ops[op]["line"]), "operation %s is declared but isn't in OPERATIONS" % op)
    # The trait's methods: each default body says `not_answered("id")`, which names the wire id of the method.
    trait = re.search(r"pub trait HostApi\b[^{]*\{", text)
    method_ids: Dict[str, str] = {}
    if trait:
        body = text[trait.end() - 1 : match_close(text, trait.end() - 1)]
        for m in re.finditer(r"fn\s+(\w+)\s*\([^{]*\{[^}]*?not_answered\(\s*\"(\w+)\"\s*\)", body, re.S):
            method_ids[m.group(1)] = m.group(2)
    # What the server answers: the methods of `impl HostApi for ...` blocks in this repository.
    answered: Dict[str, str] = {}
    for path, code in rust_files():
        for impl in re.finditer(r"impl\s+(?:[\w:]*::)?HostApi\s+for\s+[^{]+\{", code):
            end = match_close(code, impl.end() - 1)
            for fn in re.finditer(r"\bfn\s+(\w+)\s*\(", code[impl.end() : end]):
                op_id = method_ids.get(fn.group(1))
                if op_id:
                    answered[op_id] = "%s:%d" % (rel(path), line_of(code, impl.end() + fn.start()))
    for op_id, op in sorted(ops.items()):
        extra = {
            "method": op["method"],
            "path": op["path"],
            "capability": op["capability"],
            "since": op["since"],
            "answered": op_id in answered,
        }
        if op_id in answered:
            extra["answeredAt"] = answered[op_id]
        add("hostcall", op_id, "%s:%d" % (host.as_posix().replace(str(pathlib.Path.home()), "~"), op["line"]), **extra)
    for op_id in answered:
        if op_id not in ops:
            miss("hostcall", answered[op_id], "the server answers %s, which the Host API doesn't declare" % op_id)


# ---------------------------------------------------------------------------------------------------------------------
# Jobs
# ---------------------------------------------------------------------------------------------------------------------


def scan_jobs() -> None:
    """Task kinds the server starts, the regular jobs, and the loops the server runs while it is up."""
    jobs: Dict[str, Dict[str, Any]] = {}
    for e in [e for e in ENTRIES if e["kind"] == "job"]:
        jobs[e["key"]] = e
    for path, text in rust_files():
        code = code_only(text)
        # Work the server shows in its list of tasks: `core.start_task("backup", title, ...)`.
        for m in re.finditer(r'\.start_task\(\s*(?:\n\s*)?"([\w-]+)"', code):
            where = "%s:%d" % (rel(path), line_of(code, m.start()))
            if m.group(1) in jobs:
                jobs[m.group(1)]["sources"].append("start_task at " + where)
            else:
                e = add("job", m.group(1), where, sources=["start_task"])
                jobs[m.group(1)] = e
    # The regular jobs of the core (`enum Job`).
    tasks = CRATES / "wms-core/src/tasks.rs"
    ttext = tasks.read_text(encoding="utf-8")
    found = re.search(r"pub enum Job\s*\{", ttext)
    if found:
        body = ttext[found.end() : match_close(ttext, found.end() - 1)]
        for m in re.finditer(r"^\s*(\w+),", code_only(body), re.M):
            name = m.group(1).lower()
            where = "%s:%d" % (rel(tasks), line_of(ttext, found.end() + m.start()))
            if name in jobs:
                jobs[name]["sources"].append("core::Job")
            else:
                jobs[name] = add("job", name, where, sources=["core::Job"])
    # Loops the server starts at start-up: `let schedule = tokio::spawn({ ... backups.serve() ... })`.
    server = CRATES / "wms-server/src"
    for path, text in rust_files():
        if server not in path.parents:
            continue
        code = code_only(text)
        for m in re.finditer(r"let\s+(\w+)\s*=\s*tokio::spawn\(", code):
            chunk = code[m.end() : m.end() + 400]
            runs = re.search(r"async move\s*\{\s*([\w.]+\.\w+)\(", chunk)
            add(
                "job",
                "service:" + m.group(1),
                "%s:%d" % (rel(path), line_of(code, m.start())),
                sources=["tokio::spawn in the server's start-up"],
                runs=runs.group(1) if runs else None,
            )
    # Spawns elsewhere are the crates' own background work (a sampler, a sweeper, a keeper); there is no id to list
    # them by, so they are counted.
    elsewhere: Dict[str, int] = {}
    for path, text in rust_files():
        if server in path.parents:
            continue
        crate = path.relative_to(CRATES).parts[0]
        count = len(re.findall(r"\btokio::spawn\(|\bthread::Builder::new\(\)|\bthread::spawn\(", code_only(text)))
        if count:
            elsewhere[crate] = elsewhere.get(crate, 0) + count
    if elsewhere:
        miss(
            "job",
            "crates/*",
            "background spawns inside library crates have no registered id and are not listed: "
            + ", ".join("%s=%d" % kv for kv in sorted(elsewhere.items())),
        )


# ---------------------------------------------------------------------------------------------------------------------
# Putting it together
# ---------------------------------------------------------------------------------------------------------------------


def head_sha() -> str:
    try:
        return subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def drop_empty(entry: Dict[str, Any]) -> Dict[str, Any]:
    """An entry without the extras that are None."""
    return {k: v for k, v in entry.items() if v is not None}


def build(module_src: Optional[str]) -> Dict[str, Any]:
    contract = load_contract()
    lines = yaml_lines()
    base = ""
    if contract is not None:
        base = served_base(contract)
        scan_routes(contract, base, lines)
        scan_events(contract, lines)
        scan_settings(contract, lines)
        scan_contract_jobs(contract, lines)
    scan_outside_routes(base or "/api/v2")
    scan_database()
    scan_flags()
    scan_env()
    scan_hostcalls(module_src)
    scan_jobs()
    entries = sorted((drop_empty(e) for e in ENTRIES), key=lambda e: (e["kind"], e["key"]))
    # One key must only be listed once per kind; a repeat is a bug in this script, so it is told.
    previous = None
    for e in entries:
        if previous and (previous["kind"], previous["key"]) == (e["kind"], e["key"]):
            miss(e["kind"], e["where"], "the key %r is listed twice (also at %s)" % (e["key"], previous["where"]))
        previous = e
    counts: Dict[str, int] = {}
    for e in entries:
        counts[e["kind"]] = counts.get(e["kind"], 0) + 1
    return {
        "generatedFrom": head_sha(),
        "servedBase": base,
        "entries": entries,
        "counts": dict(sorted(counts.items())),
        "misses": sorted(MISSES, key=lambda m: (m["kind"], m["where"], m["note"])),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Lists what the Rust server exposes, as JSON.")
    parser.add_argument("--out", metavar="FILE", help="write the JSON here instead of printing it")
    parser.add_argument("--module-src", metavar="DIR", help="the WittyMediaSDK checkout (or witty-api's host.rs) to read the Host API from")
    args = parser.parse_args()
    text = json.dumps(build(args.module_src), indent=2, sort_keys=False) + "\n"
    if args.out:
        pathlib.Path(args.out).write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
