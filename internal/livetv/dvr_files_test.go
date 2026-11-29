// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package livetv

import (
	"context"
	"errors"
	"log/slog"
	"net/http"
	"net/http/httptest"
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

// "Cancel and delete" of a recording that is running: the recorder still has the file open when
// it is told to stop, and on Windows an open file can't be removed. The delete failed, the row
// stayed, and the recording then ended as done. The recorder is waited for first.
func TestCancelAndDeleteARunningRecording(t *testing.T) {
	m, f := testManager(t)
	// A stream that goes on for as long as anyone listens.
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		for r.Context().Err() == nil {
			if _, err := w.Write(tsData(50, false)); err != nil {
				return
			}
			w.(http.Flusher).Flush()
			time.Sleep(10 * time.Millisecond)
		}
	}))
	t.Cleanup(srv.Close)
	ch := f.add(1, Channel{Number: "9", Name: "Endless", Driver: "iptv"}, srv.URL+"/live.ts")
	folder := t.TempDir()
	m.Folder = func() string { return folder }
	ctx := context.Background()
	now := time.Now().Unix()
	r, err := m.Schedule(ctx, ch.ID, 1, "Endless", "", now, now+60)
	if err != nil {
		t.Fatal(err)
	}
	m.startDue(ctx)
	path := ""
	for deadline := time.Now().Add(10 * time.Second); time.Now().Before(deadline); time.Sleep(20 * time.Millisecond) {
		if got, err := m.recording(ctx, r.ID); err == nil && got.Path != "" {
			if st, err := os.Stat(got.Path); err == nil && st.Size() > 0 {
				path = got.Path
				break
			}
		}
	}
	if path == "" {
		t.Fatal("the recording never wrote anything")
	}
	if err := m.CancelRecording(ctx, r.ID, true); err != nil {
		t.Fatalf("cancel and delete: %v", err)
	}
	if _, err := os.Stat(path); err == nil {
		t.Error("the file is still there")
	}
	if _, err := m.recording(ctx, r.ID); !errors.Is(err, ErrNotFound) {
		t.Errorf("the recording is still listed: %v", err)
	}
	if n := f.used(1); n != 0 {
		t.Errorf("%d tuners still taken", n)
	}
}
