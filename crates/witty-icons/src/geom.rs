// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Vector shapes: outlines of lines and cubic curves, and the shapes the marks are drawn from.

use crate::gomath::{atan2, cos, hypot, sin, tan};
use std::f64::consts::PI;

/// A point in a drawing's own units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pt {
    pub x: f64,
    pub y: f64,
}

/// A point.
pub(crate) fn pt(x: f64, y: f64) -> Pt {
    Pt { x, y }
}

impl Pt {
    pub(crate) fn add(self, q: Pt) -> Pt {
        pt(self.x + q.x, self.y + q.y)
    }

    pub(crate) fn sub(self, q: Pt) -> Pt {
        pt(self.x - q.x, self.y - q.y)
    }

    pub(crate) fn mul(self, k: f64) -> Pt {
        pt(self.x * k, self.y * k)
    }
}

pub(crate) fn lerp_pt(a: Pt, b: Pt, t: f64) -> Pt {
    pt(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// One piece of an outline: a straight line (`c1` and `c2` unused) or a cubic curve, to `to`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Elem {
    pub curve: bool,
    pub c1: Pt,
    pub c2: Pt,
    pub to: Pt,
}

/// One closed outline.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sub {
    pub start: Pt,
    pub elems: Vec<Elem>,
}

/// A set of closed outlines, filled with the non-zero rule: an outline that runs the other way round from the one
/// around it is a hole. `cut` and `solid` set the directions, so a drawing never has to think about it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Path {
    pub subs: Vec<Sub>,
}

impl Path {
    /// `self` with the outlines of `others` put in.
    pub(crate) fn add(&self, others: &[Path]) -> Path {
        let mut out = self.clone();
        for o in others {
            out.subs.extend(o.subs.iter().cloned());
        }
        out
    }

    /// Moves every point through `f` (scale, move, mirror).
    pub(crate) fn map(&self, f: &dyn Fn(Pt) -> Pt) -> Path {
        let subs = self
            .subs
            .iter()
            .map(|s| Sub {
                start: f(s.start),
                elems: s.elems.iter().map(|e| Elem { curve: e.curve, c1: f(e.c1), c2: f(e.c2), to: f(e.to) }).collect(),
            })
            .collect();
        Path { subs }
    }

    /// Shifts the path.
    pub(crate) fn moved(&self, dx: f64, dy: f64) -> Path {
        self.map(&|q| pt(q.x + dx, q.y + dy))
    }

    fn oriented(&self, clockwise: bool) -> Path {
        let subs = self
            .subs
            .iter()
            .map(|s| if (s.area() > 0.0) != clockwise { s.reversed() } else { s.clone() })
            .collect();
        Path { subs }
    }

    /// Makes every outline of the path fill (none is a hole).
    pub(crate) fn solid(&self) -> Path {
        self.oriented(true)
    }

    /// The box around the path's points (control points included, which is close enough for laying things out).
    pub(crate) fn bounds(&self) -> (Pt, Pt) {
        let mut min = pt(f64::INFINITY, f64::INFINITY);
        let mut max = pt(f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut see = |q: Pt| {
            min.x = min.x.min(q.x);
            min.y = min.y.min(q.y);
            max.x = max.x.max(q.x);
            max.y = max.y.max(q.y);
        };
        for s in &self.subs {
            see(s.start);
            for e in &s.elems {
                see(e.to);
                if e.curve {
                    see(e.c1);
                    see(e.c2);
                }
            }
        }
        (min, max)
    }
}

/// `base` with holes punched where the holes are. Holes must lie inside base and not overlap each other.
pub(crate) fn cut(base: &Path, holes: &[&Path]) -> Path {
    let mut out = base.solid();
    for h in holes {
        out = out.add(&[h.oriented(false)]);
    }
    out
}

impl Sub {
    pub(crate) fn reversed(&self) -> Sub {
        if self.elems.is_empty() {
            return self.clone();
        }
        let mut n = Sub { start: self.elems[self.elems.len() - 1].to, elems: Vec::new() };
        for i in (0..self.elems.len()).rev() {
            let from = if i > 0 { self.elems[i - 1].to } else { self.start };
            let e = self.elems[i];
            n.elems.push(Elem { curve: e.curve, c1: e.c2, c2: e.c1, to: from });
        }
        n
    }

