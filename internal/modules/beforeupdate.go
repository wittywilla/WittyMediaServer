// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"sort"
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"github.com/wittywilla/wittymodule"
)

// Before a server update, the admin sees which modules the new version will turn off because they
// were made for this one, and whether a version made for the new one is ready. It's the one place
// an admin learns of a missing module before it's too late (MODULE-API-0.9.md, section 3).

// UpdateImpact is one module the next server turns off until it's updated.
type UpdateImpact struct {
	ID    string `json:"id"`
	Name  string `json:"name"`
	From  string `json:"from"`         // the version in use now
	To    string `json:"to,omitempty"` // the newest version made for the next server, when one is known
	Ready bool   `json:"ready"`
	Line  string `json:"line"` // "WittyPlay 0.7.20 → 0.8.0", or "WittyTuner 0.5.1: not ready yet"
}

// BeforeUpdate is the "Before you update" list, in the words people see.
type BeforeUpdate struct {
	Next    string         `json:"next"`
	Title   string         `json:"title"`
	Message string         `json:"message"`
	Modules []UpdateImpact `json:"modules"`
	// AllReady: every one has a version made for the next server. Button is the main button's
	// words: "Update everything", or "Update anyway" when some aren't ready.
	AllReady bool   `json:"allReady"`
	Button   string `json:"button"`
	NotNow   string `json:"notNow"`
}

// BeforeUpdate lists the modules in use that a server of version next would turn off. Nil when
// there are none, or next can't be compared. It reads what is known, without going online.
func (m *Manager) BeforeUpdate(next string) *BeforeUpdate {
	if !wittymodule.Valid(next) {
		return nil
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	var out []UpdateImpact
	for _, id := range m.order {
		e := m.mods[id]
		if e == nil || e.dir == "" || !updatable(e.man) || !madeForOlder(e.man, next) {
			continue
		}
		m.loadFeed(id, e)
		it := UpdateImpact{ID: id, Name: e.builtin.Name, From: e.man.Version}
		if to := m.newestFor(e, next); to != "" {
			it.To, it.Ready = to, true
			it.Line = it.Name + " " + it.From + " → " + to
		} else {
			it.Line = i18n.F("{name} {version}: not ready yet", "name", it.Name, "version", it.From)
		}
		out = append(out, it)
	}
	if len(out) == 0 {
		return nil
	}
	sort.SliceStable(out, func(i, j int) bool { return out[i].Ready && !out[j].Ready })
	b := &BeforeUpdate{Next: next, Modules: out, AllReady: true, Title: i18n.T("Before you update"), NotNow: i18n.T("Not now")}
	for _, it := range out {
		b.AllReady = b.AllReady && it.Ready
	}
	if b.AllReady {
		b.Message = i18n.T("These modules will be turned off until they're updated. Updates for all of them are ready, and you'll be asked to install them as soon as the server has restarted:")
		b.Button = i18n.T("Update everything")
	} else {
		b.Message = i18n.F("These modules will be turned off until they're updated. Some have no version for WittyMediaServer {series} yet: they stay off, with nothing they saved lost, until there is one.",
			"series", serverSeries(next))
		b.Button = i18n.T("Update anyway")
	}
	return b
}

// newestFor is the newest known version of a module that a server of version next would run, not
// withdrawn, or "". Call with m.mu held.
func (m *Manager) newestFor(e *entry, next string) string {
	best := ""
	for ver, k := range e.known {
		if k.man == nil || supports(k.man, next) != nil || e.state.Withdrawn.Find(ver) != nil {
			continue
		}
		if wittymodule.Prerelease(ver) && !wittymodule.Prerelease(next) {
			continue
		}
		if best == "" || wittymodule.Compare(ver, best) > 0 {
			best = ver
		}
	}
	return strings.TrimSpace(best)
}
