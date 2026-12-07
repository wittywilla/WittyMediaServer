// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"math"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/logging"
)

// Live sessions: a rolling stream for TV channels and tuners. A session asks
// its feed what to play now, runs FFmpeg on it, and keeps a sliding window of
// the segments that come out. Everyone on a channel reads the same files, and
// FFmpeg runs only while someone keeps asking for the playlist.

// ErrLiveBusy: the server is already converting as many streams as allowed.
var ErrLiveBusy = errors.New("the server is already converting as many streams as it is set to; try again when one has finished")

// LiveInput is one run of FFmpeg.
type LiveInput struct {
	InputArgs []string // input options and -i; a slate when Slate is set
	Seek      float64  // start this far in (files only)
	Duration  float64  // stop after this long; 0 = until the input ends
	Total     float64  // how long the whole input runs, where that is known
	// Stdin feeds the input (MPEG-TS from a tuner); closed when the run ends.
	Stdin       io.ReadCloser
	VideoFilter string // deinterlacing and the like
	// Height is the shorter side of the input's picture, when known (as Spec.Height).
	Height int
	// VideoCodec and PixFmt are the input picture's, when known (as Spec's): whether the
	// graphics chip can decode, deinterlace and resize it.
	VideoCodec, PixFmt string
	AudioIndex         int  // ffmpeg a:N; -1 = none, silence is added
	CopyVideo          bool // H.264 sources pass through without converting
	// ToneMap: the picture is HDR of this range (as ffmpeg.Stream.Range says: "hdr10" or "hlg"),
	// mapped to an ordinary picture where this machine can do that in time (liveToneMap).
	ToneMap string
	// Realtime: the input already arrives at viewing speed (a tuner, a live
	// address), so FFmpeg must not be paced.
	Realtime bool
	Slate    bool
	Release  func() // called when the run ends (frees a tuner)
	// OnFail hears what FFmpeg said when a run failed, so that the next one can
	// do without what it could not decode.
	OnFail func(stderr string)
	// Refused closes when the input turns out to be something that must not play, and
	// Refusal says why. It ends the session for good; nil for an input that can't.
	Refused <-chan struct{}
	Refusal func() error

	// fromKeyframe: Seek is a keyframe of the file's, which a copied picture starts at (#687).
	fromKeyframe bool
}

// LiveFeed says what to play at a moment. An error ends the session unless
// the session is told to retry.
type LiveFeed func(ctx context.Context, at time.Time) (*LiveInput, error)

// LiveSpec describes a live session.
type LiveSpec struct {
	ID string
	// LogSession is the session it logs under; "" = its ID.
	LogSession string
	Feed       LiveFeed
	SegmentSec float64 // default 4
	WindowSec  float64 // how much stays available for pausing and rewinding; default 300
	MaxHeight  int
	Quality    ffmpeg.Quality
	AudioRate  string
	Preset     string
	IdleSec    float64 // stop this long after the last request; default 45
	// Shift plays the feed this far behind the clock: the feed is asked for, and the
	// program date-times say, the moment Shift ago. One viewer's start-over stream of a
	// library channel is the channel's own schedule, shifted.
	Shift time.Duration
	// Stop, when set, is called once when the session ends for any reason.
	OnStop func()
}

type liveSeg struct {
	Seq  int
	File string
	Dur  float64
	Disc bool // a discontinuity comes before this segment
	At   time.Time
	// Air is the moment on the air the segment starts at: what EXT-X-PROGRAM-DATE-TIME says,
	// so every player on the channel can keep to the same moment.
	Air time.Time
}

// LiveSession is one running channel.
type LiveSession struct {
	Spec LiveSpec
	Dir  string
	// copyFailed: inputs whose copied picture failed or ended at once; their runs are converted
	// instead (only the loop's goroutine uses it).
	copyFailed map[string]bool
	// fallback is how much of the graphics chip the next runs use (as Session's).
	fallback atomic.Int32
	// work is what the latest run uses, for the player's stream information.
	work liveWork
	// hdrLeft: the latest run leaves an HDR picture as it is (liveToneMap), said once in the log.
	hdrLeft     atomic.Bool
	hdrLeftOnce sync.Once

	m      *Manager
	log    *slog.Logger
	mu     sync.Mutex
	ctx    context.Context
	cancel context.CancelFunc
	segs   []liveSeg
	next   int // next sequence number
	disc   int // discontinuities that have left the window
	target float64
	lastAt time.Time
	// viewers: players that say who they are, and when each last asked. Those
	// can say when they leave, so a channel flicked past does not hold FFmpeg
	// or a tuner until the idle timeout.
	viewers map[string]time.Time
	anonAt  time.Time
	err     error
	failed  chan struct{} // closed when err is set
	// looping: the session's loop was started; ended is closed when it has returned. Until
	// then it may still be asking its feed (a database query) or writing into Dir.
	looping atomic.Bool
	ended   chan struct{}
	stopd   bool
	ready   chan struct{} // closed when the first segments exist
	isRdy   bool
	// realtime: the run going on reads an input that arrives at viewing speed (a tuner), with no
	// start-up burst ahead of the clock.
	realtime bool
	runs     int
	// nextDisc: the next segment follows a change of input.
	nextDisc bool
	// endRun ends the run going now; restarted says that was asked for, so
	// the feed is asked again at once rather than the end counted as a failure.
	// Asked for between runs, it makes the feed's answer out of date instead.
	endRun    context.CancelFunc
	restarted bool
	// air: the moment on the air the next segment starts at. It runs on with the segments,
	// and only jumps forward (after a gap: a stream that failed and came back) when an input
	// starts later than that. An input that starts early, as the first one's burst makes the
	// next one do, carries the timeline on rather than taking it back.
	air time.Time
	// runner lets tests stand in for FFmpeg.
	runner func(ctx context.Context, s *LiveSession, in *LiveInput, run int, burst bool) error
}

