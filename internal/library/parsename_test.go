// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import "testing"

func TestParseName(t *testing.T) {
	cases := []struct {
		in    string
		title string
		year  int
	}{
		{"8707Dr.Story.The.Treeline.iso", "Dr Story The Treeline", 0},
		{"8707Dr.Story.The.Treeline", "Dr Story The Treeline", 0}, // the scanner passes names without the extension
		{"The.Matrix.1999.1080p.BluRay.x264.mkv", "The Matrix", 1999},
		{"Some.Movie.Title", "Some Movie Title", 0},
		{"Polar Express (2004)", "Polar Express", 2004},
		{"SWAMPTALE_2", "Swamptale 2", 0},
		{"1917.2019.mkv", "1917", 2019},
	}
	for _, c := range cases {
		title, year := ParseName(c.in)
		y := 0
		if year != nil {
			y = *year
		}
		if title != c.title || y != c.year {
			t.Errorf("ParseName(%q) = %q, %d; want %q, %d", c.in, title, y, c.title, c.year)
		}
	}
}

func TestWebURL(t *testing.T) {
	for in, want := range map[string]string{
		"https://example.com/a.mp3": "https://example.com/a.mp3",
		" HTTP://x/y ":              "HTTP://x/y",
		`C:\Users\me\secret.txt`:    "",
		"file:///etc/passwd":        "",
		"/etc/passwd":               "",
	} {
		if got := webURL(in); got != want {
			t.Errorf("webURL(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestClipNameKeepsTheWholeName(t *testing.T) {
	for in, want := range map[string]string{
		"2000 Toyota 2000 Clearance Sale Commercial.mp4": "2000 Toyota 2000 Clearance Sale Commercial",
		"2000 2000 Flushes Cleaner Full Commercial":      "2000 2000 Flushes Cleaner Full Commercial",
		"Big_Buck_Bunny.trailer.ogv":                     "Big Buck Bunny trailer",
		"Copying Is Not Theft.webm":                      "Copying Is Not Theft",
	} {
		if got, _ := ClipName(in); got != want {
			t.Errorf("ClipName(%q) = %q, want %q", in, got, want)
		}
	}
	if _, y := ClipName("2000 Olympic Edition Regal 2001 Buick"); y == nil || *y != 2000 {
		t.Errorf("year = %v, want the first one", y)
	}
	for _, in := range []string{"Copying Is Not Theft", "20000 Leagues Toy Commercial"} {
		if _, y := ClipName(in); y != nil {
			t.Errorf("%q: year = %v, want none", in, *y)
		}
	}
	if _, y := ClipName("Copying Is Not Theft"); y != nil {
		t.Errorf("year = %v, want none", *y)
	}
}
