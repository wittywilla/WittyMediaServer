// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"bytes"
	"context"
	"encoding/base64"
	"errors"
	"fmt"
	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"image"
	_ "image/jpeg" // so a screenshot can be checked
	_ "image/png"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"sort"
	"strings"
	"time"
	"unicode"

	"github.com/wittywilla/wittymodule"
	"golang.org/x/text/unicode/norm"
)

// What the store's pages show: every module from every store that's on, with what this server
// makes of it. Words from a third-party store are cleaned on the way through; pictures come from
// this server, never from an address in a catalogue.

// Why a version can or can't be installed.
const (
	FitOK        = "ok"
	FitTooOld    = "too-old"
	FitTooNew    = "too-new"
	FitNoBuild   = "no-build"
	FitNone      = "no-version"
	FitLibrary   = "library"
	FitWithdrawn = "withdrawn"
	// FitNeedsUpdate: the version installed was made for an older server, so it's turned off, and
	// a version made for this one is known. FitNotReady: the same, with no such version yet.
	FitNeedsUpdate = "needs-update"
	FitNotReady    = "not-ready"
	// FitBlocked: this server took the version in use out of use because it kept failing.
	FitBlocked = "blocked"
)

// The main action a store card offers for its state (MODULE-API-0.9.md, 3a). An admin gets the
// button; anyone else gets "Ask whoever runs this server to ..." in its place.
const (
	ActionInstall      = "install"
	ActionUpdate       = "update"
	ActionSwitch       = "switch"
	ActionRemove       = "remove"
	ActionRetry        = "retry"
	ActionCheck        = "check"
	ActionServerUpdate = "server-update"
)

// Fit says whether a module can be installed here, and if not, why: one kind, one sentence ready
// to show (Why), and the one main action (Action, or none).
type Fit struct {
	OK     bool   `json:"ok"`
	Kind   string `json:"kind"`
	Why    string `json:"why,omitempty"`
	Action string `json:"action,omitempty"`
}

// StoreItem is one module in the store.
type StoreItem struct {
	Key       string `json:"key"` // store/id
	Store     string `json:"store"`
	StoreName string `json:"storeName"`
	StoreHost string `json:"storeHost"`
	Official  bool   `json:"official"`
	Kind      string `json:"kind"`
	Why       string `json:"why,omitempty"`
	Lookalike string `json:"lookalike,omitempty"` // it has the name of a module from this project

	ID          string                 `json:"id"`
	Name        string                 `json:"name"`
	Summary     string                 `json:"summary,omitempty"`
	Description string                 `json:"description,omitempty"`
	Group       string                 `json:"group,omitempty"`
	Publisher   *wittymodule.Publisher `json:"publisher,omitempty"`
	Repo        string                 `json:"repo,omitempty"`
	Icon        string                 `json:"icon,omitempty"`
	Screenshots []string               `json:"screenshots,omitempty"`
	Libraries   []string               `json:"libraries,omitempty"`
	Requires    []string               `json:"requires,omitempty"`
	Needs       []string               `json:"needs,omitempty"`
	Core        bool                   `json:"core,omitempty"`
	Updates     string                 `json:"updates,omitempty"`
	Stays       string                 `json:"stays,omitempty"`

	// Of the version the store would offer: the newest that fits, or the newest there is.
	Platforms   []string `json:"platforms,omitempty"`
	Delivery    string   `json:"delivery,omitempty"`
	Version     string   `json:"version,omitempty"`
	Released    string   `json:"released,omitempty"`
	Size        int64    `json:"size,omitempty"`
	License     string   `json:"license,omitempty"`
	Permissions []string `json:"permissions,omitempty"`
	Changelog   string   `json:"changelog,omitempty"`
	MinServer   string   `json:"minServer,omitempty"`
	MaxServer   string   `json:"maxServer,omitempty"`
	// What kind of module it is: its delivery (helper, web, program, library), or builtin for a
	// part that updates with the server. Kind above says where it comes from.
	ModuleKind string `json:"moduleKind,omitempty"`
	// How finished the offered version says it is (stable, beta, experimental, incomplete), and
	// what isn't done, as the catalogue copies them; the downloaded manifest decides.
	ReleaseStatus string `json:"releaseStatus,omitempty"`
	StatusNote    string `json:"statusNote,omitempty"`
	// The SDUI the offered version adds to every app, as the catalogue sums it up.
	UI *StoreUI `json:"ui,omitempty"`
	// What the offered version adds to this server (module API 5): its routes, screens,
	// settings and data, as the catalogue sums up its integration.json.
	Integration *StoreIntegration `json:"integration,omitempty"`
	// The override the version in use was installed with, when it was.
	Override *OverrideInfo `json:"override,omitempty"`

	Fit     Fit      `json:"fit"`
	Status  *Status  `json:"status,omitempty"`
	Failure *Failure `json:"failure,omitempty"`
}

