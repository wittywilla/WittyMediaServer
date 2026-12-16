// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"bytes"
	"context"
	"encoding/json"
	"image"
	"image/color"
	"image/png"
	"net/http"
	"net/http/httptest"
	"os"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/db/dbtest"
)

func logoStore(t *testing.T) *Store {
	t.Helper()
	d, err := dbtest.Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	return &Store{DB: d}
}

// logoService is a logo service whose background work, which LookupLogos starts, has ended
// before its store closes: on Windows a database still open can't be deleted with the test's
// folder.
func logoService(t *testing.T, l *Logos) *Logos {
	t.Helper()
	t.Cleanup(func() {
		deadline := time.Now().Add(2 * time.Minute)
		for {
			l.mu.Lock()
			running := l.running
			l.mu.Unlock()
			if !running {
				return
			}
			if time.Now().After(deadline) {
				t.Error("the logo service was still running when the test ended")
				return
			}
			time.Sleep(5 * time.Millisecond)
		}
	})
	return l
}

func pngOf(t *testing.T, m image.Image) []byte {
	t.Helper()
	var b bytes.Buffer
	if err := png.Encode(&b, m); err != nil {
		t.Fatal(err)
	}
	return b.Bytes()
}

// A logo on a clear background keeps its shape, painted one colour.
func TestLogoVariantsFromTransparency(t *testing.T) {
	m := image.NewNRGBA(image.Rect(0, 0, 40, 20))
	for y := 5; y < 15; y++ {
		for x := 10; x < 30; x++ {
			m.SetNRGBA(x, y, color.NRGBA{200, 20, 20, 255})
		}
	}
	set, err := makeLogoVariants(pngOf(t, m), logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	if set.opaque {
		t.Fatal("a transparent picture was treated as opaque")
	}
	w, err := png.Decode(bytes.NewReader(set.white))
	if err != nil {
		t.Fatal(err)
	}
	if b := w.Bounds(); b.Dx() != 20 || b.Dy() != 10 {
		t.Errorf("the empty margin wasn't trimmed: %v", b)
	}
	if r, g, bl, a := w.At(5, 5).RGBA(); a == 0 || r>>8 != 255 || g>>8 != 255 || bl>>8 != 255 {
		t.Errorf("the white version isn't white: %d %d %d %d", r, g, bl, a)
	}
	d, _ := png.Decode(bytes.NewReader(set.dark))
	if r, _, _, a := d.At(5, 5).RGBA(); a == 0 || r>>8 > 40 {
		t.Errorf("the dark version isn't dark: %d %d", r, a)
	}
}

// Black letters on a white rectangle are cut out of the rectangle.
func TestLogoVariantsFromPlainBackground(t *testing.T) {
	m := image.NewNRGBA(image.Rect(0, 0, 40, 20))
	for y := 0; y < 20; y++ {
		for x := 0; x < 40; x++ {
			c := color.NRGBA{255, 255, 255, 255}
			if x >= 10 && x < 30 && y >= 5 && y < 15 {
				c = color.NRGBA{0, 0, 0, 255}
			}
			m.SetNRGBA(x, y, c)
		}
	}
	set, err := makeLogoVariants(pngOf(t, m), logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	if set.opaque {
		t.Fatal("a plain background should come off")
	}
	w, _ := png.Decode(bytes.NewReader(set.white))
	if b := w.Bounds(); b.Dx() != 20 || b.Dy() != 10 {
		t.Errorf("wanted only the letters, got %v", b)
	}
}

// alphaAt reads how solid a variant is at a point.
func alphaAt(t *testing.T, b []byte, x, y int) uint32 {
	t.Helper()
	m, err := png.Decode(bytes.NewReader(b))
	if err != nil {
		t.Fatal(err)
	}
	_, _, _, a := m.At(x, y).RGBA()
	return a >> 8
}

// A dark disc with thin light letters: the letters are only a few percent of the
// picture, and still come out as holes, not a plain white disc.
func TestLogoVariantsKeepSmallLightLetters(t *testing.T) {
	const size = 100
	m := image.NewNRGBA(image.Rect(0, 0, size, size))
	for y := 0; y < size; y++ {
		for x := 0; x < size; x++ {
			dx, dy := x-size/2, y-size/2
			if dx*dx+dy*dy <= 49*49 {
				m.SetNRGBA(x, y, color.NRGBA{10, 10, 10, 255})
			}
		}
	}
	// three short strokes, about 3% of the disc
	for _, x0 := range []int{30, 47, 64} {
		for y := 40; y < 60; y++ {
			for x := x0; x < x0+4; x++ {
				m.SetNRGBA(x, y, color.NRGBA{250, 250, 250, 255})
			}
		}
	}
	set, err := makeLogoVariants(pngOf(t, m), logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	if set.opaque {
		t.Fatal("a two-tone logo was treated as opaque")
	}
	// The disc's bounds are trimmed by one pixel each side at most; the strokes stay put.
	for _, v := range []struct {
		name string
		b    []byte
	}{{"white", set.white}, {"dark", set.dark}} {
		if a := alphaAt(t, v.b, 49, 49); a > 40 {
			t.Errorf("%s: a letter was filled in (alpha %d)", v.name, a)
		}
		if a := alphaAt(t, v.b, 49, 20); a < 200 {
			t.Errorf("%s: the disc lost its body (alpha %d)", v.name, a)
		}
	}
}

// A logo in two colours of similar brightness with white shapes inside: the white
// shapes are cut out, and the coloured body stays solid.
func TestLogoVariantsCutWhiteShapesFromColour(t *testing.T) {
	m := image.NewNRGBA(image.Rect(0, 0, 120, 60))
	for y := 0; y < 60; y++ {
		for x := 0; x < 120; x++ {
			c := color.NRGBA{240, 120, 20, 255} // orange
			if x >= 60 {
				c = color.NRGBA{30, 90, 200, 255} // blue
			}
			if (x >= 15 && x < 35 || x >= 80 && x < 100) && y >= 20 && y < 40 {
				c = color.NRGBA{255, 255, 255, 255}
			}
			m.SetNRGBA(x, y, c)
		}
	}
	// a transparent notch, so it reads as a logo on a clear background
	for y := 0; y < 10; y++ {
		for x := 50; x < 70; x++ {
			m.SetNRGBA(x, y, color.NRGBA{})
		}
	}
	set, err := makeLogoVariants(pngOf(t, m), logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	if set.opaque {
		t.Fatal("this logo can keep its shape in one colour")
	}
	if a := alphaAt(t, set.white, 25, 30); a > 40 {
		t.Errorf("the white shape on orange was filled in (alpha %d)", a)
	}
	if a := alphaAt(t, set.white, 90, 30); a > 40 {
		t.Errorf("the white shape on blue was filled in (alpha %d)", a)
	}
	if a := alphaAt(t, set.white, 5, 50); a < 200 {
		t.Errorf("the orange body was lost (alpha %d)", a)
	}
	if a := alphaAt(t, set.white, 115, 50); a < 200 {
		t.Errorf("the blue body was lost (alpha %d)", a)
	}
}

// Red letters on a black backdrop, with a light piece and a grey shadow reaching the
// clear background: the letters are close to the backdrop in brightness but not in
// colour, and are cut out, while the light piece and the shadow stay.
func TestLogoVariantsCutColouredLettersFromBackdrop(t *testing.T) {
	m := image.NewNRGBA(image.Rect(0, 0, 120, 100))
	for y := 0; y < 100; y++ {
		for x := 0; x < 120; x++ {
			switch {
			case x >= 10 && x < 100 && y >= 10 && y < 90:
				m.SetNRGBA(x, y, color.NRGBA{20, 20, 20, 255}) // the backdrop
			case x >= 100 && x < 108 && y >= 14 && y < 94:
				m.SetNRGBA(x, y, color.NRGBA{190, 190, 195, 255}) // its shadow
			case x >= 104 && y < 10:
				m.SetNRGBA(x, y, color.NRGBA{255, 230, 0, 255}) // a light piece
			}
		}
	}
	for _, x0 := range []int{25, 50, 75} { // three red letters
		for y := 30; y < 70; y++ {
			for x := x0; x < x0+12; x++ {
				m.SetNRGBA(x, y, color.NRGBA{225, 35, 35, 255})
			}
		}
	}
	set, err := makeLogoVariants(pngOf(t, m), logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	if set.opaque {
		t.Fatal("a logo on a clear background was treated as opaque")
	}
	// The empty margin on the left is trimmed: x is 10 less than drawn.
	if a := alphaAt(t, set.white, 45, 50); a > 40 {
		t.Errorf("a red letter was filled in (alpha %d)", a)
	}
	if a := alphaAt(t, set.white, 5, 50); a < 200 {
		t.Errorf("the backdrop was lost (alpha %d)", a)
	}
	if a := alphaAt(t, set.white, 93, 50); a < 200 {
		t.Errorf("the shadow was lost (alpha %d)", a)
	}
	if a := alphaAt(t, set.white, 100, 5); a < 200 {
		t.Errorf("the light piece was lost (alpha %d)", a)
	}
}

// A light emblem beside a dark word is a piece of the logo of its own, not a hole:
// it reaches the clear background, so it stays.
func TestLogoVariantsKeepSeparatePieces(t *testing.T) {
	m := image.NewNRGBA(image.Rect(0, 0, 100, 30))
	for y := 0; y < 30; y++ {
		for x := 0; x < 100; x++ {
			switch {
			case x < 20:
				m.SetNRGBA(x, y, color.NRGBA{250, 220, 40, 255}) // a light emblem
			case x >= 25:
				m.SetNRGBA(x, y, color.NRGBA{20, 20, 30, 255}) // a dark word, larger
			}
		}
	}
	set, err := makeLogoVariants(pngOf(t, m), logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	if set.opaque {
		t.Fatal("a transparent logo was treated as opaque")
	}
	if a := alphaAt(t, set.white, 10, 15); a < 200 {
		t.Errorf("the emblem was cut out (alpha %d)", a)
	}
	if a := alphaAt(t, set.white, 60, 15); a < 200 {
		t.Errorf("the word was lost (alpha %d)", a)
	}
}

// Logos kept before the drawing changed are drawn again from their originals, once.
func TestRemakeVariantsRedrawsKeptLogos(t *testing.T) {
	s := logoStore(t)
	ctx := context.Background()
	l := &Logos{Store: s, Dir: t.TempDir()}
	g, err := s.EnsureLogo(ctx, LogoNetwork, "Some Network")
	if err != nil {
		t.Fatal(err)
	}
	m := image.NewNRGBA(image.Rect(0, 0, 100, 100))
	for y := 0; y < 100; y++ {
		for x := 0; x < 100; x++ {
			if dx, dy := x-50, y-50; dx*dx+dy*dy <= 40*40 {
				m.SetNRGBA(x, y, color.NRGBA{10, 10, 10, 255})
			}
		}
	}
	for y := 40; y < 60; y++ {
		for x := 45; x < 55; x++ {
			m.SetNRGBA(x, y, color.NRGBA{250, 250, 250, 255})
		}
	}
	if err := l.store(ctx, g, pngOf(t, m), LogoCandidate{Source: "test"}); err != nil {
		t.Fatal(err)
	}
	// Pretend it was drawn the old way: the white picture is all solid.
	before, _ := s.LogoByID(ctx, g.ID)
	solid := image.NewNRGBA(image.Rect(0, 0, 80, 80))
	for i := range solid.Pix {
		solid.Pix[i] = 255
	}
	if err := os.WriteFile(l.pathFor(before.file, "white"), pngOf(t, solid), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := l.RemakeVariants(ctx); err != nil {
		t.Fatal(err)
	}
	after, _ := s.LogoByID(ctx, g.ID)
	if after.Version != before.Version+1 || after.file == before.file {
		t.Fatalf("the version didn't move on: %d → %d", before.Version, after.Version)
	}
	if _, err := os.Stat(l.pathFor(before.file, "white")); !os.IsNotExist(err) {
		t.Error("the old pictures were left behind")
	}
	b, err := os.ReadFile(l.ImagePath(after, "white"))
	if err != nil {
		t.Fatal(err)
	}
	if a := alphaAt(t, b, 40, 40); a > 40 {
		t.Errorf("the redrawn white picture still has its letter filled in (alpha %d)", a)
	}
	// Once is enough.
	if err := l.RemakeVariants(ctx); err != nil {
		t.Fatal(err)
	}
	if again, _ := s.LogoByID(ctx, g.ID); again.Version != after.Version {
		t.Error("the logos were redrawn a second time")
	}
}

// A photo has no background to take off: it stays whole.
func TestLogoVariantsOpaquePhoto(t *testing.T) {
	m := image.NewNRGBA(image.Rect(0, 0, 40, 40))
	for y := 0; y < 40; y++ {
		for x := 0; x < 40; x++ {
			m.SetNRGBA(x, y, color.NRGBA{uint8(x * 6), uint8(y * 6), uint8(x * y % 255), 255})
		}
	}
	set, err := makeLogoVariants(pngOf(t, m), logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	if !set.opaque || !bytes.Equal(set.white, set.original) {
		t.Fatal("a picture that can't be cut out should stay as it is")
	}
}

// Whatever comes in, only pixels come out; anything that isn't a picture is refused.
func TestLogoRefusesWhatIsNotAPicture(t *testing.T) {
	for name, b := range map[string][]byte{
		"svg":   []byte(`<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>`),
		"html":  []byte(`<html><script>alert(1)</script></html>`),
		"empty": {},
		"huge":  bytes.Repeat([]byte{0}, maxLogoBytes+1),
	} {
		if _, err := makeLogoVariants(b, logoDrawing{}); err == nil {
			t.Errorf("%s was accepted", name)
		}
	}
	// Trailing data on a real picture doesn't survive being written again.
	m := image.NewNRGBA(image.Rect(0, 0, 8, 8))
	m.SetNRGBA(3, 3, color.NRGBA{9, 9, 9, 255})
	evil := append(pngOf(t, m), []byte("<script>alert(1)</script>")...)
	set, err := makeLogoVariants(evil, logoDrawing{})
	if err != nil {
		t.Fatal(err)
	}
	for _, out := range [][]byte{set.original, set.white, set.dark} {
		if bytes.Contains(out, []byte("script")) {
			t.Fatal("trailing data survived")
		}
	}
}

func TestFreeLogoLicense(t *testing.T) {
	for l, want := range map[string]bool{
		"Public domain": true, "PD-textlogo": true, "CC0": true, "CC BY 4.0": true, "CC BY-SA 3.0": true, "CC-BY-SA-4.0": true,
		"CC BY-NC 4.0": false, "CC BY-ND 4.0": false, "CC BY-NC-SA 4.0": false, "Fair use": false, "Non-free logo": false, "": false, "All rights reserved": false,
	} {
		if FreeLogoLicense(l) != want {
			t.Errorf("licence %q: want %v", l, want)
		}
	}
}

func TestBrandKeyTreatsSpellingsAlike(t *testing.T) {
	if a, b := BrandKey("Warner Bros."), BrandKey("warner  bros"); a != b {
		t.Errorf("%q and %q", a, b)
	}
	if a, b := BrandKey("Acme, Inc."), BrandKey("ACME"); a != b {
		t.Errorf("%q and %q", a, b)
	}
	if BrandKey("  --  ") != "" {
		t.Error("punctuation alone isn't a name")
	}
}

// fakeWikimedia answers as Wikidata and Commons do.
func fakeWikimedia(t *testing.T, license string) (*WikimediaLogos, *int) {
	t.Helper()
	calls := 0
	m := image.NewNRGBA(image.Rect(0, 0, 40, 20))
	for y := 5; y < 15; y++ {
		for x := 10; x < 30; x++ {
			m.SetNRGBA(x, y, color.NRGBA{10, 10, 10, 255})
		}
	}
	pic := pngOf(t, m)
	var srv *httptest.Server
	srv = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls++
		q := r.URL.Query()
		switch {
		case r.URL.Path == "/pic.png":
			w.Write(pic)
		case q.Get("action") == "wbsearchentities":
			json.NewEncoder(w).Encode(map[string]any{"search": []map[string]string{{"id": "Q1"}, {"id": "Q2"}}})
		case q.Get("action") == "wbgetentities":
			json.NewEncoder(w).Encode(map[string]any{"entities": map[string]any{
				"Q1": map[string]any{"labels": map[string]any{"en": map[string]string{"value": "Acme Studio"}}, "descriptions": map[string]any{"en": map[string]string{"value": "American film studio"}},
					"claims": map[string]any{"P154": []map[string]any{{"rank": "normal", "mainsnak": map[string]any{"datavalue": map[string]any{"value": "Acme logo.svg"}}}}}},
				// A film with the same name: the right word is missing from what it is.
				"Q2": map[string]any{"labels": map[string]any{"en": map[string]string{"value": "Acme Studio"}}, "descriptions": map[string]any{"en": map[string]string{"value": "1999 album"}},
					"claims": map[string]any{"P154": []map[string]any{{"rank": "normal", "mainsnak": map[string]any{"datavalue": map[string]any{"value": "Album cover.png"}}}}}},
			}})
		case q.Get("action") == "query":
			json.NewEncoder(w).Encode(map[string]any{"query": map[string]any{"pages": map[string]any{"1": map[string]any{"title": "File:Acme logo.svg", "imageinfo": []map[string]any{{
				"thumburl": "https://upload.wikimedia.org/acme.png", "descriptionurl": "https://commons.wikimedia.org/wiki/File:Acme_logo.svg",
				"extmetadata": map[string]any{"LicenseShortName": map[string]string{"value": license}, "Artist": map[string]string{"value": "<a href='x'>Some Author</a>"}},
			}}}}}})
		default:
			w.WriteHeader(404)
		}
	}))
	t.Cleanup(srv.Close)
	return &WikimediaLogos{Client: &http.Client{Transport: rewriteTo{srv.URL}}, WikidataAPI: srv.URL + "/wd", CommonsAPI: srv.URL + "/c"}, &calls
}

// rewriteTo sends a picture's address to the fake server.
type rewriteTo struct{ base string }

func (rt rewriteTo) RoundTrip(r *http.Request) (*http.Response, error) {
	if strings.Contains(r.URL.Host, "wikimedia") {
		r2 := r.Clone(r.Context())
		u, _ := r.URL.Parse(rt.base + "/pic.png")
		r2.URL = u
		r2.Host = ""
		return http.DefaultTransport.RoundTrip(r2)
	}
	return http.DefaultTransport.RoundTrip(r)
}

func TestBestLogoFile(t *testing.T) {
	claim := func(rank, file, language string) logoClaim {
		var c logoClaim
		c.Rank = rank
		c.Mainsnak.Datavalue.Value = json.RawMessage(strconv.Quote(file))
		if language != "" {
			if err := json.Unmarshal([]byte(`{"P407":[{"datavalue":{"value":{"id":"`+language+`"}}}]}`), &c.Qualifiers); err != nil {
				t.Fatal(err)
			}
		}
		return c
	}
	const japanese = "Q5287"
	for _, c := range []struct {
		name   string
		claims []logoClaim
		want   string
	}{
		// As Wikidata has them for the NES: the Japanese console's logo is listed last.
		{"English over another language", []logoClaim{claim("normal", "NES logo.svg", wdEnglish), claim("normal", "Family Computer logo.svg", japanese)}, "NES logo.svg"},
		{"no language over another language", []logoClaim{claim("normal", "Plain.svg", ""), claim("normal", "Super Famicom.svg", japanese)}, "Plain.svg"},
		{"preferred over everything", []logoClaim{claim("preferred", "SNES logo.svg", ""), claim("normal", "English.svg", wdEnglish)}, "SNES logo.svg"},
		{"the last among equals", []logoClaim{claim("normal", "Old.svg", ""), claim("normal", "New.svg", "")}, "New.svg"},
		{"another language beats nothing", []logoClaim{claim("normal", "Only.svg", japanese)}, "Only.svg"},
		{"deprecated is never used", []logoClaim{claim("deprecated", "Wrong.svg", "")}, ""},
	} {
		if got := bestLogoFile(c.claims); got != c.want {
			t.Errorf("%s: got %q, want %q", c.name, got, c.want)
		}
	}
}

// An entity's claims come all together, and other properties' qualifiers hold strings. One of
// those must not stop its logos being read.
func TestLogoClaimsReadBesideOtherProperties(t *testing.T) {
	var claims map[string][]logoClaim
	err := json.Unmarshal([]byte(`{
		"P3984": [{"rank":"normal","mainsnak":{"datavalue":{"value":"a name"}},"qualifiers":{"P1810":[{"datavalue":{"value":"named as"}}]}}],
		"P625": [{"rank":"normal","mainsnak":{"datavalue":{"value":{"latitude":1}}},"qualifiers":{"P585":[{"datavalue":{"value":{"time":"+2020"}}}]}}],
		"P154": [
			{"rank":"normal","mainsnak":{"datavalue":{"value":"NES logo.svg"}},"qualifiers":{"P407":[{"datavalue":{"value":{"id":"Q1860"}}}],"P1810":[{"datavalue":{"value":"NES"}}]}},
			{"rank":"normal","mainsnak":{"datavalue":{"value":"Family Computer logo.svg"}},"qualifiers":{"P407":[{"datavalue":{"value":{"id":"Q5287"}}}]}}
		]}`), &claims)
	if err != nil {
		t.Fatal(err)
	}
	if got := bestLogoFile(claims[wdLogoImage]); got != "NES logo.svg" {
		t.Errorf("got %q", got)
	}
}

func TestLogoServiceAsksNobodyWithoutConsent(t *testing.T) {
	s := logoStore(t)
	src, calls := fakeWikimedia(t, "PD-textlogo")
	l := logoService(t, &Logos{Store: s, Dir: t.TempDir(), Source: src, Gap: 1})
	ctx := context.Background()
	got, err := l.LookupLogos(ctx, []LogoRef{{LogoStudio, "Acme Studio"}}, true)
	if err != nil || len(got) != 1 || got[0].Has {
		t.Fatalf("%+v %v", got, err)
	}
	l.work(ctx) // what Kick runs
	if *calls != 0 {
		t.Fatalf("%d requests before anyone agreed", *calls)
	}
	if _, err := l.Candidates(ctx, &got[0], ""); err != ErrLogosNotAgreed {
		t.Fatalf("candidates without consent: %v", err)
	}
}

func TestLogoServiceDownloadsAfterConsentAndCredits(t *testing.T) {
	s := logoStore(t)
	src, _ := fakeWikimedia(t, "PD-textlogo")
	dir := t.TempDir()
	l := logoService(t, &Logos{Store: s, Dir: dir, Source: src, Gap: 1})
	ctx := context.Background()
	if _, err := s.EnsureLogo(ctx, LogoStudio, "Acme Studio"); err != nil {
		t.Fatal(err)
	}
	if err := s.DB.SetSetting(ctx, "logoConsent", LogoConsentVersion); err != nil {
		t.Fatal(err)
	}
	l.work(ctx)
	g, err := s.LogoFor(ctx, LogoStudio, "acme studio")
	if err != nil || g == nil || !g.Has {
		t.Fatalf("no logo: %+v %v", g, err)
	}
	if g.License != "PD-textlogo" || g.Credit != "Some Author" || !strings.HasPrefix(g.SourceURL, "https://commons") {
		t.Errorf("credit: %+v", g)
	}
	for _, v := range []string{"white", "dark", "original"} {
		if _, err := os.Stat(l.ImagePath(g, v)); err != nil {
			t.Errorf("%s: %v", v, err)
		}
	}
	// Declining and asking to remove them takes them away again.
	if err := l.SetLogoConsent(ctx, false, true); err != nil {
		t.Fatal(err)
	}
	after, _ := s.LogoFor(ctx, LogoStudio, "Acme Studio")
	if after.Has {
		t.Error("still has a logo after declining")
	}
	if _, err := os.Stat(l.ImagePath(g, "white")); err == nil {
		t.Error("the file is still there")
	}
}

// A file with a licence that doesn't allow this is never taken.
func TestLogoServiceSkipsUnfreeFiles(t *testing.T) {
	s := logoStore(t)
	src, _ := fakeWikimedia(t, "CC BY-NC 4.0")
	l := logoService(t, &Logos{Store: s, Dir: t.TempDir(), Source: src, Gap: 1})
	ctx := context.Background()
	s.EnsureLogo(ctx, LogoStudio, "Acme Studio")
	s.DB.SetSetting(ctx, "logoConsent", LogoConsentVersion)
	l.work(ctx)
	g, _ := s.LogoFor(ctx, LogoStudio, "Acme Studio")
	if g.Has || g.Status != LogoNone {
		t.Fatalf("%+v", g)
	}
}

// The owner's own logo needs no consent and survives declining.
func TestOwnLogoStaysAfterDeclining(t *testing.T) {
	s := logoStore(t)
	l := &Logos{Store: s, Dir: t.TempDir(), Gap: 1}
	ctx := context.Background()
	g, _ := s.EnsureLogo(ctx, LogoNetwork, "Local Access")
	m := image.NewNRGBA(image.Rect(0, 0, 8, 8))
	m.SetNRGBA(3, 3, color.NRGBA{9, 9, 9, 255})
	got, err := l.Upload(ctx, g, pngOf(t, m))
	if err != nil || !got.Has || got.Source != "you" {
		t.Fatalf("%+v %v", got, err)
	}
	if err := l.SetLogoConsent(ctx, false, true); err != nil {
		t.Fatal(err)
	}
	after, _ := s.LogoFor(ctx, LogoNetwork, "Local Access")
	if !after.Has {
		t.Error("the owner's own logo was removed")
	}
}

func TestChannelBrandName(t *testing.T) {
	for in, want := range map[string]string{
		"PBS":                  "PBS",
		"NBC HD":               "NBC",
		"BBC One HD":           "BBC One",
		"BBC One FHD":          "BBC One",
		"Discovery Channel":    "Discovery Channel",
		"Discovery (US)":       "Discovery",
		"HBO [UK] 1080p":       "HBO",
		"US: Cartoon Network":  "Cartoon Network",
		"UK | Sky Atlantic HD": "Sky Atlantic",
		"[FR] Arte":            "Arte",
		"ESPN.us":              "ESPN",
		"Comedy Central +1":    "Comedy Central",
		"Fox (East)":           "Fox",
		"Comedy Central":       "Comedy Central",
		"WABC-TV 7":            "WABC-TV",
		"KQED 9.1":             "KQED",
		"Channel 4":            "",
		"Channel 12 HD":        "",
		"News":                 "",
		"Movies":               "",
		"Movies HD":            "",
		"Movies 24/7 (US)":     "",
		"Local TV":             "",
		"Community Access":     "",
		"12":                   "",
		"":                     "",
		"http://evil.example/": "",
		"a":                    "",
	} {
		if got := ChannelBrandName(in); got != want {
			t.Errorf("%q: got %q, want %q", in, got, want)
		}
	}
	if got := ChannelBrandName(strings.Repeat("Very Long Name ", 20)); got != "" {
		t.Errorf("something that long isn't a station's name: %q", got)
	}
}

func TestListLogos(t *testing.T) {
	s := logoStore(t)
	ctx := context.Background()
	for _, n := range []string{"Open Network", "Open_Studio", "Other", "100% Pictures"} {
		if _, err := s.EnsureLogo(ctx, LogoNetwork, n); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := s.EnsureLogo(ctx, LogoStudio, "Open Pictures"); err != nil {
		t.Fatal(err)
	}
	all, total, err := s.ListLogos(ctx, "", "", 0, 0)
	if err != nil || total != 5 || len(all) != 5 {
		t.Fatalf("all: %d %d %v", total, len(all), err)
	}
	if l, total, _ := s.ListLogos(ctx, LogoNetwork, "open", 100, 0); total != 2 || len(l) != 2 {
		t.Errorf("by kind and name: %d", total)
	}
	if l, total, _ := s.ListLogos(ctx, "", "open", 1, 1); total != 3 || len(l) != 1 {
		t.Errorf("a page: %d %d", total, len(l))
	}
	if _, total, _ := s.ListLogos(ctx, "", "%", 100, 0); total != 5 {
		t.Errorf("a name with nothing to search on is everything: %d", total)
	}
	if _, total, _ := s.ListLogos(ctx, "", "' OR 1=1 --", 100, 0); total != 0 {
		t.Errorf("that's only words: %d", total)
	}
}

// discWithLetter is a dark disc with a light bar in its middle, drawn in code.
func discWithLetter() *image.NRGBA {
	m := image.NewNRGBA(image.Rect(0, 0, 100, 100))
	for y := 0; y < 100; y++ {
		for x := 0; x < 100; x++ {
			if dx, dy := x-50, y-50; dx*dx+dy*dy <= 40*40 {
				m.SetNRGBA(x, y, color.NRGBA{10, 10, 10, 255})
			}
		}
	}
	for y := 40; y < 60; y++ {
		for x := 45; x < 55; x++ {
			m.SetNRGBA(x, y, color.NRGBA{250, 250, 250, 255})
		}
	}
	return m
}

func whiteAlpha(t *testing.T, l *Logos, g *Logo, x, y int) uint32 {
	t.Helper()
	b, err := os.ReadFile(l.ImagePath(g, "white"))
	if err != nil {
		t.Fatal(err)
	}
	return alphaAt(t, b, x, y)
}

// Each drawing an administrator can choose draws what it says.
func TestLogoDrawings(t *testing.T) {
	b := pngOf(t, discWithLetter())
	for _, c := range []struct {
		draw         string
		middle, body bool // solid in the middle (the bar), and in the disc's body
		opaque       bool
	}{
		{DrawAuto, false, true, false},
		{DrawShape, true, true, false},
		{DrawInvert, true, false, false},
		{DrawColour, true, true, true},
	} {
		set, err := makeLogoVariants(b, logoDrawing{draw: c.draw})
		if err != nil {
			t.Fatal(err)
		}
		if set.opaque != c.opaque {
			t.Errorf("%q: opaque %v", c.draw, set.opaque)
		}
		if c.draw == DrawInvert {
			// Only the bar is left, and the picture is trimmed to it.
			m, _ := png.Decode(bytes.NewReader(set.white))
			if b := m.Bounds(); b.Dx() != 10 || b.Dy() != 20 || alphaAt(t, set.white, 5, 10) < 200 {
				t.Errorf("invert: wanted only the bar, got %v", b)
			}
			continue
		}
		// The disc is trimmed to 81 pixels across from 9: the middle is at 40, the body at 40,12.
		if got := alphaAt(t, set.white, 40, 40) > 128; got != c.middle {
			t.Errorf("%q: the middle solid %v, want %v", c.draw, got, c.middle)
		}
		if got := alphaAt(t, set.white, 40, 12) > 128; got != c.body {
			t.Errorf("%q: the body solid %v, want %v", c.draw, got, c.body)
		}
	}
	if err := ValidLogoDrawing("sparkly", 0); err == nil {
		t.Error("an unknown drawing was allowed")
	}
	if err := ValidLogoDrawing(DrawAuto, 99); err == nil {
		t.Error("a cut out of range was allowed")
	}
}

// A drawing chosen by hand, and an administrator's own white version, stay through the
// start-up redraw and a new download of the logo.
func TestLogoChoicesSurviveRedrawAndDownload(t *testing.T) {
	s := logoStore(t)
	ctx := context.Background()
	l := &Logos{Store: s, Dir: t.TempDir()}
	g, err := s.EnsureLogo(ctx, LogoNetwork, "Some Network")
	if err != nil {
		t.Fatal(err)
	}
	if err := l.store(ctx, g, pngOf(t, discWithLetter()), LogoCandidate{Source: "test"}); err != nil {
		t.Fatal(err)
	}
	g, _ = s.LogoByID(ctx, g.ID)
	if whiteAlpha(t, l, g, 40, 40) > 40 {
		t.Fatal("the automatic drawing should cut the bar out")
	}
	g, err = l.SetDrawing(ctx, g, DrawShape, 0)
	if err != nil {
		t.Fatal(err)
	}
	if g.Draw != DrawShape || whiteAlpha(t, l, g, 40, 40) < 200 {
		t.Fatal("the shape drawing wasn't drawn at once")
	}
	// The start-up redraw, as after an update.
	if err := s.DB.SetSetting(ctx, "logoMatteVersion", ""); err != nil {
		t.Fatal(err)
	}
	if err := l.RemakeVariants(ctx); err != nil {
		t.Fatal(err)
	}
	g, _ = s.LogoByID(ctx, g.ID)
	if g.Draw != DrawShape || whiteAlpha(t, l, g, 40, 40) < 200 {
		t.Error("the redraw forgot the chosen drawing")
	}
	// A new download of the logo.
	if err := l.store(ctx, g, pngOf(t, discWithLetter()), LogoCandidate{Source: "test"}); err != nil {
		t.Fatal(err)
	}
	g, _ = s.LogoByID(ctx, g.ID)
	if g.Draw != DrawShape || whiteAlpha(t, l, g, 40, 40) < 200 {
		t.Error("a new download forgot the chosen drawing")
	}

	// Its own white version: a plain square.
	sq := image.NewNRGBA(image.Rect(0, 0, 30, 30))
	for i := range sq.Pix {
		sq.Pix[i] = 255
	}
	before := g.Version
	g, err = l.SetOwnVariant(ctx, g, "white", pngOf(t, sq))
	if err != nil {
		t.Fatal(err)
	}
	if g.Version <= before || len(g.Own) != 1 || g.Own[0] != "white" {
		t.Fatalf("the own version wasn't recorded: version %d, own %v", g.Version, g.Own)
	}
	ownWhite := func() bool {
		m, err := png.Decode(bytes.NewReader(must(os.ReadFile(l.ImagePath(g, "white")))))
		return err == nil && m.Bounds().Dx() == 30
	}
	if !ownWhite() {
		t.Fatal("the white picture isn't the own one")
	}
	if err := l.store(ctx, g, pngOf(t, discWithLetter()), LogoCandidate{Source: "test"}); err != nil {
		t.Fatal(err)
	}
	_ = s.DB.SetSetting(ctx, "logoMatteVersion", "")
	_ = l.RemakeVariants(ctx)
	g, _ = s.LogoByID(ctx, g.ID)
	if !ownWhite() {
		t.Error("a new download or redraw replaced the own white version")
	}
	if g, err = l.RemoveOwnVariant(ctx, g, "white"); err != nil {
		t.Fatal(err)
	}
	if ownWhite() || len(g.Own) != 0 {
		t.Error("removing the own version didn't go back to the drawn one")
	}
	if _, err := l.SetOwnVariant(ctx, g, "sideways", pngOf(t, sq)); err == nil {
		t.Error("an unknown version was allowed")
	}
}

func must[T any](v T, err error) T {
	if err != nil {
		panic(err)
	}
	return v
}
