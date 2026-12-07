// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package hls runs FFmpeg transcodes that produce HLS segments on demand.
//
// The server writes the playlist itself from the known duration, forces
// keyframes on segment boundaries and (re)starts FFmpeg at whichever segment a
// client asks for. That gives instant seeking anywhere without transcoding
// the whole file first.
package hls

import (
	"bytes"
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"log/slog"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/logging"
)

// Spec describes one transcode.
type Spec struct {
	ID string
	// ItemID is what this stream plays, so that someone holding its address can be checked
	// against their limits like anyone asking for the item.
	ItemID int64
	// LogSession is the session this stream logs under when it is part of
	// something bigger (a disc's streams use the disc's); "" = its own ID.
	LogSession  string
	InputArgs   []string // input options and -i
	Duration    float64  // total seconds (required)
	VideoFilter string   // extra -vf chain (deinterlace etc.); aspect normalisation is added automatically
	// ToneMap: the picture is HDR of this range (as ffmpeg.Stream.Range says) and is mapped to
	// an ordinary one, once it has been brought down to MaxHeight. The caller checks that this
	// FFmpeg can (Tools.ToneMapFilter).
	ToneMap    string
	AudioIndex int // ffmpeg audio stream index (a:N), -1 = no audio
	// VideoIndex is the picture's stream (v:N). It isn't always 0: cover art can come
	// first, and some files hold several pictures.
	VideoIndex int
	// NoVideo: a file that only has sound, in a video library.
	NoVideo bool
	// AudioInput is the input (of those InputArgs opens) that has the audio;
	// 0 = the same one as the video. With a second input every input seeks,
	// and Duration limits the output, since the picture may be an endless
	// generated one or the sound may loop.
	AudioInput    int
	AudioChannels int    // 0 = keep (max 6)
	AudioFilter   string // extra -af chain, before the output's own (karaoke: leave out the vocals)
	SubtitleIndex int    // s:N to burn in, -1 = none
	// SubtitleText: that stream is text (SubRip, ASS), which the picture-overlay
	// way of burning in draws nothing for; it goes through the subtitles filter,
	// which reads Source itself.
	SubtitleText bool
	// SubtitleFile: what's burned in is this file beside the video, not a stream of it.
	// SubtitleIndex must still be 0 or more.
	SubtitleFile string
	AudioCodec   string // aac (default) | mp3
	SegmentSec   float64
	MaxHeight    int    // 0 = source
	VideoBitrate string // e.g. "8M"; empty = quality mode
	// Height is the shorter side of the source's picture, when known: its height, or its width
	// for an upright one. With MaxHeight it says how big what comes out is, which decides how
	// many threads convert it.
	Height int
	// VideoCodec and PixFmt are the source picture's (as FFprobe names them), when known. With a
	// hardware encoder they decide whether the graphics chip can decode it too, so that the
	// picture stays there from decoding to encoding (see ffmpeg.GPUPipe). "" = not known, which
	// decodes on the processor.
	VideoCodec, PixFmt string
	// Quality is the encoder choice and quality profile from Settings.
	Quality    ffmpeg.Quality
	LowLatency bool // menus: tiny segments, zerolatency
	CopyVideo  bool // remux; see Growing
	CopyAudio  bool // with CopyVideo: the sound goes through unchanged too
	// FMP4 stores segments as fragmented MP4 instead of MPEG-TS: what HEVC
	// needs in HLS. VideoTag sets the MP4 sample tag ("hvc1" for Apple players).
	FMP4     bool
	VideoTag string
	// Growing serves FFmpeg's own playlist, which grows while it runs, instead
	// of one written ahead from the duration. A copied stream can only be cut
	// at the file's keyframes, so its segment lengths aren't known before it
	// has been read. It starts at StartSec and can't be entered part-way:
	// clients seek past what exists by opening a new stream.
	Growing  bool
	StartSec float64
	// Source and Variant describe the stream in its master playlist, for
	// clients that get subtitles as HLS renditions.
	Source  string
	Variant *Variant
	// Preset overrides the libx264 preset (e.g. "superfast" for DVD menus or
	// low-power machines). Ignored by hardware encoders.
	Preset string
	// SeekMargin is how far (seconds) before where it should start FFmpeg begins
	// reading, then cuts to the exact frame. Transport and program streams have
	// no index: a seek in them lands up to about a second late, and FFmpeg fills
	// the gap by holding the first picture. That shows at every restart as a
	// frozen moment and then a skip. It costs the decoding of this much at each
	// start, so it is only for inputs that need it: a GOP or two is enough.
	SeekMargin float64
	// Holes are stretches of the input's clock to leave out of the stream, for an
	// input that holds more than it should show. Only for a stream being converted.
	Holes []Hole
	// Group names the ladder a robust stream's rung belongs to (see LadderPlaylist):
	// a player takes one rung at a time, so FFmpeg runs for one rung of a group at a
	// time, and a viewer who leaves leaves them all. "" = a stream on its own.
	Group string
	// HoldLastFrame pads video (and audio) to Duration by repeating the last
	// frame. DVD menus and transitions are often a single still picture
	// shown for many seconds; without this the stream would be one frame
	// long and players stall waiting for more.
	HoldLastFrame bool
	// Rate is the player's playback rate when it asked for the stream (0 = 1×); see SetRate. It
	// is where a new stream starts from, and decides nothing about which stream it is.
	Rate float64
}

// Variant is the single stream a master playlist points at.
type Variant struct {
	BandwidthKbps int
	Codecs        string // RFC 6381; empty when not known for sure
	Width, Height int
	Range         string // SDR | PQ | HLG; empty for SDR
	Subtitles     []Rendition
}

// Rendition is a WebVTT subtitle track of a stream.
type Rendition struct {
	Stream int // subtitle stream number in the source (s:N)
	// File: it isn't in the source. It's this subtitle file beside it, in this format.
	File, Format string
	Name         string
	Language     string
	Default      bool
	Forced       bool
}

type job struct {
	startSeg int
	hw       hwChoice // what it uses of the graphics chip
	cmd      *exec.Cmd
	done     chan struct{}
	err      error
	stderr   logging.Tail // FFmpeg can warn for every frame of a damaged file for hours
	lastSeg  atomic.Int64 // the newest finished segment, kept current by watch
	stopped  atomic.Bool  // ended on purpose: how it exits says nothing
	pace     pace         // how fast it makes segments (pace.go)
	// slowSince: when watch first saw it fall behind the player (pace.go); only watch uses it.
	slowSince time.Time
}

// Session is a running or idle transcode.
type Session struct {
	Spec     Spec
	Dir      string
	mu       sync.Mutex
	job      *job
	lastUsed time.Time
	used     atomic.Int64 // lastUsed as Unix nanoseconds, for the manager to read without taking mu
	tools    *ffmpeg.Tools
	log      *slog.Logger // guarded by mu: TieTo can change it
	logID    string       // the session it logs under
	m        *Manager
	// lastAsked is the newest segment a viewer asked for; FFmpeg rests once it
	// is far ahead of this.
	lastAsked atomic.Int64
	// asking counts segment requests waiting on this stream now, for LeaveSoon.
	asking atomic.Int32
	// starts numbers the requests that needed FFmpeg started somewhere else; the newest wins
	// (see startFor).
	starts    atomic.Int64
	lastStart time.Time // when FFmpeg last started; guarded by mu
	prunedTo  int
	lastPrune time.Time
	// viewers: who has been watching lately (several accounts can share one
	// stream), so one of them leaving doesn't end it for the others.
	viewers map[string]time.Time
	// fallback is how much of the graphics chip this stream's next jobs use (levelGPU, …): a
	// job that failed takes it a step down, so the next one does without what failed.
	fallback atomic.Int32
	// rate is the player's playback rate (float64 bits; 0 = never said, which is 1×), and
	// paceStep how many times the stream went to a faster setting to keep up with it (pace.go).
	rate     atomic.Uint64
	paceStep atomic.Int32
	// ended: the manager let go of this session (Stop, StopAll, forgotten). Nothing starts FFmpeg in
	// it again. A segment request that was waiting when its viewer left (the page's last one, still
	// open while the page went) restarted the run the goodbye had just stopped, in a session no sweep
	// could see any more, and FFmpeg went on converting a film nobody watched. Guarded by mu.
	ended bool
}

