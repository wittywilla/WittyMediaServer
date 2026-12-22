// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/logging"
	modmgr "github.com/wittywilla/wittymediaserver/internal/modules"
	"github.com/wittywilla/wittymediaserver/internal/tasks"
	"github.com/wittywilla/wittymodule"
	"github.com/wittywilla/wittymodule/service"
)

// Module API 7's extension points and shared features (WittyModule docs/EXTENSION-POINTS.md).
// Every module reaches them the same way, ours or anyone's: nothing here names a module.
//
//   - GET  /api/extensions        the menus, actions and player controls this profile sees, for
//     every app to draw with its own components;
//   - POST /api/extensions/run    runs one that runs an op, as the module's own route would be
//     called, with every check that route has;
//   - GET  /api/extensions/features  the shared features in use, and the modules left out (admins);
//   - POST /api/extensions/jobs/{module}/{id}  an administrator runs a module's job now;
//   - the host API's /features calls (hostFeature, hostFeatureCall), between modules;
//   - the job runner, which runs every module's jobs on their schedule.

// extModules is what this file asks the module manager; tests stand in for it.
type extModules interface {
	Integrations() ([]modmgr.InUse, uint64)
	Features() ([]modmgr.FeatureInUse, map[string]string)
	Feature(caller, name string) (modmgr.FeatureInUse, error)
}

func (s *Server) extMods() extModules {
	if s.extModsForTest != nil {
		return s.extModsForTest
	}
	if s.Modules == nil {
		return nil
	}
	return s.Modules
}

// moduleCall calls a module's service; tests stand in for it.
func (s *Server) moduleCall(ctx context.Context, module, call string, args, out any) error {
	if s.moduleCallForTest != nil {
		return s.moduleCallForTest(ctx, module, call, args, out)
	}
	if s.Modules == nil {
		return errors.New("no modules on this server")
	}
	return managerScans{s.Modules}.Call(ctx, module, call, args, out)
}

func (s *Server) extensionRoutes(m *http.ServeMux) {
	m.Handle("GET /api/extensions", s.requireUser(s.handleExtensions))
	m.Handle("POST /api/extensions/run", s.requireUser(s.handleExtensionRun))
	m.Handle("POST /api/extensions/jobs/{module}/{id}", s.requireAdmin(s.handleJobRunNow))
	m.Handle("GET /api/extensions/features", s.requireAdmin(s.handleFeatures))
}

// ---------------------------------------------------------------- what a profile sees

// Extension is one menu entry, action or player control as an app is sent it.
type Extension struct {
	Module string `json:"module"`
	ID     string `json:"id"`
	Label  string `json:"label"`
	Icon   string `json:"icon,omitempty"`
	// Menu: account, add or admin (menus); On: item or library (actions); Place: bar or menu
	// (player controls).
	Menu         string          `json:"menu,omitempty"`
	On           string          `json:"on,omitempty"`
	Place        string          `json:"place,omitempty"`
	MediaKinds   []string        `json:"mediaKinds,omitempty"`
	LibraryKinds []string        `json:"libraryKinds,omitempty"`
	Confirm      string          `json:"confirm,omitempty"`
	Run          wittymodule.Run `json:"run"`
}

// Extensions is GET /api/extensions.
type Extensions struct {
	// Version is the extension points this server offers (ext): an app leaves out a kind it
	// doesn't know.
	Version        int         `json:"version"`
	Menus          []Extension `json:"menus"`
	Actions        []Extension `json:"actions"`
	PlayerControls []Extension `json:"playerControls"`
	// Features is the shared features a module's web bundle offers to other bundles, from modules
	// this person may use: the web host's features.get reads it.
	Features []WebFeature `json:"features"`
}

// WebFeature is a shared feature offered in the web app.
type WebFeature struct {
	Name    string `json:"name"`
	Version string `json:"version"`
	Module  string `json:"module"`
}

