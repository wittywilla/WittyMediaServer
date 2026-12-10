// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package madelogo

import (
	"fmt"
	"hash/fnv"
	"html"
	"math"
	"strconv"
	"strings"
)

// Version goes up whenever a change here draws any logo differently, so pictures kept by a
// browser or an app are asked for again.
const Version = 1

// Design is one logo's choices. Every part comes from the channel's kind and its number, so
// a channel keeps its logo across restarts and through a change of name.
type Design struct {
	Theme  Theme  `json:"theme"`
	Frame  int    `json:"frame"`
	Motif  int    `json:"motif"`
	Fill   int    `json:"fill"`   // fillBare, fillOutline or fillSolid
	Layout int    `json:"layout"` // with the name: layoutStack, layoutSide or layoutPlate
	Type   int    `json:"type"`   // one of typeStyles
	Seed   uint64 `json:"-"`      // the motif's own proportions
}

const (
	fillBare    = iota // the picture alone
	fillOutline        // the frame's outline around the picture
	fillSolid          // the picture cut out of a solid frame
	fills
)

const (
	layoutStack = iota // the emblem over the name
	layoutSide         // the emblem beside the name
	layoutPlate        // the emblem over a plate with the name cut out of it
	layouts
)

// typeStyles: the lettering's stroke weight, slant and spacing.
var typeStyles = []struct{ weight, slant, track float64 }{
	{1.0, 0, 0.4},
	{1.45, 0, 0},
	{1.0, 0.17, 0.2},
	{1.45, 0.17, 0.6},
}

// Pick is the design for a channel. Each choice steps by an amount that shares no factor
// with how many there are, from a starting point hashed from the kind, so channels whose
// numbers follow one another always differ in frame, picture, fill and lettering.
func Pick(t Theme, id int64) Design {
	if _, ok := themes[t.Kind]; !ok {
		t.Kind = "general"
	}
	n := uint64(id)
	at := func(part string, step uint64, count int) int {
		h := fnv.New64a()
		h.Write([]byte("wittytv-logo/" + t.Kind + "/" + part))
		return int((h.Sum64()%uint64(count) + n*step) % uint64(count))
	}
	h := fnv.New64a()
	fmt.Fprintf(h, "wittytv-logo/%s/%d/%d", t.Kind, t.Decade, id)
	return Design{
		Theme:  t,
		Frame:  at("frame", 5, len(frames)),
		Motif:  at("motif", 1, len(info(t.Kind).motifs)),
		Fill:   at("fill", 2, fills),
		Layout: at("layout", 1, layouts),
		Type:   at("type", 3, len(typeStyles)),
		Seed:   h.Sum64(),
	}
}

// Key names a design for caching: the same key is the same picture.
func (d Design) Key() string {
	return fmt.Sprintf("%d-%s-%d-%x%d%d%d%d-%x", Version, d.Theme.Kind, d.Theme.Decade, d.Frame, d.Motif, d.Fill, d.Layout, d.Type, d.Seed>>40)
}

// Count is how many designs a kind of channel has: with its name, and the emblem alone.
func Count(kind string) (withName, emblem int) {
	emblem = len(info(kind).motifs) * len(frames) * fills
	return emblem * layouts * len(typeStyles), emblem
}

// Variants a logo is drawn in, as the logos WittyTV downloads have them.
const (
	VariantWhite  = "white"  // for dark screens
	VariantDark   = "dark"   // for light screens
	VariantColour = "colour" // in its kind's own colour
)

// Colour is what a variant paints in.
func (d Design) Colour(variant string) string {
	switch variant {
	case VariantDark:
		return "#101218" // as the dark variants of downloaded logos
	case VariantColour:
		hue := info(d.Theme.Kind).hue + float64(d.Seed%41) - 20
		return hsl(hue, 0.72, 0.52)
	}
	return "#ffffff"
}

// Size of the picture: wide with the name, square without.
const (
	wideW, wideH = 300, 180
	squareSide   = 180
)

// SVG draws a design: with the channel's name in it, or the emblem alone.
func SVG(d Design, name string, withName bool, variant string) []byte {
	name = strings.TrimSpace(name)
	if name == "" {
		withName = false
	}
	w, h := float64(squareSide), float64(squareSide)
	if withName {
		w, h = wideW, wideH
	}
	var m strings.Builder
	p := &pen{b: &m, c: white}
	r := rng(d.Seed)
	if !withName {
		emblem(p, d, &r, 8, 8, 164)
	} else {
		ts := typeStyles[d.Type%len(typeStyles)]
		layout := d.Layout
		// Beside the emblem, a long single word would come out too small to read from
		// across the room: it goes under the emblem instead.
		if text, ok := foldName(name); layout == layoutSide && ok {
			if _, size := fit(text, ts, 142, 152, 3); size*capHeight < 30 {
				layout = layoutStack
			}
		}
		switch layout {
		case layoutSide:
			emblem(p, d, &r, 6, 22, 136)
			lettering(p, name, ts, 152, 14, 142, 152, 3, false)
		case layoutPlate:
			emblem(p, d, &r, 98, 2, 104)
			p.fill(rrect(4, 110, 292, 66, 16))
			p.with(black, func() { lettering(p, name, ts, 20, 120, 260, 46, 2, true) })
		default:
			emblem(p, d, &r, 92, 2, 116)
			lettering(p, name, ts, 6, 124, 288, 52, 2, true)
		}
	}
	label := html.EscapeString(name)
	if label == "" {
		label = html.EscapeString(Label(d.Theme.Kind))
	}
	ws, hs := num(w), num(h)
	var out strings.Builder
	fmt.Fprintf(&out, `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 %s %s" width="%s" height="%s" role="img" aria-label="%s">`, ws, hs, ws, hs, label)
	fmt.Fprintf(&out, `<title>%s</title>`, label)
	fmt.Fprintf(&out, `<defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="%s" height="%s">%s</mask></defs>`, ws, hs, m.String())
	fmt.Fprintf(&out, `<rect width="%s" height="%s" fill="%s" mask="url(#m)"/></svg>`, ws, hs, d.Colour(variant))
	return []byte(out.String())
}