// Manager owns sessions and the temp directory.
type Manager struct {
	dirSeq  uint64 // numbers the sessions' folders; guarded by mu
	tools   *ffmpeg.Tools
	root    string
	log     *slog.Logger
	mu      sync.Mutex
	session map[string]*Session
	max     int // FFmpeg processes running at once
	live    liveRegistry
	// hwMu guards gpuFailed and hwRunning. Sessions reach them while holding their own lock,
	// and mu is taken before a session's lock (makeRoom, ActiveCount), so these must not be
	// under mu: nothing else is ever locked while hwMu is held.
	hwMu sync.Mutex
	// gpuFailed: encoder and source picture kinds whose GPU pipeline failed here, so that
	// other streams of the same kind don't each fail once first. Guarded by hwMu.
	gpuFailed map[string]bool
	hwRunning map[string]int // jobs running on each hardware encoder (see hwCaps); guarded by hwMu
	// smallMachine, when set, says whether this is a small machine (see small); nil asks internal/pace.
	smallMachine func() bool
}

// ErrBusy: as many transcodes are running as the server allows
// (-max-transcodes), and all of them have someone watching.
var ErrBusy = errors.New("this server is busy with other streams; try again in a moment")

const (
	// maxSessions caps known streams; each has a folder, usually with segments.
	maxSessions = 200
	// A viewer who has asked for nothing for this long gives up their place
	// when someone else needs to start a transcode (they restart on return).
	yieldAfter = 20 * time.Second
	pauseAfter = 90 * time.Second
	// Finished segments stay this long after the last request, for a viewer
	// who comes back; the session itself is kept longer (it costs next to
	// nothing), so a film paused for hours still plays when resumed.
	cleanAfter  = 10 * time.Minute
	forgetAfter = 24 * time.Hour
	// A fast machine can convert a film at many times its speed, taking every
	// core and disk space for parts nobody may watch. FFmpeg stops when it is
	// this many segments ahead of the viewer and starts again as they near it.
	maxAheadSegs = 90
	wakeSegs     = 30
	// Segments the viewer passed this long ago are removed.
	keepBehindSegs = 150
	pruneEvery     = 30 * time.Second
)

// sessionDirRe matches the folders this package makes (see the IDs in
// api_play.go, dvdsession and bdsession), a live channel's among them: live-<channel>-r<n>
// (live.go), which holds up to a time-shift buffer's worth of segments. Left out, those stayed
// for good after a crash or a power cut. Its -r<n> ending is asked for, so a folder of the
// owner's that only starts with "live-" isn't taken for one.
var sessionDirRe = regexp.MustCompile(`^((v|dvd|bd|clip)-[0-9a-zA-Z-]+|live-[0-9a-zA-Z_-]+-r[0-9]+)$`)

func NewManager(tools *ffmpeg.Tools, root string, max int, log *slog.Logger) *Manager {
	if max < 1 {
		max = 1
	}
	m := &Manager{tools: tools, root: root, log: log, session: map[string]*Session{}, max: max}
	cleanRoot(root)
	if err := os.MkdirAll(root, 0o755); err != nil {
		log.Error("could not make the transcode folder", "cat", "transcode", "dir", root, "err", err)
	}
	logging.Loop("hls sweep", m.sweep, "cat", "transcode")
	return m
}

// IsSessionDir says a folder's name is one this package makes. The transcode folder can
// hold anything else, so nothing else may be taken for a leftover of a stream.
func IsSessionDir(name string) bool { return sessionDirRe.MatchString(name) }

// cleanRoot removes what an earlier run left: only folders of the kind this
// package makes. The transcode folder is the owner's choice and could hold
// anything else.
func cleanRoot(root string) {
	entries, err := os.ReadDir(root)
	if err != nil {
		return
	}
	for _, e := range entries {
		if e.IsDir() && sessionDirRe.MatchString(e.Name()) {
			_ = os.RemoveAll(filepath.Join(root, e.Name()))
		}
	}
}

func (m *Manager) sweep() {
	for range time.Tick(30 * time.Second) {
		m.sweepOnce()
	}
}

func (m *Manager) sweepOnce() {
	var clean []*Session
	m.mu.Lock()
	for id, s := range m.session {
		s.mu.Lock()
		idle := time.Since(s.lastUsed)
		s.mu.Unlock()
		switch {
		// A growing stream can't continue where it was stopped; it is paced, so
		// it may run on until its session expires, and then it is opened again.
		case idle > forgetAfter, idle > cleanAfter && s.Spec.Growing:
			s.end()
			clean = append(clean, s)
			delete(m.session, id)
		case idle > cleanAfter:
			clean = append(clean, s)
		case idle > pauseAfter && !s.Spec.Growing:
			s.pause()
		}
	}
	m.mu.Unlock()
	for _, s := range clean { // waiting for FFmpeg to go must not hold up other streams
		s.stopAndClean()
	}
}

// makeRoom is called before starting FFmpeg for session s. When the limit is
// reached, the transcode nobody has asked anything of for the longest time
// gives way; if everyone is watching, s has to wait.
func (m *Manager) makeRoom(s *Session) error {
	if s.Spec.Growing { // growing streams copy, and have their own limit
		return nil
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	running := 0
	var oldest *Session
	var oldestUsed time.Time
	var siblings []*Session // other rungs of s's ladder
	for _, o := range m.session {
		if o == s || o.Spec.Growing { // growing streams copy, and have their own limit
			continue
		}
		o.mu.Lock()
		active, used := o.job != nil && !o.job.finished(), o.lastUsed
		o.mu.Unlock()
		if active && s.Spec.Group != "" && o.Spec.Group == s.Spec.Group {
			siblings = append(siblings, o)
			continue
		}
		if active {
			running++
			if oldest == nil || used.Before(oldestUsed) {
				oldest, oldestUsed = o, used
			}
		}
	}
	if running+len(siblings) < m.max {
		return nil
	}
	// Another rung of the same ladder gives way first: the player has moved on from it
	// (restSiblings would rest it shortly), and it mustn't keep the rung it moved to waiting.
	for _, o := range siblings {
		o.stop()
	}
	if running < m.max {
		return nil
	}
	if time.Since(oldestUsed) > yieldAfter {
		oldest.logger().Info("transcode limit reached: pausing an idle stream", "idle", time.Since(oldestUsed).Round(time.Second).String())
		oldest.stop()
		return nil
	}
	return ErrBusy
}

// Get returns a session by id.
func (m *Manager) Get(id string) *Session {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.session[id]
}

// Ensure returns the session with this spec id, creating it if needed.
func (m *Manager) Ensure(spec Spec) *Session {
	s, created := m.ensure(spec)
	if created && spec.Growing {
		s.Warm() // without the manager's lock: starting FFmpeg takes time, and other streams wait on it
	}
	return s
}

func (m *Manager) ensure(spec Spec) (s *Session, created bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if s, ok := m.session[spec.ID]; ok {
		return s, false
	}
	if len(m.session) >= maxSessions {
		m.dropOldestLocked()
	}
	if spec.SegmentSec <= 0 {
		spec.SegmentSec = 4
		if spec.LowLatency {
			spec.SegmentSec = 2
		}
	}
	logID := spec.LogSession
	if logID == "" {
		logID = spec.ID
	}
	// Its own folder, never the one a stopped stream with this ID may still be clearing.
	m.dirSeq++
	s = &Session{Spec: spec, Dir: filepath.Join(m.root, fmt.Sprintf("%s-r%d", spec.ID, m.dirSeq)), lastUsed: time.Now(), tools: m.tools, log: m.sessionLog(logID), logID: logID, m: m, viewers: map[string]time.Time{}}
	s.used.Store(time.Now().UnixNano())
	if spec.Rate > 0 {
		s.rate.Store(math.Float64bits(min(max(spec.Rate, minRate), maxRate)))
	}
	_ = os.MkdirAll(s.Dir, 0o755) // tried again before FFmpeg starts, which logs a failure
	if spec.Growing {
		m.evictGrowing(maxGrowing - 1)
	}
	m.session[spec.ID] = s
	return s, true
}

func (m *Manager) sessionLog(id string) *slog.Logger {
	return m.log.With("cat", "transcode", "session", id)
}

// logger is what this stream logs through.
func (s *Session) logger() *slog.Logger {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.log
}

// LogSession is the session this stream logs under.
func (s *Session) LogSession() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.logID
}

// TieTo moves the stream's logging to another session: a stream outlives the
// disc session that made it, and the next one to open that disc takes it over.
func (s *Session) TieTo(id string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if id != "" && id != s.logID {
		s.log, s.logID = s.m.sessionLog(id), id
	}
}

// dropOldestLocked ends the least recently used stream. Call with m.mu held.
func (m *Manager) dropOldestLocked() {
	var oldest *Session
	var id string
	for k, s := range m.session {
		if oldest == nil || s.used.Load() < oldest.used.Load() {
			oldest, id = s, k
		}
	}
	if oldest != nil {
		oldest.stop()
		_ = os.RemoveAll(oldest.Dir)
		delete(m.session, id)
	}
}

