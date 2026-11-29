// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"strings"

	"github.com/wittywilla/wittymediaserver/internal/i18n"
	"github.com/wittywilla/wittymodule"
)

// A module made for an older server is turned off, never deleted: its data folder and its rows
// stay, so the update picks them up. These are the words people see for it, the same on every
// app (the server sends them): one title, one sentence, one main action.

// NeedsUpdate is a module whose installed version was made for an older server.
type NeedsUpdate struct {
	// Kind is "needs-update" when a version made for this server is known, and "not-ready"
	// when there isn't one yet (FitNeedsUpdate, FitNotReady).
	Kind    string `json:"kind"`
	Version string `json:"version"`          // the version installed, turned off
	Update  string `json:"update,omitempty"` // the version made for this server, when there is one
	Title   string `json:"title"`
	Message string `json:"message"`
	// Action is the main button: "update" (Update {name}) or "check" (Check again).
	Action string `json:"action"`
	Button string `json:"button"`
	// AskAdmin is what someone who doesn't run the server sees in place of the button.
	AskAdmin string `json:"askAdmin"`
}

// BlockedVersion is a version this server took out of use because it kept failing.
type BlockedVersion struct {
	Version string `json:"version"`
	Why     string `json:"why"`
}

// NeedsUpdateFor says it, for a module named name whose installed version is version. latest is
// the newest version made for this server, if any is known.
func NeedsUpdateFor(name, version string, latest *Offer) *NeedsUpdate {
	n := &NeedsUpdate{Version: version,
		AskAdmin: i18n.F("Ask whoever runs this server to update {name}.", "name", name)}
	if latest != nil {
		n.Kind, n.Update, n.Action = FitNeedsUpdate, latest.Version, ActionUpdate
		n.Title = i18n.F("{name} needs an update", "name", name)
		n.Message = i18n.F("The version you have ({version}) was made for an older WittyMediaServer, so it's turned off. Version {update} is made for this server.",
			"version", version, "update", latest.Version)
		n.Button = i18n.F("Update {name}", "name", name)
		return n
	}
	n.Kind, n.Action = FitNotReady, ActionCheck
	n.Title = i18n.F("{name} isn't ready for this server yet", "name", name)
	n.Message = i18n.F("The version you have ({version}) was made for an older WittyMediaServer, so it's turned off. Nothing you've saved in it is lost. It will be back as soon as a version for this server is out: you'll get a notification.",
		"version", version)
	n.Button = i18n.T("Check again")
	return n
}

// serverSeries is this server's series as people say it: "0.9" for 0.9.0-alpha.
func serverSeries(server string) string {
	v := strings.TrimPrefix(server, "v")
	if i := strings.IndexAny(v, "-+"); i >= 0 {
		v = v[:i]
	}
	if p := strings.Split(v, "."); len(p) >= 2 {
		return p[0] + "." + p[1]
	}
	return v
}

// policyWords is the module policy for a server of this version, the same everywhere it is shown.
func policyWords(server string) string {
	if !wittymodule.Valid(server) {
		server = wittymodule.FirstServer
	}
	return i18n.F("Modules have to be made for this version of WittyMediaServer ({series}). One made for an older version is turned off until it's updated; nothing it saved is lost.",
		"series", serverSeries(server))
}
