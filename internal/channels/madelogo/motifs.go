// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package madelogo

import (
	"fmt"
	"math"
	"strconv"
)

// Motifs: the picture in the middle of an emblem, one family per kind of channel. Each is
// drawn from plain shapes in a 100 by 100 box, and takes a few of its proportions from the
// channel's own random source, so two channels with the same motif still differ. They are
// WittyTV's own drawings: everyday symbols, nobody's mark.

type motif func(p *pen, r *rng, t Theme)

// --- broadcasting ---

func mTower(p *pen, r *rng, _ Theme) {
	p.stroke(open(28, 94, 50, 22, 72, 94), 7)
	bars := 2 + r.intn(2)
	for i := 1; i <= bars; i++ {
		y := 22 + 72*float64(i)/float64(bars+1)
		h := (y - 22) * 22 / 72
		p.line(50-h, y, 50+h, y, 5)
	}
	p.circle(50, 16, 8)
	arcs := 1 + r.intn(2)
	for i := 0; i < arcs; i++ {
		rad := 20 + 11*float64(i)
		p.stroke(arc(50, 16, rad, 50, 110), 5)
		p.stroke(arc(50, 16, rad, 250, 310), 5)
	}
}

func mWaves(p *pen, r *rng, _ Theme) {
	cx, cy := 22.0, 78.0
	p.circle(cx, cy, 10)
	n := 3 + r.intn(2)
	for i := 1; i <= n; i++ {
		p.stroke(arc(cx, cy, 10+float64(i)*62/float64(n), 2, 88), 8)
	}
}

func mDish(p *pen, r *rng, _ Theme) {
	tilt := r.between(-12, 12)
	p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 50 50)">`, num(tilt)))
	p.fill("M10,28 Q30,82 86,70 Q60,56 10,28 Z")
	p.line(42, 54, 70, 26, 5)
	p.circle(72, 24, 7)
	p.b.WriteString(`</g>`)
	p.fill(poly(40, 70, 60, 70, 70, 96, 30, 96))
}

// --- the day and the timetable ---

func mSunrise(p *pen, r *rng, _ Theme) {
	rays := 5 + r.intn(4)
	p.fill("M22,72 A28,28 0 0,1 78,72 Z")
	for i := 0; i < rays; i++ {
		a := -80 + 160*float64(i)/float64(rays-1)
		s, c := math.Sincos(a * math.Pi / 180)
		p.line(50+36*s, 72-36*c, 50+46*s, 72-46*c, 6)
	}
	p.line(6, 82, 94, 82, 7)
	if r.intn(2) == 0 {
		p.line(24, 94, 76, 94, 6)
	}
}

func mSunMoon(p *pen, r *rng, _ Theme) {
	p.fill("M50,14 A36,36 0 0,0 50,86 Z")
	p.fill("M56,14 A36,36 0 0,1 56,86 A26,26 0 0,0 56,14 Z")
	n := 3 + r.intn(3)
	for i := 0; i < n; i++ {
		a := 200 + 140*float64(i)/float64(n-1)
		s, c := math.Sincos(a * math.Pi / 180)
		p.line(46+40*s, 50-40*c, 46+48*s, 50-48*c, 5)
	}
}

func mClock(p *pen, r *rng, _ Theme) {
	p.ring(50, 50, 40, 8)
	ticks := []int{4, 12}[r.intn(2)]
	for i := 0; i < ticks; i++ {
		a := float64(i) * 360 / float64(ticks) * math.Pi / 180
		s, c := math.Sincos(a)
		p.line(50+28*s, 50-28*c, 50+32*s, 50-32*c, 4)
	}
	h := float64(r.intn(12)) * 30
	m := float64(r.intn(4)) * 90
	hs, hc := math.Sincos(h * math.Pi / 180)
	ms, mc := math.Sincos(m * math.Pi / 180)
	p.line(50, 50, 50+16*hs, 50-16*hc, 7)
	p.line(50, 50, 50+25*ms, 50-25*mc, 5)
	p.circle(50, 50, 5)
}

func mCalendar(p *pen, r *rng, _ Theme) {
	p.fill(rrect(8, 16, 84, 78, 10) + " " + rrect(16, 36, 68, 50, 3))
	p.fill(rrect(26, 6, 9, 20, 4))
	p.fill(rrect(65, 6, 9, 20, 4))
	on := r.intn(9)
	for i := 0; i < 9; i++ {
		x, y := 22+float64(i%3)*20, 42+float64(i/3)*14
		if i == on {
			p.fill(rrect(x-2, y-2, 18, 14, 2))
		} else {
			p.fill(rrect(x+3, y+1, 8, 7, 1))
		}
	}
}

func mDial(p *pen, r *rng, _ Theme) {
	n := 8 + r.intn(5)
	p.fill(poly(star(n, 50, 50, 46, 40, 0)...) + " " + circ(50, 50, 22))
	a := float64(r.intn(n)) * 360 / float64(n) * math.Pi / 180
	s, c := math.Sincos(a)
	p.line(50, 50, 50+16*s, 50-16*c, 8)
}

// --- decades: the years themselves, in big figures ---

func decadeLabel(t Theme) string {
	if t.Decade <= 0 {
		return "TV"
	}
	if t.Decade >= 2000 {
		return strconv.Itoa(t.Decade/10*10) + "S"
	}
	return strconv.Itoa(t.Decade%100) + "S"
}

func decadeFigures(p *pen, t Theme, y, h float64) {
	s := decadeLabel(t)
	w := textWidth(s, 1.6, 0)
	size := math.Min(h/capHeight, 88/w)
	x := 50 - w*size/2
	p.stroke(letters(s, x, y+(h-capHeight*size)/2, size, 1.6, 0, 0), 1.6*size)
}

func mDecadeRays(p *pen, r *rng, t Theme) {
	n := 7 + r.intn(4)
	for i := 0; i < n; i++ {
		a := -70 + 140*float64(i)/float64(n-1)
		s, c := math.Sincos(a * math.Pi / 180)
		p.line(50+30*s, 60-30*c, 50+48*s, 60-48*c, 5)
	}
	decadeFigures(p, t, 44, 40)
}