// maxGrowing limits growing streams at once: each runs FFmpeg until it finishes
// or expires, needs no request to keep going, and a new one starts at every
// seek past what exists, so they must not be able to pile up.
const maxGrowing = 8

// evictGrowing ends the longest-unused growing streams, leaving at most keep.
// A viewer still on one gets a 404 and opens it again. The caller holds m.mu.
func (m *Manager) evictGrowing(keep int) {
	for {
		n := 0
		var oldest string
		var at time.Time
		for id, s := range m.session {
			if !s.Spec.Growing {
				continue
			}
			n++
			s.mu.Lock()
			used := s.lastUsed
			s.mu.Unlock()
			if oldest == "" || used.Before(at) {
				oldest, at = id, used
			}
		}
		if n <= keep {
			return
		}
		s := m.session[oldest]
		s.stop()
		_ = os.RemoveAll(s.Dir)
		delete(m.session, oldest)
	}
}

// Stop ends and deletes a session.
func (m *Manager) Stop(id string) {
	m.mu.Lock()
	s, ok := m.session[id]
	delete(m.session, id)
	m.mu.Unlock()
	if ok {
		s.end()
		s.stopAndClean()
	}
}

// LeaveOthers says one viewer has moved to the stream keep: every other stream whose ID starts with
// prefix (the same film in another size or with other tracks) that this viewer used is left, and
// stops now unless someone else is watching it. A viewer converts one stream of a film at a time: on
// a small machine the stream a player stepped down from, still converting next to the new one, kept
// both slower than the film and the picture black. Streams of a ladder (group) are left together.
func (m *Manager) LeaveOthers(viewer, prefix, keep string) {
	if viewer == "" || prefix == "" {
		return
	}
	var group string
	if k := m.Get(keep); k != nil {
		group = k.Spec.Group
	}
	m.mu.Lock()
	var others []*Session
	for id, s := range m.session {
		if id == keep || !strings.HasPrefix(id, prefix) || (group != "" && s.Spec.Group == group) || s.Spec.Growing {
			continue
		}
		s.mu.Lock()
		_, used := s.viewers[viewer]
		s.mu.Unlock()
		if used {
			others = append(others, s)
		}
	}
	m.mu.Unlock()
	for _, s := range others {
		m.leave(s, viewer)
	}
}

// goneGrace is how long a page that went away waits before its stream stops (LeaveSoon).
var goneGrace = 3 * time.Second

// LeaveSoon is Leave for a page that is going away (the tab closed, reloaded, or went to another
// address): the request saying so can reach the server after the next page has already opened the same
// stream (a reload, or the same film again), and stopping it then cut that page's conversion off part
// way. So it waits a moment, and leaves only if nothing has asked for the stream since and no request
// is still waiting on it.
func (m *Manager) LeaveSoon(id, viewer string) {
	s := m.Get(id)
	if s == nil {
		return
	}
	at := time.Now().UnixNano()
	time.AfterFunc(goneGrace, func() {
		if m.Get(id) != s || s.used.Load() > at || s.asking.Load() > 0 {
			return
		}
		m.Leave(id, viewer)
	})
}

// Leave says one viewer (any string that tells devices apart) is done with a
// stream; it stops when nobody else has used it lately.
func (m *Manager) Leave(id, viewer string) {
	s := m.Get(id)
	if s == nil {
		return
	}
	if s.Spec.Group != "" {
		for _, o := range m.group(s.Spec.Group) {
			m.leave(o, viewer)
		}
		return
	}
	m.leave(s, viewer)
}

func (m *Manager) leave(s *Session, viewer string) {
	s.mu.Lock()
	delete(s.viewers, viewer)
	others := false
	for _, seen := range s.viewers {
		others = others || time.Since(seen) < pauseAfter
	}
	s.mu.Unlock()
	if !others {
		m.Stop(s.Spec.ID)
	}
}

// group returns the streams of a ladder.
func (m *Manager) group(name string) []*Session {
	m.mu.Lock()
	defer m.mu.Unlock()
	var out []*Session
	for _, s := range m.session {
		if s.Spec.Group == name {
			out = append(out, s)
		}
	}
	return out
}

// Sibling is the rung of this stream's ladder with that ID, or nil.
func (s *Session) Sibling(id string) *Session {
	o := s.m.Get(id)
	if o == nil || s.Spec.Group == "" || o.Spec.Group != s.Spec.Group {
		return nil
	}
	return o
}

// siblingRest is how long a rung the player has left keeps converting: a player that
// changes rung may still be fetching a segment of the old one, or come straight back.
var siblingRest = 6 * time.Second

// restSiblings lets the other rungs of this stream's ladder rest once nobody asks for
// them: a player takes one rung at a time, and a rung it left would otherwise run on far
// ahead, for nobody, taking the processor the new rung needs.
func (s *Session) restSiblings() {
	if s.Spec.Group == "" {
		return
	}
	asked := time.Now().UnixNano()
	for _, o := range s.m.group(s.Spec.Group) {
		if o == s || !o.Active() {
			continue
		}
		time.AfterFunc(siblingRest, func() {
			if o.used.Load() < asked {
				o.logger().Debug("resting: the player moved to another rung")
				o.stop()
			}
		})
	}
}

// StopAll ends every session (shutdown).
func (m *Manager) StopAll() {
	m.mu.Lock()
	all := m.session
	m.session = map[string]*Session{}
	m.mu.Unlock()
	for _, s := range all {
		s.end()
		s.stopAndClean()
	}
}

// See records who is using a stream.
func (s *Session) See(viewer string) {
	s.mu.Lock()
	s.viewers[viewer] = time.Now()
	s.lastUsed = time.Now()
	s.used.Store(s.lastUsed.UnixNano())
	s.mu.Unlock()
}

// SegmentCount is the number of segments for the duration.
func (s *Session) SegmentCount() int {
	n := int(s.Spec.Duration / s.Spec.SegmentSec)
	if float64(n)*s.Spec.SegmentSec < s.Spec.Duration-0.05 {
		n++
	}
	if n < 1 {
		n = 1
	}
	return n
}

// Playlist renders the VOD playlist.
func (s *Session) Playlist(segURL func(n int) string) []byte {
	s.touch()
	var b strings.Builder
	n := s.SegmentCount()
	fmt.Fprintf(&b, "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:%d\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n", int(s.Spec.SegmentSec+0.999))
	for i := 0; i < n; i++ {
		d := s.Spec.SegmentSec
		if i == n-1 {
			d = s.Spec.Duration - float64(i)*s.Spec.SegmentSec
			if d <= 0 {
				d = s.Spec.SegmentSec
			}
		}
		fmt.Fprintf(&b, "#EXTINF:%.3f,\n%s\n", d, segURL(i))
	}
	b.WriteString("#EXT-X-ENDLIST\n")
	return []byte(b.String())
}

func (s *Session) touch() {
	now := time.Now()
	s.used.Store(now.UnixNano())
	s.mu.Lock()
	s.lastUsed = now
	s.mu.Unlock()
}

// SegmentExt is the file extension of this stream's segments.
func (s *Session) SegmentExt() string {
	if s.Spec.FMP4 {
		return ".m4s"
	}
	return ".ts"
}

func (s *Session) segPath(n int) string {
	return filepath.Join(s.Dir, fmt.Sprintf("seg%05d%s", n, s.SegmentExt()))
}

// growingName is the file FFmpeg writes a growing stream's playlist to.
const growingName = "ffmpeg-0.m3u8"

// growingTarget is the least target duration a growing playlist announces.
const growingTarget = 10

// GrowingPlaylist is FFmpeg's playlist as it stands, with segments renamed by
// segURL (a segment number, or -1 for the fMP4 init segment). It waits until
// the first segments exist: players give up on a nearly empty playlist.
func (s *Session) GrowingPlaylist(ctx context.Context, segURL func(n int) string) ([]byte, error) {
	s.touch()
	p := filepath.Join(s.Dir, growingName)
	deadline := time.Now().Add(45 * time.Second)
	for {
		s.mu.Lock()
		j := s.job
		s.mu.Unlock()
		b, err := os.ReadFile(p)
		if err == nil && (bytes.Count(b, []byte("#EXTINF")) >= 3 || (j != nil && j.finished())) {
			return rewriteGrowing(b, segURL), nil
		}
		if j != nil && j.finished() {
			return nil, fmt.Errorf("remux ended before the stream started: %s", tail(j.stderr.String(), 800))
		}
		if time.Now().After(deadline) {
			return nil, errors.New("timed out waiting for the stream")
		}
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(150 * time.Millisecond):
		}
	}
}

