// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package brandart

import (
	"image"
	"image/draw"
	"math"
)

// Kit is everything needed to draw the family in one concept.
type Kit struct {
	Concept Concept
	Pal     Palette
}

// NewKit is the family in concept c with the house palette.
func NewKit(c Concept) Kit { return Kit{Concept: c, Pal: HousePalette()} }

// Mark is one app's mark at a size: small below 48 pixels.
func (k Kit) Mark(p Product, px int) Mark { return Design(k.Concept, p, k.Pal, px > 0 && px < 48) }

// backOn paints the app's background inside outline.
func backOn(m Mark, outline Path) []Layer {
	var out []Layer
	for _, p := range m.Back {
		out = append(out, Layer{outline, p})
	}
	return out
}

func glyphAt(layers []Layer, k float64) []Layer {
	c := Pt{Page / 2, Page / 2}
	f := func(q Pt) Pt { return c.add(q.sub(c).mul(k)) }
	var out []Layer
	for _, l := range layers {
		p := l.Paint
		p.From, p.To = f(p.From), f(p.To)
		out = append(out, Layer{l.Path.Map(f), p})
	}
	return out
}

func square() Path { return Rect(0, 0, Page, Page, 0) }

// Mono is the mark in one colour with no background.
func (k Kit) Mono(p Product, px int, c Colour, s float64) Art {
	m := k.Mark(p, px)
	return Art{W: Page, H: Page, Layers: glyphAt([]Layer{{m.MonoPath(), Fill(c)}}, s)}
}

// Tile is the mark on its own rounded square, for the places that show the picture as it is:
// the web, Windows, Linux, the docs. margin is the clear border (a fraction of the page).
func (k Kit) Tile(p Product, px int) Art {
	m := k.Mark(p, px)
	margin, radius, scale := Page*0.03, Page*0.22, 1.36
	if px > 0 && px < 48 {
		// The smallest sizes use every pixel: no margin, a smaller radius, a bigger glyph.
		margin, radius, scale = 0, Page*0.2, 1.08
	}
	outline := Rect(margin, margin, Page-2*margin, Page-2*margin, radius)
	return Art{W: Page, H: Page, Layers: append(backOn(m, outline), glyphAt(m.Glyph(), scale)...)}
}