func mDecadeStripes(p *pen, r *rng, t Theme) {
	decadeFigures(p, t, 8, 46)
	n := 2 + r.intn(2)
	for i := 0; i < n; i++ {
		y := 66 + float64(i)*11
		p.fill(rrect(8+float64(i)*6, y, 84-float64(i)*12, 6, 3))
	}
}

func mDecadeBurst(p *pen, r *rng, t Theme) {
	n := 10 + r.intn(6)
	p.stroke(poly(star(n, 50, 50, 48, 38, r.between(0, 20))...), 5)
	decadeFigures(p, t, 30, 40)
}

// --- comedy and drama ---

func mGrin(p *pen, r *rng, _ Theme) {
	p.fill(circ(50, 50, 44) + " " + circ(35, 38, 6) + " " + circ(65, 38, 6) + " M24,56 Q50,90 76,56 Q50,68 24,56 Z")
	_ = r
}

func mBurst(p *pen, r *rng, _ Theme) {
	n := 10 + r.intn(7)
	pts := star(n, 50, 50, 48, 30, r.between(0, 30))
	for i := 0; i < len(pts); i += 4 {
		k := r.between(0.8, 1)
		pts[i] = 50 + (pts[i]-50)*k
		pts[i+1] = 50 + (pts[i+1]-50)*k
	}
	p.fill(poly(pts...) + " " + circ(50, 50, 12))
}

func mWink(p *pen, r *rng, _ Theme) {
	p.ring(50, 50, 40, 8)
	p.circle(36, 40, 6)
	p.stroke("M58,40 Q65,34 72,40", 6)
	p.stroke("M30,60 Q50,78 70,60", 7)
	_ = r
}

func mCurtain(p *pen, r *rng, _ Theme) {
	p.fill("M4,8 L46,8 Q40,50 18,58 Q30,72 26,96 L4,96 Z")
	p.fill("M96,8 L54,8 Q60,50 82,58 Q70,72 74,96 L96,96 Z")
	n := 4 + r.intn(3)
	for i := 0; i < n; i++ {
		w := 92 / float64(n)
		x := 4 + w*float64(i)
		p.fill(fmt.Sprintf("M%s L%s Q%s %s Z", pt(x, 4), pt(x+w, 4), pt(x+w/2, 22), pt(x, 4)))
	}
}

func mMask(p *pen, r *rng, _ Theme) {
	sad := r.intn(2) == 0
	mouth := "M34,70 Q50,58 66,70 Q50,64 34,70 Z"
	if !sad {
		mouth = "M32,62 Q50,82 68,62 Q50,70 32,62 Z"
	}
	p.fill("M14,14 Q50,4 86,14 Q90,64 50,94 Q10,64 14,14 Z M28,40 Q36,30 44,40 Q36,46 28,40 Z M56,40 Q64,30 72,40 Q64,46 56,40 Z " + mouth)
}

func mSpotlight(p *pen, r *rng, _ Theme) {
	w := r.between(26, 40)
	p.fill(poly(42, 10, 58, 10, 50+w, 76, 50-w, 76))
	p.fill(ellipse(50, 82, w+6, 10))
	p.fill(rrect(36, 2, 28, 14, 4))
}

// --- horror ---

func mGhost(p *pen, r *rng, _ Theme) {
	n := 3 + r.intn(2)
	d := "M18,96 L18,46 Q18,8 50,8 Q82,8 82,46 L82,96"
	w := 64 / float64(n)
	for i := 0; i < n; i++ {
		x := 82 - w*float64(i)
		d += fmt.Sprintf(" Q%s %s", pt(x-w/2, 80), pt(x-w, 96))
	}
	d += " Z " + ellipse(38, 42, 6, 9) + " " + ellipse(62, 42, 6, 9)
	if r.intn(2) == 0 {
		d += " " + ellipse(50, 64, 6, 8)
	}
	p.fill(d)
}

func mBatMoon(p *pen, r *rng, _ Theme) {
	p.ring(50, 50, 44, 5)
	y := r.between(44, 56)
	p.fill(fmt.Sprintf("M50,%s Q44,%s 40,%s Q30,%s 8,%s Q20,%s 18,%s Q30,%s 34,%s Q42,%s 50,%s Q58,%s 66,%s Q70,%s 82,%s Q80,%s 92,%s Q70,%s 60,%s Q56,%s 50,%s Z",
		num(y-14), num(y-14), num(y-6), num(y-14), num(y-6), num(y), num(y+12), num(y+4), num(y+14), num(y+8), num(y+16),
		num(y+8), num(y+14), num(y+4), num(y+12), num(y), num(y-6), num(y-14), num(y-6), num(y-14), num(y-14)))
	p.fill(poly(44, y-12, 42, y-22, 48, y-14) + " " + poly(56, y-12, 58, y-22, 52, y-14))
}

func mFangs(p *pen, r *rng, _ Theme) {
	p.fill("M6,30 Q50,64 94,30 Q50,96 6,30 Z")
	p.fill(poly(30, 44, 38, 48, 34, 70))
	p.fill(poly(70, 44, 62, 48, 66, 70))
	n := 2 + r.intn(3)
	for i := 0; i < n; i++ {
		x := 20 + float64(i)*60/float64(n)
		p.fill(fmt.Sprintf("M%s L%s L%s Q%s %s Q%s %s Z", pt(x, 4), pt(x+12, 4), pt(x+12, 14), pt(x+12, 24), pt(x+6, 24), pt(x, 24), pt(x, 14)))
	}
}

// --- science fiction and fantasy ---

func mPlanet(p *pen, r *rng, _ Theme) {
	tilt := r.between(-30, 30)
	p.circle(50, 50, 26)
	p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 50 50)">`, num(tilt)))
	p.stroke(ellipse(50, 50, 46, 13), 6)
	p.b.WriteString(`</g>`)
	if r.intn(2) == 0 {
		p.circle(84, 16, 5)
	}
}

func mRocket(p *pen, r *rng, _ Theme) {
	lean := r.between(-20, 20)
	p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 50 50)">`, num(lean)))
	p.fill("M50,4 Q70,22 68,66 L32,66 Q30,22 50,4 Z " + circ(50, 36, 8))
	p.fill(poly(32, 50, 18, 74, 32, 70))
	p.fill(poly(68, 50, 82, 74, 68, 70))
	p.fill("M38,72 L62,72 Q58,90 50,98 Q42,90 38,72 Z")
	p.b.WriteString(`</g>`)
}

