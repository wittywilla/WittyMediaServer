#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""
go-inventory.py - the mechanical list of everything the Go server exposes.

Why it exists
    0.10.0 has no Go left in the server. Before the Go directories are deleted, this
    script lists every route, setting, table, column, flag, environment variable, host
    call, background job and live event the Go code has, so each can be matched, one
    by one, against the Rust rewrite. A missed entry is a feature that could vanish
    without anyone noticing.

How to use it
    python3 scripts/rust/go-inventory.py            writes docs/plans/GO-INVENTORY.json
    python3 scripts/rust/go-inventory.py --check    rebuilds it in memory, and fails (exit 1)
                                                    if the file on disk is different

    Only Python's standard library is used. Go is never built or run: the source is
    read as text. The output is the same every time for the same source (everything is
    sorted, nothing depends on the clock or the machine), apart from "generatedFrom",
    which is the commit the script ran on. --check ignores that one field, because
    committing the file changes HEAD.

How it reads Go
    A small lexer (mask_go) blanks out comments and the insides of strings, keeping
    every character in its place. Structure (brackets, commas, `+`) is then found in
    the blanked copy, and text is read from the original at the same offsets. So a
    comma or a brace inside a string never confuses it, and a registration that sits in
    a comment is never counted. Names that are string constants (`const x = "..."`),
    keys built from a constant and a variable (`prefix + id`), and small helper
    functions that just return such a string are followed. A part that is only known
    at run time shows as {} in the key.

    Anything that looks like a registration but cannot be read this way goes into the
    "misses" list. Nothing is dropped silently.