type liveRun struct {
	n        int
	playlist string
	seen     int
}

type liveRegistry struct {
	mu       sync.Mutex
	sessions map[string]*LiveSession
	once     sync.Once
	dirSeq   atomic.Uint64 // numbers the sessions' folders
}

func (m *Manager) liveSweep() {
	for range time.Tick(5 * time.Second) {
		m.live.mu.Lock()
		var idle []*LiveSession
		for _, s := range m.live.sessions {
			s.mu.Lock()
			if time.Since(s.lastAt).Seconds() > s.Spec.IdleSec {
				idle = append(idle, s)
			}
			s.mu.Unlock()
		}
		m.live.mu.Unlock()
		for _, s := range idle {
			m.StopLive(s.Spec.ID)
		}
	}
}

// EnsureLive returns the running session with this id, starting one if
// needed. Live sessions count against the transcode limit.
func (m *Manager) EnsureLive(spec LiveSpec) (*LiveSession, error) {
	s, _, err := m.EnsureLiveMade(spec)
	return s, err
}

// EnsureLiveMade is EnsureLive, saying also whether this call made the session. A caller that
// opened something for its spec to use (a tuner) has to let it go when the session is someone
// else's: two calls for one id at the same moment both find none running, and only one's spec
// is ever used.
func (m *Manager) EnsureLiveMade(spec LiveSpec) (*LiveSession, bool, error) {
	m.live.once.Do(func() { logging.Loop("live sweep", m.liveSweep, "cat", "transcode") })
	m.live.mu.Lock()
	defer m.live.mu.Unlock()
	if m.live.sessions == nil {
		m.live.sessions = map[string]*LiveSession{}
	}
	if s, ok := m.live.sessions[spec.ID]; ok {
		s.Touch()
		return s, false, nil
	}
	if m.max > 0 && len(m.live.sessions) >= m.max {
		return nil, false, ErrLiveBusy
	}
	s := m.newLive(spec)
	m.live.sessions[spec.ID] = s
	s.looping.Store(true)
	logging.Go("live stream", s.loop, "cat", "transcode", "session", s.logID())
	return s, true, nil
}

func (s *LiveSession) logID() string {
	if s.Spec.LogSession != "" {
		return s.Spec.LogSession
	}
	return s.Spec.ID
}

func (m *Manager) newLive(spec LiveSpec) *LiveSession {
	if spec.SegmentSec <= 0 {
		spec.SegmentSec = 4
		if m.small() {
			// A small machine: the stream is ready after two segments, so shorter ones are a quicker
			// tune-in (smallLiveSegmentSec).
			spec.SegmentSec = smallLiveSegmentSec
		}
	}
	if spec.WindowSec <= 0 {
		spec.WindowSec = 300
	}
	if spec.IdleSec <= 0 {
		spec.IdleSec = 45
	}
	ctx, cancel := context.WithCancel(context.Background())
	// Its own folder, never the one a stopped session of this channel may still be clearing:
	// that goes on for a few seconds on Windows, and would take the new one's segments with it.
	dir := filepath.Join(m.root, fmt.Sprintf("live-%s-r%d", safeName(spec.ID), m.live.dirSeq.Add(1)))
	s := &LiveSession{Spec: spec, Dir: dir, m: m, ctx: ctx, cancel: cancel, lastAt: time.Now(), anonAt: time.Now().Add(-viewerStale), target: spec.SegmentSec,
		failed: make(chan struct{}), ready: make(chan struct{}), ended: make(chan struct{})}
	s.log = m.sessionLog(s.logID())
	_ = os.RemoveAll(dir)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		s.log.Warn("could not make the stream's folder", "dir", dir, "err", err)
	}
	return s
}

// GetLive returns a running session, or nil.
func (m *Manager) GetLive(id string) *LiveSession {
	m.live.mu.Lock()
	defer m.live.mu.Unlock()
	return m.live.sessions[id]
}

// StopLive ends a session and deletes its segments.
func (m *Manager) StopLive(id string) {
	m.live.mu.Lock()
	s := m.live.sessions[id]
	delete(m.live.sessions, id)
	m.live.mu.Unlock()
	if s != nil {
		s.stop()
	}
}

// StopAllLive ends every live session (shutdown).
func (m *Manager) StopAllLive() {
	m.live.mu.Lock()
	all := m.live.sessions
	m.live.sessions = nil
	m.live.mu.Unlock()
	for _, s := range all {
		s.stop()
	}
	// Shutdown closes the database next: a channel still asking what it plays would be
	// querying a closed database, and leave its files open behind it.
	until := time.Now().Add(stopWait)
	for _, s := range all {
		s.waitEnded(time.Until(until))
	}
}

// stopWait is how long a stopped session's loop is given to return: FFmpeg is killed and a
// feed's query cancelled at once, so this is only ever reached by something stuck.
const stopWait = 5 * time.Second

// waitEnded waits for a stopped session's loop to return, for at most d.
func (s *LiveSession) waitEnded(d time.Duration) {
	if !s.looping.Load() || s.ended == nil {
		return
	}
	t := time.NewTimer(max(d, 0))
	defer t.Stop()
	select {
	case <-s.ended:
	case <-t.C:
	}
}

// LiveCount is the number of channels running now.
func (m *Manager) LiveCount() int {
	m.live.mu.Lock()
	defer m.live.mu.Unlock()
	return len(m.live.sessions)
}