// rewriteGrowing renames the segments in FFmpeg's playlist and makes players
// start at its beginning (a playlist that is still growing otherwise starts
// near its end, as if it were live). FFmpeg raises the target duration when a
// long gap between keyframes comes along, which players may refuse in a playlist
// they already know, so it starts high enough to cover the usual cases.
func rewriteGrowing(b []byte, segURL func(n int) string) []byte {
	var out strings.Builder
	for _, line := range strings.Split(strings.ReplaceAll(string(b), "\r\n", "\n"), "\n") {
		switch {
		case line == "":
			continue
		case strings.HasPrefix(line, "#EXT-X-MAP:"):
			fmt.Fprintf(&out, "#EXT-X-MAP:URI=\"%s\"\n", segURL(-1))
		case strings.HasPrefix(line, "#EXT-X-TARGETDURATION:"):
			n, _ := strconv.Atoi(strings.TrimPrefix(line, "#EXT-X-TARGETDURATION:"))
			fmt.Fprintf(&out, "#EXT-X-TARGETDURATION:%d\n", max(n, growingTarget))
		case strings.HasPrefix(line, "#EXT-X-VERSION:"):
			out.WriteString(line + "\n#EXT-X-START:TIME-OFFSET=0,PRECISE=YES\n")
		case strings.HasPrefix(line, "#"):
			out.WriteString(line + "\n")
		default:
			name := strings.TrimSuffix(strings.TrimSuffix(strings.TrimPrefix(line, "seg"), ".ts"), ".m4s")
			if n, err := strconv.Atoi(name); err == nil {
				out.WriteString(segURL(n) + "\n")
			}
		}
	}
	return []byte(out.String())
}

// MasterPlaylist points at the stream and its subtitle renditions. subs maps
// a position in Variant.Subtitles to its media playlist.
func (s *Session) MasterPlaylist(media string, subs func(i int) string) []byte {
	v := s.Spec.Variant
	if v == nil {
		v = &Variant{}
	}
	return s.LadderPlaylist([]LadderEntry{{Media: media, Variant: *v}}, subs)
}

// LadderEntry is one rung of a ladder: its media playlist and what it holds.
type LadderEntry struct {
	Media   string
	Variant Variant
}

// LadderPlaylist is a master playlist offering several rungs of the same stream, with
// this stream's subtitle renditions shared by all of them. The first rung is where
// players start (the HLS specification has them start with the first one listed), so the
// server, which knows what the connection was measured to carry, chooses it.
func (s *Session) LadderPlaylist(rungs []LadderEntry, subs func(i int) string) []byte {
	v := s.Spec.Variant
	if v == nil {
		v = &Variant{}
	}
	var b strings.Builder
	version := 4
	if s.Spec.FMP4 {
		version = 7
	}
	fmt.Fprintf(&b, "#EXTM3U\n#EXT-X-VERSION:%d\n#EXT-X-INDEPENDENT-SEGMENTS\n", version)
	yn := func(on bool) string {
		if on {
			return "YES"
		}
		return "NO"
	}
	seen := map[string]int{}
	for i, r := range v.Subtitles {
		name := strings.NewReplacer(`"`, "'", "\n", " ", "\r", " ").Replace(r.Name)
		// Names must differ within the group.
		if seen[name]++; seen[name] > 1 {
			name = fmt.Sprintf("%s (%d)", name, seen[name])
		}
		fmt.Fprintf(&b, `#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="%s",DEFAULT=%s,AUTOSELECT=%s,FORCED=%s`, name, yn(r.Default), yn(r.Default || r.Forced), yn(r.Forced))
		if r.Language != "" {
			fmt.Fprintf(&b, `,LANGUAGE="%s"`, r.Language)
		}
		fmt.Fprintf(&b, ",URI=\"%s\"\n", subs(i))
	}
	for _, e := range rungs {
		rv := e.Variant
		kbps := rv.BandwidthKbps
		if kbps <= 0 {
			kbps = 8000
		}
		fmt.Fprintf(&b, "#EXT-X-STREAM-INF:BANDWIDTH=%d,AVERAGE-BANDWIDTH=%d", kbps*1000, kbps*1000)
		if rv.Codecs != "" {
			fmt.Fprintf(&b, `,CODECS="%s"`, rv.Codecs)
		}
		if rv.Width > 0 && rv.Height > 0 {
			fmt.Fprintf(&b, ",RESOLUTION=%dx%d", rv.Width, rv.Height)
		}
		if rv.Range != "" {
			fmt.Fprintf(&b, ",VIDEO-RANGE=%s", rv.Range)
		}
		if len(v.Subtitles) > 0 {
			b.WriteString(`,SUBTITLES="subs"`)
		}
		fmt.Fprintf(&b, "\n%s\n", e.Media)
	}
	return []byte(b.String())
}

// SubtitlePlaylist is the media playlist of one subtitle rendition: the whole
// track as a single WebVTT file, which is allowed for video on demand.
func (s *Session) SubtitlePlaylist(vtt string) []byte {
	s.touch()
	d := s.Spec.Duration - s.Spec.StartSec
	if d < 1 {
		d = 1
	}
	return []byte(fmt.Sprintf("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:%d\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:%.3f,\n%s\n#EXT-X-ENDLIST\n",
		int(d+0.999), d, vtt))
}

// InitSegment is the fMP4 header of a growing stream, once FFmpeg has written it.
func (s *Session) InitSegment(ctx context.Context) (string, error) {
	return s.waitFile(ctx, filepath.Join(s.Dir, "init.mp4"))
}

// waitFile waits for a file of a running growing stream.
func (s *Session) waitFile(ctx context.Context, p string) (string, error) {
	s.touch()
	deadline := time.Now().Add(60 * time.Second)
	for time.Now().Before(deadline) {
		if fileReady(p) {
			return p, nil
		}
		s.mu.Lock()
		j := s.job
		s.mu.Unlock()
		if j == nil || j.finished() {
			if fileReady(p) {
				return p, nil
			}
			return "", errors.New("this stream has no such segment; open it again")
		}
		select {
		case <-ctx.Done():
			return "", ctx.Err()
		case <-time.After(pollEvery(deadline)):
		}
	}
	return "", errors.New("timed out waiting for segment")
}

// Segment returns the path of segment n, starting or restarting FFmpeg as
// needed and waiting until the file is complete.
func (s *Session) Segment(ctx context.Context, n int) (string, error) {
	s.touch()
	s.asking.Add(1)
	defer s.asking.Add(-1)
	if s.Spec.Growing {
		if n < 0 {
			return "", errors.New("segment out of range")
		}
		return s.waitFile(ctx, s.segPath(n))
	}
	if n < 0 || n >= s.SegmentCount() {
		return "", errors.New("segment out of range")
	}
	s.lastAsked.Store(int64(n))
	s.restSiblings() // the player is on this rung now, whether its segment is made or not
	p := s.segPath(n)
	if fileReady(p) {
		s.prune(n)
		s.wake(n)
		return p, nil
	}
	// A stream that holds its last frame (DVD menus and interactive clips) is
	// never entered part-way: such clips often carry a second of video and
	// then minutes of sound over that one picture (a credits card, a game
	// screen), so a seek past the last frame leaves nothing to show and the
	// segments come out empty. It is converted from the start, which is
	// quick for these short, simple clips, and later segments wait for it.
	from := n
	if s.Spec.HoldLastFrame {
		from = 0
	}
	j, err := s.startFor(ctx, n, from)
	if err != nil {
		return "", err
	}

	deadline := time.Now().Add(segmentWait)
	for time.Now().Before(deadline) {
		if fileReady(p) {
			return p, nil
		}
		select {
		case <-ctx.Done():
			return "", ctx.Err()
		case <-j.done:
			if fileReady(p) {
				return p, nil
			}
			if j.stopped.Load() {
				// Stopped on purpose, which says nothing about this segment: usually a seek
				// elsewhere took the stream over. Wait for whatever runs now if it will get
				// here, and give way to the newer request if not.
				if j, err = s.afterStop(ctx, n, from); err != nil {
					return "", err
				}
				continue
			}
			if j.hw.level < s.fallback.Load() {
				// It failed using the chip (see hwExit): the same again with less of it.
				if j, err = s.startFor(ctx, n, from); err != nil {
					return "", err
				}
				continue
			}
			msg := strings.TrimSpace(j.stderr.String())
			if len(msg) > 2000 {
				msg = msg[len(msg)-2000:]
			}
			return "", fmt.Errorf("transcode ended before segment %d: %s", n, msg)
		case <-time.After(pollEvery(deadline)):
		}
	}
	// What FFmpeg said goes to the log only: the error reaches viewers, and a cut-off path in it
	// would get past what hides paths from them.
	s.logger().Warn("a segment took too long", "cat", "transcode", "segment", n, "ffmpeg", j.stderrTail(500))
	return "", j.tooSlow(n)
}