func mSaucer(p *pen, r *rng, _ Theme) {
	p.fill("M30,46 Q30,20 50,20 Q70,20 70,46 Z")
	p.fill(ellipse(50, 50, 46, 12) + " " + circ(28, 50, 3.5) + " " + circ(50, 53, 3.5) + " " + circ(72, 50, 3.5))
	n := 2 + r.intn(3)
	for i := 0; i < n; i++ {
		x := 50 + (float64(i)-float64(n-1)/2)*14
		p.line(x, 70, x+(x-50)*0.5, 94, 5)
	}
}

func mAtom(p *pen, r *rng, _ Theme) {
	n := 2 + r.intn(2)
	for i := 0; i < n; i++ {
		p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 50 50)">`, num(float64(i)*180/float64(n))))
		p.stroke(ellipse(50, 50, 46, 15), 5)
		p.b.WriteString(`</g>`)
	}
	p.circle(50, 50, 9)
}

func mCastle(p *pen, r *rng, _ Theme) {
	towers := 2 + r.intn(2)
	d := "M10,96 L10,40 L18,40 L18,32 L26,32 L26,40 L34,40 L34,32 L42,32 L42,40 L58,40 L58,32 L66,32 L66,40 L74,40 L74,32 L82,32 L82,40 L90,40 L90,96 Z"
	if towers == 3 {
		d += " M38,40 L38,18 L44,18 L44,12 L50,12 L50,18 L56,18 L56,12 L62,12 L62,40 Z"
	}
	p.fill(d + " M42,96 L42,74 Q50,62 58,74 L58,96 Z")
	p.line(50, 12, 50, 2, 3)
	p.fill(poly(50, 2, 64, 6, 50, 10))
}

func mGem(p *pen, r *rng, _ Theme) {
	top := r.between(26, 36)
	p.fill(poly(22, 14, 78, 14, 96, top, 50, 94, 4, top))
	p.with(p.cut(), func() {
		p.stroke(open(4, top, 96, top), 3)
		p.stroke(open(36, 14, 30, top, 50, 94, 70, top, 64, 14), 3)
	})
}

func mSparkle(p *pen, r *rng, _ Theme) {
	p.fill(poly(star(4, 44, 54, 42, 10, 0)...))
	n := 1 + r.intn(2)
	for i := 0; i < n; i++ {
		cx, cy, s := 80.0, 20.0+float64(i)*58, 14-float64(i)*4
		p.fill(poly(star(4, cx, cy, s, s/3.5, 0)...))
	}
}

// --- action and adventure ---

func mBolt(p *pen, r *rng, _ Theme) {
	k := r.between(-8, 8)
	p.fill(poly(58+k, 2, 18, 56, 46, 56, 36-k, 98, 82, 40, 54, 40, 70+k, 2))
}

func mChevrons(p *pen, r *rng, _ Theme) {
	n := 2 + r.intn(2)
	for i := 0; i < n; i++ {
		x := 10 + float64(i)*80/float64(n)
		p.stroke(open(x, 18, x+28, 50, x, 82), 13)
	}
}

func mCompass(p *pen, r *rng, _ Theme) {
	n := []int{4, 8}[r.intn(2)]
	p.ring(50, 50, 42, 5)
	p.fill(poly(star(n, 50, 50, 48, 10, 0)...))
	p.with(p.cut(), func() { p.circle(50, 50, 5) })
}

func mPeaks(p *pen, r *rng, _ Theme) {
	h := r.between(10, 24)
	p.fill(poly(2, 92, 38, h, 62, 60, 72, 40, 98, 92) + " " + poly(38, h, 30, h+18, 38, h+12, 46, h+18))
	p.line(38, h, 38, h-14+4, 3)
	p.fill(poly(38, h-12, 50, h-8, 38, h-4))
}

func mPin(p *pen, r *rng, _ Theme) {
	p.fill("M50,98 Q20,60 20,38 A30,30 0 0,1 80,38 Q80,60 50,98 Z " + circ(50, 38, 12))
	if r.intn(2) == 0 {
		p.stroke("M8,96 L92,96", 4)
	}
}

// --- animation and children ---

func mBall(p *pen, r *rng, _ Theme) {
	y := r.between(30, 50)
	p.fill(circ(64, y, 24))
	p.with(p.cut(), func() { p.stroke(arc(64, y, 14, 200, 280), 4) })
	for i := 0; i < 3; i++ {
		yy := y - 12 + float64(i)*12
		p.line(8+float64(i%2)*6, yy, 32, yy, 6)
	}
	p.stroke("M30,94 L98,94", 5)
}

func mSplat(p *pen, r *rng, _ Theme) {
	n := 7 + r.intn(4)
	pts := around(n, 50, 50, 30, r.between(0, 40))
	d := circ(50, 50, 30)
	for i := 0; i < len(pts); i += 2 {
		k := r.between(1.3, 1.6)
		cx, cy := 50+(pts[i]-50)*k, 50+(pts[i+1]-50)*k
		d += " " + circ(cx, cy, r.between(6, 11))
	}
	p.b.WriteString(`<g>`)
	p.c2fill(d)
	p.b.WriteString(`</g>`)
}

// c2fill fills shapes that overlap without their overlaps cancelling out.
func (p *pen) c2fill(d string) {
	fmt.Fprintf(p.b, `<path d="%s" fill="%s" fill-rule="nonzero"/>`, d, p.c)
}

func mBlocks(p *pen, r *rng, _ Theme) {
	p.fill(rrect(8, 52, 40, 40, 5) + " " + rrect(18, 62, 20, 20, 2))
	p.fill(rrect(52, 52, 40, 40, 5) + " " + circ(72, 72, 10))
	off := r.between(-8, 8)
	p.fill(rrect(30+off, 8, 40, 40, 5) + " " + poly(50+off, 16, 62+off, 38, 38+off, 38))
}

