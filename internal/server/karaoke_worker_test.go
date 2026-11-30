// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"bufio"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/separator"
)

// fakeDemucsEnv makes this test program stand in for the installed Demucs kept running between
// songs (internal/separator/demucs_worker.py): TestMain hands over to fakeDemucsWorker when it's set.
const fakeDemucsEnv = "WMS_TEST_FAKE_DEMUCS"

// fakeDemucsWorker speaks the worker's lines: READY, then for each song its four parts (copies of
// the song, which is audio) and DONE.
func fakeDemucsWorker() {
	fmt.Println("READY")
	in := bufio.NewScanner(os.Stdin)
	for in.Scan() {
		var job struct{ Input, Output string }
		if json.Unmarshal(in.Bytes(), &job) != nil {
			os.Exit(2)
		}
		song, err := os.ReadFile(job.Input)
		if err != nil {
			fmt.Println("FAIL the song can't be read")
			continue
		}
		dir := filepath.Join(job.Output, "htdemucs", "song")
		_ = os.MkdirAll(dir, 0o755)
		fmt.Fprint(os.Stderr, " 50%|#####     |")
		for _, part := range []string{"vocals", "drums", "bass", "other"} {
			_ = os.WriteFile(filepath.Join(dir, part+".flac"), song, 0o644)
		}
		fmt.Println("DONE 0.1 cpu")
	}
}

// fakeInstalledDemucs makes the server's separator folder read as a finished install whose Python is
// this test program.
func fakeInstalledDemucs(t *testing.T, ts *testServer) string {
	t.Helper()
	dir := ts.separatorDir()
	py := filepath.Join(dir, "venv", "bin", "python")
	if runtime.GOOS == "windows" {
		py = filepath.Join(dir, "venv", "Scripts", "python.exe")
	}
	if err := os.MkdirAll(filepath.Dir(py), 0o755); err != nil {
		t.Fatal(err)
	}
	self, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	if os.Link(self, py) != nil && os.Symlink(self, py) != nil {
		src, err := os.Open(self)
		if err != nil {
			t.Fatal(err)
		}
		defer src.Close()
		dst, err := os.OpenFile(py, os.O_CREATE|os.O_WRONLY, 0o755)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := io.Copy(dst, src); err != nil {
			t.Fatal(err)
		}
		dst.Close()
	}
	info, _ := json.Marshal(separator.Info{Version: "4.0.1", Model: separator.Model, Accel: "cpu", Installed: time.Now()})
	put(t, filepath.Join(dir, "installed.json"), info)
	t.Setenv(fakeDemucsEnv, "1")
	t.Cleanup(ts.sepWorker.Stop)
	return dir
}

// The installed Demucs is started once and separates one song after another; removing it stops it
// first (it holds its folder's files open while it runs).
func TestKaraokeKeepsTheInstalledSeparatorRunning(t *testing.T) {
	f := newExtrasFixture(t)
	ts := f.ts
	dir := fakeInstalledDemucs(t, ts)
	other := ts.item(t, &library.Item{LibraryID: f.song.LibraryID, Kind: "audio", Path: filepath.Join(filepath.Dir(f.song.Path), "02 Other.flac"), Title: "Other"})
	put(t, other.Path, testFLAC)

	for i, it := range []*library.Item{f.song, other} {
		url := fmt.Sprintf("/api/media/%d/karaoke", it.ID)
		// As the web player asks: it makes its own quick version, so only the separated one is made.
		if a := decode[karaokeAnswer](t, ts.do(t, "POST", url+"/prepare?quick=0", f.adult, nil)); a.State != "preparing" {
			t.Fatalf("song %d, asked: %+v", i+1, a)
		}
		a := karaokeUntil(t, ts, url, f.adult, func(a karaokeAnswer) bool { return a.State != "preparing" })
		if a.State != "ready" || a.Quality != "stems" || a.Mix != "parts" || len(a.Stems) != 4 {
			t.Fatalf("song %d: %+v", i+1, a)
		}
		if ts.mediaJobTask(fmt.Sprintf("stems-approx:%d", it.ID)) != "" {
			t.Errorf("song %d: a quick version was made though none was asked for", i+1)
		}
	}
	if n := ts.sepWorker.Starts(); n != 1 || !ts.sepWorker.Running() {
		t.Errorf("two songs started Demucs %d times (running %v); once is the point", n, ts.sepWorker.Running())
	}
	st := decode[map[string]any](t, ts.do(t, "GET", "/api/karaoke/status", f.admin, nil))
	if sep := st["separator"].(map[string]any); sep["source"] != "installed" || st["songs"] != float64(2) {
		t.Errorf("status: %v", st)
	}

	if w := ts.do(t, "DELETE", "/api/karaoke/separator", f.admin, nil); w.Code != 200 {
		t.Fatalf("removing it: %d %s", w.Code, w.Body)
	}
	if ts.sepWorker.Running() {
		t.Error("removed, and still running")
	}
	if _, err := os.Stat(dir); !os.IsNotExist(err) {
		t.Errorf("removed, and its folder is still there: %v", err)
	}
}