// mayUseModule says whether a person may see what a module adds: not when their profile is kept
// from its feature, nor when its parental switches keep them from the module.
func (s *Server) mayUseModule(u *auth.User, module, feature string) bool {
	a := accessFor(u)
	if a == nil {
		return true
	}
	if feature != "" && !a.Can(feature) {
		return false
	}
	for f, modules := range featureModules {
		if slices.Contains(modules, module) && !a.Can(f) {
			return false
		}
	}
	return a.LiveTV || !slices.Contains(liveTVModules, module)
}

// featureModules are the modules a profile's switches keep it from, by switch; liveTVModules those
// of an account that doesn't see Live TV at all.
var (
	featureModules = map[string][]string{library.FeatureGames: {"wittyplay", "wittycouch", "wittyrigs"}}
	liveTVModules  = []string{"wittytv", "wittytuner"}
)

// extensionsFor is what this person sees, from the modules in use.
func (s *Server) extensionsFor(u *auth.User) Extensions {
	out := Extensions{Version: modmgr.ExtVersion, Menus: []Extension{}, Actions: []Extension{}, PlayerControls: []Extension{}, Features: []WebFeature{}}
	mods := s.extMods()
	if mods == nil || u == nil {
		return out
	}
	in, _ := mods.Integrations()
	allowed := map[string]bool{}
	for _, mod := range in {
		allowed[mod.ID] = s.mayUseModule(u, mod.ID, mod.Integration.Feature)
	}
	feats, _ := mods.Features()
	for _, f := range feats {
		if f.Web && allowed[f.Module] {
			out.Features = append(out.Features, WebFeature{Name: f.Name, Version: f.Version, Module: f.Module})
		}
	}
	for _, mod := range in {
		e := mod.Integration.Extends
		if e == nil || !s.mayUseModule(u, mod.ID, mod.Integration.Feature) {
			continue
		}
		for _, x := range e.Menus {
			if x.Admin && !u.IsAdmin {
				continue
			}
			out.Menus = append(out.Menus, Extension{Module: mod.ID, ID: x.ID, Label: x.Label, Icon: x.Icon, Menu: x.Menu, Run: x.Run})
		}
		for _, x := range e.Actions {
			if x.Admin && !u.IsAdmin {
				continue
			}
			out.Actions = append(out.Actions, Extension{Module: mod.ID, ID: x.ID, Label: x.Label, Icon: x.Icon, On: x.On,
				MediaKinds: x.MediaKinds, LibraryKinds: x.LibraryKinds, Confirm: x.Confirm, Run: x.Run})
		}
		for _, x := range e.PlayerControls {
			if x.Admin && !u.IsAdmin {
				continue
			}
			out.PlayerControls = append(out.PlayerControls, Extension{Module: mod.ID, ID: x.ID, Label: x.Label, Icon: x.Icon,
				Place: x.Place, MediaKinds: x.MediaKinds, Run: x.Run})
		}
	}
	return out
}

// GET /api/extensions: every module's menus, actions and player controls this profile sees.
func (s *Server) handleExtensions(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "private, no-cache")
	writeJSON(w, 200, s.extensionsFor(userFrom(r)))
}

// ---------------------------------------------------------------- running one

// findRun is the run of a module's menu entry, action or player control, and whether it may
// carry a position (a player control's).
func findRun(in *wittymodule.Integration, id string) (wittymodule.Run, bool, bool) {
	e := in.Extends
	if e == nil {
		return wittymodule.Run{}, false, false
	}
	for _, x := range e.Menus {
		if x.ID == id {
			return x.Run, false, x.Admin
		}
	}
	for _, x := range e.Actions {
		if x.ID == id {
			return x.Run, false, x.Admin
		}
	}
	for _, x := range e.PlayerControls {
		if x.ID == id {
			return x.Run, true, x.Admin
		}
	}
	return wittymodule.Run{}, false, false
}

