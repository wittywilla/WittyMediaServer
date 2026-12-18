# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""Calls to the server, as an app makes them: JSON in and out, a bearer token, and nothing else."""
import http.client
import json
import urllib.parse

BASE = "/api/v2"


class Pending(Exception):
    """What this step needs isn't in the build yet. Not a failure: the report lists it as pending, with why."""


class Answer:
    def __init__(self, status, headers, body):
        self.status, self.headers, self.body = status, headers, body

    @property
    def json(self):
        try:
            return json.loads(self.body) if self.body else None
        except ValueError:
            return None

    @property
    def code(self):
        j = self.json
        return j.get("code") if isinstance(j, dict) else None

    def text(self, limit=400):
        return self.body[:limit].decode("utf-8", "replace")

    def __repr__(self):
        return f"HTTP {self.status} {self.text(300)}"


class Client:
    """One device: a token, or none."""

    def __init__(self, port, token=None, timeout=60):
        self.port, self.token, self.timeout = port, token, timeout

    def signed(self, token):
        return Client(self.port, token, self.timeout)

    def raw(self, method, path, body=None, headers=None, base=BASE):
        h = dict(headers or {})
        if self.token:
            h.setdefault("Authorization", f"Bearer {self.token}")
        data = body
        if body is not None and not isinstance(body, (bytes, bytearray)):
            data = json.dumps(body).encode()
            h.setdefault("Content-Type", "application/json")
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=self.timeout)
        try:
            c.request(method, base + path, data, h)
            r = c.getresponse()
            return Answer(r.status, {k.lower(): v for k, v in r.getheaders()}, r.read())
        finally:
            c.close()

    def call(self, method, path, body=None, expect=None, what=None, **kw):
        """A call that must answer `expect` (a status or a tuple of them). A planned operation (501) is Pending."""
        a = self.raw(method, path, body, **kw)
        if a.status == 501:
            raise Pending(f"{method} {path} answers 501 ({a.code or 'planned'}): {what or 'not built yet'}")
        if expect is not None:
            want = expect if isinstance(expect, tuple) else (expect,)
            if a.status not in want:
                raise AssertionError(f"{method} {path}: expected {'/'.join(map(str, want))}, got {a!r}")
        return a

    def get(self, path, expect=200, **kw):
        return self.call("GET", path, expect=expect, **kw)

    def post(self, path, body=None, expect=(200, 201), **kw):
        return self.call("POST", path, body if body is not None else {}, expect=expect, **kw)

    def put(self, path, body, expect=(200, 204), **kw):
        return self.call("PUT", path, body, expect=expect, **kw)

    def patch(self, path, body, expect=(200, 204), **kw):
        return self.call("PATCH", path, body, expect=expect, **kw)

    def delete(self, path, expect=(200, 204), **kw):
        return self.call("DELETE", path, expect=expect, **kw)

    def url(self, path, base=BASE):
        return f"http://127.0.0.1:{self.port}{base}{path}"


def q(**params):
    """A query string from the parameters that are set."""
    p = {k: v for k, v in params.items() if v is not None}
    return ("?" + urllib.parse.urlencode(p)) if p else ""