func mBalloon(p *pen, r *rng, _ Theme) {
	n := 1 + r.intn(3)
	for i := 0; i < n; i++ {
		cx := 50 + (float64(i)-float64(n-1)/2)*26
		cy := 34 + float64(i%2)*8
		rx := 22 - float64(n-1)*3
		p.fill(ellipse(cx, cy, rx, rx*1.2))
		p.fill(poly(cx-4, cy+rx*1.2+4, cx+4, cy+rx*1.2+4, cx, cy+rx*1.2-2))
		p.stroke(fmt.Sprintf("M%s Q%s %s", pt(cx, cy+rx*1.2+4), pt(cx-8, 80), pt(50, 98)), 3)
	}
}

func mKite(p *pen, r *rng, _ Theme) {
	p.fill(poly(50, 2, 82, 34, 50, 74, 18, 34))
	p.with(p.cut(), func() {
		p.line(50, 2, 50, 74, 3)
		p.line(18, 34, 82, 34, 3)
	})
	sway := r.between(-14, 14)
	p.stroke(fmt.Sprintf("M50,74 Q%s %s", pt(50+sway, 86), pt(40, 98)), 3)
	for i := 0; i < 2; i++ {
		y := 82 + float64(i)*10
		x := 50 + sway*0.6 - float64(i)*6
		p.fill(poly(x-7, y-4, x+7, y+4, x+7, y-4, x-7, y+4))
	}
}

// --- family and the heart ---

// heartFull is the heart traced the whole way round.
func heartFull(cx, cy, s float64) string {
	return fmt.Sprintf("M%s C%s %s %s C%s %s %s C%s %s %s C%s %s %s Z",
		pt(cx, cy+40*s),
		pt(cx-16*s, cy+26*s), pt(cx-46*s, cy+6*s), pt(cx-46*s, cy-16*s),
		pt(cx-46*s, cy-44*s), pt(cx-8*s, cy-44*s), pt(cx, cy-22*s),
		pt(cx+8*s, cy-44*s), pt(cx+46*s, cy-44*s), pt(cx+46*s, cy-16*s),
		pt(cx+46*s, cy+6*s), pt(cx+16*s, cy+26*s), pt(cx, cy+40*s))
}

func mHouse(p *pen, r *rng, _ Theme) {
	p.fill(poly(50, 6, 96, 46, 84, 46, 84, 94, 16, 94, 16, 46, 4, 46) + " " + heartFull(50, 66, 0.4))
	if r.intn(2) == 0 {
		p.fill(rrect(66, 12, 10, 22, 1))
	}
}

func mHeart(p *pen, r *rng, _ Theme) {
	p.fill(heartFull(50, 52, 1))
	if r.intn(2) == 0 {
		p.with(p.cut(), func() { p.stroke(arc(30, 34, 10, 290, 360), 4) })
	}
}

func mHeartPair(p *pen, r *rng, _ Theme) {
	k := r.between(0.55, 0.65)
	p.fill(heartFull(36, 46, k))
	p.with(p.cut(), func() { p.stroke(heartFull(64, 58, k), 10) })
	p.fill(heartFull(64, 58, k))
}

func mFamily(p *pen, r *rng, _ Theme) {
	sizes := [][3]float64{{24, 30, 12}, {50, 44, 9}, {76, 30, 12}}
	if r.intn(2) == 0 {
		sizes[1], sizes[2] = sizes[2], sizes[1]
		sizes[1][0], sizes[2][0] = 50, 76
	}
	for _, s := range sizes {
		x, y, h := s[0], s[1], s[2]
		p.circle(x, y, h)
		p.fill(fmt.Sprintf("M%s Q%s %s Z", pt(x-h*1.7, 96), pt(x, y+h*0.6), pt(x+h*1.7, 96)))
	}
}

// --- crime, mystery, suspense ---

func mLens(p *pen, r *rng, _ Theme) {
	p.ring(40, 40, 28, 10)
	p.line(60, 60, 90, 90, 14)
	if r.intn(2) == 0 {
		p.stroke(arc(40, 40, 18, 290, 350), 4)
	}
}

func mPrint(p *pen, r *rng, _ Theme) {
	n := 5 + r.intn(2)
	for i := 0; i < n; i++ {
		rad := 8 + float64(i)*8
		gap := r.between(10, 40)
		p.stroke(fmt.Sprintf("M%s Q%s %s Q%s %s", pt(50-rad, 60+float64(i)), pt(50-rad, 20-rad*0.9), pt(50, 20-rad*0.6), pt(50+rad, 20-rad*0.9), pt(50+rad, 60-gap*0.3)), 4.5)
	}
}

func mBadge(p *pen, r *rng, _ Theme) {
	n := 5 + r.intn(3)
	pts := star(n, 50, 50, 44, 24, 0)
	d := poly(pts...)
	for i := 0; i < len(pts); i += 4 {
		d += " " + circ(pts[i], pts[i+1], 6)
	}
	p.c2fill(d)
	p.with(p.cut(), func() { p.ring(50, 50, 14, 4) })
}

func mKeyhole(p *pen, r *rng, _ Theme) {
	p.fill(circ(50, 50, 46) + " " + circ(50, 40, 12) + " " + poly(44, 46, 56, 46, 62, 78, 38, 78))
	_ = r
}

func mQuestion(p *pen, r *rng, _ Theme) {
	s := 13.0
	p.stroke(letters("?", 50-4*s/2-0.75*s, 6, s, 1.5, 0, r.between(-0.05, 0.15)), 1.5*s)
}

func mEye(p *pen, r *rng, _ Theme) {
	h := r.between(26, 34)
	p.fill(fmt.Sprintf("M4,50 Q50,%s 96,50 Q50,%s 4,50 Z %s", num(50-h*1.6), num(50+h*1.6), circ(50, 50, 19)))
	p.circle(50, 50, 10)
}

func mCrosshair(p *pen, r *rng, _ Theme) {
	p.ring(50, 50, 36, 7)
	if r.intn(2) == 0 {
		p.ring(50, 50, 18, 5)
	} else {
		p.circle(50, 50, 7)
	}
	p.line(50, 2, 50, 26, 7)
	p.line(50, 74, 50, 98, 7)
	p.line(2, 50, 26, 50, 7)
	p.line(74, 50, 98, 50, 7)
}

