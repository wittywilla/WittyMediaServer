// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"slices"

	"github.com/wittywilla/wittymediaserver/internal/channels/madelogo"
)

// Made logos: a channel with no logo of its own wears one WittyTV draws for it (package
// madelogo), chosen by what the channel plays. The owner's own upload, and a logo they
// picked from the logo service, always come first; Look.LogoKind "none" means no logo at all.

// MadeLogoSetting: whether made logos carry the channel's name ("1", the default) or are
// the emblem alone ("0"). WittyTV's own setting, in its settings page.
const MadeLogoSetting = "tvMadeLogoName"

// LogoTheme is the kind of channel this is, for its made logo: how WittyTV's suggestions
// make channels (Suggest), told back from the definition, so a channel made by hand that
// plays the same things gets the same kind.
func (c *Channel) LogoTheme() madelogo.Theme {
	d := &c.Definition
	r := &d.Rules
	switch {
	case d.Clone != nil || d.Mode == "clone":
		return madelogo.Theme{Kind: "clone"}
	case r.onlyClips():
		return madelogo.Theme{Kind: "discs"}
	}
	if dec := r.decade(); dec > 0 {
		return madelogo.Theme{Kind: "era", Decade: dec}
	}
	if len(r.Networks) == 1 {
		switch {
		case d.Mode == "timetable":
			return madelogo.Theme{Kind: "as-aired"}
		case d.Mode == "rules" && len(d.Blocks) >= 2:
			return madelogo.Theme{Kind: "dayparts"}
		}
		return madelogo.Theme{Kind: "network"}
	}
	if len(r.Shows) == 1 {
		return madelogo.Theme{Kind: "marathon"}
	}
	if d.saturdayMorning() {
		return madelogo.Theme{Kind: "saturday"}
	}
	for _, g := range r.Genres {
		if k := madelogo.GenreKind(g); k != "genre" {
			return madelogo.Theme{Kind: k}
		}
	}
	switch {
	case len(r.Genres) > 0:
		return madelogo.Theme{Kind: "genre"}
	case r.MaxAge != nil && *r.MaxAge <= 12:
		return madelogo.Theme{Kind: "kids"}
	case len(r.Studios) > 0:
		return madelogo.Theme{Kind: "studio"}
	case len(r.Collections) > 0 || len(r.Items) > 0 || len(r.Shows) > 1:
		return madelogo.Theme{Kind: "collection"}
	}
	if len(r.Kinds) > 0 {
		films, discs := true, true
		for _, k := range r.Kinds {
			films = films && (k == "movies" || k == "discs")
			discs = discs && k == "discs"
		}
		switch {
		case discs:
			return madelogo.Theme{Kind: "discs"}
		case films:
			return madelogo.Theme{Kind: "movies"}
		}
	}
	if len(r.Libraries) > 0 {
		return madelogo.Theme{Kind: "library"}
	}
	return madelogo.Theme{Kind: "general"}
}

// decade is the one decade the rules keep to, if they keep to one: 1980 for the 1980s.
func (r *Rules) decade() int {
	switch {
	case len(r.Decades) == 1:
		return r.Decades[0]
	case r.YearFrom > 0 && r.YearTo > 0 && r.YearFrom/10 == r.YearTo/10:
		return r.YearFrom / 10 * 10
	}
	return 0
}

// saturdayMorning: a children's block at the weekend before noon, as the Saturday Morning
// suggestion has.
func (d *Definition) saturdayMorning() bool {
	for _, b := range d.Blocks {
		if !slices.Contains(b.Days, 6) || b.Start >= "12:00" {
			continue
		}
		rules := &d.Rules
		if b.Rules != nil {
			rules = b.Rules
		}
		for _, g := range rules.Genres {
			if k := madelogo.GenreKind(g); k == "kids" || k == "animation" {
				return true
			}
		}
	}
	return false
}

// MadeLogo is the design of the logo WittyTV draws for this channel, and whether it has
// one: not when the owner said the channel has no logo.
func (c *Channel) MadeLogo() (madelogo.Design, bool) {
	if c.Look.LogoKind == "none" {
		return madelogo.Design{}, false
	}
	return madelogo.Pick(c.LogoTheme(), c.ID), true
}