// ErrStillMaking: the wait for a segment ran out while FFmpeg, still running, was making the ones
// before it: a machine slower than the stream (a small NAS converting a big film). Nothing failed,
// and the segment is coming, so the server answers 503 with Retry-After, which every player tries
// again, rather than 500, which the apps took for a failure and stopped on.
var ErrStillMaking = errors.New("the server is still converting this part; ask again")

// tooSlow says how far FFmpeg got before a wait for segment n ran out, which tells a machine too
// busy to keep up (some finished) from a conversion that never got going (none). A job that is
// still running and finished one lately is ErrStillMaking.
func (j *job) tooSlow(n int) error {
	got := "none of them yet"
	if last := int(j.lastSeg.Load()); last >= j.startSeg {
		got = fmt.Sprintf("%d to %d", j.startSeg, last)
	}
	err := fmt.Errorf("timed out waiting for segment %d: FFmpeg started at %d and had finished %s", n, j.startSeg, got)
	if !j.finished() && j.lastSeg.Load() >= int64(j.startSeg) && n > int(j.lastSeg.Load()) {
		return fmt.Errorf("%w (%v)", ErrStillMaking, err)
	}
	return err
}

// stderrTail is the end of what FFmpeg printed, at most max bytes.
func (j *job) stderrTail(max int) string {
	said := strings.TrimSpace(j.stderr.String())
	if len(said) > max {
		said = said[len(said)-max:]
	}
	return said
}

// wantsStart: the running job (if any) won't reach segment n soon.
func (s *Session) wantsStart(n int) bool {
	j := s.job
	if j == nil || j.finished() || n < j.startSeg {
		return true
	}
	return !s.Spec.HoldLastFrame && n > int(j.lastSeg.Load())+6
}

// ErrSuperseded: a newer request moved the stream elsewhere before this one's segment was made,
// as when a viewer skips several times in a row. Nothing is wrong with the stream; a player that
// still wants the segment asks again (the server answers 503, which players retry).
var ErrSuperseded = errors.New("the stream moved to another place; ask again")

// ensureJob returns a job that will produce segment n, starting FFmpeg at
// segment from if there is none.
func (s *Session) ensureJob(n, from int) (*job, error) {
	return s.startFor(context.Background(), n, from)
}

// exitWait is how long a restart waits for the FFmpeg it stopped to be gone. A killed FFmpeg
// goes within milliseconds on an idle machine; on a busy one it can take a while, and until
// then it may still hold the files its successor writes (Windows refuses to open or replace a
// file another process has open) or finish a segment the new run is also making.
var exitWait = 3 * time.Second

// A restart within burstGap of the last start is part of a burst of seeks, and waits
// burstSettle before starting, which lets a newer seek take its place (see startFor).
var (
	burstGap    = time.Second
	burstSettle = 250 * time.Millisecond
)

// startFor returns a job that will produce segment n for a request that gives up when ctx
// ends, starting FFmpeg at segment from if nothing running will get there soon.
//
// Seeks come in bursts (a viewer pressing skip five times, or dragging along the timeline),
// and each one would otherwise stop FFmpeg and start another. The newest request wins: one
// that finds a newer one asked for a start meanwhile gives way (ErrSuperseded) without
// starting anything, and one whose viewer has gone starts nothing either. A run that is
// stopped is waited for before the next one starts.
func (s *Session) startFor(ctx context.Context, n, from int) (*job, error) {
	s.mu.Lock()
	if s.ended {
		s.mu.Unlock()
		return nil, ErrEnded
	}
	if !s.wantsStart(n) {
		defer s.mu.Unlock()
		return s.job, nil
	}
	mine := s.starts.Add(1)
	old := s.stopLocked()
	burst := time.Since(s.lastStart) < burstGap
	s.mu.Unlock()
	old.waitGone(exitWait)
	if burst {
		// FFmpeg was started a moment ago: another seek is likely on its way, and starting
		// FFmpeg for a place the viewer is already leaving costs more than this short wait.
		select {
		case <-ctx.Done():
		case <-time.After(burstSettle):
		}
	}
	if err := ctx.Err(); err != nil { // the player moved on while the old run went
		return nil, err
	}
	// Without the session's lock: makeRoom looks at the other sessions.
	if err := s.m.makeRoom(s); err != nil {
		return nil, err
	}
	for {
		s.mu.Lock()
		if !s.wantsStart(n) { // another request for this stream got here first
			defer s.mu.Unlock()
			return s.job, nil
		}
		if s.starts.Load() != mine {
			s.mu.Unlock()
			return nil, ErrSuperseded
		}
		if s.ended { // let go of while this request waited for the old run to go
			s.mu.Unlock()
			return nil, ErrEnded
		}
		running := s.stopLocked()
		if running == nil || running.finished() {
			defer s.mu.Unlock()
			return s.startLocked(from)
		}
		// Something else (a resumed run) started meanwhile: let it go first, as above.
		s.mu.Unlock()
		running.waitGone(exitWait)
	}
}

// afterStop is what a request waiting for segment n does when the run it waited on was stopped
// on purpose: wait on the run that replaced it if that will make n, start one if nothing runs
// (a rest, or the limit on transcodes, stopped it), and give way to a newer request if that
// moved the stream elsewhere.
func (s *Session) afterStop(ctx context.Context, n, from int) (*job, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	s.mu.Lock()
	j := s.job
	moved := j != nil && !j.finished()
	if moved && !s.wantsStart(n) {
		s.mu.Unlock()
		return j, nil
	}
	s.mu.Unlock()
	if moved || s.lastAsked.Load() != int64(n) {
		return nil, ErrSuperseded
	}
	return s.startFor(ctx, n, from)
}

// waitGone waits up to d for a stopped run's FFmpeg to have exited. A nil job has nothing to wait for.
func (j *job) waitGone(d time.Duration) {
	if j == nil {
		return
	}
	select {
	case <-j.done:
	case <-time.After(d):
	}
}

// wake starts FFmpeg again when it rested (see maxAheadSegs, and pause) and
// the viewer is nearing the end of what is ready.
func (s *Session) wake(n int) {
	if s.Spec.HoldLastFrame {
		return
	}
	s.mu.Lock()
	idle := s.job == nil // a job that ended by itself reached the end, or failed
	s.mu.Unlock()
	if !idle {
		return
	}
	for i, end := n+1, min(n+s.wakeAhead(), s.SegmentCount()); i < end; i++ {
		if !fileReady(s.segPath(i)) {
			if _, err := s.ensureJob(i, i); err != nil {
				s.logFailedStart("could not resume a transcode", err)
			}
			return
		}
	}
}

// prune removes segments far behind the viewer, so a long film doesn't fill a
// small disk with what was watched an hour ago.
func (s *Session) prune(n int) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if time.Since(s.lastPrune) < pruneEvery {
		return
	}
	s.lastPrune = time.Now()
	for ; s.prunedTo < n-keepBehindSegs; s.prunedTo++ {
		_ = os.Remove(s.segPath(s.prunedTo))
	}
}

// Warm starts FFmpeg on the first segment in the background (if nothing has
// been produced yet) so a stream the viewer is about to see is ready sooner.
func (s *Session) Warm() {
	s.mu.Lock()
	busy := s.job != nil || fileReady(s.segPath(0))
	s.mu.Unlock()
	if busy {
		return
	}
	if _, err := s.ensureJob(0, 0); err != nil {
		s.logFailedStart("could not start a transcode ahead of the viewer", err)
	}
}

// WarmAt starts FFmpeg at the segment holding sec, if nothing there is made or being made,
// so that a stream a player is about to fetch is ready sooner: the player still has the
// master playlist, the media playlist and the segment to ask for, each a round trip, which
// on a slow connection is a second or more.
func (s *Session) WarmAt(sec float64) {
	n := int(sec / s.Spec.SegmentSec)
	if s.Spec.Growing || s.Spec.HoldLastFrame || n < 0 || n >= s.SegmentCount() {
		return
	}
	s.mu.Lock()
	// A stream already converting is someone's: starting it at another place would take
	// it away from them.
	busy := (s.job != nil && !s.job.finished()) || fileReady(s.segPath(n))
	s.mu.Unlock()
	if busy {
		return
	}
	s.lastAsked.Store(int64(n))
	if _, err := s.ensureJob(n, n); err != nil {
		s.logFailedStart("could not start a transcode ahead of the viewer", err)
	}
}

