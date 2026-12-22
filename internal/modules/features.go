// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"fmt"
	"slices"

	"github.com/wittywilla/wittymodule"
)

// The shared-feature registry (module API 7, WittyModule docs/EXTENSION-POINTS.md). A module
// offers features by name and version (integration.json provides) and uses others' by name and
// range (uses). The registry is worked out from the modules in use and turned on, every time
// they change, and decides two things:
//
//   - one provider per name: where two modules offer the same feature, the first in module order
//     keeps it and the other isn't used, with the reason, until an administrator turns one off;
//   - a module that uses a feature without "optional" isn't used while no module in use offers
//     it at a version in its range, with the reason. That can take a module out that another
//     one needed in turn, so it is worked out until nothing changes.
//
// A module the registry leaves out has nothing in use: no routes, screens, extension points or
// host calls, exactly as if it were turned off, and it comes back by itself once what it needs is
// there.

// FeatureInUse is a shared feature in use: its name and version, and the module offering it.
type FeatureInUse struct {
	Name    string   `json:"name"`
	Version string   `json:"version"`
	Module  string   `json:"module"`
	Calls   []string `json:"calls,omitempty"`
	Web     bool     `json:"web,omitempty"`
	Label   string   `json:"label,omitempty"`
	// UsedBy are the modules in use that use it.
	UsedBy []string `json:"usedBy,omitempty"`
}

// featureState is the registry for one set of modules in use.
type featureState struct {
	offers  map[string]FeatureInUse
	blocked map[string]string // module → why it isn't used
}

// candidate is a module in use and turned on, before the registry has had its say.
type candidate struct {
	id   string
	name string
	in   *wittymodule.Integration
}

// resolveFeatures works out the registry for modules in use, in module order.
func resolveFeatures(cands []candidate) featureState {
	st := featureState{blocked: map[string]string{}}
	names := map[string]string{}
	for _, c := range cands {
		names[c.id] = c.name
	}
	for {
		st.offers = map[string]FeatureInUse{}
		for _, c := range cands {
			if _, out := st.blocked[c.id]; out {
				continue
			}
			for _, p := range c.in.Provides {
				if prev, ok := st.offers[p.Name]; ok && prev.Module != c.id {
					st.blocked[c.id] = fmt.Sprintf("%s offers %s, and so does %s. Only one module can offer a feature: turn one of them off.",
						c.name, p.Name, names[prev.Module])
					break
				}
				st.offers[p.Name] = FeatureInUse{Name: p.Name, Version: p.Version, Module: c.id, Calls: p.Calls, Web: p.Web, Label: p.Label}
			}
		}
		// A module blocked as a second provider may have put some of its features in before it
		// was found out.
		for n, f := range st.offers {
			if _, out := st.blocked[f.Module]; out {
				delete(st.offers, n)
			}
		}
		changed := false
		for _, c := range cands {
			if _, out := st.blocked[c.id]; out {
				continue
			}
			for _, u := range c.in.Uses {
				f, ok := st.offers[u.Name]
				if u.Optional || (ok && wittymodule.FeatureInRange(f.Version, u.Range)) {
					continue
				}
				if ok {
					st.blocked[c.id] = fmt.Sprintf("%s needs %s %s, and %s offers %s.", c.name, u.Name, u.Range, names[f.Module], f.Version)
				} else {
					st.blocked[c.id] = fmt.Sprintf("%s needs %s %s, which no module in use offers.", c.name, u.Name, u.Range)
				}
				changed = true
				break
			}
		}
		if !changed {
			break
		}
	}
	for _, c := range cands {
		if _, out := st.blocked[c.id]; out {
			continue
		}
		for _, u := range c.in.Uses {
			if f, ok := st.offers[u.Name]; ok && wittymodule.FeatureInRange(f.Version, u.Range) {
				f.UsedBy = append(f.UsedBy, c.id)
				st.offers[u.Name] = f
			}
		}
	}
	return st
}

// features is the registry for the modules in use now. m.mu is held.
func (m *Manager) featuresLocked() featureState {
	if m.featGen == m.useGen+1 && m.feat.offers != nil {
		return m.feat
	}
	var cands []candidate
	for _, id := range m.order {
		e := m.mods[id]
		if e.integ != nil && e.dir != "" && !e.state.Disabled {
			cands = append(cands, candidate{id: id, name: e.man.Name, in: e.integ})
		}
	}
	m.feat, m.featGen = resolveFeatures(cands), m.useGen+1
	return m.feat
}

// Features are the shared features in use, by name, and the modules the registry leaves out,
// with why.
func (m *Manager) Features() ([]FeatureInUse, map[string]string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	st := m.featuresLocked()
	out := make([]FeatureInUse, 0, len(st.offers))
	for _, f := range st.offers {
		out = append(out, f)
	}
	slices.SortFunc(out, func(a, b FeatureInUse) int {
		switch {
		case a.Name < b.Name:
			return -1
		case a.Name > b.Name:
			return 1
		}
		return 0
	})
	blocked := make(map[string]string, len(st.blocked))
	for k, v := range st.blocked {
		blocked[k] = v
	}
	return out, blocked
}

// Feature is the module offering a shared feature to the module caller, when caller uses it
// and the version in use is in caller's range. The error says what's missing, in words.
func (m *Manager) Feature(caller, name string) (FeatureInUse, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	st := m.featuresLocked()
	if why, out := st.blocked[caller]; out {
		return FeatureInUse{}, fmt.Errorf("%s", why)
	}
	e := m.mods[caller]
	if e == nil || e.integ == nil {
		return FeatureInUse{}, fmt.Errorf("%s isn't in use", caller)
	}
	i := slices.IndexFunc(e.integ.Uses, func(u wittymodule.FeatureUse) bool { return u.Name == name })
	if i < 0 {
		return FeatureInUse{}, &FeatureError{NotUsed: true, Text: fmt.Sprintf("%s doesn't say it uses %s (integration.json uses)", e.man.Name, name)}
	}
	f, ok := st.offers[name]
	if !ok || !wittymodule.FeatureInRange(f.Version, e.integ.Uses[i].Range) {
		return FeatureInUse{}, &FeatureError{Text: fmt.Sprintf("no module in use offers %s %s", name, e.integ.Uses[i].Range)}
	}
	return f, nil
}

// FeatureError is a refused feature: one the caller doesn't use (NotUsed), or one not there.
type FeatureError struct {
	NotUsed bool
	Text    string
}

func (e *FeatureError) Error() string { return e.Text }
