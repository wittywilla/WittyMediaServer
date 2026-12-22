// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/wittywilla/wittymodule"
	"github.com/wittywilla/wittymodule/host"
)

// The module API this server speaks: 7, and only 7, from 0.9.5-alpha (docs/MODULES-API5.md has what
// API 5 added, which API 6 and 7 keep; API 7's extension points and shared features are
// WittyModule's docs/EXTENSION-POINTS.md and features.go and extensions.go here). The numbers are the server's own: it decides what it takes, and
// the published wittymodule a server is built with may be older than the contract here (a test
// keeps wittymodule's from getting ahead of these). A module built for an older server is turned
// off, its data kept, until it's updated.
//
// A module of API 5 and later owns its whole feature: a version carries integration.json, saying
// which routes it answers, what its web bundle adds, its data and its lifecycle. A version built
// for another API isn't taken.
const (
	API    = 7
	MinAPI = 7
)

// A module of API 5 says what it adds to this server in integration.json (wittymodule
// Integration): its routes, what its web bundle adds to the web app, its data and its
// lifecycle. The server reads it from the version's folder, checks it before the version is
// used, and applies it while the version is in use (docs/MODULES-API5.md).

// Offers is what this server offers a module, host feature by host feature: the versions a
// module's integration.json ranges are checked against.
func Offers() map[string]int {
	return map[string]int{
		wittymodule.HostHTTP:     1,
		wittymodule.HostWeb:      WebHostVersion,
		wittymodule.HostAPI:      HostAPIVersion,
		wittymodule.HostExt:      ExtVersion,
		wittymodule.HostFeatures: FeaturesVersion,
	}
}

// HostAPIVersion is the host API this server offers: 2 since scan hooks (PATCH /items/{id},
// POST /libraries/{id}/scan); 3 since shared features (GET /features/{name}, POST
// /features/{name}/{call}).
const HostAPIVersion = 3

// WebHostVersion is the web app's host object a bundle is given: 6 since shared features
// (host.features).
const WebHostVersion = 6

// ExtVersion is the extension points this server offers (integration.json extends): 1 has menus,
// actions, player controls and jobs.
const ExtVersion = 1

// FeaturesVersion is the shared-feature registry (provides, uses): 1.
const FeaturesVersion = 1

// ReservedPaths are the first parts of /api/modules/{id}/... that are the server's own, which a
// module's route can't start with.
var ReservedPaths = []string{"install", "rollback", "versions", "pin", "autoupdate", "latest", "source",
	"icon", "notices", "add", "remove", "enable", "disable", "web", "failed", "pending", "override", "check", "secrets"}

// readIntegration reads and checks a version's integration.json: nil and no error when it has
// none and needn't.
func (m *Manager) readIntegration(dir string, man *wittymodule.Manifest) (*wittymodule.Integration, error) {
	b, err := os.ReadFile(filepath.Join(dir, wittymodule.IntegrationFile))
	if errors.Is(err, fs.ErrNotExist) {
		if man.NeedsIntegration() {
			return nil, fmt.Errorf("it has no %s, which says what a module adds to a server", wittymodule.IntegrationFile)
		}
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	in, err := wittymodule.ParseIntegration(b)
	if err != nil {
		return nil, err
	}
	if err := in.Validate(man); err != nil {
		return nil, fmt.Errorf("its %s doesn't pass the checks: %s", wittymodule.IntegrationFile, firstLines(err.Error(), 3))
	}
	if err := host.Needs(in, Offers()); err != nil {
		return nil, fmt.Errorf("this server is too old or too new for it: %w", err)
	}
	for _, r := range in.HTTP {
		first, _, _ := strings.Cut(strings.TrimPrefix(r.Path, "/"), "/")
		for _, res := range ReservedPaths {
			if first == res {
				return nil, fmt.Errorf("its route %s starts with %q, which is the server's own", r.Path, res)
			}
		}
	}
	if m.cfg.IntegrationCheck != nil {
		if err := m.cfg.IntegrationCheck(man.ID, in); err != nil {
			return nil, err
		}
	}
	return in, nil
}

func firstLines(s string, n int) string {
	lines := strings.SplitN(s, "\n", n+1)
	if len(lines) > n {
		lines = lines[:n]
	}
	return strings.Join(lines, "; ")
}

// InUse is a module's integration while one of its versions is in use.
type InUse struct {
	ID          string
	Name        string
	Version     string
	Integration *wittymodule.Integration
}

// Integrations are the integrations of the modules in use and turned on, in module order, and a
// number that changes whenever the versions in use may have, so a caller can keep what it makes
// of them.
func (m *Manager) Integrations() ([]InUse, uint64) {
	m.mu.Lock()
	defer m.mu.Unlock()
	var out []InUse
	blocked := m.featuresLocked().blocked
	for _, id := range m.order {
		e := m.mods[id]
		if _, out := blocked[id]; out {
			continue
		}
		if e.integ != nil && e.dir != "" && !e.state.Disabled {
			out = append(out, InUse{ID: id, Name: e.man.Name, Version: e.man.Version, Integration: e.integ})
		}
	}
	return out, m.useGen
}

// Integration is one module's integration in use, nil when it has none: a module with none in
// use (absent, turned off, or a version older than API 5) is the server's own copy's to answer.
func (m *Manager) Integration(id string) *wittymodule.Integration {
	m.mu.Lock()
	defer m.mu.Unlock()
	if e := m.mods[id]; e != nil && e.dir != "" && !e.state.Disabled {
		if _, out := m.featuresLocked().blocked[id]; out {
			return nil
		}
		return e.integ
	}
	return nil
}

// ScanBy is the module that scans a kind of library (integration.json's scan part).
type ScanBy struct {
	ID, Name, Version string
	Part              wittymodule.ScanPart
	// On: a version of it that scans the kind is in use and turned on. Without one, Part is
	// empty and the kind's items are kept as they are, unless the server scans it itself.
	On bool
}

// ScanModule is the module whose version in use scans this kind of library. With none in use,
// it's a module known to bring libraries of the kind (off or not installed), so a scan can
// say which one is missing; false when no module is known for the kind at all.
func (m *Manager) ScanModule(kind string) (ScanBy, bool) {
	m.mu.Lock()
	defer m.mu.Unlock()
	for _, id := range m.order {
		e := m.mods[id]
		if e.integ == nil || e.integ.Scan == nil || !slices.Contains(e.integ.Scan.LibraryKinds, kind) || e.dir == "" || !e.on() {
			continue
		}
		return ScanBy{ID: id, Name: e.man.Name, Version: e.man.Version, Part: *e.integ.Scan, On: true}, true
	}
	for _, id := range m.order {
		e := m.mods[id]
		if e.builtin != nil && slices.Contains(e.builtin.Libraries, kind) {
			return ScanBy{ID: id, Name: e.builtin.Name}, true
		}
	}
	return ScanBy{}, false
}

// Known says whether this server knows a module of this ID, installed or not.
func (m *Manager) Known(id string) bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.mods[id] != nil
}

// Name is a module's name, for an app to show; its ID when it has none.
func (m *Manager) Name(id string) string {
	m.mu.Lock()
	defer m.mu.Unlock()
	if e := m.mods[id]; e != nil && e.man != nil && e.man.Name != "" {
		return e.man.Name
	}
	return id
}
