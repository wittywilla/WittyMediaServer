// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"context"
	"crypto/sha1"
	"encoding/hex"
	"errors"
	"fmt"
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"io/fs"
	"log/slog"
	"math"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/logging"
	"github.com/wittywilla/wittymediaserver/internal/mediaextras"
	"github.com/wittywilla/wittymediaserver/internal/mediatypes"
	"github.com/wittywilla/wittymediaserver/internal/pace"
	"github.com/wittywilla/wittymediaserver/internal/tasks"
)

// Scanner walks library paths and keeps items up to date.
type Scanner struct {
	Store    *Store
	Tools    *ffmpeg.Tools
	CacheDir string
	// ImagesDir holds downloaded and generated artwork; "cache:<name>"
	// references are relative to it, so it can be moved.
	ImagesDir string
	TMDBKey   func() string
	// TVDBKey returns TheTVDB API key and optional subscriber PIN.
	TVDBKey func() (key, pin string)
	// TVMazeOn reports whether TVmaze may be used when there is no TheTVDB key.
	TVMazeOn func() bool
	// WikidataOn: Wikidata may fill in movies when there is no TMDB key.
	WikidataOn func() bool
	// MusicBrainzOn: audio CDs may be looked up by their table of contents.
	MusicBrainzOn func() bool
	// MusicBrainzBase and CoverArtBase replace the services' addresses in tests.
	MusicBrainzBase, CoverArtBase string
	// AnimeTitles: english | romaji | native titles for anime libraries.
	AnimeTitles func() string
	// Agents returns the custom metadata agents, in the order they run.
	Agents func() []Agent
	// Modules are the modules that scan kinds of library (scan hooks, module API 5): games are
	// WittyPlay's. May be nil: then every library is scanned by the server's own walks.
	Modules ScanModules
	// TMDBBase replaces TMDB's address in tests.
	TMDBBase string
	// OnScanned runs after a scan of a library that holds films or shows.
	OnScanned func()
	// AfterScan is told when any library's scan has finished without trouble. It's called
	// with the scan's turn at the disk given up, and must not hold things up.
	AfterScan func(libraryID int64)
	// SaveMeta reports whether to write NFO/artwork beside the media.
	SaveMeta func() bool
	// NoPoster says what a video with no poster of its own gets: NoPosterFrame (also when
	// nil), NoPosterTitle or NoPosterNone.
	NoPoster func() string
	Log      *slog.Logger
	// Tasks is where scans show up in the activity panel. May be nil.
	Tasks *tasks.Registry

	// slot lets one library scan at a time: a small machine has one disk and a
	// few cores to spare, and the periodic rescan starts every library at once.
	slot chan struct{}

	mu      sync.Mutex
	running map[int64]context.CancelFunc
	live    map[int64]*liveScan // guarded by mu
	// Progress for the UI.
	Progress map[int64]*ScanProgress
	lastTrim time.Time // when the caches were last kept to their limits; guarded by mu
	// stopping: the server is stopping, so a scan that fails now carries on at the next start.
	stopping atomic.Bool
}

type ScanProgress struct {
	LibraryID int64  `json:"libraryId"`
	Phase     string `json:"phase"`
	Current   string `json:"current"`
	Found     int    `json:"found"`
	Done      int    `json:"done"`
	StartedAt int64  `json:"startedAt"`
	// Mode is how much the scan reads again: changes, or full.
	Mode ScanMode `json:"mode"`
	// Resumed: a restart cut this scan short and it's carrying on.
	Resumed bool `json:"resumed,omitempty"`
	// Total is how much the phase has to get through, when it isn't the files found (grouping and
	// describing count their own), and Done is of it.
	Total int `json:"total,omitempty"`
	// Detail is the module's word on what it's working on now: a short name, such as the console
	// a games library's scan is sorting. "" when it says nothing.
	Detail string `json:"detail,omitempty"`
}

func NewScanner(store *Store, tools *ffmpeg.Tools, cacheDir string, tmdbKey func() string, log *slog.Logger) *Scanner {
	sc := &Scanner{Store: store, Tools: tools, CacheDir: cacheDir, ImagesDir: filepath.Join(cacheDir, "images"), TMDBKey: tmdbKey, Log: log.With("cat", "library"), slot: make(chan struct{}, 1), running: map[int64]context.CancelFunc{}, live: map[int64]*liveScan{}, Progress: map[int64]*ScanProgress{}}
	return sc
}

// Start scans a library for changes in the background (no-op if already scanning).
func (s *Scanner) Start(libraryID int64) bool { return s.StartBy(libraryID, ScanChanges, tasks.By{}) }

