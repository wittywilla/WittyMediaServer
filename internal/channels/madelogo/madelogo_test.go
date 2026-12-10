// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package madelogo

import (
	"bytes"
	"encoding/xml"
	"io"
	"strings"
	"testing"
)

// A channel gets the same logo every time: across restarts nothing but its kind and number decide.
func TestDesignsAreStable(t *testing.T) {
	for _, k := range Kinds() {
		for id := int64(1); id < 40; id++ {
			a, b := Pick(Theme{Kind: k, Decade: 1980}, id), Pick(Theme{Kind: k, Decade: 1980}, id)
			if a != b {
				t.Fatalf("%s %d: %+v then %+v", k, id, a, b)
			}
			if !bytes.Equal(SVG(a, "Night Owl", true, VariantWhite), SVG(b, "Night Owl", true, VariantWhite)) {
				t.Fatalf("%s %d: drawn differently twice", k, id)
			}
		}
	}
	// And the same as when this was written, so a change that redraws every logo is a choice
	// (bump Version) rather than an accident.
	if got := Pick(Theme{Kind: "horror"}, 7).Key(); got != pinnedKey {
		t.Errorf("horror channel 7 is now %s, was %s: bump Version if that's meant", got, pinnedKey)
	}
}

const pinnedKey = "1-horror-0-82211-bcb4a4"

// Channels whose numbers follow one another differ in every part of the design, so two
// neighbours in the guide never look alike, even of the same kind.
func TestNeighboursDiffer(t *testing.T) {
	for _, k := range Kinds() {
		th := Theme{Kind: k}
		for id := int64(1); id < 300; id++ {
			a, b := Pick(th, id), Pick(th, id+1)
			if a.Frame == b.Frame || a.Motif == b.Motif || a.Fill == b.Fill || a.Layout == b.Layout || a.Type == b.Type {
				t.Fatalf("%s %d and %d share a part: %+v %+v", k, id, id+1, a, b)
			}
			if bytes.Equal(SVG(a, "Same Name", false, VariantWhite), SVG(b, "Same Name", false, VariantWhite)) {
				t.Fatalf("%s %d and %d are drawn alike", k, id, id+1)
			}
		}
		// Within a dozen channels no frame comes back.
		seen := map[int]int64{}
		for id := int64(1); id <= int64(len(frames)); id++ {
			f := Pick(th, id).Frame
			if was, ok := seen[f]; ok {
				t.Fatalf("%s: %d and %d share frame %d", k, was, id, f)
			}
			seen[f] = id
		}
	}
}

// The name is in the logo by default, and can be left out: then the logo is the square emblem.
func TestNameOnAndOff(t *testing.T) {
	d := Pick(Theme{Kind: "comedy"}, 3)
	with, without := string(SVG(d, "Laugh Track", true, VariantWhite)), string(SVG(d, "Laugh Track", false, VariantWhite))
	if !strings.Contains(with, `viewBox="0 0 300 180"`) || !strings.Contains(without, `viewBox="0 0 180 180"`) {
		t.Errorf("sizes: %.80s / %.80s", with, without)
	}
	if len(with) <= len(without) {
		t.Error("the name added nothing")
	}
	for _, s := range []string{with, without} {
		if !strings.Contains(s, `aria-label="Laugh Track"`) || !strings.Contains(s, `<title>Laugh Track</title>`) {
			t.Errorf("not named for screen readers: %.200s", s)
		}
	}
	// Every layout draws the name in WittyTV's lettering: no font is asked of the device.
	for l := 0; l < layouts; l++ {
		d.Layout = l
		if s := string(SVG(d, "Laugh Track", true, VariantWhite)); strings.Contains(s, "<text") {
			t.Errorf("layout %d asked the device for a font", l)
		}
	}
	// A name with no letters at all is the emblem.
	if s := string(SVG(d, "  ", true, VariantWhite)); !strings.Contains(s, `viewBox="0 0 180 180"`) {
		t.Error("an empty name made a wide logo")
	}
}

// One stencil, three paints: white, dark and the kind's colour, all on transparent.
func TestVariants(t *testing.T) {
	d := Pick(Theme{Kind: "music"}, 11)
	w, k, c := SVG(d, "Tune In", true, VariantWhite), SVG(d, "Tune In", true, VariantDark), SVG(d, "Tune In", true, VariantColour)
	if !bytes.Contains(w, []byte(`fill="#ffffff" mask="url(#m)"`)) || !bytes.Contains(k, []byte(`fill="#101218" mask="url(#m)"`)) {
		t.Error("white or dark paint is wrong")
	}
	if bytes.Equal(c, w) || bytes.Equal(c, k) {
		t.Error("the colour variant is white or dark")
	}
	if !bytes.Equal(bytes.Replace(w, []byte("#ffffff"), []byte("#101218"), 1), k) {
		t.Error("white and dark differ in more than their paint")
	}
	// The only thing painted is the stencil: nothing fills the background.
	if n := bytes.Count(w, []byte("<rect")); n != 1 {
		t.Errorf("%d rects", n)
	}
}

