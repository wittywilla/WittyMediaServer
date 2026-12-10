// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package madelogo

import (
	"fmt"
	"math"
	"strings"
)

// pen draws shapes in one paint: white for what shows, black for what is cut out, inside
// the stencil (mask) that every made logo is. Coordinates are a motif's own 100 by 100 box.
type pen struct {
	b *strings.Builder
	c string // "#fff" or "#000"
}

func (p *pen) fill(d string) {
	fmt.Fprintf(p.b, `<path d="%s" fill="%s" fill-rule="evenodd"/>`, d, p.c)
}

func (p *pen) stroke(d string, w float64) {
	fmt.Fprintf(p.b, `<path d="%s" fill="none" stroke="%s" stroke-width="%s" stroke-linecap="round" stroke-linejoin="round"/>`, d, p.c, num(w))
}

func (p *pen) circle(cx, cy, r float64) { p.fill(circ(cx, cy, r)) }

func (p *pen) ring(cx, cy, r, w float64) { p.stroke(circ(cx, cy, r), w) }

func (p *pen) line(x1, y1, x2, y2, w float64) {
	p.stroke("M"+pt(x1, y1)+" L"+pt(x2, y2), w)
}

// with draws in the other paint for a moment: a cut inside a shape, or a shape inside a cut.
func (p *pen) with(c string, f func()) {
	was := p.c
	p.c = c
	f()
	p.c = was
}

// cut is the paint that takes away from what this pen draws.
func (p *pen) cut() string {
	if p.c == white {
		return black
	}
	return white
}

const (
	white = "#fff"
	black = "#000"
)

func pt(x, y float64) string { return num(x) + "," + num(y) }

// circ is a circle as path data, so it can share a path with holes.
func circ(cx, cy, r float64) string {
	return fmt.Sprintf("M%s A%s,%s 0 1,0 %s A%s,%s 0 1,0 %s Z", pt(cx-r, cy), num(r), num(r), pt(cx+r, cy), num(r), num(r), pt(cx-r, cy))
}

func ellipse(cx, cy, rx, ry float64) string {
	return fmt.Sprintf("M%s A%s,%s 0 1,0 %s A%s,%s 0 1,0 %s Z", pt(cx-rx, cy), num(rx), num(ry), pt(cx+rx, cy), num(rx), num(ry), pt(cx-rx, cy))
}

// rrect is a rectangle with rounded corners.
func rrect(x, y, w, h, r float64) string {
	r = math.Min(r, math.Min(w, h)/2)
	if r <= 0 {
		return fmt.Sprintf("M%s L%s L%s L%s Z", pt(x, y), pt(x+w, y), pt(x+w, y+h), pt(x, y+h))
	}
	q := num(r) + "," + num(r) + " 0 0,1 "
	return "M" + pt(x+r, y) + " L" + pt(x+w-r, y) + " A" + q + pt(x+w, y+r) + " L" + pt(x+w, y+h-r) + " A" + q + pt(x+w-r, y+h) +
		" L" + pt(x+r, y+h) + " A" + q + pt(x, y+h-r) + " L" + pt(x, y+r) + " A" + q + pt(x+r, y) + " Z"
}

// poly joins points (x, y, x, y…) into a closed shape.
func poly(xy ...float64) string {
	var b strings.Builder
	for i := 0; i+1 < len(xy); i += 2 {
		if i == 0 {
			b.WriteString("M")
		} else {
			b.WriteString(" L")
		}
		b.WriteString(pt(xy[i], xy[i+1]))
	}
	b.WriteString(" Z")
	return b.String()
}

// open joins points without closing.
func open(xy ...float64) string {
	s := poly(xy...)
	return strings.TrimSuffix(s, " Z")
}

// around is n points on a circle, starting at rot degrees (0 = straight up).
func around(n int, cx, cy, r, rot float64) []float64 {
	out := make([]float64, 0, 2*n)
	for i := range n {
		a := (rot + 360*float64(i)/float64(n)) * math.Pi / 180
		out = append(out, cx+r*math.Sin(a), cy-r*math.Cos(a))
	}
	return out
}

// star is n points alternating between an outer and an inner radius.
func star(n int, cx, cy, r1, r2, rot float64) []float64 {
	out := make([]float64, 0, 4*n)
	for i := range 2 * n {
		r := r1
		if i%2 == 1 {
			r = r2
		}
		a := (rot + 180*float64(i)/float64(n)) * math.Pi / 180
		out = append(out, cx+r*math.Sin(a), cy-r*math.Cos(a))
	}
	return out
}

// arc is part of a circle, from a0 to a1 degrees clockwise (0 = straight up).
func arc(cx, cy, r, a0, a1 float64) string {
	p := func(a float64) (float64, float64) {
		a *= math.Pi / 180
		return cx + r*math.Sin(a), cy - r*math.Cos(a)
	}
	x0, y0 := p(a0)
	x1, y1 := p(a1)
	large := 0
	if a1-a0 > 180 {
		large = 1
	}
	return fmt.Sprintf("M%s A%s,%s 0 %d,1 %s", pt(x0, y0), num(r), num(r), large, pt(x1, y1))
}

// rng is a small, fixed random source: the same seed gives the same logo on every machine.
type rng uint64

func (r *rng) next() uint64 {
	*r += 0x9e3779b97f4a7c15
	z := uint64(*r)
	z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9
	z = (z ^ (z >> 27)) * 0x94d049bb133111eb
	return z ^ (z >> 31)
}

func (r *rng) intn(n int) int { return int(r.next() % uint64(n)) }

// between is a number from a up to b.
func (r *rng) between(a, b float64) float64 {
	return a + (b-a)*float64(r.next()>>11)/float64(1<<53)
}