// StartBy starts a scan of a library, reading again only what changed or, with ScanFull,
// everything, saying who asked. It has no time limit: it runs until it's done, a person stops
// it, or nothing moves for StuckAfter. A scan that was stopped, or that a restart cut short,
// picks up where it left off: files it has already seen, unchanged, take almost no time, and a
// Full rescan doesn't read again what it has read already.
func (s *Scanner) StartBy(libraryID int64, mode ScanMode, by tasks.By) bool {
	if mode != ScanFull {
		mode = ScanChanges
	}
	s.mu.Lock()
	if _, ok := s.running[libraryID]; ok {
		s.mu.Unlock()
		return false
	}
	ctx, cancel := context.WithCancelCause(context.Background())
	stop := func() { cancel(nil) }
	live := &liveScan{last: time.Now(), cancel: cancel, mode: mode, stuckAfter: StuckAfter, stuckCheck: stuckCheck}
	s.running[libraryID] = stop
	s.live[libraryID] = live
	s.Progress[libraryID] = &ScanProgress{LibraryID: libraryID, Phase: "starting", StartedAt: time.Now().Unix(), Mode: mode}
	s.mu.Unlock()
	name, rig := "", false
	if lib, err := s.Store.Library(ctx, libraryID); err == nil {
		name, rig = lib.Name, lib.IsRig()
	}
	run, err := s.Store.beginRun(ctx, libraryID, mode)
	if err != nil {
		s.Log.WarnContext(ctx, "could not write down a scan, so a restart would start it again", "library", libraryID, "err", err)
		run = &scanRun{mode: mode, since: time.Now().Unix()}
	}
	live.mode, live.resumed = run.mode, run.resumed
	s.progress(libraryID, func(p *ScanProgress) { p.Mode, p.Resumed = run.mode, run.resumed })
	title := "Scanning " + name
	if run.mode == ScanFull {
		title = i18n.F("Full rescan of {name}", "name", name)
	}
	phase := i18n.T("Waiting for its turn")
	if run.resumed {
		phase = i18n.T("Waiting to carry on where it left off")
	}
	t := s.Tasks.Queue(tasks.Spec{Type: tasks.TypeScan, Title: title, Phase: phase, LibraryID: libraryID, LibraryName: name, Unit: "files",
		By: by, Cancel: stop, Pausable: true, RetryKey: strconv.FormatInt(libraryID, 10) + "/" + string(run.mode), Quiet: rig})
	id := logging.NewID("scan")
	ctx = logging.WithSession(ctx, id) // every record of this scan carries it
	ctx = pace.Background(ctx)         // and it gives way to people on a small machine
	ctx = context.WithValue(ctx, runKey{}, run)
	ctx = context.WithValue(ctx, liveKey{}, live)
	logging.Go("library scan", func() {
		defer func() {
			s.mu.Lock()
			delete(s.running, libraryID)
			delete(s.live, libraryID)
			delete(s.Progress, libraryID)
			s.mu.Unlock()
		}()
		watching, stopWatching := context.WithCancel(ctx)
		go live.watch(watching)
		err := scanGuarded(func() error { return s.scan(context.WithValue(ctx, taskKey{}, t), libraryID) }, "cat", "library", "session", id)
		stopWatching()
		if cause := context.Cause(ctx); err != nil && errors.Is(cause, ErrScanStuck) {
			err = cause
		}
		// What a restart cut short carries on at the next start; anything else is over.
		if s.stopping.Load() && err != nil {
			t.Fail("The server stopped during this scan. It carries on where it left off when the server starts again.", "", err)
			s.Log.InfoContext(ctx, "scan cut short by the server stopping; it carries on at the next start", "library", libraryID, "err", err)
			return
		}
		s.Store.endRun(context.Background(), libraryID)
		if errors.Is(err, ErrScanStuck) {
			t.Fail(err.Error(), stuckFix, nil)
		} else {
			t.Finish(err)
		}
		if err != nil {
			if errors.Is(err, context.Canceled) {
				s.Log.InfoContext(ctx, "scan cancelled", "library", libraryID)
				return
			}
			s.Log.ErrorContext(ctx, "scan failed", "library", libraryID, "err", err)
			return
		}
		if s.AfterScan != nil {
			s.AfterScan(libraryID)
		}
	}, "cat", "library", "session", id)
	return true
}

// HoldScans keeps any library from being scanned until release is called, once it has
// waited for one that's going to reach a stopping point. For work that needs the files
// and the database to hold still, such as a backup. Scans asked for meanwhile wait their
// turn, shown as queued.
func (s *Scanner) HoldScans(ctx context.Context) (release func(), err error) {
	select {
	case s.slot <- struct{}{}:
		var once sync.Once
		return func() { once.Do(func() { <-s.slot }) }, nil
	case <-ctx.Done():
		return nil, ctx.Err()
	}
}

// findUnlessCancelled walks a folder, and doesn't keep whoever cancelled waiting. A slow
// network share can take minutes to walk, and one that hangs may never answer, so the walk
// has a goroutine of its own and stops at the next file it reaches once cancelled.
//
// Asked to pause, it stops at the next file too, and the scan's own pause, which gives up its
// turn at the disk, runs here in the scan's goroutine while the walk waits for it.
func findUnlessCancelled(ctx context.Context, find func(string, walkStep) ([]candidate, error), root string, pauseWanted func() bool, pause func() error) ([]candidate, error) {
	type found struct {
		list []candidate
		err  error
	}
	ch := make(chan found, 1)
	held, goOn := make(chan struct{}), make(chan error, 1)
	step := func() error {
		if err := ctx.Err(); err != nil || !pauseWanted() {
			return err
		}
		select {
		case held <- struct{}{}:
		case <-ctx.Done():
			return ctx.Err()
		}
		select {
		case err := <-goOn:
			return err
		case <-ctx.Done():
			return ctx.Err()
		}
	}
	logging.Go("library walk", func() {
		list, err := walkGuarded(find, root, step)
		ch <- found{list, err}
	}, "cat", "library")
	for {
		select {
		case f := <-ch:
			return f.list, f.err
		case <-held:
			err := pause()
			goOn <- err
			if err != nil {
				return nil, err
			}
		case <-ctx.Done():
			return nil, ctx.Err()
		}
	}
}

// errWalkStopped: a walk ended on a fault of the server's own, so what it found can't be
// trusted to be everything there is. The scan keeps that folder's items, as for a drive
// that's away.
var errWalkStopped = errors.New("the server hit a fault while reading this folder; it's in the log")

// walkGuarded runs a walk, turning a panic into errWalkStopped: a waiter that's never
// answered would hold the scan, and every scan and backup behind it, for ever.
func walkGuarded(find func(string, walkStep) ([]candidate, error), root string, step walkStep) (list []candidate, err error) {
	defer func() {
		if p := recover(); p != nil {
			logging.ReportPanic("library walk", p, "cat", "library")
			list, err = nil, errWalkStopped
		}
	}()
	return find(root, step)
}

// scanGuarded runs a whole scan, turning a panic into an error, so its activity entry
// ends as failed instead of showing it running until the server restarts.
func scanGuarded(scan func() error, attrs ...any) (err error) {
	defer func() {
		if p := recover(); p != nil {
			logging.ReportPanic("library scan", p, attrs...)
			err = fmt.Errorf("the scan stopped on a fault in the server (%v)", p)
		}
	}()
	return scan()
}

// scanResult says what came of a scan, for the activity history.
func scanResult(files, problems int, took time.Duration) string {
	plural := func(n int, one, many string) string {
		if n == 1 {
			return "1 " + one
		}
		return strconv.Itoa(n) + " " + many
	}
	s := i18n.F("Looked at {files} in {round}", "files", plural(files, "file", "files"), "round", took.Round(time.Second))
	if problems == 0 {
		return s + ", with no problems."
	}
	return s + ", with " + plural(problems, "problem", "problems") + "."
}

type taskKey struct{}

// scanTask is the activity entry of the scan this context belongs to. May be nil, and
// a nil one does nothing.
func scanTask(ctx context.Context) *tasks.Handle {
	t, _ := ctx.Value(taskKey{}).(*tasks.Handle)
	return t
}

// scanTally counts what a file or a lookup failed at without stopping the scan,
// for the summary at its end. With the network down, a scan of thousands would
// otherwise say the same thing thousands of times.
type scanTally struct {
	mu   sync.Mutex
	what map[string]*tallied
}

type tallied struct {
	n   int
	err error // the last one
}

type tallyKey struct{}

