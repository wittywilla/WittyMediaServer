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

// Making stems for a song that has none. internal/mediaextras/separate.go says what the
// two ways are and why neither is built in; docs/LYRICS-KARAOKE.md says it for people.
//
//   - POST .../stems/approximate: FFmpeg takes one channel from the other. Anyone who may
//     play the song may ask while making karaoke versions is left to the server
//     (karaokeAuto "auto"), because it costs about what playing it does, within the same
//     hourly limit per account as karaoke's own; with "admin" or "never" only an
//     administrator may (approxRefusal). The result is kept and labelled "approximate".
//   - POST .../stems/separate: the owner's separator, when one is named on the machine
//     (config.StemSeparator). Administrators only: it can hold a processor for minutes.
//
// Both are media jobs: queued, one at a time, low priority, a task each.

// separatorTimeout is how long one song may take the owner's separator.
var separatorTimeout = 45 * time.Minute

// separationInfo is the "separation" part of GET /api/media/{id}/stems: what this server
// can make for this song, and whether it is making it now.
type separationInfo struct {
	// Approximate: FFmpeg's centre-channel removal can be asked for.
	Approximate separationWay `json:"approximate"`
	// External: the owner's separator can be asked for (by an administrator).
	External separationWay `json:"external"`
	// Best is the best this server can make: "separator" or "approximate", "" for neither.
	// Separator names the one in use ("Demucs"), found on the machine or named in its
	// configuration.
	Best      string `json:"best"`
	Separator string `json:"separator,omitempty"`
}

type separationWay struct {
	Available bool `json:"available"`
	// Reason says why not: not-a-song, not-a-file, no-ffmpeg, not-configured, admin-only,
	// off (karaoke versions are turned off for everyone but administrators).
	Reason string `json:"reason,omitempty"`
	// Task is the task making it now, when one is.
	Task string `json:"task,omitempty"`
	// Note is what a person should know about the result.
	Note string `json:"note,omitempty"`
	// Error is why the last try failed, in words for the person who asked, until it is
	// tried again or the server restarts.
	Error string `json:"error,omitempty"`
}

// approxFailure is what anyone may be told about a failed approximate instrumental: the
// reason when it is about the song itself, and otherwise only that it failed, because
// FFmpeg's own words hold paths.
func approxFailure(err error) string {
	switch {
	case err == nil:
		return ""
	case errors.Is(err, errNotStereo):
		return i18n.T("This song is mono, so there are no two channels to take from each other.")
	}
	return i18n.T("It couldn't be made. The server's log says why.")
}

const approxNote = "Approximate: made by cancelling what the left and right channels share. The voice is quieter, not gone, and the music is mono."

func (s *Server) separatorWords() []string {
	words, _, _, _ := s.separator(context.Background())
	return words
}

func (s *Server) separationFor(r *http.Request, it *library.Item) separationInfo {
	var out separationInfo
	base := ""
	switch {
	case it.Kind != "audio":
		base = "not-a-song"
	case !localFileItem(it):
		base = "not-a-file"
	}
	out.Approximate = separationWay{Reason: base, Note: approxNote, Task: s.mediaJobTask(fmt.Sprintf("stems-approx:%d", it.ID))}
	out.Approximate.Error = approxFailure(s.mediaJobError(fmt.Sprintf("stems-approx:%d", it.ID)))
	if base == "" {
		if why := s.approxRefusal(r); why != "" {
			out.Approximate.Reason = why // the route refuses before it looks for FFmpeg
		} else if s.Tools == nil || s.Tools.FFmpeg == "" {
			out.Approximate.Reason = "no-ffmpeg"
		} else {
			out.Approximate.Available = true
		}
	}
	out.External = separationWay{Reason: base, Task: s.mediaJobTask(fmt.Sprintf("stems-separate:%d", it.ID))}
	// The separator's own words can hold paths, so they are for administrators, who started it.
	if err := s.mediaJobError(fmt.Sprintf("stems-separate:%d", it.ID)); err != nil && userFrom(r).IsAdmin {
		out.External.Error = err.Error()
	}
	words, name, _, _ := s.separator(r.Context())
	switch {
	case words != nil:
		out.Best, out.Separator = "separator", name
	case s.Tools != nil && s.Tools.FFmpeg != "":
		out.Best = "approximate"
	}
	if base == "" {
		switch {
		case words == nil:
			out.External.Reason = "not-configured"
		case !userFrom(r).IsAdmin:
			out.External.Reason = "admin-only"
		default:
			out.External.Available = true
		}
	}
	return out
}

