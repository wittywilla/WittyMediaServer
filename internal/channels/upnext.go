// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import "context"

// "Coming up next": when the banner shows over a programme. The What's next screen is
// placed by the schedule itself (see play and RoleNext).

// bannerTail is how long before a programme's own end the banner near the end goes
// away: it shows over the last minutes, as the credits start, not over the last frame.
const bannerTail = 30

// BannerTimes are when the "Up next" banner starts over a programme, as Unix seconds,
// in order. cur is the programme as the guide tells it (GuideNow), list the schedule
// that covers it. Times are in the programme itself, never in a break inside it: what
// is said is "after this", so it's said over this. A programme too short to carry a
// banner gets none. credits is how far into the title its end credits start, where that
// is known (0 = not known): the banner near the end then shows as they start, rather
// than a guess at the last minute.
func BannerTimes(u UpNext, list []Programme, cur *Programme, credits int64) []int64 {
	if cur == nil || cur.Kind != KindShow || u.Banner == "" || u.Banner == BannerOff {
		return nil
	}
	// The stretches of this programme, in order: breaks may sit between them.
	var parts []Programme
	var total int64
	for _, p := range list {
		if p.Kind != KindShow || p.ItemID != cur.ItemID || p.Start < cur.Start || p.Start >= cur.End {
			continue
		}
		parts = append(parts, p)
		total += p.End - p.Start
	}
	sec := u.BannerLen()
	// at turns a moment of the programme (seconds into what plays of it) into a time.
	at := func(off int64) int64 {
		for _, p := range parts {
			if n := p.End - p.Start; off < n {
				return p.Start + off
			} else {
				off -= n
			}
		}
		return -1
	}
	var out []int64
	if (u.Banner == BannerMiddle || u.Banner == BannerBoth) && total >= 5*60 {
		out = append(out, at(total/2-sec/2))
	}
	if u.Banner == BannerEnd || u.Banner == BannerBoth {
		switch {
		case credits > 60 && credits+creditsLead+sec <= total:
			out = append(out, at(credits+creditsLead))
		case total >= 2*sec+bannerTail+60:
			out = append(out, at(total-bannerTail-sec))
		}
	}
	return out
}

// creditsLead: the banner over the credits waits this long into them, so it doesn't land on
// the last frame of the story.
const creditsLead = 3

// CreditsSpan is when a programme's end credits play, as Unix seconds, from credits (how
// far into the title they start) to the end of the programme's last stretch; ok is false
// when they aren't known, or were cut to keep to the timetable.
func CreditsSpan(list []Programme, cur *Programme, credits int64) (from, to int64, ok bool) {
	if cur == nil || cur.Kind != KindShow || credits <= 60 {
		return 0, 0, false
	}
	for _, p := range list {
		if p.Kind != KindShow || p.ItemID != cur.ItemID || p.Start < cur.Start || p.Start >= cur.End {
			continue
		}
		n := p.End - p.Start
		if credits >= p.Offset && credits < p.Offset+n {
			from = p.Start + credits - p.Offset
		}
		to = p.End
	}
	return from, to, from > 0 && to-from >= 10
}

// ResolveUpNext is the "coming up next" a channel uses: its own, or else def, the
// server's default.
func (d *Definition) ResolveUpNext(def UpNext) UpNext {
	if d.Bumpers.UpNext != nil {
		return *d.Bumpers.UpNext
	}
	return def
}

// UpNextSetting is the server's default "coming up next", as JSON ("" = DefaultUpNext).
const UpNextSetting = "tvUpNext"

// UpNextDefault is the server's default "coming up next".
func (s *Store) UpNextDefault(ctx context.Context) UpNext {
	u, err := ParseUpNext(s.DB.GetSetting(ctx, UpNextSetting, ""))
	if err != nil {
		return DefaultUpNext
	}
	return u
}

// planned is the definition a channel's schedule is made from: its own, with the
// server's default "coming up next" filled in when it follows that.
func (s *Store) planned(ctx context.Context, c *Channel) *Definition {
	d := c.Definition
	if d.Bumpers.UpNext == nil {
		u := s.UpNextDefault(ctx)
		d.Bumpers.UpNext = &u
	}
	return &d
}

// RebuildDefaultFollowers rebuilds every channel that follows the server's default "coming
// up next", after a change to it, from after what is on now.
func (s *Store) RebuildDefaultFollowers(ctx context.Context) error {
	list, err := s.List(ctx)
	if err != nil {
		return err
	}
	for _, c := range list {
		if c.Definition.Bumpers.UpNext == nil {
			if err := s.Rebuild(ctx, c.ID, false); err != nil {
				return err
			}
		}
	}
	return nil
}
