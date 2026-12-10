// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package madelogo

import (
	"strconv"
	"strings"
	"unicode"

	"golang.org/x/text/unicode/norm"
)

// The lettering: WittyTV's own stroke letters, drawn as lines so a name looks the same in
// every browser and app (no font on the device is asked for). Capitals only, on a grid six
// units high; each glyph is path data with M, L, Q and Z, which scale and slant as plain
// points. A name with letters outside this set falls back to the device's own sans-serif.

type glyph struct {
	w float64 // advance, before the gap between letters
	d string
}

const capHeight = 6.0

var glyphs = map[rune]glyph{
	'A':  {4, "M0,6 L0,2 Q0,0 2,0 Q4,0 4,2 L4,6 M0,3.6 L4,3.6"},
	'B':  {4, "M0,3 L2.5,3 Q3.8,3 3.8,1.5 Q3.8,0 2.5,0 L0,0 L0,6 L2.7,6 Q4,6 4,4.5 Q4,3 2.7,3"},
	'C':  {4, "M4,1 Q3.3,0 2,0 Q0,0 0,3 Q0,6 2,6 Q3.3,6 4,5"},
	'D':  {4, "M0,0 L0,6 L1.8,6 Q4,6 4,3 Q4,0 1.8,0 Z"},
	'E':  {3.6, "M3.6,0 L0,0 L0,6 L3.6,6 M0,3 L2.8,3"},
	'F':  {3.6, "M3.6,0 L0,0 L0,6 M0,3 L2.8,3"},
	'G':  {4, "M4,1 Q3.3,0 2,0 Q0,0 0,3 Q0,6 2,6 Q4,6 4,4 L4,3.3 L2.4,3.3"},
	'H':  {4, "M0,0 L0,6 M4,0 L4,6 M0,3 L4,3"},
	'I':  {0, "M0,0 L0,6"},
	'J':  {3.6, "M3.6,0 L3.6,4.2 Q3.6,6 1.8,6 Q0,6 0,4.6"},
	'K':  {4, "M0,0 L0,6 M4,0 L0,3.6 M1.4,2.7 L4,6"},
	'L':  {3.4, "M0,0 L0,6 L3.4,6"},
	'M':  {5, "M0,6 L0,0 L2.5,3.6 L5,0 L5,6"},
	'N':  {4, "M0,6 L0,0 L4,6 L4,0"},
	'O':  {4.4, "M2.2,0 Q4.4,0 4.4,3 Q4.4,6 2.2,6 Q0,6 0,3 Q0,0 2.2,0 Z"},
	'P':  {4, "M0,6 L0,0 L2.6,0 Q4,0 4,1.7 Q4,3.4 2.6,3.4 L0,3.4"},
	'Q':  {4.4, "M2.2,0 Q4.4,0 4.4,3 Q4.4,6 2.2,6 Q0,6 0,3 Q0,0 2.2,0 Z M2.8,4.4 L4.6,6.4"},
	'R':  {4, "M0,6 L0,0 L2.6,0 Q4,0 4,1.7 Q4,3.4 2.6,3.4 L0,3.4 M2.2,3.4 L4,6"},
	'S':  {4, "M4,1 Q3.4,0 2,0 Q0,0 0,1.6 Q0,3 2,3 Q4,3 4,4.4 Q4,6 2,6 Q0.6,6 0,5"},
	'T':  {4, "M0,0 L4,0 M2,0 L2,6"},
	'U':  {4, "M0,0 L0,4 Q0,6 2,6 Q4,6 4,4 L4,0"},
	'V':  {4, "M0,0 L2,6 L4,0"},
	'W':  {5.6, "M0,0 L1.3,6 L2.8,2.2 L4.3,6 L5.6,0"},
	'X':  {4, "M0,0 L4,6 M4,0 L0,6"},
	'Y':  {4, "M0,0 L2,3 L4,0 M2,3 L2,6"},
	'Z':  {4, "M0,0 L4,0 L0,6 L4,6"},
	'0':  {3.6, "M1.8,0 Q3.6,0 3.6,3 Q3.6,6 1.8,6 Q0,6 0,3 Q0,0 1.8,0 Z"},
	'1':  {1.8, "M0,1.3 L1.8,0 L1.8,6"},
	'2':  {4, "M0,1.2 Q0.6,0 2,0 Q4,0 4,1.8 Q4,3 0,6 L4,6"},
	'3':  {4, "M0,0.8 Q0.6,0 2,0 Q4,0 4,1.5 Q4,3 2,3 Q4,3 4,4.5 Q4,6 2,6 Q0.6,6 0,5.2 M1.4,3 L2,3"},
	'4':  {4, "M3,6 L3,0 L0,4.2 L4,4.2"},
	'5':  {4, "M3.8,0 L0.4,0 L0,3 Q0.8,2.4 2,2.4 Q4,2.4 4,4.2 Q4,6 2,6 Q0.6,6 0,5.2"},
	'6':  {4, "M3.6,0.6 Q3,0 2,0 Q0,0 0,3.5 Q0,6 2,6 Q4,6 4,4.3 Q4,2.6 2,2.6 Q0.6,2.6 0,3.8"},
	'7':  {4, "M0,0 L4,0 L1.4,6"},
	'8':  {4, "M2,3 Q0.2,3 0.2,1.5 Q0.2,0 2,0 Q3.8,0 3.8,1.5 Q3.8,3 2,3 Q0,3 0,4.5 Q0,6 2,6 Q4,6 4,4.5 Q4,3 2,3 Z"},
	'9':  {4, "M0.4,5.4 Q1,6 2,6 Q4,6 4,2.5 Q4,0 2,0 Q0,0 0,1.7 Q0,3.4 2,3.4 Q3.4,3.4 4,2.2"},
	'&':  {4, "M4,6 L0.8,2 Q0.4,1.4 0.6,0.8 Q1,0 1.8,0 Q2.8,0 2.8,1 Q2.8,1.8 1.6,2.6 Q0,3.6 0,4.6 Q0,6 1.8,6 Q3,6 4,4.2"},
	'\'': {0, "M0,0 L0,1.6"},
	'-':  {2.6, "M0,3.4 L2.6,3.4"},
	'.':  {0, "M0,5.95 L0,6"},
	',':  {0.4, "M0.4,5.6 L0,6.8"},
	'!':  {0, "M0,0 L0,4.2 M0,5.95 L0,6"},
	'?':  {4, "M0,1.2 Q0.6,0 2,0 Q4,0 4,1.6 Q4,2.8 2,3.4 L2,4.2 M2,5.95 L2,6"},
	':':  {0, "M0,1.95 L0,2 M0,5.95 L0,6"},
	'+':  {4, "M0,3 L4,3 M2,1 L2,5"},
	'/':  {3, "M3,0 L0,6"},
	'(':  {1.8, "M1.8,0 Q0,1.5 0,3 Q0,4.5 1.8,6"},
	')':  {1.8, "M0,0 Q1.8,1.5 1.8,3 Q1.8,4.5 0,6"},
	'#':  {4.4, "M1.4,0 L0.8,6 M3.6,0 L3,6 M0,2 L4.4,2 M0,4 L4.4,4"},
	'*':  {3.6, "M1.8,1 L1.8,5 M0,2 L3.6,4 M0,4 L3.6,2"},
	' ':  {2.2, ""},
}

