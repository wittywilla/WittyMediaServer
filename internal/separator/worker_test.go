// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package separator

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

// The stand-in for demucs_worker.py is this test program itself, started with SEP_FAKE_WORKER
// set: it speaks the same lines, so the tests run wherever Go does, with no Python.
//
//	a song named *fail*   FAIL, and it carries on
//	a song named *die*    it ends without a word
//	a song named *slow*   it never finishes (until it's stopped)
func TestMain(m *testing.M) {
	if os.Getenv("SEP_FAKE_WORKER") != "" {
		fakeWorker()
		return
	}
	os.Exit(m.Run())
}

func fakeWorker() {
	if os.Getenv("SEP_FAKE_WORKER") == "never-ready" {
		time.Sleep(time.Minute)
		return
	}
	// One line per start, so a test can count them, with what it was started with.
	if log := os.Getenv("SEP_FAKE_LOG"); log != "" {
		f, _ := os.OpenFile(log, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644)
		fmt.Fprintln(f, strings.Join(os.Args[1:], " "))
		f.Close()
	}
	fmt.Println("READY")
	in := bufio.NewScanner(os.Stdin)
	for in.Scan() {
		var job struct{ Input, Output string }
		if json.Unmarshal(in.Bytes(), &job) != nil {
			os.Exit(2)
		}
		switch {
		case strings.Contains(job.Input, "die"):
			os.Exit(3)
		case strings.Contains(job.Input, "slow"):
			time.Sleep(time.Minute)
		case strings.Contains(job.Input, "fail"):
			fmt.Println("FAIL the card's memory is full")
			continue
		}
		fmt.Fprint(os.Stderr, " 50%|#####     |")
		// Progress and DONE travel down two pipes, read by two goroutines, and the worker stops listening for a
		// song's progress the moment it is done: a real separation says DONE long after its last progress line.
		time.Sleep(200 * time.Millisecond)
		dir := filepath.Join(job.Output, "htdemucs", "song")
		_ = os.MkdirAll(dir, 0o755)
		_ = os.WriteFile(filepath.Join(dir, "vocals.wav"), []byte(job.Input), 0o644)
		fmt.Println("DONE 0.1 cpu")
	}
}

// safeBuffer is a buffer the worker's reader may write while the test reads it.
type safeBuffer struct {
	mu sync.Mutex
	b  bytes.Buffer
}

func (s *safeBuffer) Write(p []byte) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.b.Write(p)
}

func (s *safeBuffer) String() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.b.String()
}

// fakeInstall is a folder that reads as an installed Demucs, whose "Python" is this test program.
func fakeInstall(t *testing.T, accel string) (dir string, f *Found, env []string, log string) {
	t.Helper()
	dir = t.TempDir()
	in, _ := json.Marshal(Info{Version: "4.0.1", Model: Model, Accel: accel, Installed: time.Now()})
	if err := os.WriteFile(filepath.Join(dir, infoFile), in, 0o644); err != nil {
		t.Fatal(err)
	}
	log = filepath.Join(dir, "starts.log")
	f = &Found{Name: "Demucs", Path: os.Args[0], Installed: true, Accel: AccelByID(accel)}
	env = append(os.Environ(), "SEP_FAKE_WORKER=1", "SEP_FAKE_LOG="+log)
	return dir, f, env, log
}