// minorFailure records one such failure: at Debug during a scan, where the
// summary counts it, and as a warning when it happens outside one.
func (s *Scanner) minorFailure(ctx context.Context, msg string, err error, args ...any) {
	args = append(args, "err", err)
	if ctx.Err() != nil || errors.Is(err, context.Canceled) {
		s.Log.DebugContext(ctx, msg, args...)
		return
	}
	t, _ := ctx.Value(tallyKey{}).(*scanTally)
	if t == nil {
		s.Log.WarnContext(ctx, msg, args...)
		return
	}
	s.Log.DebugContext(ctx, msg, args...)
	t.mu.Lock()
	defer t.mu.Unlock()
	e := t.what[msg]
	if e == nil {
		e = &tallied{}
		t.what[msg] = e
	}
	e.n++
	e.err = err
}

// report leaves a warning for each kind of failure, and says how many in all. The
// activity panel gets it in a person's words.
func (t *scanTally) report(ctx context.Context, log *slog.Logger) int {
	t.mu.Lock()
	defer t.mu.Unlock()
	total := 0
	task := scanTask(ctx)
	for msg, e := range t.what {
		total += e.n
		log.WarnContext(ctx, "scan had failures", "what", msg, "count", e.n, "err", e.err)
		words, fix := tasks.Explain(e.err)
		task.ProblemN("", strings.TrimSpace(sentenceCase(msg)+": "+words+" "+fix), e.n)
	}
	return total
}

// sentenceCase gives a log message a capital letter, for showing it to someone.
func sentenceCase(s string) string {
	if s == "" {
		return s
	}
	return strings.ToUpper(s[:1]) + s[1:]
}

// Cancel stops a running scan.
func (s *Scanner) Cancel(libraryID int64) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if c, ok := s.running[libraryID]; ok {
		c()
	}
}

// progress updates what the UI shows of a scan, which also says the scan is moving.
func (s *Scanner) progress(id int64, f func(p *ScanProgress)) {
	s.mu.Lock()
	defer s.mu.Unlock()
	p := s.Progress[id]
	if p == nil {
		return
	}
	f(p)
	what := "it was " + p.Phase
	if p.Current != "" {
		what = "it was on " + p.Current
	}
	s.live[id].doing(what)
}

// Running says a scan of this library is queued or under way.
func (s *Scanner) Running(id int64) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	_, ok := s.running[id]
	return ok
}

// ScanningFor says whether a library whose scan this module answers is being scanned now. What
// the module's pages show (the consoles a games scan has sorted so far) changes meanwhile, so
// they're drawn again until it ends.
func (s *Scanner) ScanningFor(ctx context.Context, module string) bool {
	s.mu.Lock()
	ids := make([]int64, 0, len(s.running))
	for id := range s.running {
		ids = append(ids, id)
	}
	s.mu.Unlock()
	for _, id := range ids {
		lib, err := s.Store.Library(ctx, id)
		if err != nil {
			continue
		}
		if m, ok := s.scanModule(lib.Type); ok && m.On && m.ID == module {
			return true
		}
	}
	return false
}

// Snapshot returns a copy of the progress for a library, or nil when idle.
func (s *Scanner) Snapshot(id int64) *ScanProgress {
	s.mu.Lock()
	defer s.mu.Unlock()
	if p := s.Progress[id]; p != nil {
		cp := *p
		return &cp
	}
	return nil
}

type candidate struct {
	path  string
	kind  string
	size  int64
	mtime int64
	// motion: the clip of a live photo (photos libraries).
	motion string
	// format is the registry's id, when the content said it and the name didn't.
	format string
	// known is what the library already says about this path, if anything.
	known *knownFile
	// reread: a Full rescan began then (Unix seconds), so this file is read again unless it
	// has been since. 0: only a change has it read again.
	reread int64
}

// discover lists playable things under a root: video files, disc images and
// VIDEO_TS folders (a folder containing VIDEO_TS becomes one item).
func discover(root string, step walkStep) ([]candidate, error) {
	return discoverVideos(root, true, step)
}

// discoverClips is for commercials: short, small files are the whole point.
func discoverClips(root string, step walkStep) ([]candidate, error) {
	return discoverVideos(root, false, step)
}

// walkStep is called at each thing a folder walk comes to, and an error from it stops the
// walk. A scan uses it to pause at the next file, not once the whole folder has been walked.
// nil does nothing.
type walkStep func() error

func (w walkStep) next() error {
	if w == nil {
		return nil
	}
	return w()
}

// unreadable remembers what a walk couldn't open, and where. The walk carries on past it,
// and the scan, which is handed it as an error along with what was found, logs it and keeps
// what those places held: not being able to look isn't finding nothing.
type unreadable struct {
	n     int
	first error
	paths []string
}

// maxUnreadable is how many places a walk remembers by name. Past it the whole folder is taken
// to be in trouble (unreadError.all).
const maxUnreadable = 2000

func (u *unreadable) note(p string, err error) {
	if u.n++; u.first == nil {
		u.first = err
	}
	// Gone since its folder was listed: what it held has gone with it.
	if !errors.Is(err, fs.ErrNotExist) && len(u.paths) <= maxUnreadable {
		u.paths = append(u.paths, p)
	}
}

func (u *unreadable) with(err error) error {
	if err != nil || u.n == 0 {
		return err
	}
	return &unreadError{n: u.n, first: u.first, paths: u.paths}
}

// unreadError is a walk that got to its end without being able to look everywhere.
type unreadError struct {
	n     int
	first error
	paths []string // where it couldn't look
}

func (e *unreadError) Error() string {
	return fmt.Sprintf("%d folders or files could not be read, the first: %v", e.n, e.first)
}
func (e *unreadError) Unwrap() error { return e.first }

// all: too many places to name, so nothing under the folder walked can be called gone.
func (e *unreadError) all() bool { return len(e.paths) > maxUnreadable }

// entryMTime is when an entry last changed, or 0 if it's gone since its folder was listed.
func entryMTime(d os.DirEntry) int64 {
	if st, err := d.Info(); err == nil {
		return st.ModTime().Unix()
	}
	return 0
}