func safeName(id string) string {
	return strings.Map(func(r rune) rune {
		if r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == '-' || r == '_' {
			return r
		}
		return '_'
	}, id)
}

func (s *LiveSession) stop() {
	s.mu.Lock()
	if s.stopd {
		s.mu.Unlock()
		return
	}
	s.stopd = true
	s.mu.Unlock()
	s.cancel()
	if s.Spec.OnStop != nil {
		s.Spec.OnStop()
	}
	// FFmpeg may need a moment to let go of its files, on Windows above all.
	logging.Go("live cleanup", func() {
		s.waitEnded(stopWait) // or its last write lands in a folder just removed, and stays
		var err error
		for i := 0; i < 20; i++ {
			if err = os.RemoveAll(s.Dir); err == nil {
				return
			}
			time.Sleep(250 * time.Millisecond)
		}
		s.log.Warn("could not remove a stream's segments", "dir", s.Dir, "err", err)
	}, "cat", "transcode", "session", s.logID())
}

// Touch records that someone is still watching.
func (s *LiveSession) Touch() {
	s.mu.Lock()
	s.lastAt = time.Now()
	s.mu.Unlock()
}

// viewerStale: a player silent this long has gone without saying so.
const viewerStale = 30 * time.Second

// Viewer records a named player as watching.
func (s *LiveSession) Viewer(name string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.lastAt = time.Now()
	if name == "" {
		s.anonAt = s.lastAt
		return
	}
	if s.viewers == nil {
		s.viewers = map[string]time.Time{}
	}
	if len(s.viewers) < 4096 {
		s.viewers[name] = s.lastAt
	}
}

// watched says whether anyone is still here.
func (s *LiveSession) watched() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := time.Now()
	for k, at := range s.viewers {
		if now.Sub(at) > viewerStale {
			delete(s.viewers, k)
		}
	}
	return len(s.viewers) > 0 || now.Sub(s.anonAt) < viewerStale
}

// leaveGrace lets the same person's next player take over (from the guide's
// preview to full screen) without starting the channel again.
const leaveGrace = 2 * time.Second

// LeaveLive is a player saying it has gone. When it was the last, the channel
// stops shortly after, freeing FFmpeg and any tuner.
func (m *Manager) LeaveLive(id, viewer string) {
	s := m.GetLive(id)
	if s == nil {
		return
	}
	s.mu.Lock()
	delete(s.viewers, viewer)
	s.mu.Unlock()
	time.AfterFunc(leaveGrace, func() {
		defer logging.Recover("live leave", "cat", "transcode", "session", s.logID())
		if !s.watched() && m.GetLive(id) == s {
			m.StopLive(id)
		}
	})
}

// RestartLive ends what a running channel is playing and asks its feed what to
// play now, as when a channel's schedule has been made again. Everyone watching
// stays: the stream goes on after a discontinuity, with no error. It reports
// whether the channel was running.
func (m *Manager) RestartLive(id string) bool {
	s := m.GetLive(id)
	if s == nil {
		return false
	}
	s.mu.Lock()
	end := s.endRun
	s.restarted = true
	s.mu.Unlock()
	s.log.Info("live stream restarted: its schedule changed")
	if end != nil {
		end()
	}
	return true
}

// Err is why the session failed, if it did.
func (s *LiveSession) Err() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.err
}

func (s *LiveSession) fail(err error) {
	s.mu.Lock()
	first := s.err == nil
	if first {
		s.err = err
		close(s.failed)
	}
	s.mu.Unlock()
	if first {
		s.log.Warn("live stream failed", "err", err)
	}
}

// WaitReady blocks until there is something to play, the session fails or
// ctx ends.
func (s *LiveSession) WaitReady(ctx context.Context) error {
	select {
	case <-s.ready:
		return nil
	case <-s.failed:
		return s.Err()
	case <-ctx.Done():
		return ctx.Err()
	}
}

// startBurst is how many seconds a first run may run ahead of real time, so
// the viewer gets a picture right away and has something to buffer.
//
// copyBurst is that for a copied picture. A copy can only be cut at the file's own keyframes,
// often ten seconds apart, and a channel plays from its second segment: with 12 seconds, a
// film like that took 12 seconds to start, and 3 with 24. It stays below the half minute a
// library channel lets a run end early by before it fills the gap with a slate.
const (
	startBurst = 12
	copyBurst  = 24
)

// burstFor is how many seconds a first run of this input reads ahead of real time.
func burstFor(in *LiveInput) int {
	if in.CopyVideo {
		return copyBurst
	}
	return startBurst
}

// runAhead is how many seconds of the input a run reads at once, before it keeps to real time: a
// run may end that much sooner than its programme.
func (s *LiveSession) runAhead(in *LiveInput, burst bool) float64 {
	if !burst || in.Realtime || s.m.tools == nil || !s.m.burstSupported() {
		return 0
	}
	return float64(burstFor(in))
}

// clock is the moment on the air now: the wall clock, less the session's shift.
func (s *LiveSession) clock() time.Time { return time.Now().Add(-s.Spec.Shift) }

// LiveHeadStart is how far ahead of real time a stream starts out, which its
// feed may keep to.
const LiveHeadStart = startBurst * time.Second