// foldName puts a name in the letters there are: capitals, accents taken off (É is E),
// ß as SS, and the rest of what's typed alike (curly quotes, dashes) as the plain one.
// ok is false when a letter or number has no glyph at all, for the device's font to draw.
func foldName(name string) (out string, ok bool) {
	var b strings.Builder
	ok = true
	for _, r := range norm.NFD.String(strings.TrimSpace(name)) {
		if unicode.Is(unicode.Mn, r) {
			continue
		}
		switch r {
		case 'ß':
			b.WriteString("SS")
			continue
		case '‘', '’', '`', '´':
			r = '\''
		case '–', '—', '‐', '‑':
			r = '-'
		case '\t', '\n', '\r', '_', ' ':
			r = ' '
		case '“', '”', '"':
			continue
		case 'æ', 'Æ':
			b.WriteString("AE")
			continue
		case 'ø', 'Ø':
			r = 'O'
		}
		r = unicode.ToUpper(r)
		if _, have := glyphs[r]; have {
			b.WriteRune(r)
		} else if unicode.IsLetter(r) || unicode.IsNumber(r) {
			ok = false
			b.WriteRune(r)
		}
	}
	return strings.Join(strings.Fields(b.String()), " "), ok
}

// letterGap is the space between letters, in grid units, past the stroke's own width.
const letterGap = 1.5

// textWidth is how wide a folded line is, in grid units, at a stroke weight and tracking.
func textWidth(s string, weight, track float64) float64 {
	w := 0.0
	n := 0
	for _, r := range s {
		g := glyphs[r]
		w += g.w + weight
		n++
	}
	if n > 1 {
		w += float64(n-1) * (letterGap + track)
	}
	return w
}

// letters draws one line of folded text as path data: its top left at x, y, each grid unit
// size wide, slanted by slant (0 upright; 0.2 leans a fifth of the height). The stroke
// weight sits inside the box, so the line is exactly textWidth*size wide.
func letters(s string, x, y, size, weight, track, slant float64) string {
	var b strings.Builder
	pen := weight / 2
	for _, r := range s {
		g := glyphs[r]
		if g.d != "" {
			writeGlyph(&b, g.d, func(gx, gy float64) (float64, float64) {
				gx += pen
				gy = gy*(capHeight-weight)/capHeight + weight/2
				return x + (gx+(capHeight-gy)*slant)*size, y + gy*size
			})
		}
		pen += g.w + weight + letterGap + track
	}
	return b.String()
}

// writeGlyph copies path data, moving each x,y pair through at.
func writeGlyph(b *strings.Builder, d string, at func(x, y float64) (float64, float64)) {
	for _, tok := range strings.Fields(d) {
		cmd := ""
		if c := tok[0]; c >= 'A' && c <= 'Z' {
			cmd, tok = tok[:1], tok[1:]
			b.WriteString(cmd)
		}
		if tok == "" {
			continue
		}
		xs, ys, _ := strings.Cut(tok, ",")
		px, _ := strconv.ParseFloat(xs, 64)
		py, _ := strconv.ParseFloat(ys, 64)
		px, py = at(px, py)
		if cmd == "" {
			b.WriteByte(' ')
		}
		b.WriteString(num(px))
		b.WriteByte(',')
		b.WriteString(num(py))
		b.WriteByte(' ')
	}
}

// num writes a coordinate with two decimals at most.
func num(v float64) string {
	s := strconv.FormatFloat(v, 'f', 2, 64)
	s = strings.TrimRight(strings.TrimRight(s, "0"), ".")
	if s == "-0" || s == "" {
		return "0"
	}
	return s
}
