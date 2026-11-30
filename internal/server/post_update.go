// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/wittywilla/wittymediaserver/docs/whatsnew"
	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	modmgr "github.com/wittywilla/wittymediaserver/internal/modules"
	"github.com/wittywilla/wittymediaserver/internal/notify"
)

// Post-update setup (docs/POST-UPDATE-SETUP.md): after the server starts on a new minor version
// (0.8 → 0.9, 0.9 → 0.10), an administrator updates or removes every module that no longer
// fits before anyone else can use it. Until then every app route but a few answers 503
// post_update_required, and the apps and the web show "an admin needs to finish setting it up".
// A patch update never runs it, and neither does a fresh install, which has first run instead.

// The setup states GET /api/capabilities and GET /api/status say.
const (
	SetupStateDone       = "done"
	SetupStateFirstRun   = "first-run"
	SetupStatePostUpdate = "post-update"
)

const (
	// settingLastRunVersion is the version that last finished starting up (or finished setup):
	// what an update is measured from.
	settingLastRunVersion = "lastRunVersion"
	// settingPostUpdateFrom is the version updated from while post-update setup waits; "" when it doesn't.
	settingPostUpdateFrom = "postUpdateFrom"
	// settingPostUpdateModules is the modules that needed a choice when setup was first opened,
	// so finishing can say how many were updated and how many removed.
	settingPostUpdateModules = "postUpdateModules"
	// settingWhatsNewHidden + an administrator's id is "1" once they turned off What's new.
	settingWhatsNewHidden = "whatsNewHidden."
	// settingPostUpdateKeptOff is the modules an administrator chose to keep turned off for now, as a JSON list of ids:
	// ones with no version for this server yet. They no longer hold setup up; once a version is out, they ask again.
	settingPostUpdateKeptOff = "postUpdateKeptOff"
)

// firstPostUpdateMinor is the minor that brought post-update setup: a server that never wrote
// lastRunVersion and runs this minor or later was last run before it, so on 0.8.
var firstPostUpdateMinor = [2]int{0, 9}

// ModuleChoice is one installed module the server won't run after an update, and what the
// administrator can do about it.
type ModuleChoice struct {
	ID      string `json:"id"`
	Name    string `json:"name"`
	Icon    string `json:"icon,omitempty"`
	Version string `json:"version"` // the version installed
	// Situation: needs-update (Offer is made for this server), not-ready (no version is yet),
	// withdrawn (taken back for security; Offer replaces it when there is one), refused (signature
	// or publisher rules), offline (the catalogue can't be reached to know).
	Situation string `json:"situation"`
	Offer     string `json:"offer,omitempty"`
	// Why is the module code's own plain words, when it has some.
	Why string `json:"why,omitempty"`
	// KeptOff: the administrator chose "Keep it off for now" (only when there is nothing to update it to). It stays
	// turned off and no longer holds setup up, until a version for this server is out (Situation needs-update).
	KeptOff bool `json:"keptOff,omitempty"`
}

// canKeepOff: a module with nothing to update it to may be kept turned off for now instead of removed. One with an
// update waits for Update or Remove, and a withdrawn one for Switch or Remove: it was taken back for security.
func canKeepOff(c ModuleChoice) bool {
	return c.Situation == ChoiceNotReady || c.Situation == ChoiceOffline || c.Situation == ChoiceRefused
}

// waiting is the choices that still hold setup up: all but the ones kept off.
func waiting(list []ModuleChoice) []ModuleChoice {
	out := []ModuleChoice{}
	for _, c := range list {
		if !c.KeptOff {
			out = append(out, c)
		}
	}
	return out
}

// The situations of a ModuleChoice.
const (
	ChoiceNeedsUpdate = "needs-update"
	ChoiceNotReady    = "not-ready"
	ChoiceWithdrawn   = "withdrawn"
	ChoiceRefused     = "refused"
	ChoiceOffline     = "offline"
)

// moduleFit is all post-update setup asks of the module code. The module loader decides which
// modules are turned off for being too old (module API 6, MODULE-API-0.9.md §3); this only
// lists them.
type moduleFit interface {
	// NeedingChoice is every installed module the server won't run, in display order.
	NeedingChoice() []ModuleChoice
	// InstalledVersion is the version of a module in use, and whether it is installed at all.
	InstalledVersion(id string) (string, bool)
}