// StoreView is everything the store's pages need at once.
type StoreView struct {
	Server      string      `json:"server"`
	API         int         `json:"api"`
	MinAPI      int         `json:"minApi"`
	Policy      string      `json:"policy"`
	MinServer   string      `json:"minServer"`
	Platform    string      `json:"platform"`
	CheckedAt   int64       `json:"checkedAt,omitempty"`
	CheckError  string      `json:"checkError,omitempty"`
	Stores      []StoreInfo `json:"stores"`
	Items       []StoreItem `json:"items"`
	Updates     int         `json:"updates"`
	Run         *Run        `json:"run,omitempty"`
	RepairRoute string      `json:"repairRoute"`
	Sandbox     SandboxInfo `json:"sandbox"`
}

// RepairRoute is where the repair tools are, in Settings.
const RepairRoute = "/settings/repair"

func thisPlatform() string { return runtime.GOOS + "-" + runtime.GOARCH }

// listedCatalog is this project's catalogue, and where its relative addresses resolve from.
func (m *Manager) listedCatalog() (*wittymodule.Catalog, string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.cat, m.catFrom
}

// offer picks the version to show: the newest that fits and hasn't been withdrawn, or failing
// that the newest there is, with why it can't be used.
func (s *Stores) offer(mod *wittymodule.CatalogModule) (*wittymodule.CatalogVersion, Fit) {
	if len(mod.Versions) == 0 {
		return nil, Fit{Kind: FitNone, Why: i18n.F("No version of {name} for this server is published yet.", "name", mod.Name)}
	}
	server := s.m.cfg.Server
	var first Fit
	for i := range mod.Versions {
		v := &mod.Versions[i]
		f := fitOf(mod.Name, v, server)
		if i == 0 {
			first = f
		}
		if f.OK {
			return v, f
		}
	}
	return &mod.Versions[0], first
}

// listedManifest is a catalogue version as its manifest would say it, for the checks.
func listedManifest(name string, v *wittymodule.CatalogVersion) *wittymodule.Manifest {
	return &wittymodule.Manifest{Name: name, Version: v.Version, API: v.API, MinServer: v.MinServer, MaxServer: v.MaxServer}
}

// fitOf says whether one version can be installed on a server of this version, on this system.
func fitOf(name string, v *wittymodule.CatalogVersion, server string) Fit {
	if v.Withdrawn != nil {
		return Fit{Kind: FitWithdrawn, Why: i18n.F("Its publisher withdrew version {version}: {sentence}", "version", v.Version, "sentence", sentence(cleanText(v.Withdrawn.Reason)))}
	}
	// Made for an older server: never on offer, whatever else it says.
	if madeForOlder(listedManifest(name, v), server) || wittymodule.Compare(v.MinServer, MinModuleServer) < 0 {
		return Fit{Kind: FitTooOld, Why: i18n.F("There's no version of {name} for this server yet.", "name", name)}
	}
	if err := v.Supports(name, server, MinAPI, API); err != nil {
		if Explain(name, err.Error()).Kind == FailTooOld {
			return Fit{Kind: FitTooOld, Why: i18n.F("There's no version of {name} for this server yet.", "name", name)}
		}
		why := sentence(err.Error())
		if wittymodule.Valid(v.MinServer) && wittymodule.Compare(v.MinServer, server) > 0 {
			why = i18n.F("{name} {version} needs WittyMediaServer {min} or newer.", "name", name, "version", v.Version, "min", v.MinServer)
		}
		return Fit{Kind: FitTooNew, Why: why, Action: ActionServerUpdate}
	}
	for _, p := range v.Permissions {
		if !knownPermission(p) {
			return Fit{Kind: FitTooNew, Why: fmt.Sprintf("%s %s asks for %q, which this server doesn't know of. A newer server may.", name, v.Version, p), Action: ActionServerUpdate}
		}
	}
	if v.Platform(runtime.GOOS, runtime.GOARCH) == nil {
		return Fit{Kind: FitNoBuild, Why: fmt.Sprintf("%s %s has no build for this kind of computer (%s).", name, v.Version, thisPlatform())}
	}
	return Fit{OK: true, Kind: FitOK, Action: ActionInstall}
}