func mPulse(p *pen, r *rng, _ Theme) {
	k := r.between(-6, 6)
	p.stroke(open(4, 56, 28, 56, 36, 34+k, 46, 82, 56, 14, 66, 64-k, 72, 56, 96, 56), 8)
}

func mRings(p *pen, r *rng, _ Theme) {
	d := r.between(16, 22)
	p.ring(50-d, 54, 26, 8)
	p.ring(50+d, 46, 26, 8)
	p.fill(poly(star(4, 50+d, 16, 8, 2.5, 0)...))
}

func mRose(p *pen, r *rng, _ Theme) {
	n := 5 + r.intn(4)
	pts := around(n, 50, 50, 24, r.between(0, 30))
	d := ""
	for i := 0; i < len(pts); i += 2 {
		d += circ(pts[i], pts[i+1], 20) + " "
	}
	p.c2fill(d)
	p.with(p.cut(), func() { p.ring(50, 50, 12, 4) })
	p.circle(50, 50, 6)
}

// --- the real world ---

func mAperture(p *pen, r *rng, _ Theme) {
	n := 5 + r.intn(4)
	p.ring(50, 50, 42, 8)
	inner := around(n, 50, 50, 16, r.between(0, 30))
	for i := 0; i < len(inner); i += 2 {
		a := math.Atan2(inner[i+1]-50, inner[i]-50) + math.Pi/2.6
		p.line(inner[i], inner[i+1], inner[i]+36*math.Cos(a), inner[i+1]+36*math.Sin(a), 5)
	}
	p.stroke(poly(inner...), 5)
}

func mGlobe(p *pen, r *rng, _ Theme) {
	p.ring(50, 50, 42, 6)
	m := 1 + r.intn(2)
	for i := 1; i <= m; i++ {
		p.stroke(ellipse(50, 50, 42*float64(i)/float64(m+1), 42), 5)
	}
	p.line(50, 8, 50, 92, 5)
	p.line(8, 50, 92, 50, 5)
	if r.intn(2) == 0 {
		p.stroke("M16,30 Q50,38 84,30 M16,70 Q50,62 84,70", 4)
	}
}

func mLeaf(p *pen, r *rng, _ Theme) {
	tilt := r.between(-30, 10)
	p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 50 50)">`, num(tilt)))
	p.fill("M50,4 Q92,40 50,90 Q8,40 50,4 Z")
	p.with(p.cut(), func() {
		p.line(50, 20, 50, 82, 4)
		for i := 0; i < 3; i++ {
			y := 36 + float64(i)*14
			p.line(50, y, 34, y-10, 3)
			p.line(50, y, 66, y-10, 3)
		}
	})
	p.line(50, 88, 50, 98, 5)
	p.b.WriteString(`</g>`)
}

func mHorseshoe(p *pen, r *rng, _ Theme) {
	p.stroke("M24,92 L24,50 A26,26 0 0,1 76,50 L76,92", 16)
	p.with(p.cut(), func() {
		for _, h := range [][2]float64{{24, 56}, {24, 74}, {76, 56}, {76, 74}, {34, 30}, {66, 30}} {
			p.circle(h[0], h[1], 2.8)
		}
	})
	_ = r
}

func mCactus(p *pen, r *rng, _ Theme) {
	hl, hr := r.between(30, 44), r.between(24, 40)
	p.stroke("M50,96 L50,14", 18)
	p.stroke(fmt.Sprintf("M42,62 L24,62 L24,%s", num(hl)), 12)
	p.stroke(fmt.Sprintf("M58,52 L76,52 L76,%s", num(hr)), 12)
}

func mWings(p *pen, r *rng, _ Theme) {
	n := 3 + r.intn(2)
	for side := -1.0; side <= 1; side += 2 {
		for i := 0; i < n; i++ {
			y := 34 + float64(i)*9
			l := 42 - float64(i)*7
			x0 := 50 + side*12
			p.line(x0, y, x0+side*l, y-8+float64(i)*2, 6)
		}
	}
	p.fill(poly(star(5, 50, 44, 16, 6.5, 0)...))
}

func mStripes(p *pen, r *rng, _ Theme) {
	n := 2 + r.intn(2)
	for i := 0; i < n; i++ {
		y := 24 + float64(i)*20
		p.stroke(open(12, y+24, 50, y, 88, y+24), 11)
	}
}

func mStar(p *pen, r *rng, _ Theme) {
	n := 5 + r.intn(3)
	p.fill(poly(star(n, 50, 52, 48, 20, 0)...))
}

func mColumn(p *pen, r *rng, _ Theme) {
	flutes := 3 + r.intn(2)
	p.fill(rrect(14, 6, 72, 12, 3))
	p.fill(rrect(10, 84, 80, 12, 2))
	d := rrect(22, 22, 56, 58, 0)
	for i := 0; i < flutes; i++ {
		x := 22 + 56*float64(i+1)/float64(flutes+1)
		d += " " + rrect(x-2.5, 28, 5, 46, 2.5)
	}
	p.fill(d)
}

func mHourglass(p *pen, r *rng, _ Theme) {
	p.fill(rrect(16, 4, 68, 10, 3))
	p.fill(rrect(16, 86, 68, 10, 3))
	p.stroke("M24,14 Q24,40 48,50 Q24,60 24,86 M76,14 Q76,40 52,50 Q76,60 76,86", 6)
	sand := r.between(64, 74)
	p.fill(fmt.Sprintf("M50,54 L%s L%s Z", pt(30, 84), pt(70, 84)) + " " + poly(36, 30, 64, 30, 50, 44))
	_ = sand
}

func mScroll(p *pen, r *rng, _ Theme) {
	p.fill(rrect(18, 14, 64, 72, 4))
	p.fill(rrect(8, 6, 84, 14, 7))
	p.fill(rrect(8, 80, 84, 14, 7))
	p.with(p.cut(), func() {
		n := 3 + r.intn(2)
		for i := 0; i < n; i++ {
			y := 32 + float64(i)*40/float64(n)
			p.line(28, y, 72-float64(i%2)*14, y, 4)
		}
	})
}

// --- music, sport, news ---

func mBars(p *pen, r *rng, _ Theme) {
	n := 5 + r.intn(3)
	w := 88 / float64(n)
	for i := 0; i < n; i++ {
		h := r.between(24, 88)
		p.fill(rrect(6+w*float64(i)+w*0.12, 94-h, w*0.76, h, w*0.2))
	}
}