// logFailedStart is for starts nobody is waiting on, so nobody receives the
// error. A server at its limit will try again when the viewer gets there.
func (s *Session) logFailedStart(msg string, err error) {
	if errors.Is(err, ErrBusy) || errors.Is(err, ErrSuperseded) {
		s.logger().Debug(msg, "err", err)
		return
	}
	s.logger().Warn(msg, "err", err)
}

func fileReady(p string) bool {
	st, err := os.Stat(p)
	return err == nil && st.Size() > 0
}

func (j *job) finished() bool {
	select {
	case <-j.done:
		return true
	default:
		return false
	}
}

func (s *Session) startLocked(fromSeg int) (*job, error) {
	// The segments of an idle session may have been cleaned up.
	if err := os.MkdirAll(s.Dir, 0o755); err != nil {
		s.log.Warn("could not make the stream's folder", "dir", s.Dir, "err", err)
	}
	args, encoder, dir, hc := s.commandLine(fromSeg)
	cmd := ffmpeg.Command(context.Background(), s.tools.FFmpeg, args...)
	if s.Spec.FMP4 {
		cmd.Dir = dir
	}
	j := &job{startSeg: fromSeg, cmd: cmd, done: make(chan struct{}), hw: hc}
	j.pace.started = time.Now()
	j.lastSeg.Store(int64(fromSeg) - 1)
	cmd.Stderr = &j.stderr
	cmdline := ffmpeg.RedactArgs(args)
	if why := s.m.whyProcessor(s.Spec, hc); why != "" {
		// Why not the graphics chip, in words: what an owner with one needs to put right.
		s.log.Info("transcode started", "segment", fromSeg, "encoder", encoder, "height", s.Spec.MaxHeight, "level", hc.level, "whyNotGPU", why)
	} else {
		s.log.Info("transcode started", "segment", fromSeg, "encoder", encoder, "height", s.Spec.MaxHeight, "gpuPipeline", hc.onGPU, "gpuToneMap", hc.placebo, "level", hc.level)
	}
	s.log.Debug("ffmpeg command", "args", cmdline)
	started := time.Now()
	if err := cmd.Start(); err != nil {
		s.log.Error("ffmpeg could not start", "reason", logging.ExitReason(err), "err", err, "args", cmdline)
		return nil, err
	}
	s.job = j
	s.lastStart = started
	s.m.hwStarted(encoder)
	logID := s.logID
	logging.Go("ffmpeg wait", func() {
		j.err = cmd.Wait()
		s.m.hwEnded(encoder)
		s.hwExit(j)
		close(j.done)
		logging.ChildExit(s.logger(), "ffmpeg", j.err, j.stopped.Load(), &j.stderr, started, "segment", fromSeg, "args", cmdline)
	}, "cat", "transcode", "session", logID)
	logging.Go("ffmpeg watch", func() { s.watch(j) }, "cat", "transcode", "session", logID)
	return j, nil
}