func platformsOf(v *wittymodule.CatalogVersion) []string {
	out := make([]string, 0, len(v.Platforms))
	for p := range v.Platforms {
		out = append(out, p)
	}
	sort.Strings(out)
	return out
}

// mediaURL is where this server serves a catalogue's picture from.
func mediaURL(store, sha string) string { return "/api/modulestore/media/" + store + "/" + sha }

// fillListing copies what a catalogue says of a module, cleaning it when it's a third party's.
func (s *Stores) fillListing(it *StoreItem, cat *wittymodule.Catalog, mod *wittymodule.CatalogModule, clean func(string) string) {
	it.Name, it.Summary, it.Description = clean(mod.Name), clean(mod.Summary), clean(mod.Description)
	it.Group, it.Repo, it.Libraries, it.Requires, it.Core = mod.Group, mod.Repo, mod.Libraries, mod.Requires, mod.Core
	it.Updates, it.Stays = clean(mod.Updates), clean(mod.Stays)
	it.Needs = nil
	for _, n := range mod.Needs {
		it.Needs = append(it.Needs, clean(n))
	}
	it.Publisher = &wittymodule.Publisher{Name: clean(mod.Publisher.Name), URL: mod.Publisher.URL}
	if mod.Icon != nil {
		it.Icon = mediaURL(it.Store, mod.Icon.SHA256)
	}
	for i := range mod.Screenshots {
		it.Screenshots = append(it.Screenshots, mediaURL(it.Store, mod.Screenshots[i].SHA256))
	}
	v, fit := s.offer(mod)
	it.Fit = fit
	if v == nil {
		return
	}
	it.Version, it.Released, it.License, it.Permissions, it.Delivery = v.Version, v.Released, clean(v.License), v.Permissions, v.Delivery
	it.Changelog, it.MinServer, it.MaxServer = clean(v.Changelog), v.MinServer, v.MaxServer
	it.Platforms = platformsOf(v)
	if f := v.Platform(runtime.GOOS, runtime.GOARCH); f != nil {
		it.Size = f.Size
	}
	it.ModuleKind = v.Delivery
	it.ReleaseStatus, it.StatusNote, it.UI, it.Integration = catalogExtras(v)
}

// finishItem fills in what comes from the module's state on this server.
func finishItem(it *StoreItem) {
	if it.ModuleKind == "" {
		it.ModuleKind = it.Delivery
	}
	if it.Status != nil && it.Status.Override != nil {
		it.Override = it.Status.Override
	}
}

// MatchesKinds says whether an item is of one of the kinds asked for: a comma-separated list
// of moduleKind values, any of them; empty matches everything.
func (it *StoreItem) MatchesKinds(kinds string) bool {
	if strings.TrimSpace(kinds) == "" {
		return true
	}
	for k := range strings.SplitSeq(kinds, ",") {
		if strings.EqualFold(strings.TrimSpace(k), it.ModuleKind) {
			return true
		}
	}
	return false
}