// modules is the moduleFit the server uses: its stand-in in tests, else the module manager.
func (s *Server) moduleFit() moduleFit {
	if s.moduleFitForTest != nil {
		return s.moduleFitForTest
	}
	if s.Modules == nil {
		return nil
	}
	return reportFit{s.Modules}
}

// reportFit reads what needs a choice from the module manager's report, as it stands on
// v0.9.0-alpha before module API 6: a module made for an older server, or one whose version
// in use was withdrawn. Once the loader turns old modules off, it should say so itself (a
// state of its own, or NeedingChoice on the manager), and this is what changes.
type reportFit struct{ m *modmgr.Manager }

func (f reportFit) NeedingChoice() []ModuleChoice { return choicesFromReport(f.m.Report()) }

// choicesFromReport is the modules in a manager's report that need a choice, and what each can do.
func choicesFromReport(rep modmgr.Report) []ModuleChoice {
	out := []ModuleChoice{}
	for _, st := range rep.Modules {
		nu := st.NeedsUpdate
		ver := st.Version
		if nu != nil && nu.Version != "" {
			ver = nu.Version // turned off: the version installed
		}
		if ver == "" || !st.Installed && nu == nil {
			continue
		}
		c := ModuleChoice{ID: st.ID, Name: st.Name, Icon: st.Icon, Version: ver}
		switch {
		case st.Withdrawn != nil:
			offer := ""
			if st.Latest != nil && st.Latest.Blocked == "" && st.Latest.Version != ver {
				offer = st.Latest.Version
			}
			c.Situation, c.Offer, c.Why = ChoiceWithdrawn, offer, st.Withdrawn.Reason
		case nu != nil && nu.Kind == modmgr.FitNeedsUpdate && nu.Update != "":
			c.Situation, c.Offer, c.Why = ChoiceNeedsUpdate, nu.Update, nu.Message
		case nu != nil && rep.CheckError != "":
			c.Situation, c.Why = ChoiceOffline, nu.Message
		case nu != nil:
			c.Situation, c.Why = ChoiceNotReady, nu.Message
		default:
			continue
		}
		out = append(out, c)
	}
	return out
}

func (f reportFit) InstalledVersion(id string) (string, bool) {
	for _, st := range f.m.Report().Modules {
		if st.ID == id {
			return st.Version, st.Installed && st.Version != ""
		}
	}
	return "", false
}

// postUpdateCached: 0 not looked at yet, 1 nothing waits, 2 post-update setup waits.
const (
	postUpdateUnknown = iota
	postUpdateNone
	postUpdateWaiting
)

// setupStateOf is the server's setup state: first-run, post-update or done.
func (s *Server) setupStateOf(ctx context.Context) string {
	switch {
	case !s.setupComplete(ctx):
		return SetupStateFirstRun
	case s.postUpdatePending(ctx):
		return SetupStatePostUpdate
	}
	return SetupStateDone
}

// postUpdatePending reports whether post-update setup waits for an administrator. It is worked out
// once, the first time anything asks after first run is over, from lastRunVersion.
func (s *Server) postUpdatePending(ctx context.Context) bool {
	switch s.postUpdate.Load() {
	case postUpdateNone:
		return false
	case postUpdateWaiting:
		return true
	}
	if !s.setupComplete(ctx) {
		return false // first run first; it records the version when it finishes
	}
	s.postUpdateMu.Lock()
	defer s.postUpdateMu.Unlock()
	if v := s.postUpdate.Load(); v != postUpdateUnknown {
		return v == postUpdateWaiting
	}
	pending := s.lookAtVersion(ctx)
	if pending {
		s.postUpdate.Store(postUpdateWaiting)
	} else {
		s.postUpdate.Store(postUpdateNone)
	}
	return pending
}

