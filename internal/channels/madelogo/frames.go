// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package madelogo

import "strings"

// A frame is the outline an emblem sits in: its silhouette is what tells two logos apart
// from across a room. Inner is how much of the 100 box a motif may fill inside it, and Dy
// where its middle is, for frames heavier at one end.
type frame struct {
	name  string
	d     string
	inner float64
	dy    float64
}

var frames = []frame{
	{"circle", circ(50, 50, 48), 0.62, 0},
	{"rounded square", rrect(3, 3, 94, 94, 22), 0.66, 0},
	{"hexagon", poly(around(6, 50, 50, 49, 0)...), 0.6, 0},
	{"shield", "M50,2 L95,14 Q95,70 50,98 Q5,70 5,14 Z", 0.54, -6},
	{"diamond", poly(50, 1, 99, 50, 50, 99, 1, 50), 0.48, 0},
	{"octagon", poly(around(8, 50, 50, 50, 22.5)...), 0.64, 0},
	{"burst", poly(star(16, 50, 50, 50, 42, 0)...), 0.56, 0},
	{"ticket", ticket(), 0.6, 0},
	{"screen", "M8,10 Q50,2 92,10 Q98,50 92,82 Q50,90 8,82 Q2,50 8,10 Z M24,86 L20,98 L32,98 L34,87 Z M76,86 L80,98 L68,98 L66,87 Z", 0.6, -4},
	{"slant", poly(18, 6, 98, 6, 82, 94, 2, 94), 0.56, 0},
	{"arch", "M6,98 L6,46 Q6,2 50,2 Q94,2 94,46 L94,98 Z", 0.62, 6},
	{"scallop", scallop(), 0.6, 0},
}

// ticket: a rounded square with a half-round bite out of each side.
func ticket() string {
	return "M14,4 L86,4 Q96,4 96,14 L96,38 A12,12 0 0,0 96,62 L96,86 Q96,96 86,96 L14,96 Q4,96 4,86 L4,62 A12,12 0 0,0 4,38 L4,14 Q4,4 14,4 Z"
}

// scallop: a round seal edged with twenty bumps.
func scallop() string {
	pts := around(20, 50, 50, 44, 0)
	var b strings.Builder
	b.WriteString("M" + pt(pts[0], pts[1]))
	for i := 0; i < 20; i++ {
		j := (i + 1) % 20
		b.WriteString(" A7,7 0 0,1 " + pt(pts[2*j], pts[2*j+1]))
	}
	b.WriteString(" Z")
	return b.String()
}