// failureFor is what's wrong with a module now, if anything. A failed install comes first, then
// a version that can't be used.
func failureFor(st *Status) *Failure {
	switch {
	case st == nil:
		return nil
	case st.Phase == PhaseFailed && st.Error != "":
		return Explain(st.Name, st.Error)
	case st.Error != "":
		return Explain(st.Name, st.Error)
	case st.Notice != "":
		return Explain(st.Name, st.Notice)
	}
	return nil
}

// View builds the store.
func (s *Stores) View() StoreView {
	rep := s.m.Report()
	cat, _ := s.m.listedCatalog()
	v := StoreView{Server: rep.Server, API: rep.API, MinAPI: rep.MinAPI, Policy: PolicyWords, MinServer: MinModuleServer, Platform: thisPlatform(), CheckedAt: rep.CheckedAt, CheckError: rep.CheckError,
		Stores: []StoreInfo{}, Items: []StoreItem{}, RepairRoute: RepairRoute, Run: s.CurrentRun(), Updates: s.UpdateCount(), Sandbox: rep.Sandbox}
	official := StoreInfo{ID: OfficialStore, Name: "WittyMediaServer modules", Host: hostOf(s.m.cfg.CatalogURL), URL: s.m.cfg.CatalogURL, Official: true, Enabled: true}
	if cat != nil {
		official.Name, official.Serial, official.Generated, official.Modules = cleanText(cat.Name), cat.Serial, cat.Generated, len(cat.Modules)
	}
	if rep.Catalog != nil && rep.Catalog.Error != "" {
		official.Problem = Explain("the list of modules", rep.Catalog.Error)
	}
	v.Stores = append(v.Stores, official)
	v.Stores = append(v.Stores, s.List()...)

	names := map[string]string{}
	statuses := map[string]*Status{}
	for i := range rep.Modules {
		st := &rep.Modules[i]
		statuses[st.ID] = st
		names[nameSkeleton(st.Name)] = st.ID
		it := s.officialItem(st, cat)
		finishItem(&it)
		v.Items = append(v.Items, it)
	}

	s.mu.Lock()
	entries := make([]storeEntry, 0, len(s.list))
	for _, e := range s.list {
		entries = append(entries, *e)
	}
	s.mu.Unlock()
	known := map[string]bool{}
	for _, st := range rep.Modules {
		if st.Delivery != wittymodule.DeliveryBuiltin && st.Delivery != wittymodule.DeliveryLibrary {
			known[st.ID] = true
		}
	}
	for i := range entries {
		e := &entries[i]
		if !e.Enabled || e.cat == nil {
			continue
		}
		for j := range e.cat.Modules {
			it := s.thirdPartyItem(e, &e.cat.Modules[j], known, names, statuses)
			finishItem(&it)
			v.Items = append(v.Items, it)
		}
	}
	return v
}

func (s *Stores) officialItem(st *Status, cat *wittymodule.Catalog) StoreItem {
	it := StoreItem{Key: OfficialStore + "/" + st.ID, Store: OfficialStore, Official: true, Kind: KindOfficial, ID: st.ID, Name: st.Name, Summary: st.Summary, Description: st.Description,
		Group: st.Group, Publisher: st.Publisher, Repo: st.StockRepo, Icon: st.Icon, Libraries: st.Libraries, Requires: st.Requires, Needs: st.Needs, Core: st.Core,
		Updates: st.Updates, Stays: st.Stays, Delivery: st.Delivery, License: st.License, Status: st, Fit: Fit{OK: true, Kind: FitOK}}
	it.StoreName, it.StoreHost = "WittyMediaServer modules", hostOf(s.m.cfg.CatalogURL)
	if st.Delivery == wittymodule.DeliveryBuiltin {
		it.Kind = "server"
		it.Publisher = nil
		it.Version = st.Version
		return it
	}
	if st.ComesInside {
		it.Fit = Fit{Kind: FitLibrary, Why: st.Name + " is a library: it reaches this server inside the modules built on it, so there's nothing to install on its own."}
	}
	if cat != nil {
		if mod := cat.Find(st.ID); mod != nil {
			pub, desc := it.Publisher, it.Description
			was := it.Fit
			s.fillListing(&it, cat, mod, func(x string) string { return x })
			if pub != nil {
				it.Publisher = pub
			}
			if it.Description == "" {
				it.Description = desc
			}
			if was.Kind == FitLibrary {
				it.Fit = was
			}
		} else if it.Fit.OK {
			it.Fit = Fit{Kind: FitNone, Why: i18n.F("The list of modules doesn't include {name} any more.", "name", st.Name)}
		}
	} else if it.Fit.OK && !st.Installed {
		it.Fit = Fit{Kind: FitNone, Why: "This server hasn't read the list of modules yet. Check for updates, or check its internet connection."}
	}
	if st.Unavailable != "" && it.Fit.Kind != FitLibrary {
		it.Fit = Fit{Kind: FitNoBuild, Why: st.Unavailable}
	}
	installedFit(&it, st)
	it.Failure = failureFor(st)
	return it
}