// commandLine is FFmpeg's command for this stream from segment fromSeg on, what makes its
// picture ("copy" when nothing does), and the folder FFmpeg runs in.
func (s *Session) commandLine(fromSeg int) (args []string, encoder, dir string, hc hwChoice) {
	sp := s.Spec
	start := float64(fromSeg) * sp.SegmentSec
	// Damaged discs and rips often carry runs of broken audio frames; ffmpeg
	// would abort once 2/3 of the frames failed to decode and leave the
	// stream unfinished, so decode errors never end a transcode.
	args = []string{"-hide_banner", "-loglevel", "warning", "-nostdin", "-y", "-max_error_rate", "1"}
	hc = s.m.chooseHW(sp.Quality, s.preset(), s.fallback.Load(), hwSourceOf(sp))
	plan := hc.plan
	if hc.placebo {
		args = append(args, ffmpeg.VulkanDevice...)
	}
	outHeight := sp.Height
	if sp.MaxHeight > 0 && (outHeight == 0 || sp.MaxHeight < outHeight) {
		outHeight = sp.MaxHeight
	}
	decThreads, encThreads := ffmpeg.StreamThreads(outHeight)
	if ownThreads(sp.Quality) {
		encThreads = 0 // the expert options say, and FFmpeg would warn about two
	}
	if !sp.CopyVideo {
		args = append(args, plan.InputArgs...)
		switch {
		case hc.onGPU:
			args = append(args, hc.pipe.Input...)
		case plan.Name == "h264_nvenc" && hc.level == levelGPU:
			args = append(args, "-hwaccel", "auto")
		}
		if decThreads > 0 && !hc.onGPU { // the first input's decoder: the picture's
			args = append(args, "-threads", strconv.Itoa(decThreads))
		}
	}
	if sp.Growing {
		if sp.StartSec > 0 {
			args = append(args, "-ss", strconv.FormatFloat(sp.StartSec, 'f', 3, 64))
			// A copied picture starts at the keyframe before the place, while sound that is
			// converted would start at the place itself: the first seconds would be picture alone,
			// and a player that sets up its buffers from the first segment has no room for the
			// sound when it comes (hls.js: bufferAppendError, #501). Both start at the keyframe
			// (and the sound filter below keeps what comes before the place).
			if sp.CopyVideo && !sp.NoVideo {
				args = append(args, "-noaccurate_seek")
			}
		}
		// A copy runs as fast as the disk reads; a few times real time leaves
		// plenty ahead of the viewer without filling the disk for nothing.
		// The first seconds as fast as they come, so a stream with far-apart keyframes
		// doesn't keep the viewer waiting for its first whole segment.
		// A player faster than 2× would catch up with 4×: twice its rate.
		args = append(args, "-readrate", strconv.FormatFloat(max(4, math.Ceil(2*s.Rate())), 'f', 0, 64))
		if s.m.burstSupported() {
			args = append(args, "-readrate_initial_burst", "30")
		}
	}
	read := start
	if start > 0 && sp.AudioInput > 0 {
		for i, a := range sp.InputArgs {
			if a == "-i" {
				at := start
				if !slices.Contains(sp.InputArgs[:i], "-i") {
					at += holesPassed(sp.Holes, start)
				}
				args = append(args, "-ss", strconv.FormatFloat(at, 'f', 3, 64))
			}
			args = append(args, a)
		}
	} else {
		margin := sp.SeekMargin
		if sp.SubtitleIndex >= 0 || sp.CopyVideo { // burning in lines up with the input's own clock; a copy starts at a keyframe
			margin = 0
		}
		read = max(0, start-margin)
		if read > 0 {
			args = append(args, "-ss", strconv.FormatFloat(read+holesPassed(sp.Holes, read), 'f', 6, 64))
		}
		args = append(args, sp.InputArgs...)
		if cut := start - read; cut > 0 {
			if len(sp.Holes) > 0 {
				cut = max(0, cut-holeSlack)
			}
			args = append(args, "-ss", strconv.FormatFloat(cut, 'f', 3, 64))
		}
	}
	bitmapFile := sp.SubtitleIndex >= 0 && sp.SubtitleFile != "" && !sp.SubtitleText
	if bitmapFile {
		// Pictures in a file of their own: a second input, read from the same place.
		if read > 0 {
			args = append(args, "-ss", strconv.FormatFloat(read, 'f', 3, 64))
		}
		args = append(args, ffmpeg.FileInput(sp.SubtitleFile)...)
	}
	if !sp.NoVideo {
		args = append(args, "-map", fmt.Sprintf("0:v:%d", sp.VideoIndex))
	}
	if sp.AudioIndex >= 0 {
		args = append(args, "-map", fmt.Sprintf("%d:a:%d?", sp.AudioInput, sp.AudioIndex))
	}
	args = append(args, "-map_metadata", "-1", "-map_chapters", "-1")

	// Video
	if sp.NoVideo {
		args = append(args, "-vn")
	} else if sp.CopyVideo {
		args = append(args, "-c:v", "copy")
		if sp.VideoTag != "" {
			args = append(args, "-tag:v", sp.VideoTag)
		}
	} else {
		var vf []string
		// burn: something is drawn into the picture, which only the processor does.
		burn := sp.SubtitleIndex >= 0
		bitmapBurn := burn && !sp.SubtitleText
		onChip := hc.onGPU && hc.pipe.OnChip()
		toneMap := func(maxHeight int) string {
			if hc.placebo {
				tm, _ := ffmpeg.GPUToneMap(sp.ToneMap, maxHeight)
				return tm
			}
			return ffmpeg.ToneMapTo(sp.ToneMap, maxHeight)
		}
		if onChip {
			// Deinterlaced and brought to size on the chip, which is where the picture stays
			// unless the processor has work to do on it.
			if sp.VideoFilter != "" {
				vf = append(vf, hc.pipe.Deinterlace(sp.VideoFilter))
			}
			pf := "nv12"
			if sp.ToneMap != "" && tenBit(sp.PixFmt) {
				pf = "p010le"
			}
			scale, download := hc.pipe.Scale(sp.MaxHeight, pf)
			vf = append(vf, scale)
			if sp.ToneMap != "" || burn {
				vf = append(vf, download)
			}
			if sp.ToneMap != "" {
				vf = append(vf, toneMap(0))
			}
		} else {
			if keep, shift := holeExprs(sp.Holes, read); keep != "" {
				vf = append(vf, fmt.Sprintf("select='%s',setpts='%s'", keep, shift))
			}
			if sp.VideoFilter != "" {
				vf = append(vf, sp.VideoFilter)
			}
			vf = append(vf, "scale=trunc(iw*sar/2)*2:ih") // H.264 refuses an odd width, and widescreen NTSC comes to 853
			if sp.ToneMap != "" {
				vf = append(vf, toneMap(sp.MaxHeight)) // which also brings it down to size
			} else if sp.MaxHeight > 0 {
				vf = append(vf, fmt.Sprintf("scale=-2:'min(ih,%d)'", sp.MaxHeight))
			}
		}
		if sp.HoldLastFrame {
			vf = append(vf, fmt.Sprintf("tpad=stop_mode=clone:stop_duration=%.3f", sp.Duration))
		}
		if sp.SubtitleIndex >= 0 && sp.SubtitleText {
			if sp.SubtitleFile != "" {
				vf = append(vf, textSubtitleFileFilter(sp.SubtitleFile, start))
			} else {
				vf = append(vf, textSubtitleFilter(sp.Source, sp.SubtitleIndex, start))
			}
		}
		if onChip && sp.ToneMap == "" && !burn {
			vf = append(vf, "setsar=1") // still on the chip, in the encoder's own format
		} else {
			vf = append(vf, "setsar=1", "format="+plan.PixFmt)
			if plan.Upload != "" && !bitmapBurn {
				vf = append(vf, plan.Upload)
			}
		}
		if bitmapBurn {
			// Burn bitmap subtitles in via a filter graph. The overlay takes pictures in the
			// computer's memory, so VA-API's upload to the chip comes after it: before it, FFmpeg
			// refused the graph and the stream went on with the processor (#1037).
			pics := fmt.Sprintf("[0:s:%d]", sp.SubtitleIndex)
			if bitmapFile {
				pics = "[1:s:0]"
			}
			after := ""
			if plan.Upload != "" {
				after = ",format=" + plan.PixFmt + "," + plan.Upload
			}
			graph := fmt.Sprintf("[0:v:%d]%s[v0];%sscale=iw:ih[s0];[v0][s0]overlay=shortest=0:eof_action=pass%s[vout]", sp.VideoIndex, strings.Join(vf, ","), pics, after)
			args = append(args, "-filter_complex", graph, "-map", fmt.Sprintf("-0:v:%d", sp.VideoIndex), "-map", "[vout]")
		} else {
			args = append(args, "-vf", strings.Join(vf, ","))
		}
		enc := plan.Name
		args = append(args, "-c:v", enc)
		if enc == "libx264" && encThreads > 0 {
			args = append(args, "-threads", strconv.Itoa(encThreads)) // before the expert options, which may set their own
		}
		args = append(args, plan.Args...)
		if rate := firstNonEmpty(sp.VideoBitrate, sp.Quality.MaxRate); rate != "" && len(sp.Quality.VideoArgs) == 0 && sp.Quality.CapRate == "" {
			args = append(args, "-maxrate", rate, "-bufsize", rate)
		}
		if sp.LowLatency && enc == "libx264" {
			args = append(args, "-tune", "zerolatency")
		}
		args = append(args, "-force_key_frames", fmt.Sprintf("expr:gte(t,n_forced*%g)", sp.SegmentSec), "-g", strconv.Itoa(int(sp.SegmentSec*30)), "-sc_threshold", "0")
		args = append(args, chipFrameTimes(hc)...)
	}
	// Audio
	if sp.AudioIndex >= 0 && sp.CopyAudio {
		args = append(args, "-c:a", "copy")
	} else if sp.AudioIndex >= 0 {
		ch := sp.AudioChannels
		codec := "aac"
		if sp.AudioCodec == "mp3" {
			codec = "libmp3lame"
			ch = 2
		}
		args = append(args, "-c:a", codec)
		// A gap or overlap of 10 ms or more in the sound's timestamps is filled
		// with silence or cut there and then, as a player would place the sound.
		// FFmpeg's usual 100 ms would leave a join that loses one sound frame
		// (32 ms of AC-3, where a disc's cell starts part way into one) to be
		// stretched back at one sample a second: out of step with the picture for
		// minutes, and more so with every such join.
		af := "aresample=async=1:min_hard_comp=0.01:first_pts=0"
		if sp.Growing && sp.StartSec > 0 && sp.CopyVideo && !sp.NoVideo {
			// Read from the keyframe before the place (-noaccurate_seek, above), the sound comes
			// with the copied picture from there: first_pts=0 would cut it back to the place,
			// and the first segment would again be picture alone (#501).
			af = "aresample=async=1:min_hard_comp=0.01"
		}
		if sp.AudioFilter != "" {
			af = sp.AudioFilter + "," + af
		}
		if keep, shift := holeExprs(sp.Holes, read); keep != "" && sp.AudioInput == 0 {
			// Not aselect: in FFmpeg 8.0 it lets every frame through, so what was read
			// past an item's end would play over the start of the next one. Marking
			// the frames to keep and selecting those works in every version.
			af = fmt.Sprintf("ametadata=mode=add:key=wms.keep:value=1:enable='%s',ametadata=mode=select:key=wms.keep,asetpts='%s',%s", keep, shift, af)
		}
		if sp.HoldLastFrame {
			af += ",apad"
		}
		switch {
		// A stream held to a rate (a viewer's choice, the limit away from home) has stereo
		// sound: the rate's budget for sound is a stereo rate (ffmpeg.Quality.WithCap), and
		// 5.1 at 384k would take most of a small one.
		case ch == 2 || ch == 0 || sp.Quality.CapRate != "":
			args = append(args, "-ac", "2", "-b:a", firstNonEmpty(sp.Quality.AudioRate, "192k"), "-af", af)
		default:
			args = append(args, "-ac", strconv.Itoa(ch), "-b:a", "384k", "-af", af)
		}
	} else {
		args = append(args, "-an")
	}
	if (sp.HoldLastFrame || sp.AudioInput > 0) && sp.Duration > start {
		args = append(args, "-t", strconv.FormatFloat(sp.Duration-start, 'f', 3, 64))
	}
	args = append(args, sp.Quality.OutputArgs...)
	args = append(args,
		"-sn",
		"-output_ts_offset", strconv.FormatFloat(start, 'f', 3, 64),
		"-f", "hls",
		"-hls_time", strconv.FormatFloat(sp.SegmentSec, 'f', 3, 64),
	)
	dir = s.Dir
	if sp.FMP4 {
		// FFmpeg writes the init segment relative to where it runs, whatever
		// the other paths say, so it runs in the stream's folder.
		if abs, err := filepath.Abs(dir); err == nil {
			dir = abs
		}
		args = append(args, "-hls_segment_type", "fmp4", "-hls_fmp4_init_filename", "init.mp4")
	} else {
		args = append(args, "-hls_segment_type", "mpegts")
		if !sp.CopyVideo {
			// The encoder's first frames have decode times below zero when it
			// starts at zero, and by default the muxers move the whole run later
			// to avoid them (by two frames, or so). A restart further on has
			// nothing to avoid, so the first restart would jump back by that much
			// and the player would lose those frames. Both muxers need telling.
			args = append(args, "-avoid_negative_ts", "disabled", "-hls_segment_options", "avoid_negative_ts=disabled")
		}
	}
	if sp.Growing {
		args = append(args, "-hls_playlist_type", "event")
	}
	args = append(args,
		"-hls_list_size", "0",
		"-hls_flags", "temp_file+independent_segments",
		"-start_number", strconv.Itoa(fromSeg),
		"-hls_segment_filename", filepath.Join(dir, "seg%05d"+s.SegmentExt()),
		filepath.Join(dir, fmt.Sprintf("ffmpeg-%d.m3u8", fromSeg)),
	)
	encoder = plan.Name
	if sp.CopyVideo {
		encoder = "copy"
	}
	return args, encoder, dir, hc
}