func discoverVideos(root string, skipSamples bool, step walkStep) ([]candidate, error) {
	var out []candidate
	var bad unreadable
	var unnamed sniffBudget
	err := filepath.WalkDir(root, func(p string, d os.DirEntry, err error) error {
		if err := step.next(); err != nil {
			return err
		}
		if err != nil {
			bad.note(p, err)
			return nil
		}
		name := d.Name()
		if d.IsDir() {
			if strings.HasPrefix(name, ".") || strings.EqualFold(name, "@eaDir") || strings.EqualFold(name, "extras") {
				return filepath.SkipDir
			}
			return nil
		}
		// "._" files are macOS's record of another file's extra attributes, left beside it
		// on drives it doesn't format itself: "._Film.iso" is a few kilobytes, never a film.
		if strings.HasPrefix(name, "._") {
			return nil
		}
		st, err := d.Info()
		if err != nil || !mediaEntry(root, p, d) || IsConvertedCopy(name) {
			return nil
		}
		switch {
		case mediatypes.IsVideo(name) && nameHolds(p, name, mediatypes.Video):
			if skipSamples && (strings.HasPrefix(strings.ToLower(name), "sample") || st.Size() < 5<<20) {
				return nil
			}
			out = append(out, candidate{path: p, kind: "video", size: st.Size(), mtime: st.ModTime().Unix()})
		default:
			if skipSamples && st.Size() < 5<<20 {
				return nil
			}
			if f := unnamed.sniff(p, name, st.Size(), mediatypes.Video); f != nil {
				out = append(out, candidate{path: p, kind: "video", size: st.Size(), mtime: st.ModTime().Unix(), format: f.ID})
			}
		}
		return nil
	})
	return stackParts(out), bad.with(err)
}

// The phases of a scan, as the activity panel names them.
const (
	phaseFinding    = "Finding files"
	phaseLooking    = "Looking at each file"
	phaseTidying    = "Tidying up"
	phaseSound      = "Reading sound formats"
	phaseWorkingOut = "Working out what each file is"
	phaseListing    = "Listing what was found"
	phaseDescribing = "Finding out about what's new"
	phaseGrouping   = "Putting what was found together"
)

