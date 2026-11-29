// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package whatsnew holds the cards of post-update setup's What's new step: one file per minor
// release (<major>.<minor>.json), shipped inside the server. A minor with no file has no cards,
// and when no minor in an update has any, the step is left out (docs/whatsnew/README.md).
package whatsnew

import (
	"embed"
	"encoding/json"
	"sort"
	"strconv"
	"strings"
)

//go:embed *.json
var files embed.FS

// Card is one feature on the What's new step.
type Card struct {
	ID    string `json:"id"`
	Title string `json:"title"`
	Body  string `json:"body"`
	// Link is a page of the web app ("/settings/modules") that a "Show me" button opens.
	Link      string `json:"link,omitempty"`
	LinkLabel string `json:"linkLabel,omitempty"`
	// Image is a picture under the web app's own files, never an outside address.
	Image string `json:"image,omitempty"`
	// Version is the minor the card came with ("0.9"), filled in here.
	Version string `json:"version"`
}

type release struct {
	Version string `json:"version"`
	Cards   []Card `json:"cards"`
}

// MaxCards is how many cards an update shows at most, however many minors it skipped.
const MaxCards = 10

// Minor reads "0.9.0-alpha" (or "0.9") as its major and minor; ok is false for anything else
// ("dev", "").
func Minor(v string) (major, minor int, ok bool) {
	v = strings.TrimPrefix(strings.TrimSpace(v), "v")
	if i := strings.IndexAny(v, "-+"); i >= 0 {
		v = v[:i]
	}
	parts := strings.Split(v, ".")
	if len(parts) < 2 {
		return 0, 0, false
	}
	a, err1 := strconv.Atoi(parts[0])
	b, err2 := strconv.Atoi(parts[1])
	if err1 != nil || err2 != nil || a < 0 || b < 0 {
		return 0, 0, false
	}
	return a, b, true
}

// Between is the cards of every minor after from up to and including to, newest first, at most
// MaxCards. from may be "" (an update from before this file existed): then only to's own cards.
func Between(from, to string) []Card {
	tMaj, tMin, ok := Minor(to)
	if !ok {
		return nil
	}
	fMaj, fMin, fok := Minor(from)
	if !fok {
		fMaj, fMin = tMaj, tMin-1
	}
	entries, err := files.ReadDir(".")
	if err != nil {
		return nil
	}
	var rels []release
	for _, e := range entries {
		b, err := files.ReadFile(e.Name())
		if err != nil {
			continue
		}
		var r release
		if json.Unmarshal(b, &r) != nil {
			continue
		}
		maj, mn, ok := Minor(r.Version)
		// After from, up to and including to.
		if !ok || order(maj, mn, fMaj, fMin) <= 0 || order(maj, mn, tMaj, tMin) > 0 {
			continue
		}
		rels = append(rels, r)
	}
	sort.Slice(rels, func(i, j int) bool {
		ai, bi, _ := Minor(rels[i].Version)
		aj, bj, _ := Minor(rels[j].Version)
		return order(ai, bi, aj, bj) > 0
	})
	out := []Card{}
	for _, r := range rels {
		for _, c := range r.Cards {
			if len(out) == MaxCards {
				return out
			}
			c.Version = r.Version
			out = append(out, c)
		}
	}
	return out
}

// order compares minor a.b with c.d: -1 if older, 0 if the same, 1 if newer.
func order(a, b, c, d int) int {
	switch {
	case a != c:
		return cmpInt(a, c)
	default:
		return cmpInt(b, d)
	}
}

func cmpInt(x, y int) int {
	switch {
	case x < y:
		return -1
	case x > y:
		return 1
	}
	return 0
}
