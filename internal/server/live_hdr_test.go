// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import "testing"

// A channel's HDR10 and HLG programmes are marked for mapping to an ordinary picture, as films are, when
// this FFmpeg has the filters; whether the machine maps it in time is the live run's to decide (#781).
func TestLiveToneMapRange(t *testing.T) {
	has := func(string) string { return "zscale…tonemap" }
	none := func(string) string { return "" }
	for _, c := range []struct {
		rng    string
		filter func(string) string
		want   string
	}{
		{"hdr10", has, "hdr10"},
		{"hlg", has, "hlg"},
		{"sdr", has, ""},
		{"dv5", has, ""}, // no base layer to map: as films
		{"", has, ""},
		{"hdr10", none, ""}, // an FFmpeg without zscale and tonemap
	} {
		if got := liveToneMapRange(c.rng, c.filter); got != c.want {
			t.Errorf("%q: %q, want %q", c.rng, got, c.want)
		}
	}
}