// songForStems is the request's item if it is a song in a library folder.
func (s *Server) songForStems(w http.ResponseWriter, r *http.Request) *library.Item {
	it := s.extrasItem(w, r)
	if it == nil {
		return nil
	}
	if it.Kind != "audio" {
		writeErr(w, 400, "only songs have stems")
		return nil
	}
	if !localFileItem(it) || !s.Store.LibraryFile(r.Context(), it.Path) {
		writeErr(w, 409, "this song isn't a file in a library, so there is nothing to make stems from")
		return nil
	}
	return it
}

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

// POST /api/media/{id}/stems/approximate: make the approximate instrumental, and keep it.
func (s *Server) handleStemsApproximate(w http.ResponseWriter, r *http.Request) {
	it := s.songForStems(w, r)
	if it == nil {
		return
	}
	if why := s.approxRefusal(r); why != "" {
		writeJSON(w, 403, map[string]any{"error": karaokeMessages[why], "reason": why})
		return
	}
	if s.Tools == nil || s.Tools.FFmpeg == "" {
		writeErr(w, 503, "FFmpeg isn't available, and it is what makes this")
		return
	}
	for _, st := range s.stemsOf(r.Context(), it) {
		if st.Name == "instrumental" {
			writeJSON(w, 200, map[string]any{"ok": true, "exists": true, "approximate": st.Approximate, "source": st.Source})
			return
		}
	}
	who := userFrom(r)
	if !who.IsAdmin && !s.karaoke.allow("approx", who.ID, karaokeApproxPerHour) {
		w.Header().Set("Retry-After", "600")
		writeJSON(w, 429, map[string]any{"error": karaokeMessages["rate-limited"], "reason": "rate-limited"})
		return
	}
	dir := filepath.Join(s.extrasRoot(), mediaextras.Key(it.ID, it.Path), mediaextras.ApproxDir)
	item := *it
	id, err := s.startMediaJob(fmt.Sprintf("stems-approx:%d", it.ID), who,
		tasks.Spec{Type: tasks.TypeOther, Title: "Making an approximate instrumental", Private: true},
		func(ctx context.Context, task *tasks.Handle) error {
			task.Item(item.Title, "")
			return s.makeApproxInstrumental(ctx, &item, dir)
		})
	jobAnswer(w, id, err)
}

// approxRefusal is why this account may not ask for an approximate instrumental, "" when
// it may: the owner's karaoke switch (Settings: Make karaoke versions) decides, as it does
// for karaoke's own requests. "Only when an admin asks" and "Never" both leave it to
// administrators, who may always make one song's version on purpose, as they may run the
// separator.
func (s *Server) approxRefusal(r *http.Request) string {
	if userFrom(r).IsAdmin {
		return ""
	}
	switch s.DB.GetSetting(r.Context(), "karaokeAuto", settingDefaults["karaokeAuto"]) {
	case "never":
		return "off"
	case "admin":
		return "admin-only"
	}
	return ""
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

// POST /api/media/{id}/stems/separate: run the owner's separator on the song, and keep the
// parts it writes.
func (s *Server) handleStemsSeparate(w http.ResponseWriter, r *http.Request) {
	it := s.songForStems(w, r)
	if it == nil {
		return
	}
	words := s.separatorWords()
	if words == nil {
		s.Log.WarnContext(r.Context(), "stems asked for, but no stem separator is set up", "cat", "extras", "item", it.ID)
		writeErr(w, 409, "No stem separator is set up on this server. Its owner names one where the server starts: see \"Making stems\" in the lyrics and karaoke guide.")
		return
	}
	if _, _, err := mediaextras.SeparatorCommand(words, "in", "out"); err != nil {
		s.Log.WarnContext(r.Context(), "the stem separator's command can't be used", "cat", "extras", "item", it.ID, "err", err)
		writeErr(w, 409, err.Error())
		return
	}
	item := *it
	id, err := s.startMediaJob(fmt.Sprintf("stems-separate:%d", it.ID), userFrom(r),
		tasks.Spec{Type: tasks.TypeOther, Title: "Separating a song into stems", Phase: "Waiting", AdminOnly: true},
		func(ctx context.Context, task *tasks.Handle) error {
			task.Item(item.Title, "")
			return s.separateStems(ctx, &item, words, task)
		})
	jobAnswer(w, id, err)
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