// lookAtVersion compares the version last run with this one, and records a patch update.
func (s *Server) lookAtVersion(ctx context.Context) bool {
	cMaj, cMin, ok := whatsnew.Minor(s.Version)
	if !ok {
		return false // a build with no version ("dev"): nothing to compare
	}
	if s.DB.GetSetting(ctx, settingPostUpdateFrom, "") != "" {
		return true // a restart before it was finished
	}
	last := s.DB.GetSetting(ctx, settingLastRunVersion, "")
	if last == "" {
		if cMaj < firstPostUpdateMinor[0] || cMaj == firstPostUpdateMinor[0] && cMin < firstPostUpdateMinor[1] {
			_ = s.DB.SetSetting(ctx, settingLastRunVersion, s.Version)
			return false
		}
		last = "0.8" // it never wrote one: it ran before post-update setup existed, and 0.9 needs 0.8's data
	}
	lMaj, lMin, ok := whatsnew.Minor(last)
	if ok && (lMaj < cMaj || lMaj == cMaj && lMin < cMin) {
		_ = s.DB.SetSetting(ctx, settingPostUpdateFrom, last)
		s.Log.InfoContext(ctx, "post-update setup waits for an administrator", "cat", "server", "from", last, "to", s.Version)
		return true
	}
	if last != s.Version {
		_ = s.DB.SetSetting(ctx, settingLastRunVersion, s.Version) // a patch, or a step back
	}
	return false
}

// postUpdateOpenPath: what anyone may still ask while post-update setup waits, on top of
// setupOpenPath: who they are, so the web knows whether to show setup or the waiting page.
func postUpdateOpenPath(p string) bool {
	return p == "/api/me" || p == "/api/profiles" || strings.HasPrefix(p, "/api/auth/")
}

// postUpdateAdminPath: what an administrator's app (not only their browser) may still ask:
// setup's routes, the modules and the store, and their own notifications.
func postUpdateAdminPath(p string) bool {
	return strings.HasPrefix(p, "/api/setup/") || p == "/api/modules" || strings.HasPrefix(p, "/api/modules/") ||
		p == "/api/modulestore" || strings.HasPrefix(p, "/api/modulestore/") || strings.HasPrefix(p, "/api/me/")
}

// postUpdateGate answers 503 post_update_required to everything but the open routes, while
// post-update setup waits. An administrator's browser passes, as during first run; an
// administrator's app passes only for what setup needs.
func (s *Server) postUpdateGate(w http.ResponseWriter, r *http.Request, p string) bool {
	if postUpdateOpenPath(p) || s.setupAdminBrowser(r) {
		return true
	}
	if postUpdateAdminPath(p) {
		if u := s.resolveUser(r); u != nil && u.IsAdmin {
			return true
		}
	}
	w.Header().Set("Retry-After", "15")
	name := s.ServerName(r.Context())
	writeJSON(w, http.StatusServiceUnavailable, map[string]any{
		"error": "post_update_required", "code": "post_update_required", "server": name,
		"message":  i18n.F("{server} was just updated. An admin needs to finish setting it up before you can use it.", "server", name),
		"finishAt": postUpdateAddress(r),
	})
	return false
}

// postUpdateAddress is where an administrator finishes post-update setup.
func postUpdateAddress(r *http.Request) string {
	return strings.TrimSuffix(setupAddress(r), "/setup") + "/setup/update"
}

func (s *Server) postUpdateRoutes(m *http.ServeMux) {
	ad := s.requireAdmin
	m.Handle("GET /api/setup/post-update", ad(s.handlePostUpdate))
	m.Handle("POST /api/setup/post-update/finish", ad(s.handlePostUpdateFinish))
	m.Handle("POST /api/setup/post-update/modules/{id}/remove", ad(s.handlePostUpdateRemove))
	m.Handle("POST /api/setup/post-update/modules/{id}/keep-off", ad(s.handlePostUpdateKeepOff))
	m.Handle("GET /api/me/whatsnew", ad(s.handleWhatsNewPref))
	m.Handle("PUT /api/me/whatsnew", ad(s.handleWhatsNewPrefPut))
}

// PostUpdateView is what GET /api/setup/post-update answers.
type PostUpdateView struct {
	// Pending: post-update setup waits. When it doesn't, Modules can still list modules that
	// broke later (a withdrawal, an old file installed), for the banner and /setup/modules.
	Pending bool   `json:"pending"`
	From    string `json:"from,omitempty"`
	Version string `json:"version"`
	Server  string `json:"server"`
	// Modules is every module that needs a choice; Left how many still hold setup up (those not kept off).
	Modules []ModuleChoice `json:"modules"`
	Left    int            `json:"left"`
	// WhatsNew: the cards of every minor updated across, newest first; empty when there are
	// none or this administrator turned the step off (WhatsNewHidden).
	WhatsNew       []whatsnew.Card `json:"whatsNew"`
	WhatsNewHidden bool            `json:"whatsNewHidden"`
	// CheckedAt is when the server last looked at the catalogue (Unix milliseconds), 0 when it hasn't since it started:
	// the step looks again when it opens on an old look, so a version published since shows as Update.
	CheckedAt int64 `json:"checkedAt,omitempty"`
}