// installedFit puts the installed module's state over the store's: an installed module that's too
// old says "Needs an update", not "Not available"; one taken out of use says so; one with a newer
// version offers Update.
func installedFit(it *StoreItem, st *Status) {
	switch {
	case st == nil || it.Fit.Kind == FitLibrary:
	case st.NeedsUpdate != nil:
		it.Fit = Fit{Kind: st.NeedsUpdate.Kind, Why: st.NeedsUpdate.Message, Action: st.NeedsUpdate.Action}
	case st.Blocked != nil:
		it.Fit = Fit{Kind: FitBlocked, Why: i18n.F("{name} {version} kept failing here, so it was turned off: {sentence}", "name", st.Name, "version", st.Blocked.Version, "sentence", sentence(st.Blocked.Why)), Action: ActionRetry}
	case st.Installed && it.Fit.OK:
		it.Fit.Action = ""
		if st.Latest != nil {
			it.Fit.Action = ActionUpdate
		}
	case st.Installed && it.Fit.Kind == FitWithdrawn:
		it.Fit.Action = ActionRemove
		if st.Latest != nil {
			it.Fit.Action = ActionSwitch
		}
	}
}

func (s *Stores) thirdPartyItem(e *storeEntry, mod *wittymodule.CatalogModule, known map[string]bool, names map[string]string, statuses map[string]*Status) StoreItem {
	it := StoreItem{Key: e.ID + "/" + mod.ID, Store: e.ID, StoreName: cleanText(e.cat.Name), StoreHost: hostOf(e.URL), ID: mod.ID}
	s.fillListing(&it, e.cat, mod, cleanText)
	it.Kind, it.Why = s.kindOf(mod.ID, known)
	if it.Kind != KindFork {
		it.Fit = Fit{Kind: it.Kind, Why: it.Why}
	}
	if owner, ok := names[nameSkeleton(it.Name)]; ok && owner != mod.ID {
		it.Lookalike = owner
	}
	if st := statuses[mod.ID]; st != nil && st.Source != nil && st.Source.Store == e.ID {
		it.Status = st
		it.Failure = failureFor(st)
	}
	return it
}

// lookalikes are letters from other alphabets, and digits, that pass for a Latin letter in a name.
var lookalikes = strings.NewReplacer(
	"а", "a", "в", "b", "е", "e", "к", "k", "м", "m", "н", "h", "о", "o", "р", "p", "с", "c", "т", "t", "у", "y", "х", "x", "і", "i", "ј", "j", "ѕ", "s", "һ", "h", "ԁ", "d", "ɡ", "g",
	"α", "a", "β", "b", "ε", "e", "ι", "i", "κ", "k", "ν", "v", "ο", "o", "ρ", "p", "τ", "t", "υ", "u", "χ", "x",
	"0", "o", "1", "i", "l", "i", "|", "i", "5", "s", "$", "s",
)

// nameSkeleton is what a name looks like to someone glancing at it: case, spacing, punctuation and
// letters that pass for others don't count. Two names with one skeleton can be mistaken for each other.
func nameSkeleton(name string) string {
	name = lookalikes.Replace(strings.ToLower(norm.NFKC.String(name)))
	return strings.Map(func(r rune) rune {
		if unicode.IsLetter(r) || unicode.IsDigit(r) {
			return r
		}
		return -1
	}, name)
}