// loop runs FFmpeg input after input until the session is stopped.
func (s *LiveSession) loop() {
	s.looping.Store(true)
	defer s.m.forgetFailed(s)
	defer close(s.ended)
	retries := 0
	burst := true
	for s.ctx.Err() == nil {
		at := s.clock()
		s.mu.Lock()
		s.restarted = false // the feed's answer takes in every change made so far
		s.mu.Unlock()
		in, err := s.Spec.Feed(s.ctx, at)
		if err != nil {
			if s.ctx.Err() == nil {
				s.fail(err)
			}
			return
		}
		runCtx, endRun := context.WithCancel(s.ctx)
		s.mu.Lock()
		if s.restarted {
			// The schedule changed while the feed was answering: ask it again.
			s.mu.Unlock()
			endRun()
			in.release()
			continue
		}
		s.runs++
		run := s.runs
		s.endRun = endRun
		s.realtime = in.Realtime
		if s.air.IsZero() || at.After(s.air) {
			s.air = at
		}
		s.mu.Unlock()
		if in.CopyVideo && s.copyFailed[copyKey(in)] {
			in.CopyVideo = false
		}
		s.copyFromKeyframe(in)
		start := time.Now()
		runner := s.runner
		if runner == nil {
			runner = runLiveFFmpeg
		}
		ahead := s.runAhead(in, burst && !in.Realtime)
		err = runner(runCtx, s, in, run, burst && !in.Realtime)
		endRun()
		in.release()
		if s.ctx.Err() != nil {
			return
		}
		burst = false
		s.mu.Lock()
		s.nextDisc = true
		s.endRun = nil
		restarted := s.restarted
		s.restarted = false
		s.mu.Unlock()
		switch {
		case isFatal(err):
			s.fail(err)
			return
		case restarted:
			// Ended on purpose: what the run said as it was stopped isn't a failure.
			retries = 0
		case err != nil || (time.Since(start) < 2*time.Second && !in.Slate && (in.Duration == 0 || in.Duration >= 3) && !(in.Duration > 0 && in.Duration <= ahead+1)):
			// (A programme that fits in the run's head start, a commercial at tune-in, is all read at
			// once and ends at once, done: not a failure, and its picture is still copied next time.)
			// Failed, or ended at once. Give up after a few tries in a row: a
			// stream that does not work must not keep FFmpeg spinning.
			retries++
			if in.CopyVideo {
				// A picture that can't be copied (a file damaged part way, a stream the muxer
				// refuses) is converted from the next try on, rather than failing again the same way.
				if s.copyFailed == nil {
					s.copyFailed = map[string]bool{}
				}
				if len(s.copyFailed) > 256 {
					clear(s.copyFailed)
				}
				s.copyFailed[copyKey(in)] = true
				s.log.Warn("copying this programme's picture failed: converting it instead", "err", err)
			}
			if retries > 5 {
				if err == nil {
					err = errors.New("the stream ended as soon as it started")
				}
				s.fail(err)
				return
			}
			s.log.Debug("trying the stream again", "retries", retries, "err", err)
			select {
			case <-s.ctx.Done():
				return
			case <-time.After(time.Duration(retries) * time.Second):
			}
		default:
			retries = 0
		}
	}
}

// On a small machine (Manager.small: up to four processors or 4 GB), a live picture the processor
// converts uses smallLivePreset unless a preset was asked for, at most smallSoftwareHeight lines, and
// streams are cut in smallLiveSegmentSec segments. A live stream has no store ahead to fall back on: at
// 2 processors, 1080p HEVC 10-bit converted with veryfast came at about 0.9 times real time, and the
// picture stood still at every tune-in; ultrafast makes it at 1.7 times. Shorter segments make the
// two a stream needs before it is ready come sooner.
const (
	smallLivePreset     = "ultrafast"
	smallLiveSegmentSec = 2
)

// copyKey names an input for copyFailed.
func copyKey(in *LiveInput) string { return strings.Join(in.InputArgs, "|") }

// What a live run does with an HDR picture (LiveInput.ToneMap).
type liveHDR int

const (
	hdrNone      liveHDR = iota // not HDR, or not converted (a copy, a slate)
	hdrOnChip                   // mapped by the graphics chip (libplacebo), at any size
	hdrProcessor                // mapped by the processor (zscale and tonemap)
	hdrLeft                     // left as it is: colours look washed out on an ordinary screen
)

func (h liveHDR) mapped() bool { return h == hdrOnChip || h == hdrProcessor }

// liveToneMap decides how a live run maps HDR to an ordinary picture (#781). A live stream has no
// store ahead to fall back on: a run that can't keep up is a picture standing still. The graphics chip
// maps it whenever it can (libplacebo, found working, which software Vulkan never counts as). Without
// one, a larger machine maps it on the processor; a small one (Manager.small) leaves it as it is, and
// says so once in the log: on two processors with no chip, a 1080p HDR10 programme converted with
// ultrafast came at 1.9× real time unmapped, 0.94× mapped with zscale and Hable (can't keep up), and
// 1.1× even at 720p (no margin for a tune-in or a break).
func liveToneMap(in *LiveInput, small, onChip bool) liveHDR {
	switch {
	case in.ToneMap == "" || in.CopyVideo || in.Slate:
		return hdrNone
	case onChip:
		return hdrOnChip
	case !small:
		return hdrProcessor
	}
	return hdrLeft
}

// copyFromKeyframe starts a copied picture that joins a file part way through at the keyframe at
// or before the place, and plays on that much longer, so the programme still ends where it should.
// A copy can only start at a keyframe: from anywhere else the picture starts at the one before the
// place while the sound starts at the place itself, the run's first second or two is picture
// alone, and players that line runs up across the discontinuity freeze the picture there or play
// on out of step (#687). From the keyframe exactly, both start, and end, together.
func (s *LiveSession) copyFromKeyframe(in *LiveInput) {
	if !in.CopyVideo || in.Seek <= 0 || in.Stdin != nil || s.m.tools == nil || s.m.tools.FFprobe == "" {
		return
	}
	path := ""
	for i, a := range in.InputArgs {
		if a == "-i" && i+1 < len(in.InputArgs) {
			path = in.InputArgs[i+1]
		}
	}
	if path == "" || strings.Contains(path, "://") || strings.HasPrefix(path, "pipe:") {
		return
	}
	ctx, cancel := context.WithTimeout(s.ctx, 10*time.Second)
	defer cancel()
	k, ok := s.m.tools.KeyframeNear(ctx, path, 0, in.Seek)
	if !ok || k > in.Seek+0.001 || in.Seek-k > 30 {
		return
	}
	if in.Duration > 0 {
		in.Duration += in.Seek - k
	}
	in.Seek = k
	in.fromKeyframe = true
}