// opRoute is the route an op calls, with its item parameter filled in.
func opRoute(in *wittymodule.Integration, op string, item int64) (method, path string, ok bool) {
	if in.SDUI == nil {
		return "", "", false
	}
	i := slices.IndexFunc(in.SDUI.Ops, func(o wittymodule.Op) bool { return o.ID == op })
	if i < 0 {
		return "", "", false
	}
	method, path, _ = strings.Cut(in.SDUI.Ops[i].HTTP, " ")
	j := slices.IndexFunc(in.HTTP, func(r wittymodule.Route) bool { return r.Path == path && slices.Contains(r.Methods, method) })
	if j < 0 {
		return "", "", false
	}
	route := in.HTTP[j]
	if route.Item != "" {
		if item <= 0 {
			return "", "", false
		}
		path = strings.Replace(path, "{"+route.Item+"}", strconv.FormatInt(item, 10), 1)
	}
	if strings.Contains(path, "{") {
		return "", "", false // a parameter nobody can fill in from here
	}
	return method, path, true
}

// POST /api/extensions/run {module, id, item?, at?}: runs a menu entry, action or player control
// whose run is an op. It goes through the server's own handler for the module's route, so the
// route's sign-in, admin, feature, screen time and item checks are exactly the ones applied.
func (s *Server) handleExtensionRun(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Module string   `json:"module"`
		ID     string   `json:"id"`
		Item   int64    `json:"item"`
		At     *float64 `json:"at"`
	}
	if err := json.NewDecoder(io.LimitReader(r.Body, 4<<10)).Decode(&in); err != nil || in.Module == "" || in.ID == "" {
		writeJSON(w, 400, map[string]string{"error": "say which module's extension to run"})
		return
	}
	u := userFrom(r)
	mods := s.extMods()
	var integ *wittymodule.Integration
	if mods != nil {
		all, _ := mods.Integrations()
		for _, m := range all {
			if m.ID == in.Module {
				integ = m.Integration
			}
		}
	}
	if integ == nil || !s.mayUseModule(u, in.Module, integ.Feature) {
		writeJSON(w, 404, map[string]string{"error": "no such extension"})
		return
	}
	run, control, admin := findRun(integ, in.ID)
	if run.Op == "" || (admin && !u.IsAdmin) {
		writeJSON(w, 404, map[string]string{"error": "no such extension, or it doesn't run an op"})
		return
	}
	method, path, ok := opRoute(integ, run.Op, in.Item)
	if !ok {
		writeJSON(w, 400, map[string]string{"error": "it needs an item"})
		return
	}
	var body []byte
	if control && in.At != nil {
		body, _ = json.Marshal(map[string]float64{"at": *in.At})
	} else {
		body = []byte("{}")
	}
	if s.mux == nil {
		writeJSON(w, 503, map[string]string{"error": "not ready"})
		return
	}
	req := r.Clone(r.Context())
	req.Method = method
	req.URL.Path = "/api/modules/" + in.Module + path
	req.URL.RawPath = ""
	req.URL.RawQuery = ""
	req.RequestURI = req.URL.RequestURI()
	req.Body = io.NopCloser(bytes.NewReader(body))
	req.ContentLength = int64(len(body))
	req.Header.Set("Content-Type", "application/json")
	s.mux.ServeHTTP(w, req)
}

// ---------------------------------------------------------------- shared features

// GET /api/extensions/features (administrators): the shared features in use, who offers each and
// who uses it, and the modules the registry leaves out, with why.
func (s *Server) handleFeatures(w http.ResponseWriter, r *http.Request) {
	out := struct {
		Version  int                   `json:"version"`
		Features []modmgr.FeatureInUse `json:"features"`
		Left     map[string]string     `json:"leftOut"`
	}{Version: modmgr.FeaturesVersion, Features: []modmgr.FeatureInUse{}, Left: map[string]string{}}
	if mods := s.extMods(); mods != nil {
		out.Features, out.Left = mods.Features()
	}
	writeJSON(w, 200, out)
}

// GET /host/v1/features/{name}: whether a feature the calling module uses is there.
func (s *Server) hostFeature(w http.ResponseWriter, r *http.Request, module string) {
	mods := s.extMods()
	if mods == nil {
		writeJSON(w, 404, map[string]string{"error": "no modules"})
		return
	}
	f, err := mods.Feature(module, r.PathValue("name"))
	if err != nil {
		var fe *modmgr.FeatureError
		if errors.As(err, &fe) && fe.NotUsed {
			writeJSON(w, 403, map[string]string{"error": err.Error()})
			return
		}
		writeJSON(w, 404, map[string]string{"error": err.Error()})
		return
	}
	writeJSON(w, 200, f)
}