// emblem draws the frame and picture in a square at x, y, size wide.
func emblem(p *pen, d Design, r *rng, x, y, size float64) {
	f := frames[d.Frame%len(frames)]
	ms := info(d.Theme.Kind).motifs
	mo := ms[d.Motif%len(ms)]
	fmt.Fprintf(p.b, `<g transform="translate(%s %s) scale(%s)">`, num(x), num(y), num(size/100))
	place := func(scale, dy float64) {
		off := 50 - 50*scale
		fmt.Fprintf(p.b, `<g transform="translate(%s %s) scale(%s)">`, num(off), num(off+dy), num(scale))
		mo(p, r, d.Theme)
		p.b.WriteString(`</g>`)
	}
	switch d.Fill {
	case fillOutline:
		p.b.WriteString(`<g transform="translate(4 4) scale(.92)">`)
		p.stroke(f.d, 7)
		p.b.WriteString(`</g>`)
		place(math.Min(f.inner*1.12, 0.74), f.dy*0.9)
	case fillSolid:
		p.fill(f.d)
		p.with(black, func() { place(math.Min(f.inner*1.08, 0.74), f.dy) })
	default:
		place(0.94, 0)
	}
	p.b.WriteString(`</g>`)
}

// lettering writes a name into a box, in as few lines as fit it best, as large as fits.
// centre: each line in the middle; otherwise from the left.
func lettering(p *pen, name string, ts struct{ weight, slant, track float64 }, x, y, w, h float64, maxLines int, centre bool) {
	text, ok := foldName(name)
	if !ok {
		deviceText(p, name, x, y, w, h, centre)
		return
	}
	best, bestSize := fit(text, ts, w, h, maxLines)
	if len(best) == 0 {
		return
	}
	block := (float64(len(best))*capHeight + float64(len(best)-1)*lineGap) * bestSize
	top := y + (h-block)/2
	var d strings.Builder
	for i, l := range best {
		lw := (textWidth(l, ts.weight, ts.track) + ts.slant*capHeight) * bestSize
		lx := x
		if centre {
			lx = x + (w-lw)/2
		}
		d.WriteString(letters(l, lx, top+float64(i)*(capHeight+lineGap)*bestSize, bestSize, ts.weight, ts.track, ts.slant))
	}
	p.stroke(strings.TrimSpace(d.String()), ts.weight*bestSize)
}

const lineGap = 2.6

// fit is how a folded name best goes into a box: its lines, and the size of a grid unit.
func fit(text string, ts struct{ weight, slant, track float64 }, w, h float64, maxLines int) ([]string, float64) {
	words := strings.Fields(text)
	if len(words) == 0 {
		return nil, 0
	}
	best, bestSize := []string{text}, 0.0
	for n := 1; n <= maxLines && n <= len(words); n++ {
		lines := wrap(words, n)
		widest := 0.0
		for _, l := range lines {
			widest = math.Max(widest, textWidth(l, ts.weight, ts.track)+ts.slant*capHeight)
		}
		size := math.Min(h/(float64(n)*capHeight+float64(n-1)*lineGap), w/widest)
		if size > bestSize*1.08 {
			best, bestSize = lines, size
		}
	}
	return best, bestSize
}

// wrap splits words into n lines as even in length as it can.
func wrap(words []string, n int) []string {
	if n <= 1 {
		return []string{strings.Join(words, " ")}
	}
	total := len(strings.Join(words, " "))
	target := float64(total) / float64(n)
	var lines []string
	var cur []string
	for i, wd := range words {
		left := len(words) - i
		need := n - len(lines) - 1
		line := strings.Join(append(cur, wd), " ")
		if len(cur) > 0 && (float64(len(line)) > target*1.15 || left <= need) && len(lines) < n-1 {
			lines = append(lines, strings.Join(cur, " "))
			cur = nil
		}
		cur = append(cur, wd)
	}
	return append(lines, strings.Join(cur, " "))
}

// deviceText: a name in letters WittyTV's lettering doesn't have, in the device's own font.
func deviceText(p *pen, name string, x, y, w, h float64, centre bool) {
	n := float64(len([]rune(name)))
	size := math.Min(h*0.62, w/math.Max(1, n*0.62))
	anchor, tx := "start", x
	if centre {
		anchor, tx = "middle", x+w/2
	}
	fmt.Fprintf(p.b, `<text x="%s" y="%s" font-family="system-ui, sans-serif" font-weight="800" font-size="%s" text-anchor="%s" dominant-baseline="central" fill="%s">%s</text>`,
		num(tx), num(y+h/2), num(size), anchor, p.c, html.EscapeString(name))
}

func hsl(h, s, l float64) string {
	h = math.Mod(math.Mod(h, 360)+360, 360) / 360
	f := func(n float64) float64 {
		k := math.Mod(n+h*12, 12)
		a := s * math.Min(l, 1-l)
		return l - a*math.Max(-1, math.Min(math.Min(k-3, 9-k), 1))
	}
	hex := func(v float64) string {
		s := strconv.FormatInt(int64(math.Round(v*255)), 16)
		if len(s) < 2 {
			s = "0" + s
		}
		return s
	}
	return "#" + hex(f(0)) + hex(f(8)) + hex(f(4))
}