// keyframeLead is how far past the keyframe a run that starts at one asks FFmpeg to seek: its
// command line seeks 3/23 s before what it's asked for, for files whose picture has B-frames, and
// would otherwise land on the keyframe before.
const keyframeLead = 0.15

// release closes what a run was fed and frees what it held.
func (in *LiveInput) release() {
	if in.Stdin != nil {
		_ = in.Stdin.Close()
	}
	if in.Release != nil {
		in.Release()
	}
}

// FatalError: retrying cannot help (an encrypted channel, say).
type FatalError struct{ Err error }

func (e *FatalError) Error() string { return e.Err.Error() }
func (e *FatalError) Unwrap() error { return e.Err }

func isFatal(err error) bool {
	var f *FatalError
	return errors.As(err, &f)
}

// forgetFailed takes a session that ended on its own off the list after a
// while, leaving time for viewers to read why.
func (m *Manager) forgetFailed(s *LiveSession) {
	if s.Err() == nil {
		return
	}
	time.AfterFunc(10*time.Second, func() {
		defer logging.Recover("live cleanup", "cat", "transcode", "session", s.logID())
		m.live.mu.Lock()
		if m.live.sessions[s.Spec.ID] == s {
			delete(m.live.sessions, s.Spec.ID)
		}
		m.live.mu.Unlock()
		s.stop()
	})
}

var (
	readrateOnce sync.Once
	hasBurst     bool
)

func (m *Manager) burstSupported() bool {
	readrateOnce.Do(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
		defer cancel()
		if out, _, err := ffmpeg.Run(ctx, m.tools.FFmpeg, []string{"-hide_banner", "-h", "long"}); err == nil {
			hasBurst = strings.Contains(string(out), "readrate_initial_burst")
		}
	})
	return hasBurst
}

// liveArgs builds one run's FFmpeg command line.
func (s *LiveSession) liveArgs(in *LiveInput, run int, burst bool) []string {
	args, _ := s.liveArgsHW(in, run, burst)
	return args
}

