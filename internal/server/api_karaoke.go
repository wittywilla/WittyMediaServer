// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"errors"
	"fmt"
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"io"
	"log/slog"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/logging"
	"github.com/wittywilla/wittymediaserver/internal/mediaextras"
	"github.com/wittywilla/wittymediaserver/internal/pace"
	"github.com/wittywilla/wittymediaserver/internal/separator"
	"github.com/wittywilla/wittymediaserver/internal/tasks"
)

// Making stems for a song that has none: the quick version (FFmpeg takes one channel from the
// other) and the separated one (the owner's separator). internal/mediaextras/separate.go says
// what the two ways are and why neither is built in; docs/LYRICS-KARAOKE.md says it for people.
// Both are asked for one way, by opening karaoke on the song (api_karaoke_auto.go), and both
// are media jobs: queued, one at a time, a task each.

// separatorTimeout is how long one song may take the owner's separator.
var separatorTimeout = 45 * time.Minute

func jobAnswer(w http.ResponseWriter, id string, err error) {
	switch {
	case err == nil:
		writeJSON(w, 202, map[string]any{"ok": true, "task": id})
	case errors.Is(err, errJobQueued):
		writeJSON(w, 202, map[string]any{"ok": true, "task": id, "already": true})
	case errors.Is(err, errJobsFull):
		w.Header().Set("Retry-After", "120")
		writeErr(w, 429, err.Error())
	default:
		writeErr(w, 503, err.Error())
	}
}

// errNotStereo: there is no "difference between the channels" of a mono song.
var errNotStereo = errors.New("this song is mono, so there are no two channels to take from each other")