func knownPermission(p string) bool {
	switch p {
	case wittymodule.PermissionNetwork, wittymodule.PermissionPrograms, wittymodule.PermissionDevices, wittymodule.PermissionData:
		return true
	}
	return false
}

// PermissionWords says what a permission means, for a person.
func PermissionWords(p string) (name, words string) {
	switch p {
	case wittymodule.PermissionNetwork:
		return "The network", i18n.T("It can connect to other computers, on your network or the internet.")
	case wittymodule.PermissionPrograms:
		return "Other programs", i18n.T("It can start other programs on this server, such as FFmpeg.")
	case wittymodule.PermissionDevices:
		return i18n.T("This machine's devices"), i18n.T("It can open hardware such as a TV tuner or a graphics card.")
	case wittymodule.PermissionData:
		return i18n.T("A folder of its own"), i18n.T("It can write to one folder this server gives it, to keep what it needs.")
	}
	return cleanText(p), i18n.T("This server doesn't know what this means, so it won't run a version that asks for it.")
}

// ItemDetail is a module's page.
type ItemDetail struct {
	Item        StoreItem       `json:"item"`
	Versions    []VersionInfo   `json:"versions"`
	Plan        []RunItem       `json:"plan"`
	BuiltOn     []ModuleRef     `json:"builtOn"`
	Permissions []PermissionRow `json:"permissions"`
	ForkWarning string          `json:"forkWarning,omitempty"`
	Fingerprint string          `json:"fingerprint,omitempty"`
	Policy      string          `json:"policy"`
	Server      string          `json:"server"`
}

// PermissionRow is one thing a module asks for.
type PermissionRow struct {
	Name  string `json:"name"`
	Words string `json:"words"`
}

// signingKeyOf is the key a store's module must be signed with: its publisher's, when the store
// names one, or the store's own. Either way the admin agreed to the store that said so.
func signingKeyOf(e *storeEntry, mod *wittymodule.CatalogModule) string {
	if mod.Publisher.Key != "" {
		return mod.Publisher.Key
	}
	return e.Key
}

// Detail builds a module's page.
func (s *Stores) Detail(store, id string) (*ItemDetail, error) {
	v := s.View()
	var it *StoreItem
	for i := range v.Items {
		if v.Items[i].Key == store+"/"+id {
			it = &v.Items[i]
			break
		}
	}
	if it == nil {
		return nil, ErrUnknown
	}
	d := &ItemDetail{Item: *it, Versions: []VersionInfo{}, Plan: []RunItem{}, BuiltOn: []ModuleRef{}, Permissions: []PermissionRow{}, Policy: PolicyWords, Server: v.Server}
	for _, r := range it.Requires {
		ref := ModuleRef{ID: r, Name: r}
		for i := range v.Items {
			if o := &v.Items[i]; o.Official && o.ID == r {
				ref.Name = o.Name
				ref.Installed = o.Status != nil && o.Status.Installed
			}
		}
		d.BuiltOn = append(d.BuiltOn, ref)
	}
	for _, p := range it.Permissions {
		name, words := PermissionWords(p)
		d.Permissions = append(d.Permissions, PermissionRow{name, words})
	}
	if it.Official || (it.Status != nil && it.Status.Source != nil && it.Status.Source.Store == store) {
		if l, err := s.m.Versions(id); err == nil {
			d.Versions = l.Versions
		}
		if !it.Official {
			d.Fingerprint = it.Status.Source.Fingerprint
		}
	} else {
		e := s.snapshot(store)
		if e == nil || e.cat == nil {
			return nil, ErrUnknownStore
		}
		mod := e.cat.Find(id)
		if mod == nil {
			return nil, ErrUnknown
		}
		d.Fingerprint = fingerprintOf(signingKeyOf(e, mod))
		for i := range mod.Versions {
			lv := &mod.Versions[i]
			f := fitOf(cleanText(mod.Name), lv, v.Server)
			vi := VersionInfo{Offer: Offer{Version: lv.Version, MinServer: lv.MinServer, MaxServer: lv.MaxServer, Notes: cleanText(lv.Changelog), Prerelease: lv.Prerelease}, Allowed: false, Refused: f.Why}
			if pf := lv.Platform(runtime.GOOS, runtime.GOARCH); pf != nil {
				vi.Size = pf.Size
			}
			d.Versions = append(d.Versions, vi)
		}
		if it.Kind == KindFork {
			d.ForkWarning = ForkWarning
		}
	}
	if it.Official {
		if plan, err := s.InstallPlan(id); err == nil {
			d.Plan = plan
		}
	}
	return d, nil
}

