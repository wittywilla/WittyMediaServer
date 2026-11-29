// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package separator

import (
	"bufio"
	"bytes"
	"context"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

// The installed Demucs, kept running between songs. Starting Python, importing PyTorch and
// loading the model costs far more than separating a song on a graphics card does (measured on
// a busy machine: about 95 s to start, 8 s to separate 3:52 of music), and it was paid again for
// every song. A Worker starts demucs_worker.py once and gives it one song after another; the
// program leaves by itself after WorkerIdle with nothing to do, so the memory comes back, and is
// started again when the next song needs it.
//
// Only the Demucs the server installed is run this way: it's the one whose Python and packages
// are known. A separator found on the machine, or named in the configuration, runs as before, a
// process a song.

//go:embed demucs_worker.py
var workerScript []byte

const workerScriptFile = "demucs_worker.py"

// WorkerIdle is how long the worker stays with nothing to do before it leaves, and
// WorkerIdleSmall how long on a machine without much memory to lend (Worker.Idle).
const (
	WorkerIdle      = 10 * time.Minute
	WorkerIdleSmall = 2 * time.Minute
)

// workerReady is how long the worker may take to say it's ready: the model loading, on a slow disk.
var workerReady = 10 * time.Minute

// ErrSong is a song the worker couldn't separate, with what it said. The worker itself is still
// there for the next one.
type ErrSong struct{ Why string }

func (e *ErrSong) Error() string { return "the separator couldn't do this song: " + e.Why }

// Worker runs songs through one long-lived Demucs. The zero value is ready to use.
type Worker struct {
	// Start starts the program, for the server to hide its window and set its priority. Nil
	// means cmd.Start.
	Start func(cmd *exec.Cmd) error
	// Idle is how long it stays with nothing to do before it leaves and gives its memory back.
	// Zero means WorkerIdle.
	Idle time.Duration

	mu   sync.Mutex // one song at a time
	proc *workerProc
	// Starts counts how many times the program was started, for the log and the tests.
	starts int
}

type workerProc struct {
	key   string
	cmd   *exec.Cmd
	in    io.WriteCloser
	lines chan string   // what it says on stdout, a line each; closed when it has gone
	gone  chan struct{} // closed once the process has ended
	err   *swapWriter
}

// swapWriter sends what the worker prints on stderr (its progress bar, its complaints) to
// whoever is listening for the song being done now.
type swapWriter struct {
	mu sync.Mutex
	w  io.Writer
}

func (s *swapWriter) Write(b []byte) (int, error) {
	s.mu.Lock()
	w := s.w
	s.mu.Unlock()
	if w != nil {
		_, _ = w.Write(b)
	}
	return len(b), nil
}

func (s *swapWriter) set(w io.Writer) {
	s.mu.Lock()
	s.w = w
	s.mu.Unlock()
}

// workerArgs are what demucs_worker.py is started with for an installed Demucs, and a key
// that changes when they do (another device chosen in Settings means another worker).
func workerArgs(dir string, f *Found, model string, idle time.Duration) (args []string, key string) {
	if idle <= 0 {
		idle = WorkerIdle
	}
	args = []string{filepath.Join(dir, workerScriptFile), "--model", model, "--idle", fmt.Sprintf("%.0f", idle.Seconds())}
	if f.Accel.ID == "dml" {
		args = append(args, "--onnx", filepath.Join(dir, "models", onnxModelFile), "--provider", "dml")
	} else {
		args = append(args, "--device", f.Accel.Device)
	}
	return args, f.Path + "\x00" + strings.Join(args, "\x00")
}

// writeScript puts the worker's program in dir, if what's there isn't this version's.
func writeScript(dir string) error {
	p := filepath.Join(dir, workerScriptFile)
	if old, err := os.ReadFile(p); err == nil && bytes.Equal(old, workerScript) {
		return nil
	}
	return os.WriteFile(p, workerScript, 0o644)
}

// Separate has the worker separate one song: input is the song, output an empty folder the
// parts go in (as Demucs lays them out). progress gets what it prints as it goes. It starts the
// worker if it isn't running, or was started for another device. A stopped ctx stops the
// worker too, since a song can't be given up half way. An *ErrSong means the song failed and
// the worker lives; any other error means the worker is gone.
func (w *Worker) Separate(ctx context.Context, dir string, f *Found, env []string, input, output string, progress io.Writer) error {
	if f == nil || !f.Installed {
		return errors.New("only the installed Demucs is kept running")
	}
	in := ReadInfo(dir)
	if in == nil {
		return errors.New("no Demucs is installed")
	}
	w.mu.Lock()
	defer w.mu.Unlock()
	args, key := workerArgs(dir, f, in.Model, w.Idle)
	if p := w.proc; p != nil {
		select {
		case <-p.gone:
			w.proc = nil // it left by itself, with nothing to do
		default:
			if p.key != key {
				w.stopLocked()
			}
		}
	}
	if w.proc == nil {
		if err := writeScript(dir); err != nil {
			return err
		}
		p, err := w.start(ctx, dir, f.Path, args, key, env, progress)
		if err != nil {
			return err
		}
		w.proc = p
	}
	p := w.proc
	p.err.set(progress)
	defer p.err.set(nil)
	job, _ := json.Marshal(map[string]string{"input": input, "output": output})
	if _, err := p.in.Write(append(job, '\n')); err != nil {
		w.stopLocked()
		return fmt.Errorf("the separator has gone: %w", err)
	}
	for {
		select {
		case <-ctx.Done():
			w.stopLocked()
			return ctx.Err()
		case line, ok := <-p.lines:
			if !ok {
				w.stopLocked()
				return errors.New("the separator ended before it had finished the song")
			}
			switch {
			case strings.HasPrefix(line, "DONE"):
				return nil
			case strings.HasPrefix(line, "FAIL"):
				return &ErrSong{Why: strings.TrimSpace(strings.TrimPrefix(line, "FAIL"))}
			}
		}
	}
}

func (w *Worker) start(ctx context.Context, dir, prog string, args []string, key string, env []string, progress io.Writer) (*workerProc, error) {
	cmd := exec.Command(prog, args...)
	cmd.Dir = dir
	cmd.Env = env
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	p := &workerProc{key: key, cmd: cmd, in: stdin, lines: make(chan string, 16), gone: make(chan struct{}), err: &swapWriter{w: progress}}
	cmd.Stderr = p.err
	start := w.Start
	if start == nil {
		start = func(c *exec.Cmd) error { return c.Start() }
	}
	if err := start(cmd); err != nil {
		return nil, fmt.Errorf("the separator couldn't be started: %w", err)
	}
	w.starts++
	go func() {
		sc := bufio.NewScanner(stdout)
		sc.Buffer(make([]byte, 0, 4096), 64<<10)
		for sc.Scan() {
			select {
			case p.lines <- strings.TrimSpace(sc.Text()):
			case <-p.gone:
			}
		}
		_ = cmd.Wait()
		close(p.gone)
		close(p.lines)
	}()
	ready := time.NewTimer(workerReady)
	defer ready.Stop()
	for {
		select {
		case <-ctx.Done():
			p.kill()
			return nil, ctx.Err()
		case <-ready.C:
			p.kill()
			return nil, fmt.Errorf("the separator wasn't ready after %s", workerReady)
		case line, ok := <-p.lines:
			if !ok {
				return nil, errors.New("the separator ended as it started")
			}
			if line == "READY" {
				return p, nil
			}
		}
	}
}

func (p *workerProc) kill() {
	_ = p.in.Close()
	if p.cmd.Process != nil {
		_ = p.cmd.Process.Kill()
	}
	select {
	case <-p.gone:
	case <-time.After(10 * time.Second):
	}
}

func (w *Worker) stopLocked() {
	if w.proc != nil {
		w.proc.kill()
		w.proc = nil
	}
}

// Stop ends the worker, if it's running: the server is stopping, or Demucs is being removed
// (its files can't be deleted while it runs). It waits for a song in hand to end first.
func (w *Worker) Stop() {
	w.mu.Lock()
	defer w.mu.Unlock()
	w.stopLocked()
}

// Running says whether the worker is there now, for Settings and the log.
func (w *Worker) Running() bool {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.proc == nil {
		return false
	}
	select {
	case <-w.proc.gone:
		return false
	default:
		return true
	}
}

// Starts is how many times the program has been started.
func (w *Worker) Starts() int {
	w.mu.Lock()
	defer w.mu.Unlock()
	return w.starts
}

// OnGraphics says whether a separator command does its work on a graphics card, where it
// takes nothing from the processor that someone watching a film would miss.
func OnGraphics(words []string) bool {
	for i := 0; i+1 < len(words); i++ {
		if (words[i] == "-d" || words[i] == "--device") && words[i+1] != "cpu" {
			return true
		}
		if words[i] == "--provider" && words[i+1] != "cpu" {
			return true
		}
	}
	return false
}