// liveArgsHW is liveArgs, with what the run uses of the graphics chip.
func (s *LiveSession) liveArgsHW(in *LiveInput, run int, burst bool) ([]string, hwChoice) {
	sp := s.Spec
	args := []string{"-hide_banner", "-loglevel", "warning", "-nostdin", "-y", "-max_error_rate", "1"}
	preset := sp.Preset
	small := s.m.small()
	if small && preset == "" {
		preset = smallLivePreset // only libx264 takes it (chooseHW)
	}
	hc := s.m.chooseHW(sp.Quality, preset, s.fallback.Load(), hwSource{codec: in.VideoCodec, pixFmt: in.PixFmt, videoFilter: in.VideoFilter,
		toneMap: in.ToneMap, cpuOnly: in.CopyVideo || in.Slate || len(sp.Quality.VideoArgs) > 0})
	plan := hc.plan
	mapOn := liveToneMap(in, small, hc.placebo)
	s.hdrLeft.Store(mapOn == hdrLeft)
	if !mapOn.mapped() {
		hc.placebo = false // the Vulkan device isn't asked for, and the stream information doesn't say so
	}
	if mapOn == hdrLeft {
		s.hdrLeftOnce.Do(func() {
			s.log.Info("HDR programme left as it is: this machine's processor can't map it to an ordinary picture in time, and it has no graphics chip that can",
				"range", in.ToneMap)
		})
	}
	if hc.placebo {
		args = append(args, ffmpeg.VulkanDevice...)
	}
	maxHeight := sp.MaxHeight
	if to := smallSoftwareHeight(in.Height); small && !hc.onGPU && !hardware(plan.Name) && !in.CopyVideo && (maxHeight == 0 || maxHeight > to) && in.Height > softwareMaxHeight+8 {
		maxHeight = to // as a film's conversion on a small machine (CapForMachine): 4K to 720 lines
	}
	outHeight := in.Height
	if maxHeight > 0 && (outHeight == 0 || maxHeight < outHeight) {
		outHeight = maxHeight
	}
	decThreads, encThreads := ffmpeg.StreamThreads(outHeight)
	if ownThreads(sp.Quality) {
		encThreads = 0
	}
	if !in.CopyVideo {
		args = append(args, plan.InputArgs...)
		switch {
		case hc.onGPU:
			args = append(args, hc.pipe.Input...)
		case plan.Name == "h264_nvenc" && hc.level == levelGPU:
			args = append(args, "-hwaccel", "auto")
		}
		if decThreads > 0 && !hc.onGPU {
			args = append(args, "-threads", strconv.Itoa(decThreads))
		}
	}
	if in.Stdin != nil {
		args = nostdinOff(args)
	}
	if !in.Realtime {
		if burst && s.m.burstSupported() {
			args = append(args, "-readrate", "1", "-readrate_initial_burst", strconv.Itoa(burstFor(in)))
		} else {
			args = append(args, "-re")
		}
	}
	switch {
	case in.fromKeyframe:
		// From the keyframe copyFromKeyframe found, sound and picture alike: not cut back to
		// the place, as an exact seek would cut the sound, after the picture's keyframe (#687).
		args = append(args, "-ss", strconv.FormatFloat(in.Seek+keyframeLead, 'f', 3, 64), "-noaccurate_seek")
	case in.Seek > 0:
		args = append(args, "-ss", strconv.FormatFloat(in.Seek, 'f', 3, 64))
	}
	args = append(args, in.InputArgs...)
	silence := in.AudioIndex < 0
	if silence {
		args = append(args, "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo")
	}
	args = append(args, "-map", "0:v:0")
	if silence {
		args = append(args, "-map", "1:a:0", "-shortest")
	} else {
		args = append(args, "-map", fmt.Sprintf("0:a:%d?", in.AudioIndex))
	}
	args = append(args, "-map_metadata", "-1", "-map_chapters", "-1", "-sn", "-dn")
	if in.CopyVideo {
		args = append(args, "-c:v", "copy")
	} else {
		var vf []string
		toneMap := func(h int) string {
			if mapOn == hdrOnChip {
				tm, _ := ffmpeg.GPUToneMap(in.ToneMap, h)
				return tm
			}
			return ffmpeg.ToneMapTo(in.ToneMap, h)
		}
		if hc.onGPU && hc.pipe.OnChip() && !mapOn.mapped() {
			// Deinterlaced and resized on the chip, and handed to its encoder there.
			if in.VideoFilter != "" {
				vf = append(vf, hc.pipe.Deinterlace(in.VideoFilter))
			}
			scale, _ := hc.pipe.Scale(maxHeight, "nv12")
			vf = append(vf, scale, "setsar=1")
		} else if hc.onGPU && hc.pipe.OnChip() {
			// Deinterlaced and resized on the chip, then brought back for the HDR mapping (as a film's,
			// hls.go), kept at 10 bits until it is mapped.
			if in.VideoFilter != "" {
				vf = append(vf, hc.pipe.Deinterlace(in.VideoFilter))
			}
			pf := "nv12"
			if tenBit(in.PixFmt) {
				pf = "p010le"
			}
			scale, download := hc.pipe.Scale(maxHeight, pf)
			vf = append(vf, scale, download, toneMap(0), "setsar=1", "format="+plan.PixFmt)
			if plan.Upload != "" {
				vf = append(vf, plan.Upload)
			}
		} else {
			if in.VideoFilter != "" {
				vf = append(vf, in.VideoFilter)
			}
			vf = append(vf, "scale=trunc(iw*sar/2)*2:ih") // H.264 refuses an odd width, and widescreen NTSC comes to 853
			switch {
			case mapOn.mapped():
				vf = append(vf, toneMap(maxHeight)) // which also brings it down to size
			case maxHeight > 0:
				vf = append(vf, fmt.Sprintf("scale=-2:'min(ih,%d)'", maxHeight))
			}
			vf = append(vf, "setsar=1", "format="+plan.PixFmt)
			if plan.Upload != "" {
				vf = append(vf, plan.Upload)
			}
		}
		args = append(args, "-vf", strings.Join(vf, ","), "-c:v", plan.Name)
		if plan.Name == "libx264" && encThreads > 0 {
			args = append(args, "-threads", strconv.Itoa(encThreads))
		}
		args = append(args, plan.Args...)
		if rate := sp.Quality.MaxRate; rate != "" && len(sp.Quality.VideoArgs) == 0 {
			args = append(args, "-maxrate", rate, "-bufsize", rate)
		}
		if plan.Name == "libx264" {
			args = append(args, "-tune", "zerolatency")
		}
		args = append(args, "-force_key_frames", fmt.Sprintf("expr:gte(t,n_forced*%g)", sp.SegmentSec), "-g", strconv.Itoa(int(sp.SegmentSec*30)), "-sc_threshold", "0")
		if in.Realtime {
			// A tuner's stream changes frame rate at a break (a 59.94 programme, a 29.97 advert), all in one run. At a
			// constant frame rate FFmpeg keeps the first feed's rate and time grid for the whole run: a programme after
			// a break at another rate had its pictures dropped or repeated onto that grid, landing up to two frames
			// late, so the sound stayed 50 to 85 ms ahead of the picture until the run ended, and a tune-in during a
			// 29.97 advert halved a 59.94 programme's frames. Each picture keeps its own time instead, on a 90 kHz grid.
			args = append(args, "-fps_mode:v", "vfr", "-enc_time_base:v", "1:90000")
		} else {
			args = append(args, chipFrameTimes(hc)...)
		}
	}
	// The same audio throughout, so a stream stays playable across programmes
	// and devices. A gap of 10 ms or more is filled or cut there and then, as in
	// a video's stream: a disc on a channel is read across its cells, and a
	// tuner's stream drops what arrives damaged, so a lost sound frame would
	// otherwise be stretched back slowly, out of step with the picture.
	//
	// A tuner's sound keeps its own times (no first_pts): when a commercial changes the sound's layout (5.1 in the
	// programme, stereo in the break), FFmpeg builds the filter again, and first_pts=0 started its times again
	// from nothing. The sound after the break then went backward in time, jumbled for seconds, and out of step
	// with the picture (#1034, "commercials bug out").
	af := "aresample=async=1:min_hard_comp=0.01:first_pts=0"
	if in.fromKeyframe || in.Realtime {
		af = "aresample=async=1:min_hard_comp=0.01" // the sound from the keyframe, as the picture; a tuner's on its own clock
	}
	args = append(args, "-c:a", "aac", "-ac", "2", "-ar", "48000", "-b:a", firstNonEmpty(sp.AudioRate, sp.Quality.AudioRate, "160k"), "-af", af)
	if in.Duration > 0 {
		args = append(args, "-t", strconv.FormatFloat(in.Duration, 'f', 3, 64))
		if in.fromKeyframe && !silence {
			// -t cuts the converted sound by its own length, and the copied picture by its
			// times, which here start a little before the seek: the picture would run on
			// past the sound. Both end with the shorter.
			args = append(args, "-shortest")
		}
	}
	args = append(args, sp.Quality.OutputArgs...)
	args = append(args,
		"-f", "hls",
		"-hls_time", strconv.FormatFloat(sp.SegmentSec, 'f', 3, 64),
		"-hls_segment_type", "mpegts",
		"-hls_list_size", "0",
		"-hls_flags", "temp_file+independent_segments",
		"-start_number", "0",
		"-hls_segment_filename", filepath.Join(s.Dir, fmt.Sprintf("r%05d-%%05d.ts", run)),
		filepath.Join(s.Dir, fmt.Sprintf("r%05d.m3u8", run)),
	)
	return args, hc
}