// UseFork makes a store's version of a module the one this server uses: the choice a fork needs,
// with its warning, and then the newest version that fits, which also has its own signature and
// manifest to pass. Without confirm it answers *ErrNeedsConfirm and changes nothing. seen is the
// fingerprint the admin was shown, when the page sends it: the store may have named another key
// since, and that one wasn't agreed to.
func (s *Stores) UseFork(store, id, by string, confirm bool, seen string, accept *OverrideAccept) error {
	if why := ForkRefusal(); why != "" {
		return errors.New(why)
	}
	e := s.snapshot(store)
	switch {
	case e == nil:
		return ErrUnknownStore
	case !e.Enabled:
		return errors.New("that store is turned off")
	case e.cat == nil:
		return errors.New("that store's list of modules hasn't been read")
	case e.Problem != nil && e.Problem.Kind == FailKey:
		return errors.New("the signing key has changed: nothing can be installed from this store")
	}
	mod := e.cat.Find(id)
	if mod == nil {
		return ErrUnknown
	}
	if why := noFork[id]; why != "" {
		return errors.New(why)
	}
	known := s.knownModules()
	if !known[id] {
		return errors.New("new kinds of module are still in development, so this server can't install one yet")
	}
	key := signingKeyOf(e, mod)
	k, err := parseSourceKey(key)
	if err != nil {
		return err
	}
	if !confirm {
		return &ErrNeedsConfirm{Warning: ForkWarning + " The key's fingerprint is " + Fingerprint(k) + "."}
	}
	if seen != "" && seen != Fingerprint(k) {
		return errors.New("the store has named a different signing key since you were asked, so nothing changed. Look at its page again")
	}
	if err := forkGoAhead(id, accept); err != nil {
		return err
	}
	v, fit := s.offer(mod)
	if v == nil || !fit.OK {
		return errors.New(fit.Why)
	}
	src := &Source{Repo: mod.Repo, Key: base64.StdEncoding.EncodeToString(k), Store: store, AddedAt: time.Now().UnixMilli(), AddedBy: by}
	if err := s.m.useStoreSource(id, src, "a version from "+hostOf(e.URL)+", key "+Fingerprint(k)); err != nil {
		return err
	}
	s.applyFork(store)
	return s.m.InstallVersion(id, v.Version, true)
}

// applyFork tells the manager what a store now offers for the modules that use it.
func (s *Stores) applyFork(store string) {
	e := s.snapshot(store)
	if e == nil || s.m == nil {
		return
	}
	if !e.Enabled {
		s.m.clearStoreListing(store)
		return
	}
	if e.cat == nil {
		return
	}
	s.m.applyStoreListing(store, e.cat, e.URL, newStoreFetcher(s.cfg.Transport, e.Private))
}

// The most a picture may be, as in the catalogue's own checks, and the most of them kept for one
// store: a catalogue can list thousands, and new ones with every serial.
const (
	maxMediaIcon  = 256 << 10
	maxMediaShot  = 2 << 20
	maxStoreMedia = 64 << 20
)