func mNote(p *pen, r *rng, _ Theme) {
	two := r.intn(2) == 0
	p.fill(ellipse(28, 78, 15, 11))
	p.line(41, 76, 41, 14, 7)
	if two {
		p.fill(ellipse(72, 70, 15, 11))
		p.line(85, 68, 85, 8, 7)
		p.fill(poly(41, 10, 85, 4, 85, 18, 41, 24))
	} else {
		p.stroke("M41,14 Q62,22 66,44", 7)
	}
}

func mVinyl(p *pen, r *rng, _ Theme) {
	grooves := 2 + r.intn(2)
	d := circ(50, 50, 46)
	p.fill(d + " " + circ(50, 50, 16))
	p.circle(50, 50, 10)
	p.with(p.cut(), func() {
		p.circle(50, 50, 3)
		for i := 0; i < grooves; i++ {
			p.stroke(arc(50, 50, 24+float64(i)*7, 20+float64(i)*30, 110+float64(i)*30), 2.5)
		}
	})
}

func mSportBall(p *pen, r *rng, _ Theme) {
	p.ring(50, 50, 42, 7)
	if r.intn(2) == 0 {
		p.stroke("M16,26 Q50,50 16,74 M84,26 Q50,50 84,74", 5)
	} else {
		p.fill(poly(around(5, 50, 50, 14, 0)...))
		pts := around(5, 50, 50, 14, 0)
		for i := 0; i < len(pts); i += 2 {
			p.line(pts[i], pts[i+1], 50+(pts[i]-50)*2.9, 50+(pts[i+1]-50)*2.9, 4)
		}
	}
}

func mTrophy(p *pen, r *rng, _ Theme) {
	p.fill("M24,8 L76,8 L74,34 Q70,58 50,62 Q30,58 26,34 Z")
	p.stroke("M26,16 Q8,16 10,32 Q12,44 30,46 M74,16 Q92,16 90,32 Q88,44 70,46", 6)
	p.fill(rrect(44, 60, 12, 18, 2))
	p.fill(rrect(28, 78, 44, 16, 3))
	if r.intn(2) == 0 {
		p.with(p.cut(), func() { p.fill(poly(star(5, 50, 30, 11, 4.5, 0)...)) })
	}
}

func mNet(p *pen, r *rng, _ Theme) {
	p.stroke("M8,92 L8,20 L92,20 L92,92", 8)
	n := 3 + r.intn(2)
	for i := 1; i <= n; i++ {
		x := 8 + 84*float64(i)/float64(n+1)
		p.line(x, 20, x, 92, 3)
	}
	for i := 1; i <= 3; i++ {
		y := 20 + 72*float64(i)/4
		p.line(8, y, 92, y, 3)
	}
}

func mMic(p *pen, r *rng, _ Theme) {
	p.fill(rrect(36, 4, 28, 50, 14))
	p.with(p.cut(), func() {
		for i := 0; i < 3; i++ {
			p.line(42, 16+float64(i)*8, 58, 16+float64(i)*8, 3)
		}
	})
	p.stroke("M24,40 Q24,70 50,70 Q76,70 76,40", 6)
	p.line(50, 70, 50, 90, 6)
	p.line(30+r.between(0, 6), 94, 70-r.between(0, 6), 94, 7)
}

func mTicker(p *pen, r *rng, _ Theme) {
	p.fill(rrect(4, 10, 92, 62, 10) + " " + rrect(14, 22, 30, 38, 3))
	p.fill(poly(20, 70, 40, 70, 18, 92))
	p.with(p.cut(), func() {
		for i := 0; i < 3; i++ {
			p.line(52, 28+float64(i)*13, 84-r.between(0, 14), 28+float64(i)*13, 5)
		}
	})
}

// --- reality, games, talk ---

func mRec(p *pen, r *rng, _ Theme) {
	for _, c := range [][4]float64{{6, 6, 1, 1}, {94, 6, -1, 1}, {6, 94, 1, -1}, {94, 94, -1, -1}} {
		p.stroke(open(c[0], c[1]+c[3]*22, c[0], c[1], c[0]+c[2]*22, c[1]), 7)
	}
	p.circle(50, 50, 18+r.between(0, 6))
}

func mDice(p *pen, r *rng, _ Theme) {
	pips := map[int][][2]float64{
		1: {{0, 0}}, 2: {{-1, -1}, {1, 1}}, 3: {{-1, -1}, {0, 0}, {1, 1}}, 4: {{-1, -1}, {1, -1}, {-1, 1}, {1, 1}},
		5: {{-1, -1}, {1, -1}, {0, 0}, {-1, 1}, {1, 1}}, 6: {{-1, -1}, {1, -1}, {-1, 0}, {1, 0}, {-1, 1}, {1, 1}},
	}
	die := func(cx, cy, s float64, v int) {
		d := rrect(cx-s, cy-s, 2*s, 2*s, s*0.3)
		for _, q := range pips[v] {
			d += " " + circ(cx+q[0]*s*0.52, cy+q[1]*s*0.52, s*0.16)
		}
		p.fill(d)
	}
	die(34, 60, 28, 1+r.intn(6))
	p.with(p.cut(), func() { p.fill(rrect(52, 4, 48, 48, 12)) })
	die(72, 28, 20, 1+r.intn(6))
}

func mWheel(p *pen, r *rng, _ Theme) {
	n := 6 + 2*r.intn(3)
	d := circ(50, 54, 42)
	pts := around(n, 50, 54, 42, 0)
	for i := 0; i < n; i += 2 {
		j := (i + 1) % n
		d += " " + poly(50, 54, pts[2*i], pts[2*i+1], pts[2*j], pts[2*j+1])
	}
	p.fill(d)
	p.ring(50, 54, 42, 4)
	p.circle(50, 54, 7)
	p.fill(poly(42, 0, 58, 0, 50, 16))
}