// Every design of every kind is well-formed SVG, whatever the name.
func TestWellFormed(t *testing.T) {
	names := []string{"Café Crème", "Straße 9", "Ünïcødé & <Friends>", `Quote "This"`, "日本のテレビ", "A", "The Very Long Channel Name That Goes On And On Forever"}
	for _, k := range Kinds() {
		for m := range info(k).motifs {
			for f := range frames {
				for fi := 0; fi < fills; fi++ {
					d := Design{Theme: Theme{Kind: k, Decade: 1990}, Frame: f, Motif: m, Fill: fi, Layout: (f + m) % layouts, Type: fi % len(typeStyles), Seed: uint64(f*31 + m)}
					checkXML(t, SVG(d, names[(f+fi)%len(names)], true, VariantColour))
				}
			}
		}
	}
}

func checkXML(t *testing.T, b []byte) {
	t.Helper()
	dec := xml.NewDecoder(bytes.NewReader(b))
	for {
		_, err := dec.Token()
		if err == io.EOF {
			return
		}
		if err != nil {
			t.Fatalf("%v in %.300s", err, b)
		}
	}
}

// A name can't put markup into the picture.
func TestNameIsEscaped(t *testing.T) {
	d := Pick(Theme{Kind: "news"}, 2)
	for _, name := range []string{`<script>alert(1)</script>`, `"><svg onload=x>`, "日本<script>"} {
		s := string(SVG(d, name, true, VariantWhite))
		if strings.Contains(s, "<script") || strings.Contains(s, "<svg onload") {
			t.Errorf("%q came through: %s", name, s)
		}
	}
}

// Names are drawn in capitals, accents off; other scripts go to the device's font.
func TestFoldName(t *testing.T) {
	for in, want := range map[string]string{"Café  crème": "CAFE CREME", "Straße": "STRASSE", "Rock ’n’ Roll": "ROCK 'N' ROLL", "Sci‑Fi — 24/7": "SCI-FI - 24/7", "Ærø": "AERO"} {
		got, ok := foldName(in)
		if got != want || !ok {
			t.Errorf("%q: %q %v, want %q", in, got, ok, want)
		}
	}
	if _, ok := foldName("日本"); ok {
		t.Error("CJK drawn with the stroke letters")
	}
	if s := string(SVG(Pick(Theme{Kind: "anime"}, 1), "日本", true, VariantWhite)); !strings.Contains(s, "<text") {
		t.Error("a name in another script vanished")
	}
}

// Genres find their kind; unknown ones still get logos.
func TestGenreKinds(t *testing.T) {
	for g, want := range map[string]string{
		"Comedy": "comedy", "Sci-Fi & Fantasy": "scifi", "Science Fiction": "scifi", "Action & Adventure": "action", "Adventure": "adventure",
		"War & Politics": "war", "Award Shows": "genre", "Children": "kids", "Talk Show": "talk", "Game Show": "gameshow", "Documentary": "documentary",
		"Horror": "horror", "Western": "western", "Soap": "soap", "Animation": "animation", "Anime": "anime", "Reality": "reality", "Romance": "romance",
		"Mystery": "mystery", "Thriller": "thriller", "Crime": "crime", "Family": "family", "History": "history", "Music": "music", "Sport": "sport",
		"News": "news", "Drama": "drama", "Fantasy": "fantasy", "Musical": "music", "Biography": "documentary", "Science": "documentary", "Space": "documentary", "Experimental": "genre",
	} {
		if got := GenreKind(g); got != want {
			t.Errorf("%s: %s, want %s", g, got, want)
		}
	}
	for _, k := range Kinds() {
		if _, ok := themes[k]; !ok {
			t.Errorf("%s has no pictures", k)
		}
		if with, emblem := Count(k); with < 1000 || emblem < 100 {
			t.Errorf("%s: only %d designs", k, with)
		}
	}
	if len(Kinds()) != len(themes) {
		t.Errorf("Kinds lists %d of %d", len(Kinds()), len(themes))
	}
}