func (s *Server) postUpdateView(r *http.Request) PostUpdateView {
	ctx := r.Context()
	v := PostUpdateView{Pending: s.postUpdatePending(ctx), Version: s.Version, Server: s.ServerName(ctx), Modules: s.moduleChoices(), WhatsNew: []whatsnew.Card{}}
	v.Left = len(waiting(v.Modules))
	if s.Modules != nil {
		v.CheckedAt = s.Modules.Report().CheckedAt
	}
	if v.Pending {
		v.From = s.DB.GetSetting(ctx, settingPostUpdateFrom, "")
		s.keepPostUpdateModules(ctx, v.Modules)
		if u := userFrom(r); u != nil {
			v.WhatsNewHidden = s.whatsNewHidden(ctx, u.ID)
		}
		if !v.WhatsNewHidden {
			v.WhatsNew = whatsnew.Between(v.From, s.Version)
		}
	}
	return v
}

func (s *Server) moduleChoices() []ModuleChoice {
	list := []ModuleChoice{}
	if f := s.moduleFit(); f != nil {
		if l := f.NeedingChoice(); l != nil {
			list = l
		}
	}
	off := s.keptOff(context.Background())
	for i := range list {
		list[i].KeptOff = off[list[i].ID] && canKeepOff(list[i])
	}
	return list
}

// keptOff is the modules an administrator chose to keep turned off for now.
func (s *Server) keptOff(ctx context.Context) map[string]bool {
	var ids []string
	_ = json.Unmarshal([]byte(s.DB.GetSetting(ctx, settingPostUpdateKeptOff, "")), &ids)
	out := map[string]bool{}
	for _, id := range ids {
		out[id] = true
	}
	return out
}

// keepPostUpdateModules remembers the first list setup showed, once, for finishing's summary.
func (s *Server) keepPostUpdateModules(ctx context.Context, list []ModuleChoice) {
	if s.DB.GetSetting(ctx, settingPostUpdateModules, "") != "" {
		return
	}
	b, _ := json.Marshal(list)
	_ = s.DB.SetSetting(ctx, settingPostUpdateModules, string(b))
}

// GET /api/setup/post-update (administrators): what post-update setup shows.
func (s *Server) handlePostUpdate(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, 200, s.postUpdateView(r))
}

// POST /api/setup/post-update/finish (administrators): every module that needed a choice has
// had one; the server is ready for everyone. 409 with how many are left otherwise.
func (s *Server) handlePostUpdateFinish(w http.ResponseWriter, r *http.Request) {
	// One more look at the catalogue first (a look younger than 5 minutes is reused): a version made for this server
	// published since the step opened makes a module kept off need a choice again, rather than finishing without it.
	if s.Modules != nil && s.postUpdatePending(r.Context()) {
		s.Modules.Check(r.Context(), 5*time.Minute)
	}
	left, err := s.FinishPostUpdate(r.Context(), userFrom(r))
	if err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	if len(left) > 0 {
		writeJSON(w, 409, map[string]any{
			"error": i18n.N("{count} module still needs a choice", "{count} modules still need a choice", len(left)),
			"left":  len(left), "modules": left,
		})
		return
	}
	writeJSON(w, 200, s.postUpdateView(r))
}