The kinds (one extractor each, below): route, setting, table, column, flag, env,
hostcall, job, event.
"""

import bisect
import json
import os
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "docs" / "plans" / "GO-INVENTORY.json"

# Directories never scanned. Test files (_test.go) are skipped too.
SKIP_DIRS = {"scripts", "testdata", ".git", "node_modules", "vendor", "target", "crates", "dist"}

KINDS = ["route", "setting", "table", "column", "flag", "env", "hostcall", "job", "event"]


# ---------------------------------------------------------------------------
# Reading Go source
# ---------------------------------------------------------------------------

def mask_go(src):
    """Return (masked, raw_strings).

    masked has the same length as src. The insides of comments and of string and rune
    literals are replaced by spaces (newlines inside comments stay, so lines still
    line up; newlines inside raw strings become spaces, so a statement that holds a
    raw string still ends at its own line's end). The quote marks stay.
    raw_strings lists (start, end) of the contents of every `...` string, for the
    SQL readers."""
    out = list(src)
    raws = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            j = src.find("\n", i)
            j = n if j < 0 else j
            for k in range(i, j):
                out[k] = " "
            i = j
        elif c == "/" and i + 1 < n and src[i + 1] == "*":
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            for k in range(i, j):
                if src[k] != "\n":
                    out[k] = " "
            i = j
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"' and src[j] != "\n":
                j += 2 if src[j] == "\\" else 1
            for k in range(i + 1, min(j, n)):
                out[k] = " "
            i = j + 1
        elif c == "`":
            j = src.find("`", i + 1)
            j = n if j < 0 else j
            raws.append((i + 1, j))
            for k in range(i + 1, j):
                out[k] = " "
            i = j + 1
        elif c == "'":
            # A rune literal: 'a', '\n', '\''. (A lone ' cannot start anything else in Go.)
            j = i + 1
            while j < n and src[j] != "'" and src[j] != "\n":
                j += 2 if src[j] == "\\" else 1
            for k in range(i + 1, min(j, n)):
                out[k] = " "
            i = j + 1
        else:
            i += 1
    return "".join(out), raws


def go_unquote(lit):
    """The value of a Go string literal as written ("..." or `...`)."""
    if lit.startswith("`"):
        return lit[1:-1]
    body = lit[1:-1]
    table = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\", '"': '"', "'": "'", "a": "\a", "b": "\b", "f": "\f", "v": "\v"}

    def rep(m):
        s = m.group(1)
        if s[0] in table and len(s) == 1:
            return table[s]
        if s[0] in "xuU":
            return chr(int(s[1:], 16))
        return m.group(0)

    return re.sub(r"\\(x[0-9a-fA-F]{2}|u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}|.)", rep, body)


class GoFile:
    """One Go source file, with its blanked copy and the helpers to read it."""

    def __init__(self, path):
        self.path = path
        self.rel = path.relative_to(ROOT).as_posix()
        self.dir = self.rel.rsplit("/", 1)[0] if "/" in self.rel else "."
        self.src = path.read_text(encoding="utf-8", errors="replace")
        self.masked, self.raws = mask_go(self.src)
        self._nl = [m.start() for m in re.finditer("\n", self.src)]
        self._funcs = None

    def line(self, off):
        return bisect.bisect_left(self._nl, off) + 1

    def where(self, off):
        return "%s:%d" % (self.rel, self.line(off))

    def match_close(self, open_off):
        """Offset of the bracket that closes the one at open_off (in the blanked text)."""
        pairs = {"(": ")", "[": "]", "{": "}"}
        depth = 0
        m = self.masked
        for i in range(open_off, len(m)):
            ch = m[i]
            if ch in "([{":
                depth += 1
            elif ch in ")]}":
                depth -= 1
                if depth == 0:
                    return i if ch == pairs[m[open_off]] else -1
        return -1

    def split_top(self, start, end, sep=","):
        """Split [start,end) of the blanked text at top-level `sep`; returns (s,e) spans."""
        spans, depth, last = [], 0, start
        m = self.masked
        for i in range(start, end):
            ch = m[i]
            if ch in "([{":
                depth += 1
            elif ch in ")]}":
                depth -= 1
            elif ch == sep and depth == 0:
                spans.append((last, i))
                last = i + 1
        spans.append((last, end))
        return [(s, e) for s, e in spans if self.masked[s:e].strip() or self.src[s:e].strip()]

    def call_args(self, open_off):
        """Argument spans of the call whose "(" is at open_off, or None."""
        close = self.match_close(open_off)
        if close < 0:
            return None
        return self.split_top(open_off + 1, close)

    # --- functions -------------------------------------------------------

    FUNC_RE = re.compile(r"^func\s*(?:\((?P<recv>[^)]*)\)\s*)?(?P<name>\w+)\s*(?:\[[^\]]*\])?\(", re.M)

    def funcs(self):
        """Top-level functions: list of dicts (name, start, end, params, body_start)."""
        if self._funcs is not None:
            return self._funcs
        out = []
        for m in self.FUNC_RE.finditer(self.masked):
            popen = m.end() - 1
            pclose = self.match_close(popen)
            if pclose < 0:
                continue
            # The body starts at the first "{" after the parameters that is not `struct{` or `interface{`.
            j = pclose + 1
            body = -1
            while j < len(self.masked):
                ch = self.masked[j]
                if ch == "{":
                    before = self.masked[max(0, j - 10):j].rstrip()
                    if before.endswith("struct") or before.endswith("interface"):
                        j = self.match_close(j) + 1
                        continue
                    body = j
                    break
                if ch == "\n" and self.masked[pclose + 1:j].strip() == "":
                    # Declaration with no body (assembly stub) - rare.
                    pass
                if ch == "\n" and j > pclose + 400:
                    break
                j += 1
            if body < 0:
                continue
            end = self.match_close(body)
            if end < 0:
                continue
            names = []
            for s, e in self.split_top(popen + 1, pclose):
                seg = self.masked[s:e].strip()
                parts = seg.split()
                if len(parts) >= 2:
                    names.append(parts[0])
                elif len(parts) == 1:
                    names.append(parts[0])  # grouped name (a, b string) or an unnamed type
            out.append({"name": m.group("name"), "start": m.start(), "end": end, "params": names, "body": body,
                        "recv": (m.group("recv") or "").strip()})
        self._funcs = out
        return out

    def func_at(self, off):
        for f in self.funcs():
            if f["start"] <= off <= f["end"]:
                return f
        return None


# ---------------------------------------------------------------------------
# The corpus: every Go file, and the string constants in them
# ---------------------------------------------------------------------------

class Corpus:
    def __init__(self):
        self.files = []
        paths = []
        for dirpath, dirnames, filenames in os.walk(ROOT):
            dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]  # never walk into skipped folders
            for name in filenames:
                if name.endswith(".go") and not name.endswith("_test.go"):
                    paths.append(Path(dirpath) / name)
        for p in sorted(paths):
            self.files.append(GoFile(p))
        self.by_rel = {f.rel: f for f in self.files}
        # consts[dir][name] = (file, rhs_start, rhs_end): package-level `const`/`var` with a value.
        self.consts = defaultdict(dict)
        # dirs_by_base["tasks"] = ["internal/tasks"]: to follow `tasks.TypeScan`.
        self.dirs_by_base = defaultdict(set)
        for f in self.files:
            self.dirs_by_base[f.dir.rsplit("/", 1)[-1]].add(f.dir)
            self._index_consts(f)
        self._busy = set()

    DECL_RE = re.compile(r"^(?:const|var)\s+(\w+)(?:\s+[\w.\[\]*]+)?\s*=[^=]", re.M)
    BLOCK_RE = re.compile(r"^(?:const|var)\s*\(", re.M)
    ENTRY_RE = re.compile(r"^[ \t]+(\w+)(?:\s+[\w.\[\]*]+)?\s*=[^=]", re.M)

    def _index_consts(self, f):
        m = f.masked
        for d in self.DECL_RE.finditer(m):
            end = m.find("\n", d.end())
            self.consts[f.dir].setdefault(d.group(1), (f, d.end() - 1, end if end >= 0 else len(m)))
        for b in self.BLOCK_RE.finditer(m):
            close = f.match_close(b.end() - 1)
            if close < 0:
                continue
            for e in self.ENTRY_RE.finditer(m, b.end(), close):
                end = m.find("\n", e.end())
                end = min(end if end >= 0 else close, close)
                self.consts[f.dir].setdefault(e.group(1), (f, e.end() - 1, end))

    # --- evaluating a string expression ------------------------------------

    def eval_str(self, f, s, e, off=None, depth=0):
        """The value of the Go string expression in f.src[s:e], or None.

        Parts only known at run time become {}. None means no literal text was found
        at all (so the whole key is unknown)."""
        v = self._eval(f, s, e, off if off is not None else s, depth)
        if v is None:
            return None
        text, lits = v
        return text if lits else None

    def _eval(self, f, s, e, off, depth):
        """Returns (text, number_of_known_literal_parts) or None when wholly unknown."""
        if depth > 8:
            return ("{}", 0)
        # Trim blanks and comments: in the blanked copy both are spaces.
        while s < e and f.masked[s].isspace():
            s += 1
        while e > s and f.masked[e - 1].isspace():
            e -= 1
        txt = f.src[s:e]
        if not txt:
            return ("{}", 0)
        # Split at top-level "+" (the blanked text has no "+" inside strings).
        mtxt_start = s
        terms = f.split_top(mtxt_start, mtxt_start + len(txt), "+")
        if len(terms) > 1:
            out, lits = "", 0
            for ts, te in terms:
                r = self._eval(f, ts, te, off, depth + 1)
                out += r[0]
                lits += r[1]
            return (out, lits)
        t = txt
        if t[0] in '"`' and t[-1] == t[0] and len(t) >= 2:
            return (go_unquote(t), 1)
        if t.startswith("(") and f.match_close(mtxt_start) == mtxt_start + len(t) - 1:
            return self._eval(f, mtxt_start + 1, mtxt_start + len(t) - 1, off, depth + 1)
        m = re.fullmatch(r"[A-Za-z_]\w*", t)
        if m:
            r = self._ident(f, t, off, depth)
            return r if r else ("{}", 0)
        m = re.fullmatch(r"([A-Za-z_]\w*)\.([A-Za-z_]\w*)", t)
        if m:
            r = self._qualified(f, m.group(1), m.group(2), depth)
            return r if r else ("{}", 0)
        m = re.match(r"([\w.]+)\(", t)
        if m and t.endswith(")"):
            name = m.group(1)
            popen = mtxt_start + m.end() - 1
            last = name.rsplit(".", 1)[-1]
            if name in ("i18n.F", "i18n.T"):
                args = f.call_args(popen)
                if args:
                    r = self._eval(f, args[0][0], args[0][1], off, depth + 1)
                    if r:
                        return r
            r = self._call(f, last, depth)
            return r if r else ("{}", 0)
        return ("{}", 0)

    def _local(self, f, name, off):
        """`name := expr` earlier in the function that holds off."""
        fn = f.func_at(off)
        if not fn:
            return None
        pat = re.compile(r"\b%s\s*:=\s*" % re.escape(name))
        for m in pat.finditer(f.masked, fn["body"], min(off, fn["end"])):
            end = f.masked.find("\n", m.end())
            return (m.end(), end if end >= 0 else fn["end"])
        return None

    def _ident(self, f, name, off, depth):
        loc = self._local(f, name, off)
        if loc:
            return self._eval(f, loc[0], loc[1], loc[0], depth + 1)
        return self._const(f.dir, name, depth)

    def _const(self, dirname, name, depth):
        c = self.consts.get(dirname, {}).get(name)
        if not c:
            return None
        key = (dirname, name)
        if key in self._busy:
            return None
        self._busy.add(key)
        try:
            cf, s, e = c
            return self._eval(cf, s, e, s, depth + 1)
        finally:
            self._busy.discard(key)

    def _qualified(self, f, pkg, name, depth):
        ext = EXTERNAL_CONSTS.get("%s.%s" % (pkg, name))
        if ext is not None:
            return (ext, 1)
        found = []
        for d in sorted(self.dirs_by_base.get(pkg, ())):
            r = self._const(d, name, depth)
            if r and r[1]:
                found.append(r)
        if len(found) >= 1:
            return found[0]
        return None

    def _call(self, f, fname, depth):
        """A call to a small helper in the same package that just returns a string."""
        for fn in f.funcs():
            if fn["name"] == fname and not fn["recv"]:
                return self._returned(f, fn, depth)
        for fn in f.funcs():
            if fn["name"] == fname:
                return self._returned(f, fn, depth)
        for other in self.files:
            if other.dir == f.dir and other is not f:
                for fn in other.funcs():
                    if fn["name"] == fname:
                        return self._returned(other, fn, depth)
        return None

    def _returned(self, f, fn, depth):
        body = f.masked[fn["body"] + 1:fn["end"]]
        rets = list(re.finditer(r"\breturn\b", body))
        if len(rets) != 1:
            return None
        s = fn["body"] + 1 + rets[0].end()
        e = f.masked.find("\n", s)
        e = fn["end"] if e < 0 else min(e, fn["end"])
        return self._eval(f, s, e, s, depth + 1)


# Constants of other Go modules (wittymodule, wittydisc, ...) that the server uses. Their
# source is not in this repository, so the values the wire uses are written down here. They
# were read from github.com/wittywilla/wittymodule@v0.6.1-0.20261210181659-7f17f4ba2898
# (see go.mod). verify_externals() re-reads them from the Go module cache when it is there.
EXTERNAL_CONSTS = {
    "host.Base": "/host/v1",
    "host.EventSessionStop": "session.stop",
    "service.MethodStart": "service",
    "service.CallBusy": "service.busy",
    "wittymodule.NotifyTask": "task",
    "wittymodule.NotifyDiagStep": "diag.step",
    "wittymodule.NotifyDiagProgress": "diag.progress",
    "wittymodule.NotifyDiagLabel": "diag.label",
    "wittymodule.NotifyDiagFinding": "diag.finding",
    "wittymodule.CallScanChoices": "scan.choices",
    "wittymodule.CallScanIdentify": "scan.identify",
    "wittymodule.CallScanDescribe": "scan.describe",
    "wittymodule.CallInstall": "lifecycle.install",
    "wittymodule.CallUpgrade": "lifecycle.upgrade",
    "wittymodule.CallEnable": "lifecycle.enable",
    "wittymodule.CallDisable": "lifecycle.disable",
    "wittymodule.CallUninstall": "lifecycle.uninstall",
    "wittymodule.CallJobRun": "job.run",
    "wittymodule.CallFeature": "feature.call",
}


def verify_externals():
    """Warn (on stderr) if the Go module cache holds a different value than EXTERNAL_CONSTS."""
    base = Path.home() / "go" / "pkg" / "mod" / "github.com" / "wittywilla"
    gomod = (ROOT / "go.mod").read_text()
    m = re.search(r"github.com/wittywilla/wittymodule (\S+)", gomod)
    if not m:
        return
    root = base / ("wittymodule@" + m.group(1))
    if not root.is_dir():
        return
    for key, want in EXTERNAL_CONSTS.items():
        pkg, name = key.split(".")
        sub = {"wittymodule": ".", "host": "host", "service": "service"}.get(pkg)
        if sub is None:
            continue
        found = None
        for p in (root / sub).glob("*.go"):
            if p.name.endswith("_test.go"):
                continue
            mm = re.search(r"\b%s\s*=\s*\"([^\"]*)\"" % name, p.read_text())
            if mm:
                found = mm.group(1)
        if found is not None and found != want:
            print("warning: %s is %r in the module cache, but %r here" % (key, found, want), file=sys.stderr)


# ---------------------------------------------------------------------------
# Collecting results
# ---------------------------------------------------------------------------

class Result:
    def __init__(self):
        self.entries = defaultdict(lambda: defaultdict(set))  # kind -> key -> {where}
        self.misses = []

    def add(self, kind, key, where):
        self.entries[kind][key].add(where)

    def miss(self, kind, where, what, why):
        self.misses.append({"kind": kind, "where": where, "what": " ".join(what.split())[:160], "why": why})


def norm_path(p):
    """Write every path parameter as {}, drop a trailing slash and a {$} end marker."""
    p = p.replace("{$}", "")
    p = re.sub(r"\{[^}]*\}", "{}", p)
    p = "/".join("{}" if re.fullmatch(r":\w+", seg) else seg for seg in p.split("/"))
    if len(p) > 1:
        p = p.rstrip("/")
    return p or "/"


def route_key(pattern):
    """'GET /api/x/{id}' -> 'GET /api/x/{}'; no method -> ANY. Returns None if it is not a pattern."""
    m = re.fullmatch(r"(?:([A-Z]+)\s+)?(\S*/\S*|/)", pattern.strip())
    if not m:
        return None
    method, path = m.group(1) or "ANY", m.group(2)
    return "%s %s" % (method, norm_path(path))


# ---------------------------------------------------------------------------
# Following a name through helper functions
# ---------------------------------------------------------------------------
# Many registrations are made through a small helper: tvSetting(ctx, k), a "get" closure,
# background("name", fn), p2p.Spawn("name", fn). KeyReader reads the string at one argument
# position. When that argument is only the helper's own parameter, the helper is a wrapper:
# every call of it is read instead, and so on up the chain. A loop variable over a list written
# in place (`for _, v := range []string{"a", "b"}`) gives each of its values.

CLOSURE_RE = re.compile(r"(?:(\w[\w.]*)\s*(:=|=|:)\s*)?\bfunc\s*\(")
RANGE_RE = re.compile(r"\bfor\s+(?:(\w+)\s*,\s*(\w+)|(\w+))\s*:?=\s*range\s+(.+?)\s*\{[ \t]*$", re.M)


def closures(f):
    """Function literals with a name (`get := func(k string)`, `Setting: func(...)`): list of dicts."""
    if getattr(f, "_closures", None) is not None:
        return f._closures
    out = []
    for m in CLOSURE_RE.finditer(f.masked):
        if not m.group(1):
            continue
        popen = m.end() - 1
        pclose = f.match_close(popen)
        if pclose < 0:
            continue
        j, body = pclose + 1, -1
        while j < len(f.masked) and j < pclose + 300:
            if f.masked[j] == "{":
                before = f.masked[max(0, j - 10):j].rstrip()
                if before.endswith("struct") or before.endswith("interface"):
                    j = f.match_close(j) + 1
                    continue
                body = j
                break
            if f.masked[j] in ";)," :
                break
            j += 1
        if body < 0:
            continue
        end = f.match_close(body)
        names = []
        for s, e in f.split_top(popen + 1, pclose):
            parts = f.masked[s:e].split()
            if parts:
                names.append(parts[0])
        out.append({"name": m.group(1).rsplit(".", 1)[-1], "op": m.group(2), "params": names, "start": m.start(), "body": body, "end": end})
    f._closures = out
    return out


class KeyReader:
    """Reads the strings a family of calls is given; see the section comment above.

    kind: the entry kind to add. fmt(value) -> key or None. allow_unknown: whether a value
    with a run-time part ({}) is kept (settings) or is a miss (environment variables)."""

    def __init__(self, corpus, res, kind, covered=(), covered_names=(), allow_unknown=False, fmt=None, local_only=False):
        self.corpus, self.res, self.kind = corpus, res, kind
        # local_only: only unexported helpers are followed, and only inside their own package. (An
        # exported name such as Call is shared by unrelated functions with other parameter lists.)
        self.local_only = local_only
        self.covered = set(covered)  # (file, expression) known to be collected some other way
        self.covered_names = set(covered_names)  # names of lists and maps whose values are collected elsewhere
        self.allow_unknown = allow_unknown
        self.fmt = fmt or (lambda v: v)
        self.queue, self.done = [], set()

    def add(self, f, off, v):
        if v is None:
            return False
        if "{}" in v and not self.allow_unknown:
            return False
        k = self.fmt(v)
        if k:
            self.res.add(self.kind, k, f.where(off))
        return True

    def read(self, f, args, idx, off, why):
        if len(args) <= idx:
            return
        s, e = args[idx]
        v = self.corpus.eval_str(f, s, e, off)
        if v is not None and self.add(f, off, v):
            return
        ident = " ".join(f.src[s:e].split())
        where = f.where(off)
        if (f.rel, ident) in self.covered:
            return
        if re.fullmatch(r"[A-Za-z_]\w*", ident):
            fn = f.func_at(off)
            # 1. a parameter of the function literal this is in, or of the function
            clo = [c for c in closures(f) if c["body"] <= off <= c["end"] and ident in c["params"]]
            if clo:
                c = min(clo, key=lambda c: c["end"] - c["start"])
                scope = None if c["op"] != ":=" else (f.dir, fn["name"] if fn else None)
                self.want(c["name"], c["params"].index(ident), f.dir, scope, global_=c["op"] != ":=")
                return
            if fn and ident in fn["params"]:
                self.want(fn["name"], fn["params"].index(ident), f.dir, None, global_=fn["name"][:1].isupper())
                return
            # 2. a loop variable
            if fn:
                # The nearest loop before this call that has the variable.
                for rm in reversed(list(RANGE_RE.finditer(f.masked, fn["body"], min(off, fn["end"])))):
                    var_k, var_v, only = rm.group(1), rm.group(2), rm.group(3)
                    target = f.src[rm.start(4):rm.end(4)].strip()
                    pos = 0 if ident in (only, var_k) else 1 if ident == var_v else None
                    if pos is None:
                        continue
                    if target in self.covered_names or target.split(".")[-1] in self.covered_names:
                        return
                    lit = re.match(r"(?:\[\][\w.]+|map\[[\w.\[\]]+\][\w.*\[\]]+)\{", target)
                    if lit:
                        open_off = rm.start(4) + len(lit.group(0)) - 1
                        close = f.match_close(open_off)
                        ok = True
                        for ss, ee in f.split_top(open_off + 1, close):
                            part = (ss, ee)
                            if "map[" in lit.group(0):
                                kv = f.split_top(ss, ee, ":")
                                if len(kv) < 2:
                                    continue
                                part = kv[0]
                            vv = self.corpus.eval_str(f, part[0], part[1], ss)
                            if vv is None or not self.add(f, ss, vv):
                                ok = False
                        if ok:
                            return
                    break
        self.res.miss(self.kind, where, f.src[off:off + 80], "the name is a run-time value this reader cannot follow")

    def want(self, name, idx, dirname, scope, global_):
        if self.local_only and name[:1].isupper():
            return
        global_ = global_ and not self.local_only
        key = (name, idx, dirname, scope, global_)
        if key not in self.done:
            self.done.add(key)
            self.queue.append(key)

    def run(self):
        """Read the calls of every wrapper found (and the wrappers those calls reveal)."""
        while self.queue:
            name, idx, dirname, scope, global_ = self.queue.pop(0)
            pat = re.compile(r"(?<![\w])(?:[\w.]+\.)?%s\(" % re.escape(name))
            for f in self.corpus.files:
                if not global_ and f.dir != dirname:
                    continue
                for m in pat.finditer(f.masked):
                    line_start = f.masked.rfind("\n", 0, m.start()) + 1
                    head = f.masked[line_start:m.start() + len(m.group(0)) - len(name) - 1]
                    if re.match(r"\s*func\s*(\([^)]*\)\s*)?$", head) or re.match(r"\s*func\s*(\([^)]*\)\s*)?\w+\.$", head):
                        continue  # the declaration itself
                    if scope is not None:
                        fn = f.func_at(m.start())
                        if not fn or (fn["name"] != scope[1] and name not in fn["params"]):
                            continue
                    args = f.call_args(m.end() - 1)
                    if args:
                        self.read(f, args, idx, m.start(), name)


# ---------------------------------------------------------------------------
# route
# ---------------------------------------------------------------------------
# Patterns read:
#   <recv>.Handle("METHOD /path", h)  and  <recv>.HandleFunc("METHOD /path", f)
#       on any receiver (the server's mux is called m everywhere; routes behind a missing
#       module are registered through the same m), the pattern being a literal, a constant
#       or a concatenation of them. No method means ANY.
#   The wittyinfo editor's own server: the `case rest == "/x" && r.Method == http.MethodGet`
#       clauses of (e *editor).api, under /api/wittyinfo/file/0, and its catch-alls.
#   The few servers with no mux (listed in EXTRA_ROUTES, each checked against its source).

HANDLE_RE = re.compile(r"(?<![\w.])([A-Za-z_][\w.]*)\.(Handle|HandleFunc)\(")
MUX_RECEIVERS = {"m", "mux", "g.m", "s.mux", "router", "r"}


def scan_routes(corpus, res):
    for f in corpus.files:
        for m in HANDLE_RE.finditer(f.masked):
            recv = m.group(1)
            if recv.split(".")[0] == "windows":
                continue
            args = f.call_args(m.end() - 1)
            if not args:
                continue
            first = corpus.eval_str(f, args[0][0], args[0][1])
            where = f.where(m.start())
            if first is None:
                ident = f.src[args[0][0]:args[0][1]].strip()
                fn = f.func_at(m.start())
                clo = [c for c in closures(f) if c["body"] <= m.start() <= c["end"] and ident in c["params"]]
                if (fn and ident in fn["params"]) or clo:
                    continue  # a wrapper (moduleRoutes.Handle, HostAPI's h): its callers register literal patterns, read on their own
                if recv in MUX_RECEIVERS:
                    res.miss("route", where, f.src[m.start():m.end() + 70], "the pattern is not a string this reader can follow")
                continue
            if "{}" in first:
                res.miss("route", where, f.src[m.start():m.end() + 70], "part of the pattern is only known at run time (routes a module declares in its manifest; they are served under ANY /api/modules/{}/{})")
                continue
            key = route_key(first)
            if key is None:
                if recv in MUX_RECEIVERS:
                    res.miss("route", where, first, "not a METHOD /path pattern")
                continue
            res.add("route", key, where)

    # The wittyinfo editor (cmd/wittyinfo/edit.go): a hand-made router.
    f = corpus.by_rel.get("cmd/wittyinfo/edit.go")
    if f:
        scan_wittyinfo_editor(f, res)

    for rel, key, probe in EXTRA_ROUTES:
        f = corpus.by_rel.get(rel)
        idx = f.src.find(probe) if f else -1
        if idx < 0:
            res.miss("route", rel, probe, "a route this script knows about is no longer where it was")
            continue
        res.add("route", key, f.where(idx))


# Servers that route by hand rather than with a mux. (file, key, text that must be in the file)
EXTRA_ROUTES = [
    # The editor's catch-alls: /api/* answers 404 JSON, everything else is its web app.
    ("cmd/wittyinfo/edit.go", "ANY /api/{}", 'strings.HasPrefix(p, "/api/")'),
    ("cmd/wittyinfo/edit.go", "ANY /", "e.static(w, r)"),
    # Answers on the server's port while the data folder is being moved.
    ("cmd/wittymediaserver/moving.go", "ANY /", "WittyMediaServer is moving its data"),
    ("cmd/wittymediaserver/moving.go", "ANY /api/data-location/progress", 'r.URL.Path == "/api/data-location/progress"'),
    # The gate in front of live-stream servers: /<secret>/<name>, GET and HEAD only.
    ("internal/livetv/hlsgate.go", "GET /{}/{}", 'strings.CutPrefix(r.URL.Path, "/"+g.secret+"/")'),
    ("internal/livetv/hlsgate.go", "HEAD /{}/{}", 'strings.CutPrefix(r.URL.Path, "/"+g.secret+"/")'),
    # The local proxy of the WittyMediaClient helper: every request goes to the server.
    ("pkg/wittyconnect/connect.go", "ANY /", "c.guard(proxy)"),
]


def scan_wittyinfo_editor(f, res):
    fn = next((x for x in f.funcs() if x["name"] == "api" and "editor" in x["recv"]), None)
    if not fn:
        res.miss("route", f.rel, "(e *editor) api", "the wittyinfo editor's router function was not found")
        return
    base = "/api/wittyinfo/file/0"
    body = f.masked[fn["body"]:fn["end"]]
    src = f.src
    clauses = list(re.finditer(r"^\tcase ([^\n]*):\n", body, re.M))
    for i, c in enumerate(clauses):
        text = src[fn["body"] + c.start(1):fn["body"] + c.end(1)]
        end = clauses[i + 1].start() if i + 1 < len(clauses) else len(body)
        inner = src[fn["body"] + c.end():fn["body"] + end]
        eq = re.search(r'rest == "([^"]*)"', text)
        pre = re.search(r'HasPrefix\(rest, "([^"]*)"', text)
        if eq:
            path = base + eq.group(1)
        elif pre:
            path = base + pre.group(1) + "{}"
        else:
            continue
        methods = re.findall(r"http\.Method(\w+)", text) or re.findall(r"case http\.Method(\w+):", inner)
        where = f.where(fn["body"] + c.start())
        for meth in (sorted({x.upper() for x in methods}) or ["ANY"]):
            res.add("route", "%s %s" % (meth, norm_path(path)), where)


# ---------------------------------------------------------------------------
# hostcall
# ---------------------------------------------------------------------------
# What a module can ask of the server, and the calls the server and a module make to
# each other over the module protocol. Patterns read:
#   h("METHOD "+b+"/path", handler) inside HostAPI() in internal/server/host_api.go:
#       the host API a module's service calls over HTTP (key: "METHOD /host/v1/path").
#   wittymodule.Call* / wittymodule.Notify* / service.Method* / service.Call*  names used
#       anywhere: the wire name of each (key: the string on the wire, e.g. "scan.choices").
#   <x>.Call("literal", ...) in internal/modules, internal/diagnose: the operations the
#       server asks of an engine program (cd, dvd, bluray, diagnose), key: the name.
#   service.Call(ctx, "<module>", "<name>", ...) with a literal name.

WIRE_REF_RE = re.compile(r"\b(wittymodule|service|host)\.((?:Call|Notify|Method|Event)[A-Z]\w*)\b")
NOT_WIRE_NAMES = {"CallError"}  # types and functions that only look like names
ENGINE_CALL_RE = re.compile(r"\.Call\(")
ENGINE_DIRS = ("internal/modules/", "internal/diagnose/", "internal/library/", "internal/server/")


def scan_hostcalls(corpus, res):
    f = corpus.by_rel.get("internal/server/host_api.go")
    if f:
        fn = next((x for x in f.funcs() if x["name"] == "HostAPI"), None)
        if fn:
            for m in re.finditer(r"(?<![\w.])h\(", f.masked[fn["body"]:fn["end"]]):
                off = fn["body"] + m.end() - 1
                args = f.call_args(off)
                if not args:
                    continue
                v = corpus.eval_str(f, args[0][0], args[0][1], off)
                where = f.where(off)
                key = route_key(v) if v else None
                if key is None or key.startswith("ANY"):
                    res.miss("hostcall", where, f.src[off:off + 60], "a host API registration this reader cannot follow")
                    continue
                res.add("hostcall", key, where)
        else:
            res.miss("hostcall", f.rel, "HostAPI()", "the host API registration function was not found")
    engine = KeyReader(corpus, res, "hostcall", local_only=True)
    for g in corpus.files:
        for m in WIRE_REF_RE.finditer(g.masked):
            pkg, name = m.group(1), m.group(2)
            full = "%s.%s" % (pkg, name)
            if name in NOT_WIRE_NAMES or name == "Call" or (pkg == "host" and name == "Event"):
                continue
            if pkg == "host" and name.startswith("Event"):
                continue  # live events, collected under "event"
            if full not in EXTERNAL_CONSTS:
                res.miss("hostcall", g.where(m.start()), full, "a wire name from another Go module that is not in EXTERNAL_CONSTS")
                continue
            res.add("hostcall", EXTERNAL_CONSTS[full], g.where(m.start()))
        if g.rel.startswith(ENGINE_DIRS) and "_windows" not in g.rel:
            for m in ENGINE_CALL_RE.finditer(g.masked):
                args = g.call_args(m.end() - 1)
                if args and not re.match(r"(\w*ctx\w*|context\.\w+\(.*|r\.Context\(\))$", g.src[args[0][0]:args[0][1]].strip()):
                    engine.read(g, args, 0, m.start(), "Call")
        for m in re.finditer(r"\bservice\.Call\(", g.masked):
            args = g.call_args(m.end() - 1)
            if args and len(args) >= 3:
                v = corpus.eval_str(g, args[2][0], args[2][1], m.start())
                if v:
                    res.add("hostcall", v, g.where(m.start()))
    engine.run()
    # The operations of the DVD engine (internal/dvd/wire.go): every Method* constant is an
    # operation on the wire, whether or not it is called from a place this reader can see.
    for g in corpus.files:
        if g.rel == "internal/dvd/wire.go":
            for m in re.finditer(r"^\s*(Method\w+)\s*=\s*\"([^\"]+)\"", g.src, re.M):
                res.add("hostcall", m.group(2), g.where(m.start()))
    # Calls with a method name that is a variable or a constant of another package.
    for g in corpus.files:
        if not g.rel.startswith("internal/modules/"):
            continue
        for m in re.finditer(r"\b(\w+)\.(Method\w+)\b", g.masked):
            if m.group(1) == "dvd" or "%s.%s" % (m.group(1), m.group(2)) in EXTERNAL_CONSTS:
                continue
            res.miss("hostcall", g.where(m.start()), m.group(0), "a method name from a package this reader does not know")


# ---------------------------------------------------------------------------
# env
# ---------------------------------------------------------------------------
# Patterns read: Getenv(X), LookupEnv(X), getenv(X) and env("NAME", default) (the helper in
# internal/config), where X is a string, a constant, or a mix. A function that passes its own
# parameter on to Getenv is a wrapper: every call of it is read instead. Any "WMS_*" string
# that no read call reached is listed in misses, so a variable read some other way is seen.

ENV_CALL_RE = re.compile(r"(?<![\w])(?:os\.|[\w.]+\.)?(Getenv|LookupEnv|getenv|lookupEnv)\(")
ENV_NAME_RE = re.compile(r"[A-Z][A-Z0-9_]*")


def scan_env(corpus, res):
    reader = KeyReader(corpus, res, "env", covered_names=(), allow_unknown=False)
    seen = set()
    orig_add = reader.add

    def add(f, off, v):
        ok = orig_add(f, off, v)
        if ok:
            seen.add(v)
        return ok

    reader.add = add
    for f in corpus.files:
        pats = [ENV_CALL_RE]
        if f.dir == "internal/config":
            pats.append(re.compile(r"(?<![\w.])(env)\("))  # the config package's own helper: env("WMS_X", default)
        for pat in pats:
            for m in pat.finditer(f.masked):
                line_start = f.masked.rfind("\n", 0, m.start()) + 1
                if re.match(r"\s*(func\b|\w+\s+func\b)", f.masked[line_start:m.end()]):
                    continue  # a declaration, or a struct field of function type
                args = f.call_args(m.end() - 1)
                if args:
                    reader.read(f, args, 0, m.start(), m.group(0))
    reader.run()
    # Strings that look like this program's own variables but were not reached by a read.
    for f in corpus.files:
        for m in re.finditer(r'"((?:WMS|WITTY)[A-Z0-9]*_[A-Z0-9_]+)"', f.src):
            if f.masked[m.start()] == '"' and m.group(1) not in seen:
                res.miss("env", f.where(m.start()), m.group(1), "named like an environment variable but never read by a call this reader knows (it may only be set)")


# ---------------------------------------------------------------------------
# flag
# ---------------------------------------------------------------------------
# Key: "<binary> --name", or "<binary> <subcommand> --name" for a flag of a subcommand;
# a subcommand word itself is "<binary> <word>" (no dashes). Single-letter flags stay "-x".
# Every spelling Go accepts (-name, --name) is one flag.
# Patterns read:
#   1. flag.NewFlagSet + its .String/.Bool/.Int/...Var definitions (the server's flags in
#      internal/config/config.go, which the tray program parses with the same code; the
#      doctor and wittyinfo flag sets).
#   2. `switch strings.TrimLeft(arg, "-") { case "name", "other": ... }` (and `switch name`,
#      and `case name == "x"`): how the hand-made parsers in cmd/wittymediaserver and
#      internal/uninstall read their flags. Each parser function is listed in DASH_PARSERS
#      with the subcommand it belongs to.
#   3. `switch args[0] { case "word": ... }` command switches (COMMAND_SWITCHES): a case
#      that starts with a dash is a flag, any other is a subcommand.
#   4. `args[i] == "--x"` style tests, in the functions listed in EQ_FLAGS.

FLAGSET_RE = re.compile(r"\b(\w+)\s*:?=\s*flag\.NewFlagSet\(([^,]+),")
FLAG_DEF_RE = re.compile(r"\b(\w+)\.(String|Bool|Int|Int64|Uint|Uint64|Float64|Duration|StringVar|BoolVar|IntVar|Int64Var|UintVar|Uint64Var|Float64Var|DurationVar|Func|BoolFunc|Var|TextVar)\(")

# (file, function, binaries, subcommand); a binary can also be a (binary, subcommand) pair
DASH_PARSERS = [
    ("cmd/wittymediaserver/backup_cmd.go", "parseBackupArgs", ["wittymediaserver"], "backup"),
    ("cmd/wittymediaserver/logs_cmd.go", "logsFlags", ["wittymediaserver"], "logs"),
    ("cmd/wittymediaserver/metadata_cmd.go", "cmdMetadata", ["wittymediaserver"], "metadata"),
    ("cmd/wittymediaserver/password_cmd.go", "resetPassword", ["wittymediaserver"], "reset-password"),
    ("cmd/wittymediaserver/config_cmd.go", "cmdReset", ["wittymediaserver"], "reset"),
    ("cmd/wittymediaserver/config_cmd.go", "cmdConfigPort", ["wittymediaserver"], "config port"),
    ("cmd/wittymediaserver/setup_cmd.go", "setupCommand", ["wittymediaserver"], "setup"),
    ("cmd/wittymediaserver/doctor_cmd.go", "cmdDoctor", ["wittymediaserver"], "doctor"),
    ("cmd/wittymediaserver/doctor_cmd.go", "doctorRemap", ["wittymediaserver"], "doctor remap"),
    ("internal/uninstall/cli.go", "ParseArgs", [("wittymediaserver", "uninstall"), ("wittymediaserver-uninstall", "")], ""),
]

# (file, regex of the switch header, binary, subcommand prefix)
COMMAND_SWITCHES = [
    ("cmd/wittymediaserver/main.go", r"switch args\[0\] \{", "wittymediaserver", ""),
    ("cmd/wittyinfo/main.go", r"switch cmd \{", "wittyinfo", ""),
    ("cmd/wittyconnect/main.go", r"switch os\.Args\[1\] \{", "wittyconnect", ""),
    ("cmd/wittymediaserver/logs_cmd.go", r"switch args\[0\] \{", "wittymediaserver", "logs"),
    ("cmd/wittymediaserver/doctor_cmd.go", r"switch args\[0\] \{", "wittymediaserver", "doctor"),
    ("cmd/wittymediaserver/backup_cmd.go", r"switch sub \{", "wittymediaserver", "backup"),
    ("cmd/wittymediaserver/metadata_cmd.go", r"switch what \{", "wittymediaserver", "metadata"),
]

# (file, function, binary, subcommand): `args[N] == "word"` tests in a function.
EQ_FLAGS = [
    ("cmd/wittymediaserver/config_cmd.go", "cmdConfig", "wittymediaserver", "config"),
    ("cmd/wittymediaserver/hardware_cmd.go", "cmdHardware", "wittymediaserver", "hardware"),
]

# Flags that are not in a switch or a flag set, each with text that must be in the file.
# (file, binary, subcommand, "--flag", probe)
EXTRA_FLAGS = [
    ("cmd/wittymediaserver/service_windows.go", "wittymediaserver", "", "--windows-service", 'serviceFlag = "--windows-service"'),
    ("cmd/wittymediaserver-tray/main.go", "wittymediaserver-tray", "", "--no-autostart", 'hasArg("-no-autostart")'),
    ("cmd/wittyinfo/main.go", "wittyinfo", "image", "--add", 'args[0] == "--add"'),
    ("cmd/wittymediaserver/config_cmd.go", "wittymediaserver", "config port", "--listen", '(w == "-listen" || w == "--listen")'),
    ("internal/modules/sandbox.go", "wittymediaserver", "", "__module-sandbox", 'SandboxFlag = "__module-sandbox"'),  # a command word, not a dashed flag
]

# These binaries parse the server's flags with internal/config (config.Parse / ParseOnly).
CONFIG_FLAG_BINARIES = ["wittymediaserver", "wittymediaserver-tray"]


def flag_word(w):
    """Normal form of one command-line word: a flag (--x / -x) or a subcommand (x)."""
    if w.startswith("/"):
        return ("flag", w)
    if w.startswith("--"):
        return ("flag", w)
    if w.startswith("-"):
        return ("flag", w if len(w) == 2 else "-" + w)
    return ("sub", w)


def add_flag(res, binary, sub, word, where, as_flag=None):
    kind, w = flag_word(word)
    if as_flag is True:
        kind, w = "flag", (word if word.startswith("-") else ("--" + word if len(word) > 1 else "-" + word))
    parts = [binary] + ([sub] if sub else []) + [w]
    res.add("flag", " ".join(parts), where)


def switch_cases(f, header_end):
    """Case literals of the switch whose "{" is at header_end-1: list of (word, offset)."""
    open_off = header_end - 1
    close = f.match_close(open_off)
    out = []
    depth = 0
    i = open_off
    m = f.masked
    # Walk the block, looking for `case ...:` at brace depth 1 (this switch's own cases).
    for cm in re.finditer(r"^[ \t]*case\b([^\n]*)$", m[open_off:close], re.M):
        start = open_off + cm.start()
        d = 0
        for ch in m[open_off:start]:
            if ch in "{":
                d += 1
            elif ch == "}":
                d -= 1
        if d != 1:
            continue
        line_start = open_off + cm.start(1)
        line_end = open_off + cm.end(1)
        for sm in re.finditer(r'"((?:[^"\\]|\\.)*)"', f.src[line_start:line_end]):
            out.append((go_unquote('"' + sm.group(1) + '"'), line_start + sm.start()))
    return out


def scan_flags(corpus, res):
    # 1. flag sets
    for f in corpus.files:
        sets = {}  # (function name, variable) -> the flag set's name
        for m in FLAGSET_RE.finditer(f.masked):
            nm = f.src[m.start(2):m.end(2)].strip()
            fn = f.func_at(m.start())
            sets[(fn["name"] if fn else None, m.group(1))] = go_unquote(nm) if nm.startswith('"') else ""
        for m in FLAG_DEF_RE.finditer(f.masked):
            recv = m.group(1)
            fn = f.func_at(m.start())
            fname = fn["name"] if fn else None
            if (fname, recv) not in sets and recv != "flag":
                continue
            args = f.call_args(m.end() - 1)
            if not args:
                continue
            idx = 1 if m.group(2).endswith("Var") or m.group(2) in ("Var", "TextVar") else 0
            if len(args) <= idx:
                continue
            lit = f.src[args[idx][0]:args[idx][1]].strip()
            if not lit.startswith('"'):
                res.miss("flag", f.where(m.start()), f.src[m.start():m.start() + 80], "the flag's name is not a plain string")
                continue
            name = go_unquote(lit)
            where = f.where(m.start())
            if f.rel == "internal/config/config.go":
                for b in CONFIG_FLAG_BINARIES:
                    add_flag(res, b, "", name, where, as_flag=True)
                continue
            parts = f.rel.split("/")
            if parts[0] != "cmd":
                res.miss("flag", where, name, "a flag set outside cmd/ and internal/config")
                continue
            binary = parts[1]
            setname = sets.get((fname, recv), "")
            sub = setname.replace(binary, "", 1).strip() if setname else ""
            add_flag(res, binary, sub, name, where, as_flag=True)

    # 2. dash-stripping parsers
    for rel, fname, binaries, sub in DASH_PARSERS:
        f = corpus.by_rel.get(rel)
        fn = next((x for x in f.funcs() if x["name"] == fname), None) if f else None
        if not fn:
            res.miss("flag", rel, fname, "a flag parser this script knows about was not found")
            continue
        body = f.masked[fn["body"]:fn["end"]]
        words = []
        for h in re.finditer(r"switch\s+(?:name\s*:=\s*)?(?:strings\.(?:ToLower\()?TrimLeft\([^\n]*?\)\)?|name)\s*(;\s*)?\{", body):
            if h.group(1):
                continue  # `switch name := ...; {` has no tag: its cases are conditions, read below
            for w, off in switch_cases(f, fn["body"] + h.end()):
                words.append((w, off))
        for cm in re.finditer(r"^[ \t]*case\b([^\n]*):$", body, re.M):
            line = f.src[fn["body"] + cm.start(1):fn["body"] + cm.end(1)]
            for nm in re.finditer(r'\bname == "([^"]+)"', line):
                words.append((nm.group(1), fn["body"] + cm.start(1) + nm.start()))
        if fname == "setupCommand":  # `strings.HasPrefix(name, "update")` stands for --update and --remove
            for w in ("update", "remove"):
                idx = f.src.find('HasPrefix(name, "%s")' % w, fn["body"], fn["end"])
                if idx >= 0:
                    words.append((w, idx))
        if not words:
            res.miss("flag", rel, fname, "no flags found in a parser that should have some")
        for w, off in words:
            for b in binaries:
                binary, bsub = (b, sub) if isinstance(b, str) else b
                add_flag(res, binary, bsub, w, f.where(off), as_flag=True)

    # 3. command switches
    for rel, header, binary, sub in COMMAND_SWITCHES:
        f = corpus.by_rel.get(rel)
        hm = re.search(header, f.masked) if f else None
        if not hm:
            res.miss("flag", rel, header, "a command switch this script knows about was not found")
            continue
        for w, off in switch_cases(f, hm.end()):
            add_flag(res, binary, sub, w, f.where(off))

    # 4. equality tests
    for rel, fname, binary, sub in EQ_FLAGS:
        f = corpus.by_rel.get(rel)
        fn = next((x for x in f.funcs() if x["name"] == fname), None) if f else None
        if not fn:
            res.miss("flag", rel, fname, "a function this script knows about was not found")
            continue
        text = f.src[fn["body"]:fn["end"]]
        for m in re.finditer(r'(?:args\[\d\]|a)\s*[!=]=\s*"([^"]+)"|"(--?[a-z][\w-]*)"', text):
            w = m.group(1) or m.group(2)
            if w in ("help", "-h", "--help"):
                continue
            add_flag(res, binary, sub, w, f.where(fn["body"] + m.start()), as_flag=None)

    # 5. flags written down by hand, each checked against its source
    for rel, binary, sub, word, probe in EXTRA_FLAGS:
        f = corpus.by_rel.get(rel)
        idx = f.src.find(probe) if f else -1
        if idx < 0:
            res.miss("flag", rel, probe, "a flag this script knows about is no longer where it was")
            continue
        add_flag(res, binary, sub, word, f.where(idx), as_flag=True if word.startswith("-") else None)
    # The server's own flags are accepted by every command that calls config.Parse/ParseOnly.
    # They are listed once, under the server and the tray; the commands that reuse them
    # are named in the file's note.


# ---------------------------------------------------------------------------
# setting
# ---------------------------------------------------------------------------
# Where a setting's key is written down. Key forms:
#   <key>                 a row of the database `settings` table (the server's settings API,
#                         and anything a feature stores there). {} marks a part made at run time.
#   <key>.<field>         a field of the JSON value kept in one such row (STRUCT_SETTINGS).
#   config.<name>         a field of the wms.json config file (the File struct).
#   settings.ini.<name>   a key of settings.ini.
# Patterns read:
#   the string lists and maps that hold the setting names: settingKeys, secretSettings,
#       settingDefaults (and its `settingDefaults["x"] =` additions), tvSettings;
#   every .GetSetting(ctx, KEY, ...) and .SetSetting(ctx, KEY, ...), KEY being a string, a
#       constant, a helper's return value or a concatenation; a function that passes its own
#       parameter on is a wrapper and its callers are read instead;
#   the `schema.*` version rows internal/db keeps; json tags of the structs listed below.

SETTING_CALL_RE = re.compile(r"\.(GetSetting|SetSetting)\(")

# Keys passed as a run-time value whose names are collected another way: (file, expression).
SETTING_COVERED = [
    ("internal/db/db.go", "t.key"),         # the schema.* rows: found by their strings in internal/db
    ("internal/db/schema080.go", "t.key"),
    ("internal/server/api_modules.go", "name"),  # the module store's per-person keys: SETTING_EXTRA
    ("internal/server/api_channels.go", "k"),   # only keys of tvSettings are accepted (handleTVSettings checks `known`)
    ("internal/server/api_play.go", "a.setting"),  # ffmpegVideoArgs, ffmpegOutputArgs: both are in settingKeys
]
# Keys built in a way this reader cannot follow, written down by hand. (file, text that must be there, key)
SETTING_EXTRA = [
    ("internal/server/api_modules.go", '"modulestore.%d.%s.%s"', "modulestore.{}.{}.{}"),  # moduleStoreName(user, module, key)
]
SETTING_LISTS = ("settingKeys", "secretSettings", "summarySettings")
SETTING_MAPS = ("settingDefaults", "tvSettings")

# (file, struct, prefix): structs whose JSON is what a setting row holds, or the config files.
STRUCT_SETTINGS = [
    ("internal/config/config.go", "File", "config."),
    ("internal/server/api_p2p.go", "p2pSettings", "p2p."),
    ("internal/server/api_remote.go", "remoteSettings", "remoteAccess."),
    ("internal/libtranscode/store.go", "Settings", "libtranscode.settings."),
    ("internal/libtranscode/tdarrlink.go", "TdarrSettings", "libtranscode.tdarr."),
]


def struct_json_fields(f, name):
    m = re.search(r"^type %s struct \{" % re.escape(name), f.masked, re.M)
    if not m:
        return None
    close = f.match_close(m.end() - 1)
    out = []
    for fm in re.finditer(r'`[^`]*json:"([^",]+)[^`]*`', f.src[m.end():close]):
        if fm.group(1) != "-":
            out.append((fm.group(1), m.end() + fm.start()))
    return out


def scan_settings(corpus, res):
    for rel, struct, prefix in STRUCT_SETTINGS:
        f = corpus.by_rel.get(rel)
        fields = struct_json_fields(f, struct) if f else None
        if fields is None:
            res.miss("setting", rel, struct, "a settings struct this script knows about was not found")
            continue
        for name, off in fields:
            res.add("setting", prefix + name, f.where(off))
    # settings.ini
    f = corpus.by_rel.get("internal/config/settings.go")
    fn = next((x for x in f.funcs() if x["name"] == "ReadSettings"), None) if f else None
    if fn:
        for h in re.finditer(r"switch key \{", f.masked[fn["body"]:fn["end"]]):
            for w, off in switch_cases(f, fn["body"] + h.end()):
                res.add("setting", "settings.ini." + w, f.where(off))
    else:
        res.miss("setting", "internal/config/settings.go", "ReadSettings", "the settings.ini reader was not found")

    reader = KeyReader(corpus, res, "setting", covered=SETTING_COVERED, covered_names=set(SETTING_LISTS) | set(SETTING_MAPS), allow_unknown=True)
    for f in corpus.files:
        for m in SETTING_CALL_RE.finditer(f.masked):
            args = f.call_args(m.end() - 1)
            if args:
                reader.read(f, args, 1, m.start(), m.group(1))
    reader.run()
    for rel, probe, key in SETTING_EXTRA:
        f = corpus.by_rel.get(rel)
        idx = f.src.find(probe) if f else -1
        if idx < 0:
            res.miss("setting", rel, probe, "a setting key this script knows about is no longer where it was")
        else:
            res.add("setting", key, f.where(idx))

    # The lists and maps of names.
    for f in corpus.files:
        for name in SETTING_LISTS:
            for m in re.finditer(r"\bvar %s\s*=\s*\[\]string\{" % name, f.masked):
                close = f.match_close(m.end() - 1)
                for s, e in f.split_top(m.end(), close):
                    v = corpus.eval_str(f, s, e, s)
                    if v is not None:
                        res.add("setting", v, f.where(s))
                    elif f.src[s:e].strip():
                        res.miss("setting", f.where(s), f.src[s:e], "an entry of %s that is not a string this reader can follow" % name)
        for m in re.finditer(r"\b%s\s*=\s*append\(\s*%s\s*,([^)]*)\)" % ("secretSettings", "secretSettings"), f.masked):
            pass  # secretSettings only repeats names of settingKeys (and one added by backups)
        for name in SETTING_MAPS:
            for m in re.finditer(r"\bvar %s\s*=\s*map\[string\]\w+\{" % name, f.masked):
                close = f.match_close(m.end() - 1)
                for s, e in f.split_top(m.end(), close):
                    parts = f.split_top(s, e, ":")
                    if len(parts) < 2:
                        continue
                    v = corpus.eval_str(f, parts[0][0], parts[0][1], s)
                    if v is not None:
                        res.add("setting", v, f.where(s))
                    elif f.src[parts[0][0]:parts[0][1]].strip():
                        res.miss("setting", f.where(s), f.src[parts[0][0]:parts[0][1]], "a key of %s that is not a string this reader can follow" % name)
        for m in re.finditer(r'\bsettingDefaults\["((?:[^"\\]|\\.)*)"\]\s*=', f.masked.replace('"', '"')):
            pass
        for m in re.finditer(r'\bsettingDefaults\[("(?:[^"\\]|\\.)*")\]\s*=', f.src):
            if f.masked[m.start()] == "s":  # code, not a comment
                res.add("setting", go_unquote(m.group(1)), f.where(m.start()))
        # Keys named in raw SQL: `... FROM settings WHERE key = 'brandName'` and the INSERT in internal/db.
        for m in re.finditer(r"settings\s+WHERE\s+key\s*=\s*'([\w.]+)'|INTO\s+settings\(key,\s*value\)\s+SELECT\s+'([\w.]+)'", f.src):
            res.add("setting", m.group(1) or m.group(2), f.where(m.start()))
        # The schema.* version rows of the database's tracks.
        if f.dir == "internal/db":
            for m in re.finditer(r'"(schema\.[a-z]+)"', f.src):
                if f.masked[m.start()] == '"':
                    res.add("setting", m.group(1), f.where(m.start()))


# ---------------------------------------------------------------------------
# table, column
# ---------------------------------------------------------------------------
# The database is SQLite. Its schema is the 0.8.0 baseline (internal/db/baseline080.sql) plus
# the migration lists in internal/db/*.go (SQL in backtick strings). Read:
#   CREATE TABLE [IF NOT EXISTS] name (...)  -> the table, and each column in the body
#       (constraint lines - PRIMARY KEY(..), UNIQUE(..), FOREIGN KEY, CHECK, CONSTRAINT - are
#       not columns);
#   ALTER TABLE name ADD COLUMN col ...      -> a column added later;
#   ALTER TABLE ... DROP COLUMN / RENAME     -> removes or renames (none exist today; if one
#       appears it is applied, and also noted in misses so it is looked at).
# There are no other stores (no bolt or other buckets). Indexes and triggers are not listed.

SQL_FILES_GO = ["internal/db/db.go", "internal/db/wittytv.go", "internal/db/metadata.go"]
SQL_FILE_RAW = "internal/db/baseline080.sql"
CREATE_RE = re.compile(r'CREATE\s+(?:VIRTUAL\s+)?TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?["`\[]?(\w+)["`\]]?\s*(\(|USING\b)', re.I)
ALTER_RE = re.compile(r'ALTER\s+TABLE\s+["`\[]?(\w+)["`\]]?\s+(ADD\s+COLUMN|ADD|DROP\s+COLUMN|RENAME\s+COLUMN|RENAME\s+TO)\s+["`\[]?(\w+)["`\]]?(?:\s+TO\s+["`\[]?(\w+)["`\]]?)?', re.I)


def sql_chunks(corpus):
    """(text, line_of(offset)) for every piece of SQL: the baseline file and the Go migration strings."""
    out = []
    p = ROOT / SQL_FILE_RAW
    if p.exists():
        text = p.read_text(encoding="utf-8")
        out.append((SQL_FILE_RAW, text, lambda off, t=text: t.count("\n", 0, off) + 1))
    for rel in SQL_FILES_GO:
        f = corpus.by_rel.get(rel)
        if not f:
            continue
        for s, e in f.raws:
            out.append((rel, f.src[s:e], lambda off, f=f, s=s: f.line(s + off)))
    return out


def strip_sql_comments(t):
    return re.sub(r"--[^\n]*", lambda m: " " * len(m.group(0)), t)


def paren_close(t, open_off):
    depth = 0
    for i in range(open_off, len(t)):
        if t[i] == "(":
            depth += 1
        elif t[i] == ")":
            depth -= 1
            if depth == 0:
                return i
    return -1


def split_sql_commas(t):
    out, depth, last = [], 0, 0
    for i, ch in enumerate(t):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        elif ch == "," and depth == 0:
            out.append((last, i))
            last = i + 1
    out.append((last, len(t)))
    return out


def scan_schema(corpus, res):
    tables = {}  # name -> {column: where}
    table_where = {}
    alters = []
    for rel, text, line_of in sql_chunks(corpus):
        t = strip_sql_comments(text)
        for m in CREATE_RE.finditer(t):
            name = m.group(1)
            where = "%s:%d" % (rel, line_of(m.start()))
            if m.group(2).upper().startswith("USING"):
                tables.setdefault(name, {})
                table_where.setdefault(name, where)
                res.miss("table", where, t[m.start():m.start() + 80], "a virtual table: its columns are not listed here")
                continue
            close = paren_close(t, m.end() - 1)
            if close < 0:
                res.miss("table", where, name, "the table definition's brackets do not close")
                continue
            cols = tables.setdefault(name, {})
            table_where.setdefault(name, where)
            body = t[m.end():close]
            for s, e in split_sql_commas(body):
                item = body[s:e].strip()
                if not item or re.match(r"(PRIMARY|UNIQUE|FOREIGN|CHECK|CONSTRAINT)\b", item, re.I):
                    continue
                cm = re.match(r'["`\[]?(\w+)["`\]]?', item)
                if cm:
                    cols.setdefault(cm.group(1), "%s:%d" % (rel, line_of(m.end() + s + (len(body[s:e]) - len(body[s:e].lstrip())))))
        for m in ALTER_RE.finditer(t):
            alters.append((m, rel, line_of(m.start())))
    for m, rel, line in alters:
        table, op, col, newname = m.group(1), re.sub(r"\s+", " ", m.group(2).upper()), m.group(3), m.group(4)
        where = "%s:%d" % (rel, line)
        if table not in tables:
            res.miss("column", where, m.group(0), "an ALTER TABLE for a table this reader did not see created")
            continue
        if op in ("ADD COLUMN", "ADD"):
            tables[table].setdefault(col, where)
        elif op == "DROP COLUMN":
            tables[table].pop(col, None)
            res.miss("column", where, m.group(0), "a column is dropped: check the Rust schema does not need it")
        elif op == "RENAME COLUMN" and newname:
            tables[table][newname] = tables[table].pop(col, where)
            res.miss("column", where, m.group(0), "a column is renamed: check the Rust schema")
        elif op == "RENAME TO":
            tables[col] = tables.pop(table)
            res.miss("table", where, m.group(0), "a table is renamed: check the Rust schema")
    for name, cols in tables.items():
        res.add("table", name, table_where.get(name, SQL_FILE_RAW))
        for c, w in cols.items():
            res.add("column", "%s.%s" % (name, c), w)
    # Go steps that rebuild a table (internal/db/gosteps.go) keep its columns: nothing to add.


# ---------------------------------------------------------------------------
# job
# ---------------------------------------------------------------------------
# Background work. Key forms:
#   task-type:<name>   a kind of task in the activity list: the Type* constants of
#                      internal/tasks, and the constants passed as tasks.Spec{Type: ...}
#   task:<title>       the title of a task a feature starts (tasks.Spec{Title: "..."}); run-time
#                      parts show as {}
#   bg:<name>          a named background goroutine: logging.Go("name", ...), s.background("name", ...),
#                      m.background("name", ...), p2p.Spawn("name", ...)
#   periodic:<dir>.<fn>  a periodic loop, named after the function it is in: time.NewTicker, time.Tick, or an
#                      endless `for {}` that waits with time.Sleep / time.After (this also catches some retry loops)
#   loop:<name>        logging.Loop("name", ...): a goroutine restarted after a panic
# The module job runner (jobs a module's manifest declares) is the bg:module jobs entry.

BG_RE = re.compile(r"(?<![\w.])logging\.(Go|Loop)\(")
TICK_RE = re.compile(r"\btime\.(?:NewTicker|Tick)\(")


def scan_jobs(corpus, res):
    # The names of background goroutines. KeyReader follows the helpers that pass a name on:
    # background("name", fn) in the server and Live TV, and p2p.Spawn("name", fn).
    bg = KeyReader(corpus, res, "job", fmt=lambda v: "bg:" + v, allow_unknown=True)
    loop = KeyReader(corpus, res, "job", fmt=lambda v: "loop:" + v, allow_unknown=True)
    for f in corpus.files:
        if f.dir == "internal/tasks":
            for m in re.finditer(r"^\s*(Type\w+)\s*=\s*\"", f.masked, re.M):
                v = corpus.eval_str(f, m.end() - 1, f.masked.find("\n", m.end()), m.start())
                if v:
                    res.add("job", "task-type:" + v, f.where(m.start()))
        for m in re.finditer(r"\bSpec\{", f.masked):
            close = f.match_close(m.end() - 1)
            if close < 0:
                continue
            body_s, body_e = m.end(), close
            for s, e in f.split_top(body_s, body_e):
                kv = f.split_top(s, e, ":")
                if len(kv) < 2:
                    continue
                k = f.src[kv[0][0]:kv[0][1]].strip()
                vs, ve = kv[1][0], e
                if k == "Type":
                    v = corpus.eval_str(f, vs, ve, s)
                    if v:
                        res.add("job", "task-type:" + v, f.where(s))
                elif k == "Title":
                    v = corpus.eval_str(f, vs, ve, s)
                    if v:
                        res.add("job", "task:" + v, f.where(s))
                    else:
                        res.miss("job", f.where(s), f.src[vs:ve], "a task title built from a variable")
        for m in BG_RE.finditer(f.masked):
            args = f.call_args(m.end() - 1)
            if args:
                (loop if m.group(1) == "Loop" else bg).read(f, args, 0, m.start(), "logging." + m.group(1))
        for m in TICK_RE.finditer(f.masked):
            fn = f.func_at(m.start())
            res.add("job", "periodic:%s.%s" % (f.dir, fn["name"] if fn else "(top level)"), f.where(m.start()))
        # An endless `for { ... }` that waits with time.Sleep or time.After is a periodic job too.
        for m in re.finditer(r"\bfor\s*\{", f.masked):
            close = f.match_close(m.end() - 1)
            if close > 0 and re.search(r"\btime\.(?:Sleep|After)\(", f.masked[m.end():close]):
                fn = f.func_at(m.start())
                res.add("job", "periodic:%s.%s" % (f.dir, fn["name"] if fn else "(top level)"), f.where(m.start()))
    bg.run()
    loop.run()


# ---------------------------------------------------------------------------
# event
# ---------------------------------------------------------------------------
# Live messages. Keys:
#   <name>                       a server-sent event name (es.send("sample", ...) in the files that
#                                use newEventStream: activity, statistics, watch-together,
#                                remote control), or a host event modules can wait for
#                                (hostEvents().publish("scan.finished", ...))
#   command:<name>               a remote-control command a controller sends a device (Cmd* in
#                                internal/wittyremote)
#   syncplay.command:<name>      a watch-together room command (Cmd* in internal/syncplay)
#   wittyconnect event:<name>    a line the WittyMediaClient helper writes ({"event": "name"})
#   wittyconnect cmd:<name>      a line the helper accepts ({"cmd": "name"})
# There are no WebSockets in the Go server.

def scan_events(corpus, res):
    for f in corpus.files:
        if "newEventStream" in f.src:
            for m in re.finditer(r"(?<![\w])(?:\w+\.)?send\(", f.masked):
                if f.masked[max(0, m.start() - 6):m.start()].strip().endswith("func"):
                    continue
                args = f.call_args(m.end() - 1)
                if not args:
                    continue
                v = corpus.eval_str(f, args[0][0], args[0][1], m.start())
                if v and "{}" not in v:
                    res.add("event", v, f.where(m.start()))
                elif f.src[args[0][0]:args[0][1]].strip().startswith('"'):
                    res.miss("event", f.where(m.start()), f.src[m.start():m.start() + 60], "an event name with a run-time part")
        for m in re.finditer(r"\bhostEvents\(\)\.publish\(", f.masked):
            args = f.call_args(m.end() - 1)
            if not args:
                continue
            v = corpus.eval_str(f, args[0][0], args[0][1], m.start())
            if v and "{}" not in v:
                res.add("event", v, f.where(m.start()))
            else:
                res.miss("event", f.where(m.start()), f.src[m.start():m.start() + 60], "a host event whose name is not a string this reader can follow")
        if f.dir == "internal/wittyremote":
            for m in re.finditer(r"^\s*(Cmd\w+)\s*=\s*\"([^\"]+)\"", f.src, re.M):
                res.add("event", "command:" + m.group(2), f.where(m.start()))
        if f.dir == "internal/syncplay":
            for m in re.finditer(r"^\s*(Cmd\w+)\s*=\s*\"([^\"]+)\"", f.src, re.M):
                res.add("event", "syncplay.command:" + m.group(2), f.where(m.start()))
        if f.rel == "cmd/wittyconnect/main.go":
            for m in re.finditer(r'"event":\s*"([^"]+)"', f.src):
                if f.masked[m.start()] == '"':
                    res.add("event", "wittyconnect event:" + m.group(1), f.where(m.start()))
            hm = re.search(r"switch cmd\.Cmd \{", f.masked)
            if hm:
                for w, off in switch_cases(f, hm.end()):
                    res.add("event", "wittyconnect cmd:" + w, f.where(off))
            else:
                res.miss("event", f.rel, "switch cmd.Cmd", "the helper's command switch was not found")


# ---------------------------------------------------------------------------
# Putting it together
# ---------------------------------------------------------------------------

def top_dir(where):
    """The top directory of a location: internal/server, pkg/sdui, cmd/wittyinfo, or the first folder."""
    parts = where.rsplit(":", 1)[0].split("/")
    if parts[0] in ("internal", "pkg", "cmd") and len(parts) > 2:
        return "/".join(parts[:2])
    return parts[0]


def head_sha():
    try:
        return subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    except Exception:
        return "unknown"


NOTE = (
    "Everything the Go server exposes, read from the Go source by scripts/rust/go-inventory.py. "
    "Every entry of every kind must have an equal in the Rust server before the Go directories are deleted. "
    "Entries are sorted by kind, key and first location; every location of a key is in its 'where' list. "
    "Key forms: route 'METHOD /path' with every path parameter written {} (ANY: no method given; includes "
    "the wittyinfo editor, the live-stream gate, the data-move page and the client helper's proxy); "
    "hostcall: 'METHOD /host/v1/path' for the host API a module's service calls, and the bare wire name "
    "('scan.choices') for module protocol calls and notifications and for the calls the server makes to engine programs; "
    "setting: a row of the database settings table (<key>, {} for a run-time part), <key>.<field> inside a "
    "setting that holds JSON, config.<name> for wms.json, settings.ini.<name> for settings.ini; "
    "table / column: the SQLite schema after every migration ('table', 'table.column'); "
    "flag: '<binary> --name', '<binary> <subcommand> --name', or '<binary> <subcommand>' for a command word "
    "(the server's own flags are accepted by every command that reads the server's configuration: backup, doctor, "
    "health, hardware, logs, metadata, reset, reset-2fa, reset-password, setup, serve and the tray program); "
    "env: the variable name; job: 'task-type:<name>', 'task:<title>', 'bg:<name>' (named background goroutine), "
    "'loop:<name>' (restarting goroutine) or 'periodic:<dir>.<function>' (periodic loop); event: the server-sent event name or host event type, "
    "'command:<name>' (remote control), 'syncplay.command:<name>', 'wittyconnect event:<name>' / 'wittyconnect cmd:<name>'. "
    "'counts.byTopDir' counts an entry once for every top directory it appears in. "
    "'generatedFrom' is the commit the script ran on; --check ignores it. "
    "Not covered, by design: routes a module declares in its manifest (they are served under "
    "ANY /api/modules/{}/{}), indexes and triggers of the database, and anything in a _test.go file, scripts/ or testdata/."
)


def build():
    verify_externals()
    corpus = Corpus()
    res = Result()
    scan_routes(corpus, res)
    scan_settings(corpus, res)
    scan_schema(corpus, res)
    scan_flags(corpus, res)
    scan_env(corpus, res)
    scan_hostcalls(corpus, res)
    scan_jobs(corpus, res)
    scan_events(corpus, res)

    def where_key(w):
        p, _, n = w.rpartition(":")
        return (p, int(n)) if n.isdigit() else (w, 0)

    entries = []
    by_kind = {k: 0 for k in KINDS}
    by_dir = defaultdict(lambda: defaultdict(int))
    for kind in KINDS:
        for key in sorted(res.entries[kind]):
            wheres = sorted(res.entries[kind][key], key=where_key)
            entries.append({"kind": kind, "key": key, "where": wheres})
            by_kind[kind] += 1
            for d in sorted({top_dir(w) for w in wheres}):
                by_dir[d][kind] += 1
                by_dir[d]["total"] += 1
    # Sorted by kind, then key, then first location (the order above already is: keys are unique per kind).
    entries.sort(key=lambda e: (KINDS.index(e["kind"]), e["key"], where_key(e["where"][0])))
    misses = sorted(res.misses, key=lambda m: (m["kind"], where_key(m["where"]), m["what"]))
    seen, uniq = set(), []
    for m in misses:
        k = (m["kind"], m["where"], m["what"])
        if k not in seen:
            seen.add(k)
            uniq.append(m)
    # Every directory that was scanned shows, with a total of 0 if nothing in it is exposed (pkg/sdui).
    for f in corpus.files:
        by_dir[top_dir(f.rel + ":1")]["total"] += 0
    counts = {
        "byKind": dict(by_kind, total=sum(by_kind.values())),
        "goFilesScanned": len(corpus.files),
        "byTopDir": {d: dict(sorted(v.items(), key=lambda kv: (kv[0] == "total", kv[0]))) for d, v in sorted(by_dir.items())},
    }
    return {"generatedFrom": head_sha(), "note": NOTE, "counts": counts, "misses": uniq, "entries": entries}


def dump(doc):
    return json.dumps(doc, indent=1, ensure_ascii=False) + "\n"


def main(argv):
    check = "--check" in argv
    doc = build()
    if check:
        if not OUT.exists():
            print("%s does not exist; run scripts/rust/go-inventory.py" % OUT.relative_to(ROOT), file=sys.stderr)
            return 1
        old = json.loads(OUT.read_text(encoding="utf-8"))
        a = dict(old)
        b = dict(doc)
        a.pop("generatedFrom", None)
        b.pop("generatedFrom", None)
        if a != b or OUT.read_text(encoding="utf-8") != dump(dict(doc, generatedFrom=old.get("generatedFrom"))):
            print("%s is out of date: run python3 scripts/rust/go-inventory.py" % OUT.relative_to(ROOT), file=sys.stderr)
            return 1
        print("%s is up to date (%d entries)" % (OUT.relative_to(ROOT), len(doc["entries"])))
        return 0
    if "--stdout" in argv:  # for go-removal.py's check, run on another commit's tree
        sys.stdout.write(dump(doc))
        return 0
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(dump(doc), encoding="utf-8")
    print("wrote %s: %d entries, %d misses" % (OUT.relative_to(ROOT), len(doc["entries"]), len(doc["misses"])))
    for k in KINDS:
        print("  %-9s %d" % (k, doc["counts"]["byKind"][k]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