// nostdinOff: FFmpeg must read its input from standard input.
func nostdinOff(args []string) []string {
	for i, a := range args {
		if a == "-nostdin" {
			return append(args[:i:i], args[i+1:]...)
		}
	}
	return args
}

func runLiveFFmpeg(ctx context.Context, s *LiveSession, in *LiveInput, run int, burst bool) error {
	args, hc := s.liveArgsHW(in, run, burst)
	w := hc.work(in.CopyVideo || in.Slate)
	w.HDRLeft = s.hdrLeft.Load()
	s.work.set(w)
	running, cancel := context.WithCancel(ctx)
	defer cancel()
	cmd := ffmpeg.Command(running, s.m.tools.FFmpeg, args...)
	var stderr logging.Tail
	cmd.Stderr = &stderr
	if in.Stdin != nil {
		cmd.Stdin = in.Stdin
		// The copy to FFmpeg's input can block on a silent tuner; do not wait for it.
		cmd.WaitDelay = 3 * time.Second
	}
	cmdline := ffmpeg.RedactArgs(args)
	s.log.Info("live transcode started", "run", run, "copy", in.CopyVideo, "slate", in.Slate)
	s.log.Debug("ffmpeg command", "args", cmdline)
	started := time.Now()
	if err := cmd.Start(); err != nil {
		s.log.Error("ffmpeg could not start", "reason", logging.ExitReason(err), "err", err, "args", cmdline)
		return err
	}
	s.m.hwStarted(hc.plan.Name)
	defer s.m.hwEnded(hc.plan.Name)
	done := make(chan error, 1)
	logging.Go("ffmpeg wait", func() { done <- cmd.Wait() }, "cat", "transcode", "session", s.logID())
	r := &liveRun{n: run, playlist: filepath.Join(s.Dir, fmt.Sprintf("r%05d.m3u8", run))}
	tick := time.NewTicker(250 * time.Millisecond)
	defer tick.Stop()
	for {
		select {
		case err := <-done:
			s.readRun(r)
			// A last update that couldn't replace the playlist (something else,
			// such as a virus scanner, had it open) is still in FFmpeg's temporary file.
			s.readRunFrom(r, r.playlist+".tmp")
			logging.ChildExit(s.log, "ffmpeg", err, ctx.Err() != nil, &stderr, started, "run", run, "args", cmdline)
			if ctx.Err() != nil {
				return nil
			}
			if err != nil {
				if f := in.fatalCause(); f != nil {
					return &FatalError{f}
				}
				if in.OnFail != nil {
					in.OnFail(stderr.String())
				}
				s.hwFailed(hc, r.seen == 0, stderr.String())
				return fmt.Errorf("%w: %s", err, tail(stderr.String(), 400))
			}
			if f := in.fatalCause(); f != nil {
				return &FatalError{f}
			}
			return nil
		case <-in.Refused:
			cancel()
			err := <-done
			logging.ChildExit(s.log, "ffmpeg", err, true, &stderr, started, "run", run, "args", cmdline)
			return &FatalError{in.Refusal()}
		case <-tick.C:
			s.readRun(r)
		}
	}
}

// hwFailed: a run that used the chip, or its encoder, failed; the next runs use less of it, as a
// video's stream does (see Session.hwExit).
func (s *LiveSession) hwFailed(c hwChoice, early bool, said string) {
	next, forget := stepDown(c, early, said)
	if next <= c.level || !s.fallback.CompareAndSwap(c.level, next) {
		return
	}
	if forget {
		s.m.hwMu.Lock()
		if s.m.gpuFailed == nil {
			s.m.gpuFailed = map[string]bool{}
		}
		s.m.gpuFailed[c.key] = true
		s.m.hwMu.Unlock()
	}
	s.log.Warn("FFmpeg failed using the graphics chip: the channel goes on with less of it", "cat", "transcode",
		"encoder", c.plan.Name, "gpuPipeline", c.onGPU, "level", next, "forAll", forget, "ffmpeg", tail(said, 500))
}

// fatalCause lets a tuner's stream say why it ended, when it refused to go on.
func (in *LiveInput) fatalCause() error {
	if c, ok := in.Stdin.(interface{ Fatal() error }); ok {
		return c.Fatal()
	}
	return nil
}

// readRun picks up the segments FFmpeg has finished.
func (s *LiveSession) readRun(r *liveRun) { s.readRunFrom(r, r.playlist) }