func mTiles(p *pen, r *rng, _ Theme) {
	hi := r.intn(6)
	for i := 0; i < 6; i++ {
		x, y := 4+float64(i%3)*32, 18+float64(i/3)*34
		d := rrect(x, y, 28, 30, 4)
		if i == hi {
			p.fill(d)
			p.with(p.cut(), func() { p.stroke(letters("?", x+7.4, y+6, 3, 1.5, 0, 0), 4.5) })
		} else {
			p.stroke(rrect(x+2, y+2, 24, 26, 3), 4)
		}
	}
}

func mBubbles(p *pen, r *rng, _ Theme) {
	p.fill(rrect(4, 6, 60, 44, 16))
	p.fill(poly(14, 46, 30, 46, 10, 62))
	p.with(p.cut(), func() { p.fill(rrect(32, 36, 68, 52, 20)) })
	p.fill(rrect(38, 42, 58, 42, 16))
	p.fill(poly(86, 80, 72, 80, 92, 98))
	p.with(p.cut(), func() {
		for i := 0; i < 3; i++ {
			p.circle(52+float64(i)*15, 63, 3.6+r.between(0, 1))
		}
	})
}

func mSofa(p *pen, r *rng, _ Theme) {
	p.fill(rrect(16, 24, 68, 36, 10))
	p.fill(rrect(4, 44, 20, 38, 8))
	p.fill(rrect(76, 44, 20, 38, 8))
	p.fill(rrect(16, 58, 68, 22, 4))
	p.fill(rrect(12, 80, 8, 14, 2) + " " + rrect(80, 80, 8, 14, 2))
	if r.intn(2) == 0 {
		p.with(p.cut(), func() { p.line(50, 30, 50, 56, 3) })
	}
}

func mSoapBubbles(p *pen, r *rng, _ Theme) {
	type b struct{ x, y, r float64 }
	bs := []b{{40, 58, 30}, {76, 30, 16}, {78, 74, 11}, {20, 18, 9}}
	for _, q := range bs {
		rad := q.r * r.between(0.9, 1.05)
		p.ring(q.x, q.y, rad, 5)
		p.stroke(arc(q.x, q.y, rad*0.62, 290, 350), 4)
	}
}

func mSpeedLines(p *pen, r *rng, _ Theme) {
	n := 7 + r.intn(4)
	for i := 0; i < n; i++ {
		a := (r.between(0, 360)) * math.Pi / 180
		s, c := math.Sincos(a)
		l := r.between(22, 34)
		p.line(50+(48-l)*s, 50-(48-l)*c, 50+48*s, 50-48*c, 4)
	}
	p.fill(poly(star(4, 50, 50, 26, 7, 45)...))
}

// --- studios and films ---

func mReel(p *pen, r *rng, _ Theme) {
	n := 5 + r.intn(2)
	d := circ(50, 50, 46) + " " + circ(50, 50, 6)
	pts := around(n, 50, 50, 26, r.between(0, 30))
	for i := 0; i < len(pts); i += 2 {
		d += " " + circ(pts[i], pts[i+1], 11)
	}
	p.fill(d)
}

func mClapper(p *pen, r *rng, _ Theme) {
	open := r.between(-16, -8)
	p.fill(rrect(8, 40, 84, 54, 6))
	p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 8 34)">`, num(open)))
	d := rrect(8, 22, 84, 16, 3)
	for i := 0; i < 4; i++ {
		x := 16 + float64(i)*20
		d += " " + poly(x, 22, x+10, 22, x+4, 38, x-6, 38)
	}
	p.fill(d)
	p.b.WriteString(`</g>`)
	p.with(p.cut(), func() { p.line(18, 60, 82, 60, 3) })
}

func mStack(p *pen, r *rng, _ Theme) {
	n := 3 + r.intn(2)
	for i := n - 1; i >= 0; i-- {
		x := 8 + float64(i)*10
		y := 8 + float64(n-1-i)*10
		w := 84 - float64(n-1)*10
		d := rrect(x, y, w, w*0.9, 7)
		p.with(p.cut(), func() { p.stroke(d, 6) })
		p.fill(d)
	}
}

func mRibbon(p *pen, r *rng, _ Theme) {
	p.fill(poly(22, 2, 78, 2, 78, 98, 50, 76, 22, 98) + " " + poly(star(5, 50, 36, 17, 7, 0)...))
	_ = r
}

func mInfinity(p *pen, r *rng, _ Theme) {
	h := r.between(18, 26)
	p.stroke(fmt.Sprintf("M50,50 C64,%s 94,%s 94,50 C94,%s 64,%s 50,50 C36,%s 6,%s 6,50 C6,%s 36,%s 50,50 Z",
		num(50-h*1.5), num(50-h*1.5), num(50+h*1.5), num(50+h*1.5), num(50-h*1.5), num(50-h*1.5), num(50+h*1.5), num(50+h*1.5)), 10)
}

func mFastFwd(p *pen, r *rng, _ Theme) {
	n := 2 + r.intn(2)
	w := 92 / float64(n)
	for i := 0; i < n; i++ {
		x := 4 + w*float64(i)
		p.fill(poly(x, 18, x+w, 50, x, 82))
	}
	if r.intn(2) == 0 {
		p.fill(rrect(90, 18, 8, 64, 2))
	}
}

func mRepeat(p *pen, r *rng, _ Theme) {
	p.stroke(arc(50, 50, 34, 20, 160), 10)
	p.stroke(arc(50, 50, 34, 200, 340), 10)
	p.fill(poly(star(3, 82, 34, 14, 7, 60)...))
	p.fill(poly(star(3, 18, 66, 14, 7, 240)...))
	_ = r
}

func mFilmStrip(p *pen, r *rng, _ Theme) {
	tilt := r.between(-14, 14)
	p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 50 50)">`, num(tilt)))
	d := rrect(18, 0, 64, 100, 4)
	for i := 0; i < 6; i++ {
		y := 4 + float64(i)*16
		d += " " + rrect(22, y, 7, 9, 1.5) + " " + rrect(71, y, 7, 9, 1.5)
	}
	d += " " + rrect(33, 8, 34, 38, 2) + " " + rrect(33, 54, 34, 38, 2)
	p.fill(d)
	p.b.WriteString(`</g>`)
}