// FinishPostUpdate ends post-update setup for by (nil: someone at the server's own terminal), when no
// module still needs a choice, and answers the ones left otherwise. Finishing records the version,
// writes one audit entry and tells every administrator. Nothing waiting: nothing to do.
// `wittymediaserver setup --post-update` calls it too, with the server stopped.
func (s *Server) FinishPostUpdate(ctx context.Context, by *auth.User) (left []ModuleChoice, err error) {
	if !s.postUpdatePending(ctx) {
		return nil, nil
	}
	if left = waiting(s.moduleChoices()); len(left) > 0 {
		return left, nil
	}
	updated, removed := s.postUpdateSummary(ctx)
	s.postUpdateMu.Lock()
	err = s.DB.SetSetting(ctx, settingLastRunVersion, s.Version)
	if err == nil {
		err = s.DB.SetSetting(ctx, settingPostUpdateFrom, "")
	}
	if err != nil {
		s.postUpdateMu.Unlock()
		return nil, err
	}
	_ = s.DB.SetSetting(ctx, settingPostUpdateModules, "")
	s.postUpdate.Store(postUpdateNone)
	s.postUpdateMu.Unlock()

	name := i18n.T("an admin at the server's computer")
	if by != nil {
		name = by.Name
	}
	detail := i18n.F("Post-update setup finished by {admin}: updated {updated}, removed {removed}", "admin", name,
		"updated", i18n.N("{count} module", "{count} modules", updated), "removed", strconv.Itoa(removed))
	s.writeAudit(ctx, by, "module", "", "post-update setup finished", "", detail)
	s.wireNotify()
	server := s.ServerName(ctx)
	s.notes.Send(ctx, s.noteAdmins(ctx), notify.Note{Kind: notify.Server,
		Title: i18n.F("{server} is ready on {version}", "server", server, "version", s.Version),
		Body:  i18n.F("{admin} finished setting it up after the update. Everyone can use it again.", "admin", name), Link: "/"},
		"post-update:"+s.Version)
	return nil, nil
}

// PostUpdateWaiting says post-update setup waits for an administrator, for the module manager's looks at the catalogue.
func (s *Server) PostUpdateWaiting(ctx context.Context) bool { return s.postUpdatePending(ctx) }

// PostUpdateState is what post-update setup waits on: whether it does, the version it came from, and
// every module that needs a choice. For `wittymediaserver setup --post-update`.
func (s *Server) PostUpdateState(ctx context.Context) (pending bool, from string, modules []ModuleChoice) {
	pending = s.postUpdatePending(ctx)
	if pending {
		from = s.DB.GetSetting(ctx, settingPostUpdateFrom, "")
	}
	modules = s.moduleChoices()
	if pending {
		s.keepPostUpdateModules(ctx, modules)
	}
	return pending, from, modules
}

// POST /api/setup/post-update/modules/{id}/remove: Remove on the Modules step. As POST /api/modules/{id}/remove it
// keeps the module's settings and saved data, but a library that needs the module doesn't stop it: the step must
// never leave an admin stuck (UPDATE-OOBE.md §2), and until it is finished they can't reach Libraries to remove one.
// Only for a module the step lists. Answers {"kept": [library names]}: the libraries left waiting for it.
func (s *Server) handlePostUpdateRemove(w http.ResponseWriter, r *http.Request) {
	if s.Modules == nil {
		writeErr(w, 404, "modules can't be updated in this build")
		return
	}
	id := r.PathValue("id")
	listed := false
	for _, c := range s.moduleChoices() {
		listed = listed || c.ID == id
	}
	if !listed {
		writeErr(w, 409, i18n.T("This module doesn't need a choice."))
		return
	}
	kept, err := s.RemoveModuleKeepingData(r.Context(), id)
	if err != nil {
		s.Log.InfoContext(r.Context(), "module change refused", "cat", "modules-store", "action", "remove", "module", id, "by", adminName(r), "err", err)
		writeModuleErr(w, err)
		return
	}
	s.Log.InfoContext(r.Context(), "module changed", "cat", "modules-store", "action", "remove", "module", id, "by", adminName(r), "librariesKept", kept)
	writeJSON(w, 200, map[string]any{"kept": kept})
}

// POST /api/setup/post-update/modules/{id}/keep-off: "Keep it off for now" on the Modules step, for a module with no
// version for this server yet. It stays turned off with everything it keeps, the rest of the server works, and setup
// can be finished; once a version for this server is out, it needs a choice again (the banner for administrators).
// Answers the step as GET /api/setup/post-update does.
func (s *Server) handlePostUpdateKeepOff(w http.ResponseWriter, r *http.Request) {
	ctx := r.Context()
	id := r.PathValue("id")
	var choice *ModuleChoice
	list := s.moduleChoices()
	for i := range list {
		if list[i].ID == id {
			choice = &list[i]
		}
	}
	switch {
	case choice == nil:
		writeErr(w, 409, i18n.T("This module doesn't need a choice."))
		return
	case !canKeepOff(*choice):
		writeErr(w, 409, i18n.T("This module has a version to update or switch to: update it or remove it."))
		return
	}
	off := s.keptOff(ctx)
	off[id] = true
	ids := make([]string, 0, len(off))
	for k := range off {
		ids = append(ids, k)
	}
	sort.Strings(ids)
	b, _ := json.Marshal(ids)
	if err := s.DB.SetSetting(ctx, settingPostUpdateKeptOff, string(b)); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	s.Log.InfoContext(ctx, "module changed", "cat", "modules-store", "action", "keep-off", "module", id, "by", adminName(r))
	writeJSON(w, 200, s.postUpdateView(r))
}

