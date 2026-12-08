// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"errors"
	"slices"
	"strconv"
	"strings"
)

// NewChannelAds is how commercials are set on a channel when it is made: the owner's
// default in WittyTV's settings, so that a new channel has its breaks from the start
// instead of each one being set by hand.
type NewChannelAds struct {
	// On: new channels get commercials at all.
	On bool `json:"on"`
	// Libraries are the commercials libraries they come from; none means every one.
	Libraries []int64 `json:"libraries,omitempty"`
	// Between, MaxSeconds, BreakEveryMin and BreakAds are as in Filler.
	Between       int `json:"between"`
	MaxSeconds    int `json:"maxSeconds"`
	BreakEveryMin int `json:"breakEveryMin"`
	BreakAds      int `json:"breakAds"`
}

// DefaultNewChannelAds is what a server starts with: two commercials after each
// programme and a break of two every quarter of an hour, from every commercials library.
var DefaultNewChannelAds = NewChannelAds{On: true, Between: 2, BreakEveryMin: 15, BreakAds: 2}

// Filler is the commercials part of a new channel's filler, from the commercials
// libraries there are (commercials). Nothing when they are off, or when none of the
// chosen libraries is one of them.
func (a NewChannelAds) Filler(commercials []int64) Filler {
	if !a.On {
		return Filler{}
	}
	var picks []CommercialPick
	for _, id := range commercials {
		if len(a.Libraries) == 0 || slices.Contains(a.Libraries, id) {
			picks = append(picks, CommercialPick{Library: id})
		}
	}
	if len(picks) == 0 {
		return Filler{}
	}
	f := Filler{Commercials: picks, Between: a.Between, MaxSeconds: a.MaxSeconds, BreakEveryMin: a.BreakEveryMin, BreakAds: a.BreakAds}
	if f.BreakEveryMin == 0 {
		f.BreakAds = 0
	} else if f.BreakAds == 0 {
		f.BreakAds = 2
	}
	return f
}

// ApplyNewChannelAds gives a definition the default commercials, keeping the rest of
// its filler (other filler rules) as it is.
func (d *Definition) ApplyNewChannelAds(a NewChannelAds, commercials []int64) {
	f := a.Filler(commercials)
	if len(f.Commercials) == 0 {
		return
	}
	d.Filler.Commercials = f.Commercials
	d.Filler.Between = f.Between
	d.Filler.MaxSeconds = f.MaxSeconds
	d.Filler.BreakEveryMin = f.BreakEveryMin
	d.Filler.BreakAds = f.BreakAds
}

// Validate checks the numbers against what a channel accepts.
func (a NewChannelAds) Validate() error {
	switch {
	case a.Between < 0 || a.Between > 5:
		return errors.New("after each programme, from 0 to 5 commercials")
	case a.MaxSeconds < 0 || a.MaxSeconds > 3600:
		return errors.New("the longest commercial can be up to 3600 seconds")
	case a.BreakEveryMin != 0 && (a.BreakEveryMin < 5 || a.BreakEveryMin > 240):
		return errors.New("a break every 5 to 240 minutes, or none")
	case a.BreakAds < 0 || a.BreakAds > 5:
		return errors.New("from 1 to 5 commercials in a break")
	}
	return nil
}

// ParseIDs reads a comma-separated list of library numbers, as the setting keeps them.
func ParseIDs(s string) ([]int64, bool) {
	var out []int64
	for _, x := range strings.Split(s, ",") {
		if x = strings.TrimSpace(x); x == "" {
			continue
		}
		n, err := strconv.ParseInt(x, 10, 64)
		if err != nil || n <= 0 {
			return nil, false
		}
		out = append(out, n)
	}
	return out, true
}
