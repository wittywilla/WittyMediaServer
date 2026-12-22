// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package mediaextras

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

var (
	mp4Head  = []byte("\x00\x00\x00\x20ftypisom\x00\x00\x02\x00isomiso2mp41")
	webmHead = []byte("\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\xf7\x81\x01\x42\xf2\x81\x04\x42\xf3\x81\x08\x42\x82\x84webm")
)

func write(t *testing.T, p string, b []byte) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(p, b, 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestMagic(t *testing.T) {
	for _, c := range []struct {
		b     []byte
		video string
	}{
		{mp4Head, ".mp4"},
		{webmHead, ".webm"},
		{[]byte("fLaC\x00\x00\x00\x22"), ""},
		{[]byte("RIFF\x24\x00\x00\x00WAVEfmt "), ""},
		{[]byte("OggS\x00\x02"), ""},
		{[]byte("ID3\x04\x00\x00"), ""},
		{[]byte{0xFF, 0xFB, 0x90, 0x00}, ""},
		{[]byte{0xFF, 0xF1, 0x50, 0x80}, ""},
		{[]byte("<html><script>"), ""},
		{[]byte("\x89PNG\r\n\x1a\n"), ""},
		{[]byte("\x1a\x45\xdf\xa3 matroska"), ""},
		{nil, ""},
	} {
		if got := VideoExt(c.b); got != c.video {
			t.Errorf("video %q: %q", c.b, got)
		}
	}
}

		}
	}
}

func TestSaveUpload(t *testing.T) {
	root := t.TempDir()
	body := append(append([]byte{}, mp4Head...), bytes.Repeat([]byte{1}, 1000)...)
	dst, n, err := SaveUpload(root, "12-abc/canvas", bytes.NewReader(body), 4096, VideoExt)
	if err != nil || n != int64(len(body)) || filepath.Base(dst) != "canvas.mp4" {
		t.Fatalf("%v %d %s", err, n, dst)
	}
	if b, _ := os.ReadFile(dst); !bytes.Equal(b, body) {
		t.Error("not the same file")
	}
	if p := FirstPlain(root, "12-abc/canvas", CanvasExts); p != dst {
		t.Errorf("first plain %q", p)
	}

	// Wrong kind: nothing is kept.
	if _, _, err := SaveUpload(root, "13-abc/canvas", strings.NewReader("<html><script>alert(1)</script>"), 4096, VideoExt); !errors.Is(err, ErrBadType) {
		t.Errorf("html: %v", err)
	}
	// Too big: nothing is kept, and the old one stays.
	big := append(append([]byte{}, mp4Head...), bytes.Repeat([]byte{1}, 5000)...)
	if _, _, err := SaveUpload(root, "12-abc/canvas", bytes.NewReader(big), 4096, VideoExt); !errors.Is(err, ErrTooBig) {
		t.Errorf("big: %v", err)
	}
	if b, _ := os.ReadFile(dst); !bytes.Equal(b, body) {
		t.Error("a refused upload replaced the old one")
	}
	if _, err := os.Stat(filepath.Join(root, "13-abc")); err == nil {
		entries, _ := os.ReadDir(filepath.Join(root, "13-abc"))
		if len(entries) != 0 {
			t.Errorf("left behind: %v", entries)
		}
	}
	// Names that lead elsewhere.
	for _, rel := range []string{"../x", "a/../../x", "/abs", "a//b", "a/./b", ""} {
		if _, _, err := SaveUpload(root, rel, bytes.NewReader(body), 4096, VideoExt); err == nil {
			t.Errorf("%q was taken", rel)
		}
	}
	// A link where a folder goes isn't written through.
	if runtime.GOOS != "windows" {
		outside := t.TempDir()
		if err := os.Symlink(outside, filepath.Join(root, "evil")); err != nil {
			t.Fatal(err)
		}
		if _, _, err := SaveUpload(root, "evil/canvas", bytes.NewReader(body), 4096, VideoExt); err == nil {
			t.Error("wrote through a link")
		}
		if entries, _ := os.ReadDir(outside); len(entries) != 0 {
			t.Errorf("outside: %v", entries)
		}
	}

	found, err := RemoveMatching(root, "12-abc/canvas", CanvasExts)
	if err != nil || !found {
		t.Errorf("remove: %v %v", found, err)
	}
	if found, _ := RemoveMatching(root, "12-abc/canvas", CanvasExts); found {
		t.Error("removed twice")
	}
	if _, err := RemoveMatching(root, "../x", CanvasExts); err == nil {
		t.Error("removed outside")
	}
}

func TestKey(t *testing.T) {
	a, b := Key(5, "/m/a.mp4"), Key(5, "/m/b.mp4")
	if a == b || !strings.HasPrefix(a, "5-") {
		t.Errorf("%s %s", a, b)
	}
	if Key(5, "/m/a.mp4") != a {
		t.Error("not stable")
	}
}