func TestWorkerKeepsDemucsBetweenSongs(t *testing.T) {
	dir, f, env, log := fakeInstall(t, "cuda")
	var w Worker
	t.Cleanup(w.Stop)
	ctx := context.Background()
	for i, song := range []string{"one.flac", "two.flac", "three.flac"} {
		out := filepath.Join(t.TempDir(), "out")
		var said safeBuffer
		if err := w.Separate(ctx, dir, f, env, song, out, &said); err != nil {
			t.Fatalf("song %d: %v", i+1, err)
		}
		if b, err := os.ReadFile(filepath.Join(out, "htdemucs", "song", "vocals.wav")); err != nil || string(b) != song {
			t.Errorf("song %d: its parts aren't where Demucs puts them: %q %v", i+1, b, err)
		}
		// Its progress bar reaches whoever asked for this song.
		for deadline := time.Now().Add(5 * time.Second); !strings.Contains(said.String(), "50%") && time.Now().Before(deadline); time.Sleep(10 * time.Millisecond) {
		}
		if !strings.Contains(said.String(), "50%") {
			t.Errorf("song %d: no progress passed on: %q", i+1, said.String())
		}
	}
	if w.Starts() != 1 || !w.Running() {
		t.Errorf("three songs started it %d times (running %v); once is the point", w.Starts(), w.Running())
	}
	started, _ := os.ReadFile(log)
	if got := strings.TrimSpace(string(started)); !strings.Contains(got, workerScriptFile) || !strings.Contains(got, "--model htdemucs --idle 600") || !strings.HasSuffix(got, "--device cuda") {
		t.Errorf("started with %q", got)
	}
	if b, err := os.ReadFile(filepath.Join(dir, workerScriptFile)); err != nil || !bytes.Equal(b, workerScript) {
		t.Errorf("the worker's program wasn't written into the install: %v", err)
	}

	// A song that fails is said, and the next one still gets its turn from the same worker.
	var song *ErrSong
	if err := w.Separate(ctx, dir, f, env, "fail.flac", t.TempDir(), nil); !errors.As(err, &song) || song.Why != "the card's memory is full" {
		t.Fatalf("a failed song: %v", err)
	}
	if err := w.Separate(ctx, dir, f, env, "four.flac", t.TempDir(), nil); err != nil || w.Starts() != 1 {
		t.Errorf("after a failed song: %v, started %d times", err, w.Starts())
	}

	// Another device chosen in Settings: another worker, on that device.
	cpu := *f
	cpu.Accel = cpuAccel
	if err := w.Separate(ctx, dir, &cpu, env, "five.flac", t.TempDir(), nil); err != nil || w.Starts() != 2 {
		t.Fatalf("on the processor: %v, started %d times", err, w.Starts())
	}
	started, _ = os.ReadFile(log)
	if lines := strings.Split(strings.TrimSpace(string(started)), "\n"); len(lines) != 2 || !strings.HasSuffix(lines[1], "--device cpu") {
		t.Errorf("starts: %q", started)
	}

	// DirectML runs the converted model.
	dml := *f
	dml.Accel = dmlAccel
	if args, _ := workerArgs(dir, &dml, Model, 0); !strings.Contains(strings.Join(args, " "), "--onnx "+filepath.Join(dir, "models", onnxModelFile)+" --provider dml") {
		t.Errorf("DirectML's arguments: %q", args)
	}

	w.Stop()
	if w.Running() {
		t.Error("still running after Stop")
	}
}

func TestWorkerThatGoesIsStartedAgain(t *testing.T) {
	dir, f, env, _ := fakeInstall(t, "cuda")
	var w Worker
	t.Cleanup(w.Stop)
	ctx := context.Background()
	if err := w.Separate(ctx, dir, f, env, "one.flac", t.TempDir(), nil); err != nil {
		t.Fatal(err)
	}
	// It dies in the middle of a song: that song fails (the server does it its other way)...
	var song *ErrSong
	if err := w.Separate(ctx, dir, f, env, "die.flac", t.TempDir(), nil); err == nil || errors.As(err, &song) {
		t.Fatalf("a worker that died: %v", err)
	}
	if w.Running() {
		t.Error("a dead worker is said to be running")
	}
	// ...and the next song starts a new one.
	if err := w.Separate(ctx, dir, f, env, "two.flac", t.TempDir(), nil); err != nil || w.Starts() != 2 {
		t.Errorf("after it died: %v, started %d times", err, w.Starts())
	}

	// A task stopped by its owner stops the worker with it: the card is given back at once.
	stopping, stop := context.WithCancel(ctx)
	time.AfterFunc(300*time.Millisecond, stop)
	began := time.Now()
	if err := w.Separate(stopping, dir, f, env, "slow.flac", t.TempDir(), nil); !errors.Is(err, context.Canceled) {
		t.Errorf("a stopped song: %v", err)
	}
	if time.Since(began) > 20*time.Second || w.Running() {
		t.Errorf("stopping took %s, running %v", time.Since(began), w.Running())
	}
}

func TestWorkerThatNeverGetsReady(t *testing.T) {
	dir, f, env, _ := fakeInstall(t, "cuda")
	env = append(env, "SEP_FAKE_WORKER=never-ready")
	old := workerReady
	workerReady = 300 * time.Millisecond
	defer func() { workerReady = old }()
	var w Worker
	if err := w.Separate(context.Background(), dir, f, env, "one.flac", t.TempDir(), nil); err == nil || w.Running() {
		t.Errorf("a worker that never said READY: %v, running %v", err, w.Running())
	}
	// Only the Demucs the server installed is run this way.
	if err := w.Separate(context.Background(), dir, &Found{Name: "Spleeter", Path: os.Args[0]}, env, "one.flac", t.TempDir(), nil); err == nil {
		t.Error("a separator found on the machine was kept running")
	}
}

func TestOnGraphics(t *testing.T) {
	for words, want := range map[string]bool{
		"python -m demucs -n htdemucs -d cuda -o {output} {input}":            true,
		"python -m demucs -n htdemucs -d mps -o {output} {input}":             true,
		"python -m demucs -n htdemucs -d cpu -o {output} {input}":             false,
		"python demucs_onnx.py separate --onnx m.onnx --provider dml -o o in": true,
		"spleeter separate -p spleeter:4stems -o {output} {input}":            false,
		"demucs -n htdemucs -o {output} {input}":                              false,
	} {
		if got := OnGraphics(strings.Fields(words)); got != want {
			t.Errorf("%q: %v", words, got)
		}
	}
}