func (s *Scanner) scan(ctx context.Context, libraryID int64) error {
	lib, err := s.Store.Library(ctx, libraryID)
	if err != nil {
		return err
	}
	if lib.IsRig() {
		return nil // its games come from the PC, not from folders here
	}
	// A library of a kind a module scans is scanned by the module's hooks (scan_hooks.go).
	mod, byModule := s.scanModule(lib.Type)
	if byModule && !mod.On {
		// Without the module nothing can be told to be one, which isn't everything being gone.
		s.Log.WarnContext(ctx, "the module that scans this kind of library isn't in use; keeping the library's items as they are", "library", lib.Name, "module", mod.ID)
		task := scanTask(ctx)
		task.Begin()
		task.Result(mod.Name + " isn't installed or is turned off, so nothing here can tell what these files are. The library's items are kept as they are.")
		return nil
	}
	s.Store.setScanning(ctx, libraryID, true)
	defer s.Store.setScanning(context.Background(), libraryID, false)
	task := scanTask(ctx)
	holding := false
	takeSlot := func() error {
		if s.slot == nil {
			return nil
		}
		s.progress(libraryID, func(p *ScanProgress) { p.Phase = "waiting" })
		defer liveOf(ctx).wait()()
		select {
		case s.slot <- struct{}{}:
			holding = true
			return nil
		case <-ctx.Done():
			return ctx.Err()
		}
	}
	defer func() {
		if holding {
			<-s.slot
		}
	}()
	if err := takeSlot(); err != nil {
		return err
	}
	task.Begin()
	// A paused scan lets another library have its turn at the disk meanwhile.
	pausePoint := func() error {
		if !task.PauseWanted() {
			return ctx.Err()
		}
		if holding {
			<-s.slot
			holding = false
		}
		waited := liveOf(ctx).wait()
		err := task.Wait(ctx)
		waited()
		if err != nil {
			return err
		}
		return takeSlot()
	}
	s.Log.InfoContext(ctx, "scan started", "library", lib.Name, "type", lib.Type, "folders", len(lib.Paths))
	started := time.Now()
	tally := &scanTally{what: map[string]*tallied{}}
	ctx = context.WithValue(ctx, tallyKey{}, tally)
	failed := 0

	if byModule {
		return s.scanByModule(ctx, lib, mod, pausePoint, tally, started)
	}
	var all []candidate
	var offline []string
	// One bar across the whole scan, each phase named, with a rough idea of how long each takes.
	steps := []tasks.Step{{Name: phaseFinding, Share: 2}, {Name: phaseLooking, Share: 6}, {Name: phaseTidying, Share: 1}}
	if matchableLibrary(lib.Type) || lib.Type == "videos" {
		steps = append(steps, tasks.Step{Name: phaseSound, Share: 1})
	}
	task.Steps(steps...)
	task.Phase(phaseFinding)
	for _, root := range lib.Paths {
		if err := pausePoint(); err != nil {
			return err
		}
		s.progress(libraryID, func(p *ScanProgress) { p.Phase = "discovering"; p.Current = root })
		task.Item(filepath.Base(root), root)
		// A drive or share that is away (an unmounted mount point reads as an
		// empty folder) is not the same as every file having been deleted.
		if entries, err := os.ReadDir(root); err != nil || len(entries) == 0 {
			s.Log.WarnContext(ctx, "library folder is empty or can't be reached; keeping its items", "library", lib.Name, "dir", root, "err", err)
			task.Problem(root, i18n.T("This folder is empty or can't be reached, so what it held is being kept for now. If it's on a drive or a share, check that it's connected."))
			offline = append(offline, root)
			continue
		}
		find := discover
		switch {
		case IsAudioLibrary(lib.Type):
			find = discoverAudio
		case lib.Type == "photos":
			find = discoverPhotos
		case IsCreatorLibrary(lib.Type):
			find = discoverCreatorVideos
		case lib.Type == CommercialsType, lib.Type == "videos":
			find = discoverClips
		}
		c, err := findUnlessCancelled(ctx, find, root, task.PauseWanted, pausePoint)
		if ctx.Err() != nil {
			return ctx.Err() // before anything half-found is kept
		}
		if errors.Is(err, errWalkStopped) {
			s.Log.ErrorContext(ctx, "could not read a library folder; keeping its items", "library", lib.Name, "dir", root, "err", err)
			task.Problem(root, i18n.T("This folder couldn't be read because of a fault in the server, so what it held is being kept for now. The log has the details."))
			offline = append(offline, root)
			continue
		}
		if err != nil {
			s.Log.WarnContext(ctx, "could not read all of a library folder", "library", lib.Name, "dir", root, "err", err)
			words, fix := tasks.Explain(err)
			task.Problem(root, i18n.F("Some of this folder couldn't be read. {words} {fix}", "words", words, "fix", fix))
			// What couldn't be looked at keeps what it held, like a drive that is away: a share
			// that drops once the scan has begun reads as folders that can't be listed.
			var ue *unreadError
			if errors.As(err, &ue) {
				if ue.all() {
					offline = append(offline, root)
				} else {
					offline = append(offline, ue.paths...)
				}
			}
		}
		all = append(all, c...)
	}
	all = dropTitleExtras(all) // stems and canvases go with a title; they aren't titles
	// Files someone moved to another library or removed, and files moved here.
	if leave, adopt, err := s.Store.libraryNotes(ctx, libraryID); err == nil {
		if len(leave) > 0 {
			kept := all[:0]
			for _, c := range all {
				if !underAny(c.path, leave) {
					kept = append(kept, c)
				}
			}
			all = kept
		}
		for _, p := range adopt {
			c, err := s.adopted(p, lib)
			if err != nil {
				s.Log.WarnContext(ctx, "could not reach a title moved to this library; keeping it", "file", p, "err", err)
				offline = append(offline, p)
				continue
			}
			all = append(all, c...)
		}
	}
	rules := s.Store.loadRuleSet(ctx, lib)
	ctx = context.WithValue(ctx, rulesKey{}, rules)
	// The next new films' details are read while one is indexed (scan_ahead.go).
	ahead := s.newLookahead(ctx, lib)
	ctx = context.WithValue(ctx, aheadKey{}, ahead)
	if err := s.Store.loadKnown(ctx, libraryID, all, !IsAudioLibrary(lib.Type) && lib.Type != "photos" && lib.Type != "books"); err != nil && ctx.Err() == nil {
		s.Log.WarnContext(ctx, "could not read what the library holds in one go; looking file by file", "library", lib.Name, "err", err)
	}
	if run := runOf(ctx); run.full() {
		// Every file is read again, but for those this Full rescan has read already (before a
		// restart cut it short).
		for i := range all {
			all[i].reread = run.since
		}
	}
	s.progress(libraryID, func(p *ScanProgress) { p.Phase = "indexing"; p.Found = len(all) })
	task.Phase(phaseLooking)
	task.Progress(0, int64(len(all)))
	keep := map[string]bool{}
	tv := newTVScan()
	covers := map[string]string{} // audio: one cover per folder+album
	creators := newCreatorScan()
	var playlists []candidate
	for i, c := range all {
		if err := pausePoint(); err != nil {
			return err
		}
		s.progress(libraryID, func(p *ScanProgress) { p.Current = filepath.Base(c.path); p.Done = i })
		task.Item(filepath.Base(c.path), c.path)
		task.Progress(int64(i), int64(len(all)))
		if c.kind == playlistKind {
			playlists = append(playlists, c)
			continue // read once the songs it names are in
		}
		if s.leftOut(ctx, lib, c) {
			continue // its name says media, its content says otherwise
		}
		keep[c.path] = true
		ahead.feed(all, i)
		err := guard(func() error {
			switch {
			case lib.Type == "shows" || lib.Type == "anime":
				return s.indexEpisode(ctx, lib, c, tv)
			case IsAudioLibrary(lib.Type):
				return s.indexAudio(ctx, lib, c, covers)
			case lib.Type == "photos":
				return s.indexPhoto(ctx, lib, c)
			case IsCreatorLibrary(lib.Type):
				return s.indexCreatorVideo(ctx, lib, c, creators)
			}
			return s.index(ctx, lib, c)
		})
		if err != nil {
			if ctx.Err() == nil {
				failed++
				s.Log.WarnContext(ctx, "could not add a file to the library", "file", c.path, "err", err)
				words, fix := tasks.Explain(err)
				task.Problem(c.path, i18n.F("This file couldn't be added to the library. {words} {fix}", "words", words, "fix", fix))
			}
		} else {
			s.Log.DebugContext(ctx, "indexed", "file", c.path)
		}
	}
	task.Progress(int64(len(all)), int64(len(all)))
	task.Item("", "")
	task.Phase(phaseTidying)
	if err := s.Store.markMissing(ctx, libraryID, keep, offline); err != nil {
		return err
	}
	if lib.Type == "music" {
		if err := s.Store.unifyFolderAlbums(ctx, libraryID); err != nil && ctx.Err() == nil {
			s.Log.WarnContext(ctx, "could not put together albums split by their tags", "library", lib.Name, "err", err)
		}
	}
	if n, err := s.Store.repointStaleArt(ctx, libraryID); err != nil && ctx.Err() == nil {
		s.Log.WarnContext(ctx, "could not look for pictures that have moved", "library", lib.Name, "err", err)
	} else if n > 0 {
		s.Log.InfoContext(ctx, "pictures that were renamed or removed beside the media were looked for again", "library", lib.Name, "items", n)
	}
	s.importPlaylists(ctx, lib, playlists)
	if err := s.Store.markShowsMissing(ctx, libraryID); err != nil {
		return err
	}
	if matchableLibrary(lib.Type) || lib.Type == "videos" {
		if err := s.Store.SyncBrands(ctx); err != nil {
			s.Log.WarnContext(ctx, "could not update studios and networks", "library", lib.Name, "err", err)
		}
		s.fillAudioFormats(ctx, libraryID)
		s.fillCredits(ctx, lib)
		if err := s.Store.PrunePeople(ctx); err != nil && ctx.Err() == nil {
			s.Log.WarnContext(ctx, "could not forget people no title names", "library", lib.Name, "err", err)
		}
		if s.OnScanned != nil {
			s.OnScanned()
		}
	}
	s.Store.DB.Optimize(ctx)
	s.trimCaches()
	problems := tally.report(ctx, s.Log)
	s.Log.InfoContext(ctx, "scan finished", "library", lib.Name, "items", len(all), "errors", failed+problems,
		"offline", len(offline), "took", time.Since(started).Round(time.Second).String())
	task.Result(scanResult(len(all), failed+problems, time.Since(started)))
	return nil
}