// maxFeatureBody is the most a feature call or its answer may carry.
const maxFeatureBody = 1 << 20

// POST /host/v1/features/{name}/{call}: a module calls a shared feature another module offers.
// The caller must use it, the version in use must be in its range, and the call must be one the
// provider lists; the provider is told who calls and for whom, and checks that person's access
// with the host itself.
func (s *Server) hostFeatureCall(w http.ResponseWriter, r *http.Request, module string) {
	mods := s.extMods()
	if mods == nil {
		writeJSON(w, 424, map[string]string{"error": "no modules"})
		return
	}
	name, call := r.PathValue("name"), r.PathValue("call")
	f, err := mods.Feature(module, name)
	if err != nil {
		var fe *modmgr.FeatureError
		if errors.As(err, &fe) && fe.NotUsed {
			writeJSON(w, 403, map[string]string{"error": err.Error()})
			return
		}
		writeJSON(w, 424, map[string]string{"error": err.Error()})
		return
	}
	if !slices.Contains(f.Calls, call) {
		writeJSON(w, 404, map[string]string{"error": name + " has no call " + call})
		return
	}
	body, err := io.ReadAll(io.LimitReader(r.Body, maxFeatureBody+1))
	if err != nil || len(body) > maxFeatureBody || (len(body) > 0 && !json.Valid(body)) {
		writeJSON(w, 400, map[string]string{"error": "a feature call's body is JSON of at most 1MB"})
		return
	}
	fc := wittymodule.FeatureCall{Name: name, Call: call, From: module, Body: body}
	if u, _, err := s.onBehalf(r); err != nil {
		writeJSON(w, 403, map[string]string{"error": err.Error()})
		return
	} else if u != nil {
		fc.User = u.ID
		fc.Profile = r.Header.Get("X-Witty-On-Profile")
	}
	ctx, cancel := context.WithTimeout(r.Context(), 2*time.Minute)
	defer cancel()
	var out json.RawMessage
	if err := s.moduleCall(ctx, f.Module, wittymodule.CallFeature, fc, &out); err != nil {
		var ce *service.CallError
		if errors.As(err, &ce) {
			writeJSON(w, 502, map[string]string{"error": ce.Message, "code": ce.Code})
			return
		}
		writeJSON(w, 502, map[string]string{"error": err.Error()})
		return
	}
	if len(out) > maxFeatureBody {
		writeJSON(w, 502, map[string]string{"error": "the answer is larger than 1MB"})
		return
	}
	w.Header().Set("Content-Type", "application/json")
	if len(out) == 0 {
		out = json.RawMessage("null")
	}
	_, _ = w.Write(out)
}

// ---------------------------------------------------------------- background jobs

// jobRunner runs modules' jobs (extends.jobs) on their schedule: one at a time per job, never
// while its module is off, each shown in Tasks.
type jobRunner struct {
	mu      sync.Mutex
	running map[string]bool      // module/job
	last    map[string]time.Time // module/job → when it last started
	started map[string]bool      // module/job → run at start already
}

func jobKey(module, id string) string { return module + "/" + id }