func (s *Server) makeApproxInstrumental(ctx context.Context, it *library.Item, dir string) error {
	log := s.jobLog(ctx).With("item", it.ID)
	log.Debug("making an approximate instrumental")
	started := time.Now()
	if s.Tools.FFprobe != "" {
		pctx, cancel := context.WithTimeout(ctx, 30*time.Second)
		p, err := s.Tools.ProbeFile(pctx, it.Path)
		cancel()
		if err == nil {
			if a := p.Audio(); len(a) > 0 && a[0].Channels == 1 {
				return errNotStereo
			}
		}
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	// The instrumental, and the whole song encoded the same way beside it, so an app can
	// blend the two sample for sample.
	var tmps [2]string
	for i := range tmps {
		tmp, err := os.CreateTemp(dir, ".wms-*.tmp")
		if err != nil {
			return err
		}
		tmp.Close()
		tmps[i] = tmp.Name()
		defer os.Remove(tmp.Name())
	}
	args := append([]string{"-v", "error", "-nostdin", "-y", "-threads", "1"}, ffmpeg.FileInput(it.Path)...)
	args = append(args, mediaextras.ApproxPairArgs(tmps[0], tmps[1])...)
	cctx, cancel := context.WithTimeout(ctx, 20*time.Minute)
	defer cancel()
	if _, tail, err := ffmpeg.Run(cctx, s.Tools.FFmpeg, args, "for", "approximate instrumental", "item", it.ID); err != nil {
		return fmt.Errorf("FFmpeg couldn't make it: %w: %s", err, tail)
	}
	for _, p := range tmps {
		if fi, err := os.Stat(p); err != nil || fi.Size() == 0 || fi.Size() > mediaextras.MaxStem {
			return errors.New("FFmpeg made nothing usable")
		}
	}
	if err := os.Rename(tmps[1], filepath.Join(dir, mediaextras.ApproxFull+mediaextras.ApproxExt)); err != nil {
		return err
	}
	if err := os.Rename(tmps[0], filepath.Join(dir, "instrumental"+mediaextras.ApproxExt)); err != nil {
		return err
	}
	log.Info("an approximate instrumental was made", "took", time.Since(started).Round(time.Millisecond).String())
	s.karaokeTidy(ctx, it)
	return nil
}

func (s *Server) separateStems(ctx context.Context, it *library.Item, words []string, task *tasks.Handle) error {
	work, err := os.MkdirTemp(s.Cfg.CacheDir, "stems-*")
	if err != nil {
		if err = os.MkdirAll(s.Cfg.CacheDir, 0o755); err == nil {
			work, err = os.MkdirTemp(s.Cfg.CacheDir, "stems-*")
		}
		if err != nil {
			return err
		}
	}
	defer os.RemoveAll(work)
	prog, args, err := mediaextras.SeparatorCommand(words, it.Path, work)
	if err != nil {
		return err
	}
	task.Phase("Separating")
	log := s.jobLog(ctx).With("item", it.ID)
	cctx, cancel := context.WithTimeout(ctx, separatorTimeout)
	defer cancel()
	s.karaoke.setProgress(it.ID, 0)
	defer s.karaoke.setProgress(it.ID, -1)
	started := time.Now()
	if !s.separateWarm(cctx, it, words, work, task, log) {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if err := s.separateOnce(ctx, cctx, it, words, prog, args, work, task, log); err != nil {
			return err
		}
	}
	task.Phase(i18n.T("Keeping the parts"))
	s.compactStems(ctx, work, 0)
	dst := filepath.Join(s.extrasRoot(), mediaextras.Key(it.ID, it.Path), "stems")
	kept, err := mediaextras.CollectStems(work, dst)
	if err != nil {
		return err
	}
	list := mediaextras.Separated(dst)
	for _, k := range kept {
		list[k] = true
	}
	names := make([]string, 0, len(list))
	for k := range list {
		names = append(names, k)
	}
	if err := os.WriteFile(filepath.Join(dst, mediaextras.SeparatedList), []byte(strings.Join(names, "\n")+"\n"), 0o644); err != nil {
		// The parts are kept; only the list saying they are real is missing.
		log.Warn("could not save the list of separated stems", "dir", dst, "err", err)
	}
	// Real parts replace the approximate pair.
	if list["instrumental"] || list["vocals"] {
		approx := filepath.Join(filepath.Dir(dst), mediaextras.ApproxDir)
		_ = os.Remove(filepath.Join(approx, "instrumental"+mediaextras.ApproxExt))
		_ = os.Remove(filepath.Join(approx, mediaextras.ApproxFull+mediaextras.ApproxExt))
	}
	s.karaokeTidy(ctx, it)
	task.Result(fmt.Sprintf("Kept %s.", strings.Join(kept, ", ")))
	log.Info("a song was separated into stems", "parts", kept, "took", time.Since(started).Round(time.Second).String())
	return nil
}

// separateWarm has the installed Demucs, kept running between songs, separate one (see
// separator.Worker): no Python and no model to start for each. It answers false when that
// isn't how this song is to be done, or when it failed, and the caller runs the separator
// the ordinary way, which also knows to try the processor after a graphics card.
func (s *Server) separateWarm(ctx context.Context, it *library.Item, words []string, work string, task *tasks.Handle, log *slog.Logger) bool {
	f := s.installedSeparator()
	if f == nil || !slices.Equal(words, f.Words) {
		return false
	}
	if s.sepWorker.Start == nil {
		// On the processor it gives way to everything else, as every background job does; on a
		// graphics card it takes nothing a film would miss, and at low priority a busy machine
		// kept it from even starting for over a minute.
		low := !separator.OnGraphics(f.Words)
		s.sepWorker.Start = func(cmd *exec.Cmd) error { return ffmpeg.StartQuiet(cmd, low) }
		// The model is a gigabyte or two of memory: a machine without much gets it back sooner.
		if pace.Machine() != pace.Roomy {
			s.sepWorker.Idle = separator.WorkerIdleSmall
		}
	}
	was := s.sepWorker.Starts()
	said := &logging.Tail{}
	out := io.MultiWriter(said, &percentWatcher{last: -1, say: func(pct int) {
		s.karaoke.setProgress(it.ID, pct)
		task.Progress(int64(pct), 100)
	}})
	started := time.Now()
	err := s.sepWorker.Separate(ctx, s.separatorDir(), f, s.separatorEnv(f.Path), it.Path, work, out)
	if err != nil {
		if ctx.Err() == nil {
			log.Warn("the separator kept running couldn't do this song; running it the ordinary way", "err", err, "output", said.Last(5))
		}
		return false
	}
	log.Info("separated by the separator kept running", "on", f.Accel.ID, "took", time.Since(started).Round(100*time.Millisecond).String(), "started", s.sepWorker.Starts() != was)
	return true
}

// separateOnce runs the separator as a program for this one song, and waits for it.
func (s *Server) separateOnce(ctx, cctx context.Context, it *library.Item, words []string, prog string, args []string, work string, task *tasks.Handle, log *slog.Logger) error {
	log.Info("separating a song into stems", "separator", filepath.Base(prog))
	log.Debug("separator command", "args", strings.Join(append([]string{prog}, args...), " "))
	cmd := exec.CommandContext(cctx, prog, args...)
	cmd.Dir = work
	cmd.Env = s.separatorEnv(prog)
	said := &logging.Tail{}
	out := io.MultiWriter(said, &percentWatcher{last: -1, say: func(pct int) {
		s.karaoke.setProgress(it.ID, pct)
		task.Progress(int64(pct), 100)
	}})
	cmd.Stdout, cmd.Stderr = out, out
	cmd.WaitDelay = 10 * time.Second
	started := time.Now()
	err := ffmpeg.RunLow(cmd)
	// It printed its progress and its complaints to the same place, so the tail holds both.
	logging.ChildExit(log, "separator", err, ctx.Err() != nil, said, started)
	if err == nil {
		return nil
	}
	if cctx.Err() != nil && ctx.Err() == nil {
		log.Warn("the separator took too long and was stopped", "after", separatorTimeout.String())
		return fmt.Errorf("the separator was stopped after %s without finishing", separatorTimeout)
	}
	var notFound *exec.Error
	if errors.As(err, &notFound) {
		return fmt.Errorf("the separator %q couldn't be started: %w", prog, err)
	}
	// On a graphics card (the installed Demucs, -d cuda or mps), a failure is usually the card's:
	// its memory, or its driver. The processor always works, so the song is done again there.
	if cpu := separator.OnProcessor(words); cpu != nil && ctx.Err() == nil {
		log.Warn("separating on the graphics card failed; doing it again on the processor", "err", err, "output", said.Last(5))
		task.Phase(i18n.T("Separating on the processor"))
		cprog, cargs, cerr := mediaextras.SeparatorCommand(cpu, it.Path, work)
		if cerr != nil {
			return cerr
		}
		return s.separateOnce(ctx, cctx, it, cpu, cprog, cargs, work, task, log)
	}
	return fmt.Errorf("the separator failed: %w: %s", err, said)
}