func (s *Scanner) index(ctx context.Context, lib *Library, c candidate) error {
	if k := c.unchanged(); k != nil && k.hasPoster && !k.missing {
		return nil
	}
	existing, err := s.Store.itemByPath(ctx, lib.ID, c.path)
	if err == nil && c.same(existing, c.mtime) {
		// The file is what it was. Its details and anyone's edits stay; only a
		// picture may still be found (it needs no second look at the file or
		// the internet, and a broken file must not cost that on every scan).
		if existing.Missing {
			if err := s.Store.restore(ctx, existing.ID); err != nil {
				return err
			}
		}
		if existing.Poster == "" {
			s.findPoster(ctx, existing, c)
		}
		return nil
	}
	it := &Item{LibraryID: lib.ID, Kind: c.kind, Path: c.path, SizeBytes: c.size, MTime: c.mtime}
	meta := newTitleMeta()
	if existing != nil {
		it.ID = existing.ID
		it.AddedAt = existing.AddedAt
		meta = s.Store.TitleMeta(ctx, TargetItem, existing.ID)
	}
	prov := newProvenance()
	base := strings.TrimSuffix(filepath.Base(c.path), filepath.Ext(c.path))
	dir := filepath.Dir(c.path)
	// An id in the name says exactly what this is, and rules say how to read a folder's naming.
	hint, hasHint := IDTag(c.path)
	rules, _ := ctx.Value(rulesKey{}).(*ruleSet)
	var rule RuleResult
	var hasRule bool
	it.Title, it.Year, rule, hasRule = nameFromFile(lib, c.path, c.kind, rules)
	if hasRule && rule.ID != "" && !hasHint {
		hint, hasHint = MatchRef{rule.Source, rule.ID}, true
	}
	prov.note(it, SourceFile)

	// Technical facts.
	s.probeVideo(ctx, it)

	// Sidecars.
	it.Poster, it.Backdrop = localArtwork(dir, base)
	nfoSource := SourceNFO
	for _, nfo := range usableNFOs(lib, filmNFOs(c.path, dir, base)) {
		if applyNFO(it, nfo) {
			if nfoIsOurs(nfo) {
				nfoSource = SourceSaved
			}
			break
		}
	}
	if _, read := it.credits[CreditsNFO]; !read || len(it.credits[CreditsNFO]) == 0 {
		// No NFO (any more) names nobody; one that names nobody may sit beside one that does.
		it.credits.set(CreditsNFO, filmNFOPeople(usableNFOs(lib, filmNFOs(c.path, dir, base))))
	}
	for _, sc := range []string{c.path + ".metadata.json", filepath.Join(dir, base+".metadata.json"), filepath.Join(dir, "metadata.json")} {
		if applySidecarJSON(it, sc) {
			break
		}
	}
	if it.SortTitle == "" {
		it.SortTitle = SortTitle(it.Title)
	}
	prov.note(it, nfoSource)

	// A person's decision about the match stands: nothing is looked up against it.
	lookup := meta.MatchState == MatchAuto && !(hasRule && rule.Lookup == "none")
	if lookup && hasHint {
		if s.applyHint(ctx, it, hint, meta) {
			lookup = false
		}
	}
	if lookup {
		s.lookUpItem(ctx, it, lib, rule.Lookup, prov)
	}
	if existing != nil {
		s.Store.keepLockedItem(ctx, it, existing, meta)
	}
	prov.note(it, it.Provider)
	// What someone wrote in a .wittyinfo wins over anything found.
	s.applyInfo(ctx, it)
	// A poster of our own as the last resort.
	if it.Poster == "" {
		if p, src, err := s.fallbackPoster(ctx, it); err != nil {
			s.minorFailure(ctx, "could not make a poster", err, "file", c.path)
		} else if p != "" {
			it.Poster = p
			prov.note(it, src)
		}
	}
	if !meta.Locks["director"] && it.director != "" {
		meta.Director = it.director
		prov.sources["director"] = it.Provider
		meta.Sources["director"] = it.Provider
	}
	meta.AudioFormat = audioFormatOf(it)
	if hasRule {
		meta.Tags = cleanList(append(meta.Tags, rule.Tags...), 50, 60)
		if len(rule.Edition) > 0 && !meta.Locks["edition"] {
			meta.Edition = rule.Edition
		}
	}
	s.saveOnScan(ctx, it)
	if err := s.Store.upsertItem(ctx, it); err != nil {
		return err
	}
	s.Store.recordScan(ctx, it.ID, meta, prov)
	if hasRule && rule.Extra != "" {
		s.Store.markRuleExtra(ctx, it, rule.Extra)
	}
	return nil
}

// nameFromFile is what a scan makes of a film's file name before anything is read or looked
// up: its title and year, and the rule of the library's that its folder's naming fits.
func nameFromFile(lib *Library, path, kind string, rules *ruleSet) (title string, year *int, rule RuleResult, hasRule bool) {
	base := strings.TrimSuffix(filepath.Base(path), filepath.Ext(path))
	title, year = itemName(lib.Type, stripIDTags(base))
	// Folder name is often better than "VIDEO_TS"/"movie.mkv".
	if parentTitle, parentYear := ParseName(stripIDTags(filepath.Base(filepath.Dir(path)))); lib.Type != CommercialsType && year == nil && parentYear != nil && (len(lib.Paths) == 0 || !strings.EqualFold(filepath.Dir(path), lib.Paths[0])) {
		title, year = parentTitle, parentYear
	}
	rule, hasRule = rules.test(path)
	if hasRule {
		if rule.Title != "" {
			title = rule.Title
		}
		if rule.Year != nil {
			year = rule.Year
		}
	}
	return title, year, rule, hasRule
}

// filmNFOPeople are the people of the first of a film's NFOs that names anyone. The NFO the
// title is read from may name nobody (one this server wrote before it kept people, or one
// written by hand with the title alone) while a media centre's movie.nfo beside it lists the
// whole cast.
func filmNFOPeople(nfos []string) []CreditIn {
	for _, nfo := range nfos {
		var scratch Item
		if applyNFO(&scratch, nfo) && len(scratch.credits[CreditsNFO]) > 0 {
			return scratch.credits[CreditsNFO]
		}
	}
	return nil
}

// filmNFOs are where a film's NFO may be, in the order they're believed.
func filmNFOs(path, dir, base string) []string {
	return []string{filepath.Join(dir, base+".nfo"), filepath.Join(dir, "movie.nfo"), filepath.Join(filepath.Dir(path), filepath.Base(path)+".nfo")}
}

// lookUpItem asks the online sources about a new or changed file: the owner's own agents
// first, then the built-in ones. Discs of TV series are not looked up as films (they
// keep their name, disc label and agents' answers). only limits it to one source, for a
// rule that says where to look.
func (s *Scanner) lookUpItem(ctx context.Context, it *Item, lib *Library, only string, prov *provenance) {
	s.applyAgents(ctx, it, lib.Type)
	if it.Provider != "" {
		prov.note(it, it.Provider)
	}
	movieLike := lib.Type != "videos" && lib.Type != CommercialsType
	if key := s.TMDBKey(); key != "" && movieLike && (it.Overview == "" || it.Poster == "") && (only == "" || only == "auto" || only == "tmdb") {
		t := &TMDB{Key: key, Base: s.TMDBBase}
		if err := t.Enrich(ctx, it); err != nil {
			s.minorFailure(ctx, "metadata lookup failed", err, "source", "tmdb", "title", it.Title)
		}
	} else if key == "" && movieLike && lib.Type == "movies" && (it.Overview == "" || it.Poster == "") && (s.WikidataOn == nil || s.WikidataOn()) && (only == "" || only == "auto" || only == "wikidata") {
		// No TMDB key: basic facts and the rating from Wikidata (no key needed), and a free poster from
		// Wikimedia Commons where the film has one.
		if err := (&Wikidata{}).Enrich(ctx, it); err != nil {
			s.minorFailure(ctx, "metadata lookup failed", err, "source", "wikidata", "title", it.Title)
		}
	}
}