// RemoveModuleKeepingData takes a module off the server as Remove in setup does: its settings and saved data stay,
// and installing it again picks them up. A library that needs it stays too, with everything in it: it waits for the
// module (its scans answer module-missing) and carries on once the module is back. kept names those libraries.
// A module that another installed module is built on still waits for that one to go first.
// `wittymediaserver setup --post-update --remove` calls it too.
func (s *Server) RemoveModuleKeepingData(ctx context.Context, id string) (kept []string, err error) {
	if s.Modules == nil {
		return nil, errors.New("modules can't be changed in this build")
	}
	libs, err := s.librariesByType(ctx)
	if err != nil {
		return nil, err
	}
	// A module of API 5 is told first, keeping its data; one that can't be told still goes.
	if err := s.Modules.Uninstall(id, true); err != nil {
		s.Log.WarnContext(ctx, "a module couldn't be told it is being taken off", "cat", "modules", "module", id, "err", err)
	}
	err = s.Modules.RemoveModule(id, libs)
	var inUse *modmgr.ErrInUse
	if errors.As(err, &inUse) {
		kept = inUse.Libraries
		err = s.Modules.RemoveModule(id, nil) // the libraries are kept, waiting for it
	}
	if err != nil {
		return nil, err
	}
	if id == tunerModule {
		s.forgetWittyTVLook(ctx)
	}
	return kept, nil
}

// postUpdateSummary counts how the modules setup first listed were dealt with.
func (s *Server) postUpdateSummary(ctx context.Context) (updated, removed int) {
	var first []ModuleChoice
	_ = json.Unmarshal([]byte(s.DB.GetSetting(ctx, settingPostUpdateModules, "")), &first)
	f := s.moduleFit()
	if f == nil {
		return 0, 0
	}
	for _, c := range first {
		switch ver, ok := f.InstalledVersion(c.ID); {
		case !ok:
			removed++
		case ver != c.Version:
			updated++
		}
	}
	return updated, removed
}

func (s *Server) whatsNewHidden(ctx context.Context, uid int64) bool {
	return s.DB.GetSetting(ctx, settingWhatsNewHidden+strconv.FormatInt(uid, 10), "") == "1"
}

// GET /api/me/whatsnew (administrators): whether What's new shows after updates, for this admin.
func (s *Server) handleWhatsNewPref(w http.ResponseWriter, r *http.Request) {
	u := userFrom(r)
	writeJSON(w, 200, map[string]any{"hidden": u != nil && s.whatsNewHidden(r.Context(), u.ID)})
}

// PUT /api/me/whatsnew {hidden} (administrators): turn What's new after updates off or on, for
// this admin only. The Modules step always runs.
func (s *Server) handleWhatsNewPrefPut(w http.ResponseWriter, r *http.Request) {
	u := userFrom(r)
	if u == nil {
		writeErr(w, 401, "sign in first")
		return
	}
	var b struct {
		Hidden bool `json:"hidden"`
	}
	r.Body = http.MaxBytesReader(w, r.Body, 1024)
	if err := readJSON(r, &b); err != nil {
		writeErr(w, 400, `expected {"hidden": true|false}`)
		return
	}
	val := ""
	if b.Hidden {
		val = "1"
	}
	if err := s.DB.SetSetting(r.Context(), settingWhatsNewHidden+strconv.FormatInt(u.ID, 10), val); err != nil {
		writeErr(w, 500, err.Error())
		return
	}
	writeJSON(w, 200, map[string]any{"hidden": b.Hidden})
}

// recordFirstRunVersion: first run is over, so the version it finished on is what the next
// update is measured from.
func (s *Server) recordFirstRunVersion(ctx context.Context) {
	if _, _, ok := whatsnew.Minor(s.Version); ok {
		_ = s.DB.SetSetting(ctx, settingLastRunVersion, s.Version)
	}
	s.postUpdate.Store(postUpdateNone)
}