    /// The signed area of the outline, flattened: positive when it runs clockwise on a y-down page.
    pub(crate) fn area(&self) -> f64 {
        let pts = self.flatten(8);
        let mut a = 0.0;
        for i in 0..pts.len() {
            let j = (i + 1) % pts.len();
            a += pts[i].x * pts[j].y - pts[j].x * pts[i].y;
        }
        a / 2.0
    }

    pub(crate) fn flatten(&self, steps: usize) -> Vec<Pt> {
        let mut pts = vec![self.start];
        let mut cur = self.start;
        for e in &self.elems {
            if !e.curve {
                pts.push(e.to);
            } else {
                for i in 1..=steps {
                    pts.push(cubic_at(cur, e.c1, e.c2, e.to, i as f64 / steps as f64));
                }
            }
            cur = e.to;
        }
        pts
    }
}

fn cubic_at(a: Pt, b: Pt, c: Pt, d: Pt, t: f64) -> Pt {
    let u = 1.0 - t;
    pt(
        u * u * u * a.x + 3.0 * u * u * t * b.x + 3.0 * u * t * t * c.x + t * t * t * d.x,
        u * u * u * a.y + 3.0 * u * u * t * b.y + 3.0 * u * t * t * c.y + t * t * t * d.y,
    )
}

// ---- Shapes ----

/// Writes one outline.
pub(crate) struct Builder {
    s: Sub,
}

pub(crate) fn start(p: Pt) -> Builder {
    Builder { s: Sub { start: p, elems: Vec::new() } }
}

impl Builder {
    pub(crate) fn line(&mut self, p: Pt) -> &mut Builder {
        self.s.elems.push(Elem { to: p, ..Elem::default() });
        self
    }

    pub(crate) fn cubic(&mut self, c1: Pt, c2: Pt, p: Pt) -> &mut Builder {
        self.s.elems.push(Elem { curve: true, c1, c2, to: p });
        self
    }

    pub(crate) fn quad(&mut self, c: Pt, p: Pt) -> &mut Builder {
        let from = self.last();
        self.cubic(lerp_pt(from, c, 2.0 / 3.0), lerp_pt(p, c, 2.0 / 3.0), p)
    }

    fn last(&self) -> Pt {
        self.s.elems.last().map_or(self.s.start, |e| e.to)
    }

    /// Continues the outline round a circle from angle `a0` to `a1` (radians; y-down, so positive angles turn
    /// clockwise). The outline must already be at the arc's start.
    pub(crate) fn arc(&mut self, c: Pt, r: f64, a0: f64, a1: f64) -> &mut Builder {
        let n = (((a1 - a0).abs() / (PI / 2.0)).ceil() as i64).max(1);
        let step = (a1 - a0) / n as f64;
        let k = 4.0 / 3.0 * tan(step / 4.0);
        for i in 0..n {
            let (t0, t1) = (a0 + step * i as f64, a0 + step * (i + 1) as f64);
            let p0 = pt(c.x + r * cos(t0), c.y + r * sin(t0));
            let p1 = pt(c.x + r * cos(t1), c.y + r * sin(t1));
            let c1 = pt(p0.x - k * r * sin(t0), p0.y + k * r * cos(t0));
            let c2 = pt(p1.x + k * r * sin(t1), p1.y - k * r * cos(t1));
            self.cubic(c1, c2, p1);
        }
        self
    }

    pub(crate) fn path(&self) -> Path {
        Path { subs: vec![self.s.clone()] }
    }
}

pub(crate) fn polar(c: Pt, r: f64, a: f64) -> Pt {
    pt(c.x + r * cos(a), c.y + r * sin(a))
}

/// A full circle.
pub(crate) fn circle(cx: f64, cy: f64, r: f64) -> Path {
    let c = pt(cx, cy);
    start(polar(c, r, 0.0)).arc(c, r, 0.0, 2.0 * PI).path()
}

/// A rectangle with rounded corners. The corners are a touch squarer than circles (Apple's "continuous" corners), so a
/// large radius still reads as a rectangle.
pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64, r: f64) -> Path {
    let r = r.min(w.min(h) / 2.0);
    if r <= 0.0 {
        return start(pt(x, y)).line(pt(x + w, y)).line(pt(x + w, y + h)).line(pt(x, y + h)).path();
    }
    // The curve starts further along each side (1.28 r) and bends more gently: a cheap stand-in for a superellipse
    // that keeps every point on a cubic.
    let e = (r * 1.28).min(w.min(h) / 2.0);
    let k = e - r * 0.92;
    let mut b = start(pt(x + e, y));
    b.line(pt(x + w - e, y)).cubic(pt(x + w - k, y), pt(x + w, y + k), pt(x + w, y + e));
    b.line(pt(x + w, y + h - e)).cubic(pt(x + w, y + h - k), pt(x + w - k, y + h), pt(x + w - e, y + h));
    b.line(pt(x + e, y + h)).cubic(pt(x + k, y + h), pt(x, y + h - k), pt(x, y + h - e));
    b.line(pt(x, y + e)).cubic(pt(x, y + k), pt(x + k, y), pt(x + e, y));
    b.path()
}