// applyHint fills an item from an id its name gave. It's a person's choice as much as
// picking from a list, so it counts as one.
func (s *Scanner) applyHint(ctx context.Context, it *Item, hint MatchRef, meta *TitleMeta) bool {
	t := &Title{Target: TargetItem, ID: it.ID, Item: it, Meta: meta}
	source := hint.Source
	if source == "imdb" {
		c, err := s.findIMDb(ctx, hint.ID, t)
		if err != nil || len(c) == 0 {
			s.minorFailure(ctx, "metadata lookup failed", errors.New("no title has that IMDb id"), "id", hint.ID)
			return false
		}
		source, hint.ID = c[0].Source, c[0].ID
	}
	d, err := s.detailsOf(ctx, source, hint.ID)
	if err != nil {
		s.minorFailure(ctx, "metadata lookup failed", err, "source", source, "id", hint.ID)
		return false
	}
	if err := applyDetails(t, d, nil); err != nil {
		return false
	}
	meta.MatchState = MatchManual
	return true
}

// adopted lists what a scan looks after for a path moved to this library. A show's
// folder is under no folder of the library, so its parent counts as one for this scan.
func (s *Scanner) adopted(path string, lib *Library) ([]candidate, error) {
	st, err := os.Stat(path)
	if err != nil {
		return nil, err
	}
	if st.IsDir() {
		lib.Paths = append(lib.Paths, filepath.Dir(path))
		return discover(path, nil)
	}
	return []candidate{{path: path, kind: "video", size: st.Size(), mtime: st.ModTime().Unix()}}, nil
}

type rulesKey struct{}

// audioFormatOf says what an item's audio is, for filtering: "AC3 5.1".
func audioFormatOf(it *Item) string {
	if it.audioFormat != "" {
		return it.audioFormat
	}
	return ""
}

func audioFormatName(codec string, channels int) string {
	codec = strings.ToUpper(codec)
	switch codec {
	case "EAC3":
		codec = "E-AC3"
	case "TRUEHD":
		codec = "TrueHD"
	case "PCM_S16LE", "PCM_S24LE", "PCM_BLURAY", "PCM_DVD":
		codec = "PCM"
	case "":
		return ""
	}
	switch channels {
	case 0:
		return codec
	case 1:
		return codec + " mono"
	case 2:
		return codec + " stereo"
	case 6:
		return codec + " 5.1"
	case 8:
		return codec + " 7.1"
	}
	return codec + " " + strconv.Itoa(channels) + "ch"
}

// maxAudioFills bounds the look at files scanned before audio formats were kept, per scan.
const maxAudioFills = 200

// fillAudioFormats reads the audio format of titles scanned before it was kept.
func (s *Scanner) fillAudioFormats(ctx context.Context, libraryID int64) {
	rows, err := s.Store.DB.QueryContext(ctx, `SELECT i.id, i.path FROM items i LEFT JOIN title_meta m ON m.target = 'item' AND m.target_id = i.id
		WHERE i.library_id = ? AND i.missing = 0 AND i.show_id IS NULL AND i.kind = 'video' AND IFNULL(m.audio_format, '') = '' LIMIT ?`, libraryID, maxAudioFills)
	if err != nil {
		return
	}
	type row struct {
		id   int64
		path string
	}
	var todo []row
	for rows.Next() {
		var r row
		if rows.Scan(&r.id, &r.path) == nil {
			todo = append(todo, r)
		}
	}
	rows.Close()
	task := scanTask(ctx)
	if len(todo) > 0 {
		task.Phase(phaseSound)
	}
	for i, r := range todo {
		if task.Wait(ctx) != nil {
			return
		}
		task.Progress(int64(i), int64(len(todo)))
		task.Item(filepath.Base(r.path), r.path)
		scanMoved(ctx)
		pctx, cancel := context.WithTimeout(ctx, 30*time.Second)
		p, err := s.Tools.ProbeFile(pctx, r.path)
		cancel()
		if err != nil {
			continue
		}
		format := "none"
		if a := p.Audio(); len(a) > 0 {
			format = audioFormatName(a[0].CodecName, a[0].Channels)
		}
		m := s.Store.TitleMeta(ctx, TargetItem, r.id)
		m.AudioFormat = format
		_ = s.Store.saveTitleMeta(ctx, TargetItem, r.id, m)
	}
	if len(todo) > 0 {
		task.Progress(int64(len(todo)), int64(len(todo)))
	}
}

// findPoster looks once more for a picture for an unchanged item without one:
// a file put beside it since, else a frame from it.
func (s *Scanner) findPoster(ctx context.Context, it *Item, c candidate) {
	base := strings.TrimSuffix(filepath.Base(c.path), filepath.Ext(c.path))
	dir := filepath.Dir(c.path)
	p, _ := localArtwork(dir, base)
	if p == "" {
		var err error
		if p, err = s.thumbnail(ctx, it); err != nil {
			s.minorFailure(ctx, "could not make a thumbnail", err, "file", c.path)
		}
	}
	if p != "" {
		if err := s.Store.setPoster(ctx, it.ID, p); err != nil {
			s.Log.WarnContext(ctx, "could not save a poster", "file", it.Path, "err", err)
		}
	}
}

func orUnd(s string) string {
	if s == "" {
		return "und"
	}
	return s
}