// runJob runs one job now, unless it is running already; false when it was.
func (s *Server) runJob(ctx context.Context, module, name string, j wittymodule.Job, why string) bool {
	jr := &s.jobs
	key := jobKey(module, j.ID)
	jr.mu.Lock()
	if jr.running == nil {
		jr.running = map[string]bool{}
	}
	if jr.last == nil {
		jr.last = map[string]time.Time{}
	}
	if jr.running[key] {
		jr.mu.Unlock()
		return false
	}
	jr.running[key] = true
	jr.last[key] = time.Now()
	jr.mu.Unlock()
	limit := time.Hour
	if d, err := time.ParseDuration(j.Time); err == nil && d > 0 {
		limit = d
	}
	ctx, cancel := context.WithTimeout(ctx, limit)
	// The job's own reports through the host API's Task (named for its id) go to this task.
	t := s.Tasks.Start(tasks.Spec{Type: tasks.TypeModule, Title: name + ": " + j.Label, Source: module, Key: key, AdminOnly: true, Cancel: cancel})
	s.modTasksMu.Lock()
	if s.modTasks == nil {
		s.modTasks = map[string]*tasks.Handle{}
	}
	s.modTasks[key] = t
	s.modTasksMu.Unlock()
	logging.Go("module job", func() {
		defer cancel()
		err := s.moduleCall(ctx, module, wittymodule.CallJobRun, wittymodule.JobArgs{ID: j.ID, Why: why}, nil)
		s.modTasksMu.Lock()
		if s.modTasks[key] == t {
			delete(s.modTasks, key)
		}
		s.modTasksMu.Unlock()
		t.Finish(err)
		jr.mu.Lock()
		delete(jr.running, key)
		jr.mu.Unlock()
	}, "cat", "modules", "module", module, "job", j.ID)
	return true
}

// jobsDue runs every job that is due: at start (once per module start) and on its schedule.
func (s *Server) jobsDue(ctx context.Context, now time.Time) {
	mods := s.extMods()
	if mods == nil {
		return
	}
	in, _ := mods.Integrations()
	for _, mod := range in {
		e := mod.Integration.Extends
		if e == nil {
			continue
		}
		for _, j := range e.Jobs {
			key := jobKey(mod.ID, j.ID)
			s.jobs.mu.Lock()
			last, ran := s.jobs.last[key]
			first := j.AtStart && !s.jobs.started[key]
			if first {
				if s.jobs.started == nil {
					s.jobs.started = map[string]bool{}
				}
				s.jobs.started[key] = true
			}
			s.jobs.mu.Unlock()
			every, err := time.ParseDuration(j.Every)
			switch {
			case first:
				s.runJob(ctx, mod.ID, mod.Name, j, "start")
			case err == nil && every > 0 && (!ran || now.Sub(last) >= every):
				if !ran {
					// Counted from when the server first saw it, so a restart doesn't run every
					// scheduled job at once.
					s.jobs.mu.Lock()
					if s.jobs.last == nil {
						s.jobs.last = map[string]time.Time{}
					}
					s.jobs.last[key] = now
					s.jobs.mu.Unlock()
					continue
				}
				s.runJob(ctx, mod.ID, mod.Name, j, "schedule")
			}
		}
	}
}

// startJobRunner checks for due jobs every minute while the server runs.
func (s *Server) startJobRunner() {
	s.background("module jobs", func(ctx context.Context) {
		tick := time.NewTicker(time.Minute)
		defer tick.Stop()
		s.jobsDue(ctx, time.Now())
		for {
			select {
			case <-ctx.Done():
				return
			case now := <-tick.C:
				s.jobsDue(ctx, now)
			}
		}
	}, "cat", "modules")
}

// POST /api/extensions/jobs/{module}/{id}: an administrator runs a module's job now.
func (s *Server) handleJobRunNow(w http.ResponseWriter, r *http.Request) {
	mods := s.extMods()
	if mods != nil {
		in, _ := mods.Integrations()
		for _, mod := range in {
			if mod.ID != r.PathValue("module") || mod.Integration.Extends == nil {
				continue
			}
			for _, j := range mod.Integration.Extends.Jobs {
				if j.ID == r.PathValue("id") {
					if !s.runJob(s.jobContext(), mod.ID, mod.Name, j, "admin") {
						writeJSON(w, 409, map[string]string{"error": "it's running already"})
						return
					}
					w.WriteHeader(202)
					return
				}
			}
		}
	}
	writeJSON(w, 404, map[string]string{"error": "no such job"})
}

// jobContext is the context a job runs in: the server's background work's, which ends as the
// server stops.
func (s *Server) jobContext() context.Context {
	s.bgMu.Lock()
	defer s.bgMu.Unlock()
	if s.bgCtx == nil {
		s.bgCtx, s.bgStop = context.WithCancel(context.Background())
	}
	return s.bgCtx
}
