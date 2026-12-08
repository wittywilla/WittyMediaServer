// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"errors"
	"sync"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/logging"
	"github.com/wittywilla/wittymediaserver/internal/pace"
	"github.com/wittywilla/wittymediaserver/internal/tasks"
)

// Finding credits after a scan. WittyTV's "coming up next" shows over a programme's end
// credits where it knows them, so every episode is listened to once (api_intro_detect.go does the listening): after a scan of its
// library, in the background, at low priority, one show at a time, as a task that can be
// stopped. Episodes whose credits a person, a file or its chapters already gave are left
// alone. Off with tvFindCredits = "0".

// creditsSearch is the queue of libraries waiting to be listened to.
type creditsSearch struct {
	mu      sync.Mutex
	libs    []int64
	running bool
}

// findCreditsAfterScan queues a scanned library's new episodes.
func (s *Server) findCreditsAfterScan(libraryID int64) {
	ctx := context.Background()
	if s.tvSetting(ctx, "tvFindCredits") == "0" || (introDetectPCM == nil && (s.Tools == nil || s.Tools.FFmpeg == "")) {
		return
	}
	q := &s.credits
	q.mu.Lock()
	for _, id := range q.libs {
		if id == libraryID {
			q.mu.Unlock()
			return
		}
	}
	q.libs = append(q.libs, libraryID)
	if q.running {
		q.mu.Unlock()
		return
	}
	q.running = true
	q.mu.Unlock()
	s.background("finding credits", s.runCreditsSearch, "cat", "extras")
}

// nextCreditsLibrary takes the next library off the queue, or ends the run.
func (q *creditsSearch) next() (int64, bool) {
	q.mu.Lock()
	defer q.mu.Unlock()
	if len(q.libs) == 0 {
		q.running = false
		return 0, false
	}
	id := q.libs[0]
	q.libs = q.libs[1:]
	return id, true
}

func (s *Server) runCreditsSearch(bg context.Context) {
	sid := logging.NewID("credits")
	log := s.Log.With("cat", "extras", "session", sid)
	for {
		lib, ok := s.credits.next()
		if !ok {
			return
		}
		shows, err := s.Store.ShowsToListen(bg, lib)
		if err != nil {
			log.Warn("could not list the episodes to listen to", "library", lib, "err", err)
			continue
		}
		if len(shows) == 0 {
			continue
		}
		if err := s.listenToShows(bg, sid, lib, shows); err != nil {
			if !errors.Is(err, context.Canceled) {
				log.Warn("finding credits stopped", "library", lib, "err", err)
			}
			// Stopped by someone, or the server is stopping: the rest waits for the next scan.
			s.credits.mu.Lock()
			s.credits.libs = nil
			s.credits.mu.Unlock()
		}
	}
}

// listenToShows listens to the shows' seasons, one show at a time, giving way to a run an
// administrator started by hand.
func (s *Server) listenToShows(bg context.Context, sid string, lib int64, shows []int64) error {
	seasonsOf := map[int64]map[int][]*library.Item{}
	total := 0
	for _, id := range shows {
		eps, err := s.introEpisodes(bg, id, nil)
		if err != nil {
			return err
		}
		seasonsOf[id] = eps
		for _, e := range eps {
			total += len(e)
		}
	}
	stopped, stop := context.WithCancel(context.Background())
	defer stop()
	task := s.Tasks.Start(tasks.Spec{Type: tasks.TypeIntro, Title: "Finding intros and credits", Unit: "episodes", LibraryID: lib, Cancel: stop, AdminOnly: true})
	task.Progress(0, int64(total))
	ctx, c := context.WithCancel(pace.Background(logging.WithSession(bg, sid)))
	defer c()
	defer context.AfterFunc(stopped, c)()
	var found introCounts
	for _, id := range shows {
		if err := s.takeIntroJob(ctx); err != nil {
			task.Finish(err)
			return err
		}
		n, err := s.detectIntros(ctx, seasonsOf[id], task)
		s.releaseIntroJob()
		found.intros += n.intros
		found.credits += n.credits
		if err != nil {
			task.Finish(err)
			return err
		}
		// Every episode of the show counts as listened to, even one with nothing to compare.
		ids, err := s.showEpisodeIDs(ctx, id)
		if err == nil {
			err = s.Store.MarkListened(context.WithoutCancel(ctx), ids)
		}
		if err != nil {
			task.Finish(err)
			return err
		}
	}
	task.Result(i18n.F("Found an intro in {intros} of {total} episodes, and credits in {credits}.", "intros", found.intros, "total", total, "credits", found.credits))
	task.Finish(nil)
	return nil
}

// takeIntroJob waits until no other run is listening, and takes the turn.
func (s *Server) takeIntroJob(ctx context.Context) error {
	for {
		j := &s.introJob
		j.mu.Lock()
		if !j.running {
			j.running = true
			j.mu.Unlock()
			return nil
		}
		j.mu.Unlock()
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(15 * time.Second):
		}
	}
}

func (s *Server) releaseIntroJob() {
	s.introJob.mu.Lock()
	s.introJob.running = false
	s.introJob.mu.Unlock()
}

// showEpisodeIDs are a show's episodes that are files here.
func (s *Server) showEpisodeIDs(ctx context.Context, showID int64) ([]int64, error) {
	items, _, err := s.Store.Items(ctx, library.ItemQuery{ShowID: showID, NoTotal: true, Brief: true, Limit: 5000})
	if err != nil {
		return nil, err
	}
	var out []int64
	for _, it := range items {
		if it.Kind == "video" && localFileItem(it) {
			out = append(out, it.ID)
		}
	}
	return out, nil
}