// hwExit: a job that used the chip, or its encoder, ended in failure. The stream's next jobs
// use less of it (see stepDown), and when the job failed before it made anything, for a reason
// other than the chip being full, other streams of the same kind don't try that either (the
// driver, the chip or this FFmpeg can't do it after all: an older card without that codec, a
// driver too old, a container without the device's libraries).
func (s *Session) hwExit(j *job) {
	if j.err == nil || j.stopped.Load() {
		return
	}
	said := j.stderrTail(4000)
	next, forget := stepDown(j.hw, !fileReady(s.segPath(j.startSeg)), said)
	if next <= j.hw.level || !s.fallback.CompareAndSwap(j.hw.level, next) {
		return
	}
	if forget {
		s.m.hwMu.Lock()
		if s.m.gpuFailed == nil {
			s.m.gpuFailed = map[string]bool{}
		}
		s.m.gpuFailed[j.hw.key] = true
		s.m.hwMu.Unlock()
	}
	s.logger().Warn("FFmpeg failed using the graphics chip: the stream goes on with less of it", "cat", "transcode",
		"encoder", j.hw.plan.Name, "gpuPipeline", j.hw.onGPU, "gpuToneMap", j.hw.placebo, "level", next, "forAll", forget, "ffmpeg", tail(said, 500))
}

// tenBit: a pixel format with more than eight bits a sample.
func tenBit(pixFmt string) bool {
	return strings.Contains(pixFmt, "10") || strings.Contains(pixFmt, "12")
}

// ownThreads: the expert options set libx264's threads themselves.
func ownThreads(q ffmpeg.Quality) bool {
	return slices.Contains(q.VideoArgs, "-threads") || slices.Contains(q.OutputArgs, "-threads")
}

// Hole is a stretch of an input's clock that the stream leaves out: whatever the
// input holds there is decoded and thrown away. This is the only way to end a
// stretch of video on any frame: a frame shown after the end may be needed to
// decode one shown before it, so no cut in the bytes or packets can do it.
type Hole struct {
	At     float64 // where it lies on the stream's own timeline, in seconds
	Length float64 // how much of the input's clock it takes up
}

// holeSlack is how early a run that started before its first frame stops throwing
// frames away (seconds). Holes are as long as the times a disc's tables give, which
// are rounded, so the frames behind them can lie this little ahead of their time.
// Less than any frame, or it would let in the one before.
const holeSlack = 0.008

// holesPassed is how far ahead of the stream's time the input's clock is at a
// point where FFmpeg starts to read. At the very start it reads from the start, so
// a hole there is still ahead.
func holesPassed(holes []Hole, read float64) float64 {
	var d float64
	for _, h := range holes {
		if read > 0 && h.At <= read {
			d += h.Length
		}
	}
	return d
}

// holeExprs takes the holes still ahead out of a run of FFmpeg that started reading
// at read, with its clock counting from there: which frames to keep, and their
// times once the holes are closed. Both are "" when there is nothing to do.
func holeExprs(holes []Hole, read float64) (keep, shift string) {
	var inside, after []string
	var passed float64
	for _, h := range holes {
		if read > 0 && h.At <= read {
			continue
		}
		from := h.At - read + passed
		passed += h.Length
		inside = append(inside, fmt.Sprintf("between(t,%.6f,%.6f)", from, from+h.Length))
		after = append(after, fmt.Sprintf("gte(T,%.6f)*%.6f", from+h.Length, h.Length))
	}
	if len(inside) == 0 {
		return "", ""
	}
	return "not(" + strings.Join(inside, "+") + ")", "PTS-(" + strings.Join(after, "+") + ")/TB"
}

// textSubtitleFilter draws text subtitles from the file itself. The filter
// counts from the start of the file while the picture, after a seek, counts from
// where it started, so the clock is put right around it.
// textSubtitleFileFilter draws a subtitle file beside the video.
func textSubtitleFileFilter(path string, start float64) string {
	f := fmt.Sprintf("subtitles='%s'", escapeFilterPath(path))
	if start > 0 {
		f = fmt.Sprintf("setpts=PTS+%.3f/TB,%s,setpts=PTS-STARTPTS", start, f)
	}
	return f
}

func textSubtitleFilter(path string, stream int, start float64) string {
	f := fmt.Sprintf("subtitles=filename='%s':si=%d", escapeFilterPath(path), stream)
	if start > 0 {
		f = fmt.Sprintf("setpts=PTS+%.3f/TB,%s,setpts=PTS-STARTPTS", start, f)
	}
	return f
}

// escapeFilterPath writes a path for a quoted value in a filter graph, which is
// read twice: by the graph, where only a quote means anything inside quotes, then
// by the option. The option's name is written out, or a name holding "=" would be
// read as an option of its own.
func escapeFilterPath(p string) string {
	return strings.NewReplacer(`\`, `\\`, `:`, `\:`, `'`, `'\\\''`).Replace(filepath.ToSlash(p))
}

// watch tracks the newest finished segment so Segment() can decide whether a
// request is "coming soon" or needs a restart.
func (s *Session) watch(j *job) {
	for {
		select {
		case <-j.done:
			return
		case <-time.After(250 * time.Millisecond):
		}
		for n := int(j.lastSeg.Load()) + 1; n < s.SegmentCount(); n++ {
			if fileReady(s.segPath(n)) {
				j.lastSeg.Store(int64(n))
			} else {
				break
			}
		}
		s.checkPace(j, time.Now())
		// Far enough ahead of the viewer: rest (wake starts it again).
		if !s.Spec.HoldLastFrame && j.lastSeg.Load()-s.lastAsked.Load() > int64(s.restAhead()) {
			s.mu.Lock()
			if s.job == j {
				s.log.Debug("resting: far ahead of the viewer", "at", j.lastSeg.Load())
				s.stopLocked()
			}
			s.mu.Unlock()
			return
		}
	}
}

func firstNonEmpty(v ...string) string {
	for _, s := range v {
		if s != "" {
			return s
		}
	}
	return ""
}

func tail(s string, n int) string {
	s = strings.TrimSpace(s)
	if len(s) > n {
		return s[len(s)-n:]
	}
	return s
}

// stopLocked ends the running FFmpeg, if any, and returns its job so the caller can wait for
// it to be gone (it doesn't wait itself: the caller holds the session's lock).
func (s *Session) stopLocked() *job {
	if s.job == nil {
		return nil
	}
	j := s.job
	s.job = nil
	if !j.finished() && j.cmd.Process != nil {
		j.stopped.Store(true)
		_ = j.cmd.Process.Kill()
	}
	return j
}

func (s *Session) stop() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.stopLocked()
}

// ErrEnded: the stream was ended (its viewer left, or the server is going) while this request waited.
var ErrEnded = errors.New("this stream has ended")

// end marks the session as let go of by the manager: nothing starts FFmpeg in it again.
func (s *Session) end() {
	s.mu.Lock()
	s.ended = true
	s.mu.Unlock()
}

// stopAndClean ends FFmpeg and removes the segments. It waits for the process
// to go: an open file can't be deleted on Windows, and a process that is
// still writing would put files back in the folder.
func (s *Session) stopAndClean() {
	s.mu.Lock()
	j := s.job
	s.stopLocked()
	s.prunedTo = 0
	s.mu.Unlock()
	if j != nil {
		select {
		case <-j.done:
		case <-time.After(3 * time.Second):
		}
	}
	_ = os.RemoveAll(s.Dir)
}

// pause stops FFmpeg but keeps produced segments so playback can resume.
func (s *Session) pause() { s.stop() }

// Active reports whether FFmpeg is currently running for this session.
func (s *Session) Active() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.job != nil && !s.job.finished()
}

// keySecret is chosen afresh at every start: stream IDs built from it can't
// be guessed from a file's path, so only someone who was handed a stream
// (after the access checks) can fetch it.
var keySecret = func() []byte {
	b := make([]byte, 32)
	_, _ = rand.Read(b)
	return b
}()

// Key names a source file in stream IDs: the same file gives the same key
// (so viewers share one transcode) while the server runs.
func Key(path string) string {
	m := hmac.New(sha256.New, keySecret)
	m.Write([]byte(path))
	return hex.EncodeToString(m.Sum(nil)[:12])
}

// segmentWait is how long a request waits for a segment being made. Players give up on one after a
// minute (hls.js), so the server answers first: 503 when FFmpeg is still at it (ErrStillMaking), and the
// player asks again rather than counting a failure.
var segmentWait = 50 * time.Second

// pollEvery is how often a request waiting for a segment looks for it, given when its wait of a
// minute ends. A segment that starts a stream or follows a seek is usually there within a second
// or two, and each look is one stat of a file, so those are looked for every 20 ms rather than
// adding up to a tenth of a second to the wait; a long wait looks less often.
func pollEvery(deadline time.Time) time.Duration {
	if time.Until(deadline) > segmentWait-3*time.Second {
		return 20 * time.Millisecond
	}
	return 100 * time.Millisecond
}