/// A polygon whose corners are rounded by `r`.
pub(crate) fn poly(r: f64, pts: &[Pt]) -> Path {
    let n = pts.len();
    if r <= 0.0 {
        let mut b = start(pts[0]);
        for p in &pts[1..] {
            b.line(*p);
        }
        return b.path();
    }
    let cut_at = |i: usize| -> (Pt, Pt) {
        let (p, prev, next) = (pts[i], pts[(i + n - 1) % n], pts[(i + 1) % n]);
        let (d_prev, d_next) = (hypot(prev.x - p.x, prev.y - p.y), hypot(next.x - p.x, next.y - p.y));
        let rr = r.min(d_prev.min(d_next) / 2.0);
        (lerp_pt(p, prev, rr / d_prev), lerp_pt(p, next, rr / d_next))
    };
    let (in0, out0) = cut_at(0);
    let mut b = start(out0);
    for (i, p) in pts.iter().enumerate().skip(1) {
        let (inp, out) = cut_at(i);
        b.line(inp).quad(*p, out);
    }
    b.line(in0).quad(pts[0], out0);
    b.path()
}

/// A thick arc of width `w` with round ends, from angle `a0` to `a1`.
pub(crate) fn stroke_arc(cx: f64, cy: f64, r: f64, w: f64, a0: f64, a1: f64) -> Path {
    let c = pt(cx, cy);
    let (ro, ri, h) = (r + w / 2.0, r - w / 2.0, w / 2.0);
    let mut b = start(polar(c, ro, a0));
    b.arc(c, ro, a0, a1);
    b.arc(polar(c, r, a1), h, a1, a1 + PI);
    b.arc(c, ri, a1, a0);
    b.arc(polar(c, r, a0), h, a0 + PI, a0 + 2.0 * PI);
    b.path()
}

/// A thick line of width `w` with round ends.
pub(crate) fn capsule(x1: f64, y1: f64, x2: f64, y2: f64, w: f64) -> Path {
    let a = atan2(y2 - y1, x2 - x1);
    let h = w / 2.0;
    let (p1, p2) = (pt(x1, y1), pt(x2, y2));
    let mut b = start(polar(p1, h, a - PI / 2.0));
    b.line(polar(p2, h, a - PI / 2.0));
    b.arc(p2, h, a - PI / 2.0, a + PI / 2.0);
    b.line(polar(p1, h, a + PI / 2.0));
    b.arc(p1, h, a + PI / 2.0, a + 3.0 * PI / 2.0);
    b.path()
}

/// The family's four-pointed sparkle: points at `r`, sides pinched toward the centre. `pinch` 0 is a diamond; 0.8 is
/// a thin star.
pub(crate) fn spark(cx: f64, cy: f64, r: f64, pinch: f64) -> Path {
    let c = pt(cx, cy);
    let tips = [pt(cx, cy - r), pt(cx + r, cy), pt(cx, cy + r), pt(cx - r, cy)];
    let mut b = start(tips[0]);
    for i in 0..4 {
        let (a, z) = (tips[i], tips[(i + 1) % 4]);
        let mid = lerp_pt(a, z, 0.5);
        let ctrl = lerp_pt(mid, c, pinch);
        b.quad(ctrl, z);
    }
    b.path()
}

/// A triangle with rounded corners.
pub(crate) fn triangle(r: f64, a: Pt, b: Pt, c: Pt) -> Path {
    poly(r, &[a, b, c])
}