func mPopcorn(p *pen, r *rng, _ Theme) {
	d := poly(16, 40, 84, 40, 74, 98, 26, 98)
	for i := 0; i < 2; i++ {
		x := 37 + float64(i)*18
		d += " " + poly(x, 44, x+8, 44, x+6, 94, x+2, 94)
	}
	p.fill(d)
	n := 4 + r.intn(2)
	for i := 0; i < n; i++ {
		x := 22 + float64(i)*56/float64(n-1)
		p.circle(x, 30-float64(i%2)*10, 11)
	}
}

func mTicket(p *pen, r *rng, _ Theme) {
	tilt := r.between(-20, 20)
	p.b.WriteString(fmt.Sprintf(`<g transform="rotate(%s 50 50)">`, num(tilt)))
	p.fill("M4,26 L96,26 L96,42 A8,8 0 0,0 96,58 L96,74 L4,74 L4,58 A8,8 0 0,0 4,42 Z " + poly(star(5, 40, 50, 13, 5.5, 0)...))
	p.with(p.cut(), func() {
		for i := 0; i < 4; i++ {
			p.circle(68, 32+float64(i)*12, 2)
		}
	})
	p.b.WriteString(`</g>`)
}

// --- Saturday mornings ---

func mBowl(p *pen, r *rng, _ Theme) {
	p.fill("M4,48 L96,48 Q92,88 50,92 Q8,88 4,48 Z")
	n := 4 + r.intn(3)
	for i := 0; i < n; i++ {
		x := 18 + float64(i)*64/float64(n-1)
		p.ring(x, 38-float64(i%2)*6, 6, 4)
	}
	p.line(66, 44, 94, 8, 6)
}

func mCloudSun(p *pen, r *rng, _ Theme) {
	rays := 7 + r.intn(3)
	for i := 0; i < rays; i++ {
		a := float64(i) * 360 / float64(rays) * math.Pi / 180
		s, c := math.Sincos(a)
		p.line(64+26*s, 34-26*c, 64+36*s, 34-36*c, 5)
	}
	p.circle(64, 34, 19)
	cloud := circ(30, 66, 18) + " " + circ(52, 56, 22) + " " + circ(72, 70, 16) + " " + rrect(14, 66, 74, 22, 11)
	p.with(p.cut(), func() { p.stroke(cloud, 10) })
	p.c2fill(cloud)
}

// --- channels made from somewhere else ---

func mTwinScreens(p *pen, r *rng, _ Theme) {
	p.fill(rrect(4, 10, 56, 44, 8) + " " + rrect(11, 17, 42, 30, 3))
	p.with(p.cut(), func() { p.fill(rrect(32, 38, 68, 54, 10)) })
	p.fill(rrect(38, 44, 56, 44, 8) + " " + rrect(45, 51, 42, 30, 3))
	if r.intn(2) == 0 {
		p.fill(poly(58, 58, 74, 66, 58, 74))
	}
}

func mMirror(p *pen, r *rng, _ Theme) {
	p.line(50, 4, 50, 96, 4)
	y := r.between(30, 50)
	p.fill(poly(42, y-20, 42, y+20, 8, y))
	p.fill(poly(58, 100-y-20, 58, 100-y+20, 92, 100-y))
}

func mRabbitEars(p *pen, r *rng, _ Theme) {
	spread := r.between(10, 22)
	p.line(50, 40, 30-spread, 4, 5)
	p.line(50, 40, 70+spread, 4, 5)
	p.fill(rrect(8, 38, 84, 58, 10) + " " + rrect(16, 46, 52, 42, 4))
	p.with(p.cut(), func() {
		p.circle(80, 56, 5)
		p.circle(80, 74, 5)
	})
}

func mDisc(p *pen, r *rng, _ Theme) {
	p.fill(circ(50, 50, 46) + " " + circ(50, 50, 9))
	p.with(p.cut(), func() {
		p.stroke(arc(50, 50, 34, 300+r.between(0, 20), 345+r.between(0, 20)), 4)
		p.ring(50, 50, 16, 2.5)
	})
}

func mDiscStack(p *pen, r *rng, _ Theme) {
	n := 3 + r.intn(2)
	for i := n - 1; i >= 0; i-- {
		y := 30 + float64(i)*14
		e := ellipse(50, y, 46, 16)
		p.with(p.cut(), func() { p.stroke(e, 5) })
		p.fill(e)
	}
	p.with(p.cut(), func() { p.fill(ellipse(50, 30, 8, 3)) })
}

func mPlay(p *pen, r *rng, _ Theme) {
	p.ring(50, 50, 42, 8)
	k := r.between(0, 4)
	p.fill(poly(40-k, 28, 72+k, 50, 40-k, 72))
}

// --- libraries and everything else ---

func mBooks(p *pen, r *rng, _ Theme) {
	x := 6.0
	for x < 86 {
		w := r.between(11, 17)
		h := r.between(52, 82)
		if x+w > 94 {
			break
		}
		d := rrect(x, 88-h, w, h, 2)
		p.fill(d)
		p.with(p.cut(), func() { p.line(x+2.5, 88-h+10, x+w-2.5, 88-h+10, 2.5) })
		x += w + 3
	}
	p.fill(rrect(2, 88, 96, 8, 2))
}

func mOpenBook(p *pen, r *rng, _ Theme) {
	p.fill("M50,26 Q28,12 4,18 L4,82 Q28,76 50,90 Z M50,26 Q72,12 96,18 L96,82 Q72,76 50,90 Z")
	p.with(p.cut(), func() {
		p.line(50, 26, 50, 90, 3)
		n := 2 + r.intn(2)
		for i := 0; i < n; i++ {
			y := 36 + float64(i)*12
			p.stroke(fmt.Sprintf("M14,%s Q28,%s 42,%s M58,%s Q72,%s 86,%s", num(y), num(y-4), num(y+3), num(y+3), num(y-4), num(y)), 3)
		}
	})
}

func mTV(p *pen, r *rng, _ Theme) {
	p.line(50, 26, 32, 4, 4)
	p.line(50, 26, 70, 6, 4)
	p.fill(rrect(4, 24, 92, 64, 12) + " " + rrect(14, 34, 72, 44, 8))
	p.fill(rrect(20, 88, 10, 8, 2) + " " + rrect(70, 88, 10, 8, 2))
	if r.intn(2) == 0 {
		p.fill(poly(42, 46, 60, 56, 42, 66))
	}
}