// keepMedia writes a fetched picture, if there's room for it in this store's share of the disk.
func (s *Stores) keepMedia(path string, b []byte) error {
	s.mediaMu.Lock()
	defer s.mediaMu.Unlock()
	used := int64(len(b))
	files, _ := os.ReadDir(filepath.Dir(path))
	for _, f := range files {
		if i, err := f.Info(); err == nil {
			used += i.Size()
		}
	}
	if used > maxStoreMedia {
		return errors.New("this store has more pictures than a server keeps for one store")
	}
	return writeAtomic(path, b)
}

// pruneMedia removes the pictures a store's list no longer names. Call with s.mu held.
func (s *Stores) pruneMedia(e *storeEntry) {
	listed := map[string]bool{}
	for i := range e.cat.Modules {
		mod := &e.cat.Modules[i]
		if mod.Icon != nil {
			listed[mod.Icon.SHA256] = true
		}
		for j := range mod.Screenshots {
			listed[mod.Screenshots[j].SHA256] = true
		}
	}
	s.mediaMu.Lock()
	defer s.mediaMu.Unlock()
	folder := filepath.Join(s.folder(e.ID), "media")
	files, _ := os.ReadDir(folder)
	for _, f := range files {
		if !listed[f.Name()] {
			_ = os.Remove(filepath.Join(folder, f.Name()))
		}
	}
}

var mediaHashRe = regexp.MustCompile(`^[0-9a-f]{64}$`)

// Media serves a picture a catalogue lists: only one it lists, only of the kinds a browser can
// be trusted to read as pictures, and checked against its size and hash when it arrives. Kept
// once fetched, so a page never asks anyone else for it.
func (s *Stores) Media(ctx context.Context, store, sha string) (path, contentType string, err error) {
	if !mediaHashRe.MatchString(sha) {
		return "", "", ErrUnknown
	}
	var file *wittymodule.CatalogFile
	var base string
	var limit int64
	var small func(ctx context.Context, raw string, limit int64) ([]byte, error)
	find := func(c *wittymodule.Catalog) {
		for i := range c.Modules {
			mod := &c.Modules[i]
			if mod.Icon != nil && mod.Icon.SHA256 == sha {
				file, limit = mod.Icon, maxMediaIcon
				return
			}
			for j := range mod.Screenshots {
				if mod.Screenshots[j].SHA256 == sha {
					file, limit = &mod.Screenshots[j], maxMediaShot
					return
				}
			}
		}
	}
	folder := filepath.Join(s.cfg.Dir, storesDir, store)
	if store == OfficialStore {
		cat, from := s.m.listedCatalog()
		if cat == nil {
			return "", "", ErrUnknown
		}
		find(cat)
		base, small = from, s.m.small
	} else {
		e := s.snapshot(store)
		if e == nil || e.cat == nil || !e.Enabled {
			return "", "", ErrUnknown
		}
		find(e.cat)
		base, small = e.URL, s.fetcher(e).small
	}
	if file == nil {
		return "", "", ErrUnknown
	}
	path = filepath.Join(folder, "media", sha)
	b, err := os.ReadFile(path)
	if err != nil || sum(b) != sha {
		ref, rerr := wittymodule.ResolveCatalogURL(base, file.URL)
		if rerr != nil {
			return "", "", rerr
		}
		if file.Size > limit {
			return "", "", errors.New("the picture is larger than a catalogue may list")
		}
		b, err = small(ctx, ref, file.Size)
		if err != nil {
			return "", "", err
		}
		if int64(len(b)) != file.Size || sum(b) != sha {
			return "", "", errors.New("the picture doesn't match what the catalogue says")
		}
		if err := s.keepMedia(path, b); err != nil {
			return "", "", err
		}
	}
	cfg, format, err := image.DecodeConfig(bytes.NewReader(b))
	if err != nil || cfg.Width < 1 || cfg.Height < 1 || cfg.Width > 8192 || cfg.Height > 8192 {
		_ = os.Remove(path)
		return "", "", errors.New("that isn't a picture this server will show")
	}
	switch format {
	case "png":
		contentType = "image/png"
	case "jpeg":
		contentType = "image/jpeg"
	default:
		_ = os.Remove(path)
		return "", "", errors.New("that isn't a picture this server will show")
	}
	return path, contentType, nil
}