func (s *Scanner) probeVideo(ctx context.Context, it *Item) {
	pctx, cancel := context.WithTimeout(ctx, probeTimeout)
	defer cancel()
	p, err := s.probeFile(pctx, it.Path)
	if err != nil {
		s.minorFailure(ctx, "could not read a file's details", err, "file", it.Path)
		return
	}
	it.RuntimeSec = p.Duration()
	if it.RuntimeSec <= 0 {
		// A bare stream has no length written anywhere: read through it to find out.
		mctx, done := context.WithTimeout(ctx, 2*time.Minute)
		it.RuntimeSec = s.Tools.MeasureDuration(mctx, it.Path)
		done()
	}
	it.Container = strings.Split(p.Format.FormatName, ",")[0]
	if p.Video() != nil && it.RuntimeSec > 0 && len(StackedParts(it.Path)) <= 1 {
		// Where the picture really ends: a copy cut off part way still gives its whole length
		// (endsearly.go). Its real length is the one channels and players go by.
		if end, ok := s.Tools.LastPacket(pctx, it.Path, 0); ok {
			var note *EndsEarly
			if IsCutShort(end, it.RuntimeSec) {
				note = &EndsEarly{End: math.Round(end*10) / 10, Says: math.Round(it.RuntimeSec*10) / 10}
				s.Log.WarnContext(ctx, "this file ends before the length its header gives: it is damaged or an incomplete copy, and is listed in Library health",
					"cat", "library", "file", it.Path, "endsAt", math.Round(end), "lengthSays", math.Round(it.RuntimeSec))
				it.RuntimeSec = end
			}
			if err := s.Store.NoteEndsEarly(ctx, it.Path, note); err != nil {
				s.minorFailure(ctx, "could not note a file that ends early", err, "file", it.Path)
			}
		}
	}
	if parts := StackedParts(it.Path); len(parts) > 1 {
		// A film split across files: its length is all of them.
		pctx, done := context.WithTimeout(ctx, 60*time.Second)
		for _, part := range parts[1:] {
			if q, err := s.Tools.ProbeFile(pctx, part); err == nil {
				it.RuntimeSec += q.Duration()
			}
		}
		done()
	}
	tags := []map[string]string{p.Format.Tags}
	if v := p.Video(); v != nil {
		tags = append(tags, v.Tags)
	}
	it.recIDs = recordingIDs(tags)
	it.credits.set(CreditsTags, creditsFromTags(p.Format.Tags))
	if v := p.Video(); v != nil {
		it.VideoCodec = v.CodecName
		it.Width, it.Height = v.DisplaySize()
	}
	for i, a := range p.Audio() {
		it.AudioLangs = append(it.AudioLangs, orUnd(a.Tags["language"]))
		if i == 0 {
			it.audioFormat = audioFormatName(a.CodecName, a.Channels)
		}
	}
	for _, st := range p.Subtitles() {
		it.SubLangs = append(it.SubLangs, orUnd(st.Tags["language"]))
	}
	for _, st := range FindSubtitles(it.Path) {
		it.SubLangs = append(it.SubLangs, orUnd(st.Language))
	}
	// Recap and credits chapters, kept beside the item (markers.go).
	it.markers = chapterMarkers(p)
	// "Skip intro": an Intro/Opening chapter marks the intro exactly.
	for _, ch := range p.Chapters {
		if introChapter(ch.Tags["title"]) {
			a, _ := strconv.ParseFloat(ch.Start, 64)
			b, _ := strconv.ParseFloat(ch.End, 64)
			if b > a && b-a < 300 {
				it.IntroStart, it.IntroEnd = &a, &b
				break
			}
		}
	}
	if t := p.Format.Tags["title"]; t != "" && it.Title == "" {
		it.Title = t
	}
}

// introChapter: a chapter whose name marks the intro, in English or another language. An
// "Ending Theme" or "Outro" is the credits, and a "Previously on" the recap.
func introChapter(title string) bool {
	return mediaextras.ChapterKind(title) == mediaextras.KindIntro
}

// thumbnail grabs a frame ~20% into the feature and stores it in the cache.
func (s *Scanner) thumbnail(ctx context.Context, it *Item) (string, error) {
	return s.frameAt(ctx, it, "thumb-", 600)
}

// frameAt is thumbnail at a width, kept under a name that starts with prefix.
func (s *Scanner) frameAt(ctx context.Context, it *Item, prefix string, width int) (string, error) {
	h := sha1.Sum([]byte(it.Path))
	name := prefix + hex.EncodeToString(h[:8]) + ".jpg"
	out := filepath.Join(s.ImagesDir, name)
	if st, err := os.Stat(out); err == nil && st.Size() > 0 {
		return "cache:" + name, nil
	}
	tctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	input := ffmpeg.FileInput(it.Path)
	at := it.RuntimeSec * 0.2
	if err := s.Tools.Poster(tctx, input, at, width, out); err != nil {
		return "", err
	}
	return "cache:" + name, nil
}

// guard runs f, turning a panic into an error: files are read by parsers
// that see whatever is on disk, and one malformed disc or archive must cost
// that file, not the server.
func guard(f func() error) (err error) {
	defer func() {
		if p := recover(); p != nil {
			logging.ReportPanic("library index", p, "cat", "library") // a bug, whatever the file was
			err = fmt.Errorf("could not read this file (%v)", p)
		}
	}()
	return f()
}

// maxConvertedCache is how much made sound (MIDI songs as FLAC) is kept. Anything
// older goes first.
const maxConvertedCache = int64(2) << 30

// Limits on what's made on demand and could otherwise only grow: a thumbnail stays behind when
// its file changes or goes. Anything removed is made again if it's asked for.
var (
	maxThumbCache = int64(4) << 30
	maxStillCache = int64(1) << 30
	maxListCache  = int64(64) << 20
	// Small posters live among the real artwork, which is never trimmed: only they are.
	maxPosterThumbs = int64(512) << 20
)

// trimCaches keeps the caches within their limits, at most once a day. It's done at the end of
// a scan, which has just been through the disk anyway, so it needs no timer of its own.
func (s *Scanner) trimCaches() {
	s.mu.Lock()
	due := time.Since(s.lastTrim) >= 24*time.Hour
	if due {
		s.lastTrim = time.Now()
	}
	s.mu.Unlock()
	if !due {
		return
	}
	trimCache(filepath.Join(s.CacheDir, "thumbs"), "", maxThumbCache)
	trimCache(filepath.Join(s.CacheDir, "stills"), "", maxStillCache)
	trimCache(filepath.Join(s.CacheDir, "lists"), "", maxListCache)
	if s.ImagesDir != "" {
		trimCache(s.ImagesDir, "gamethumb-", maxPosterThumbs)
	}
}

// trimCache removes the oldest folders or files until a cache holds no more than limit.
// With a prefix, only the files and folders whose names start with it count.
func trimCache(root, prefix string, limit int64) {
	entries, err := os.ReadDir(root)
	if err != nil {
		return
	}
	type item struct {
		path string
		size int64
		mod  time.Time
	}
	var items []item
	var total int64
	for _, e := range entries {
		if !strings.HasPrefix(e.Name(), prefix) {
			continue
		}
		p := filepath.Join(root, e.Name())
		info, err := e.Info()
		if err != nil {
			continue
		}
		size := info.Size()
		if e.IsDir() {
			size = 0
			inner, _ := os.ReadDir(p)
			for _, f := range inner {
				if i, err := f.Info(); err == nil {
					size += i.Size()
				}
			}
		}
		items = append(items, item{p, size, info.ModTime()})
		total += size
	}
	if total <= limit {
		return
	}
	sort.Slice(items, func(i, j int) bool { return items[i].mod.Before(items[j].mod) })
	for _, it := range items {
		if total <= limit {
			return
		}
		if os.RemoveAll(it.path) == nil {
			total -= it.size
		}
	}
}