// readRunFrom picks up the segments a playlist of the run lists that haven't been
// picked up yet.
func (s *LiveSession) readRunFrom(r *liveRun, playlist string) {
	// A day of 4-second segments is about 2 MB of playlist.
	b, err := readShared(playlist, 4<<20)
	if err != nil {
		return
	}
	sc := bufio.NewScanner(bytes.NewReader(b))
	n := 0
	var dur float64
	for sc.Scan() {
		line := strings.TrimSpace(sc.Text())
		switch {
		case strings.HasPrefix(line, "#EXTINF:"):
			v := strings.TrimSuffix(strings.TrimPrefix(line, "#EXTINF:"), ",")
			dur, _ = strconv.ParseFloat(v, 64)
		case line != "" && !strings.HasPrefix(line, "#"):
			if n >= r.seen && dur > 0 {
				s.addSegment(filepath.Base(line), dur)
				r.seen = n + 1
			}
			n++
			dur = 0
		}
	}
}

func (s *LiveSession) addSegment(file string, dur float64) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.segs = append(s.segs, liveSeg{Seq: s.next, File: file, Dur: dur, Disc: s.nextDisc, At: time.Now(), Air: s.air})
	if !s.air.IsZero() {
		s.air = s.air.Add(time.Duration(dur * float64(time.Second)))
	}
	s.nextDisc = false
	s.next++
	if d := math.Ceil(dur); d > s.target {
		s.target = d
	}
	// Slide the window.
	var total float64
	for _, x := range s.segs {
		total += x.Dur
	}
	drop := 0
	for total > s.Spec.WindowSec && drop < len(s.segs)-3 {
		total -= s.segs[drop].Dur
		_ = os.Remove(filepath.Join(s.Dir, s.segs[drop].File))
		drop++
		// The first segment of a playlist carries no discontinuity tag, so
		// the count moves on as soon as the tag has nothing before it.
		if s.segs[drop].Disc {
			s.segs[drop].Disc = false
			s.disc++
		}
	}
	s.segs = s.segs[drop:]
	// Ready once there are two segments, or one of a small machine's short ones when the run is made ahead
	// of real time (its start-up burst), so the next comes well before a player needs it. A tuner's stream
	// comes at viewing speed: started on one segment, the player has nothing in hand, runs out of picture
	// at once (a hardware encoder's picture ends a little before its sound at each cut), and the sound
	// plays on over a picture standing still (#1034). It waits for two, as everywhere else.
	need := 2
	if s.Spec.SegmentSec <= smallLiveSegmentSec && !s.realtime {
		need = 1
	}
	if !s.isRdy && len(s.segs) >= need {
		s.isRdy = true
		close(s.ready)
	}
}

// Playlist renders the live playlist. Nothing marks it as ended: the player
// keeps asking, and each request keeps the session alive.
func (s *LiveSession) Playlist(segURL func(file string) string) []byte {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.lastAt = time.Now()
	var b strings.Builder
	first := s.next
	if len(s.segs) > 0 {
		first = s.segs[0].Seq
	}
	target := int(math.Ceil(s.target))
	fmt.Fprintf(&b, "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:%d\n#EXT-X-MEDIA-SEQUENCE:%d\n#EXT-X-DISCONTINUITY-SEQUENCE:%d\n#EXT-X-INDEPENDENT-SEGMENTS\n",
		target, first, s.disc)
	// Where a player starts behind the newest segment, so that it starts at the moment every
	// player then keeps to by the program date-times below (live sync). A stream made ahead of
	// the clock (a library channel's start-up burst) starts players at the clock: as far back as
	// it's ahead. Never less than three target durations, as HLS asks.
	hold := float64(LiveHoldBack(target))
	if n := len(s.segs); n > 0 && !s.segs[n-1].Air.IsZero() {
		last := s.segs[n-1]
		if lead := last.Air.Add(time.Duration(last.Dur * float64(time.Second))).Sub(s.clock()).Seconds(); lead > hold {
			hold = lead
		}
	}
	fmt.Fprintf(&b, "#EXT-X-SERVER-CONTROL:HOLD-BACK=%.3f\n", hold)
	for i, x := range s.segs {
		if x.Disc && i > 0 {
			b.WriteString("#EXT-X-DISCONTINUITY\n")
		}
		if !x.Air.IsZero() {
			fmt.Fprintf(&b, "#EXT-X-PROGRAM-DATE-TIME:%s\n", x.Air.UTC().Format("2006-01-02T15:04:05.000Z"))
		}
		fmt.Fprintf(&b, "#EXTINF:%.3f,\n%s\n", x.Dur, segURL(x.File))
	}
	return []byte(b.String())
}

// LiveHoldBack is the least a player sits behind the newest segment, in seconds, for a playlist
// with this target duration: three of them, as HLS asks. A channel whose stream comes in as it's
// broadcast (a tuner's) keeps that far behind the clock; one made ahead (a library channel's)
// keeps to the clock itself.
func LiveHoldBack(target int) int { return 3 * target }

// SegmentPath finds a segment still in the window, by name.
func (s *LiveSession) SegmentPath(file string) (string, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.lastAt = time.Now()
	for _, x := range s.segs {
		if x.File == file {
			return filepath.Join(s.Dir, file), true
		}
	}
	return "", false
}

// WindowSeconds is how much can be rewound right now.
func (s *LiveSession) WindowSeconds() float64 {
	s.mu.Lock()
	defer s.mu.Unlock()
	var total float64
	for _, x := range s.segs {
		total += x.Dur
	}
	return total
}

// SlateInput is a plain card with silence, for the gaps between programmes.
// The player draws what to say over it.
func SlateInput() []string {
	return []string{"-f", "lavfi", "-i", "color=c=0x0b1f5c:s=1280x720:r=25"}
}
