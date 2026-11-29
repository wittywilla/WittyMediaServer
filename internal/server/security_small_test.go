// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Every way Windows spells a path on another machine or a device is one, the NT form too
// (\??\UNC\host\share is \host\share): a path typed from another device mustn't make the server
// call out to a machine of someone's choosing.
func TestOtherMachineKnowsEverySpelling(t *testing.T) {
	for _, p := range []string{`\\host\share`, `//host/share`, `\\?\UNC\host\share`, `\\.\pipe\x`, `\??\UNC\host\share`, `/??/UNC/host/share`, ` \??\UNC\host\share`, `\??\GLOBALROOT\Device\Mup\host\share`} {
		if !otherMachine(p) {
			t.Errorf("%q counted as a folder on this machine", p)
		}
	}
	for _, p := range []string{`C:\Media`, `D:/Media/Films`, `/srv/media`, `/mnt/a b/films`, `relative\path`, `/srv/what??/x`} {
		if otherMachine(p) {
			t.Errorf("%q counted as another machine", p)
		}
	}
}

// What signs someone in or seats them never reaches the log by way of a request's query: a
// pairing's check (k), a watch party's seat (member), and the rest of what the log's own net
// calls secret, wherever in the query they stand.
func TestQueryInLogsHoldsNoSecrets(t *testing.T) {
	for _, q := range []string{"k=abc123def456", "member=SEATSEAT", "x=1&member=SEATSEAT", "code=123456", "sid=abcdef", "session=abcdef&x=1", "sign=abcdef", "hash=abcdef", "token=abcdef", "st=abcdef", "%6b=abc123def456"} {
		got := redactQuery(q)
		v, err := url.ParseQuery(got)
		if err != nil {
			t.Errorf("%q became %q", q, got)
			continue
		}
		for name, vals := range v {
			for _, val := range vals {
				if name != "x" && val != "REDACTED" {
					t.Errorf("%q is logged as %q", q, got)
				}
			}
		}
	}
	if got := redactQuery("limit=50&sort=title"); got != "limit=50&sort=title" {
		t.Errorf("a plain query became %q", got)
	}
}

// A module's pictures are in its own folder under the artwork folder, and "." or ".." is no
// module: the artwork of every library is one folder up.
func TestModuleImageNeedsAModule(t *testing.T) {
	ts := newTestServer(t)
	_, tok := ts.user(t, "pal", "adult", false, "")
	if err := os.MkdirAll(filepath.Join(ts.Cfg.ImagesDir, "modules", "wittyplay"), 0o755); err != nil {
		t.Fatal(err)
	}
	png := "\x89PNG\r\n\x1a\n" + strings.Repeat("\x00", 64)
	for _, p := range []string{filepath.Join(ts.Cfg.ImagesDir, "poster.png"), filepath.Join(ts.Cfg.ImagesDir, "modules", "inner.png"), filepath.Join(ts.Cfg.ImagesDir, "modules", "wittyplay", "cover.png")} {
		if err := os.WriteFile(p, []byte(png), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if w := ts.do(t, "GET", "/api/module-images/wittyplay/cover.png", tok, nil); w.Code != 200 {
		t.Fatalf("a module's picture: %d", w.Code)
	}
	for _, name := range []string{"..", ".", "..."} {
		if validModuleName(name) {
			t.Errorf("%q counted as a module", name)
		}
	}
	for _, p := range []string{"/api/module-images/%2e%2e/poster.png", "/api/module-images/%2e/inner.png"} {
		if w := ts.do(t, "GET", p, tok, nil); w.Code == 200 {
			t.Errorf("%s was served", p)
		}
	}
}
