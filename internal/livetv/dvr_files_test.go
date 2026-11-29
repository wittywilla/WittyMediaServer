// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package livetv

import (
	"context"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// A guide entry with a long title and a long sub-title (some guides put the synopsis there) made
// a file name longer than a file system takes. Looking for a free name then went round for ever:
// "too long" isn't "not there".
func TestRecordPathFitsAFileName(t *testing.T) {
	m := bareManager(t)
	folder := t.TempDir()
	m.Folder = func() string { return folder }
	type answer struct {
		p   string
		err error
	}
	got := make(chan answer, 1)
	go func() {
		p, err := m.recordPath(&Recording{Title: strings.Repeat("a", 130), Sub: strings.Repeat("b", 130), Start: time.Now().Unix()})
		got <- answer{p, err}
	}()
	select {
	case a := <-got:
		if a.err != nil {
			t.Fatalf("no path: %v", a.err)
		}
		if n := len(filepath.Base(a.p)); n > 255 {
			t.Errorf("a file name of %d bytes", n)
		}
		if err := os.WriteFile(a.p, []byte("x"), 0o644); err != nil {
			t.Errorf("the path can't be written: %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("still looking for a free name")
	}
	// A title cut to length doesn't end in a space or a full stop (Windows drops them from a
	// folder's name, and the file then has no folder).
	if s := safeFileName(strings.Repeat("a", 119) + " . tail"); strings.HasSuffix(s, " ") || strings.HasSuffix(s, ".") {
		t.Errorf("%q ends in a space or a full stop", s)
	}
}

// A folder that can't be reached is said so, not asked about for ever.
func TestRecordPathStopsOnAFolderItCantRead(t *testing.T) {
	m := bareManager(t)
	// A file where the title's folder would be: nothing can be looked up inside it.
	folder := t.TempDir()
	if err := os.WriteFile(filepath.Join(folder, "News"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	m.Folder = func() string { return folder }
	done := make(chan error, 1)
	go func() {
		_, err := m.recordPath(&Recording{Title: "News", Start: time.Now().Unix()})
		done <- err
	}()
	select {
	case err := <-done:
		if err == nil {
			t.Error("a path inside a file")
		}
	case <-time.After(5 * time.Second):
		t.Fatal("still looking for a free name")
	}
}

// A recording whose file can't be written isn't a stream that dropped: opening the channel again
// can't help, and it must not end as "done" with nothing recorded.
func TestRecordingThatCantWriteItsFileFails(t *testing.T) {
	defer func(f, x time.Duration) { recordingRetryFirst, recordingRetryMax = f, x }(recordingRetryFirst, recordingRetryMax)
	recordingRetryFirst, recordingRetryMax = 20*time.Millisecond, 20*time.Millisecond
	m, f := testManager(t)
	srv := iptvServer(t)
	_, ch := addIPTV(t, f, srv)
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	o, err := m.Open(ctx, ch[0].ID)
	if err != nil {
		t.Fatal(err)
	}
	last, gaps, err := m.writeAll(ctx, slog.Default(), o, ch[0].ID, filepath.Join(t.TempDir(), "gone", "x.ts"))
	if last != nil {
		last.Release()
	}
	if err == nil || gaps != 0 {
		t.Errorf("err %v after %d tries at the stream; want the file's error at once", err, gaps)
	}
	if ctx.Err() != nil {
		t.Error("it went on to the end of the recording")
	}
}
