// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The designs besides the monogram. The owner liked the W and the orbit with its dot; the five after them grow from
//! those two: plain geometry, round ends, a dot in the app's colour, each readable at 16 pixels.

use crate::geom::{Path, Pt, capsule, circle, polar, poly, pt, rect, stroke_arc, triangle};
use crate::gomath::hypot;
use crate::marks::{Concept, Product, stroke_outline, w_path};
use std::f64::consts::PI;

// Constants Go folds exactly before rounding: 3 pi / 4, 9 pi / 4, and the orbit's two ends.
const PI_075: f64 = 2.356194490192345;
const PI_225: f64 = 7.0685834705770345;
const ORBIT_FROM: f64 = -0.3653981633974483;
const ORBIT_TO: f64 = 5.077787143782138;

/// The client's screen on a stand, which every concept's client shares.
fn screen() -> Path {
    rect(222.0, 280.0, 580.0, 420.0, 92.0)
        .add(&[rect(477.0, 680.0, 70.0, 100.0, 8.0), capsule(412.0, 790.0, 612.0, 790.0, 46.0)])
}

/// The player and reader where a concept has no W of its own for them: a disc with a play cut, a book with lines cut,
/// each with its dot.
fn disc_and_book(prod: Product) -> (Path, Path, Path) {
    if prod == Product::Player {
        return (
            circle(512.0, 540.0, 300.0),
            triangle(18.0, pt(440.0, 420.0), pt(630.0, 540.0), pt(440.0, 660.0)),
            circle(772.0, 270.0, 52.0),
        );
    }
    let body = poly(
        46.0,
        &[pt(224.0, 300.0), pt(512.0, 360.0), pt(800.0, 300.0), pt(800.0, 720.0), pt(512.0, 790.0), pt(224.0, 720.0)],
    );
    let ink = capsule(300.0, 450.0, 450.0, 470.0, 30.0).add(&[
        capsule(300.0, 540.0, 450.0, 560.0, 30.0),
        capsule(574.0, 470.0, 724.0, 450.0, 30.0),
        capsule(574.0, 560.0, 724.0, 540.0, 30.0),
    ]);
    (body, ink, circle(790.0, 220.0, 52.0))
}

/// The W's five corners in a box.
fn w_points(x: f64, y: f64, w: f64, h: f64) -> [Pt; 5] {
    [pt(x, y), pt(x + w * 0.25, y + h), pt(x + w * 0.5, y + h * 0.36), pt(x + w * 0.75, y + h), pt(x + w, y)]
}

/// The thick line `a` to `b`, shortened by `g` at each end (so neighbours don't touch).
fn gapped(a: Pt, b: Pt, g: f64, w: f64) -> Path {
    let d = b.sub(a);
    let l = hypot(d.x, d.y);
    let u = d.mul(1.0 / l);
    let (p, q) = (a.add(u.mul(g)), b.sub(u.mul(g)));
    capsule(p.x, p.y, q.x, q.y, w)
}

/// A thick ring with a gap at the top right, and the moon that sits in the gap.
fn orbit_ring(c: Pt, r: f64, w: f64) -> (Path, Path) {
    let ring = stroke_arc(c.x, c.y, r, w, ORBIT_FROM, ORBIT_TO);
    let m = polar(c, r, -PI / 4.0);
    // As big as the ring is thick, but always clear of the ring's round ends.
    let dot = (w * 0.86).min(r * 0.42 - w / 2.0 - w * 0.15);
    (ring, circle(m.x, m.y, dot))
}

/// The W as a smooth curve of half-width `h` through a box.
fn wave(x: f64, y: f64, w: f64, ht: f64, h: f64, caps: bool) -> Path {
    const N: usize = 72;
    let mut pts = Vec::new();
    for i in 0..=N {
        let t = i as f64 / N as f64;
        let dip = (1.0 - (4.0 * PI * t).cos()) / 2.0; // 0 at the tops, 1 at the bottoms
        let u = (t - 0.5) / 0.13;
        let mid = (-(u * u)).exp() * 0.36;
        pts.push(pt(x + w * t, y + ht * dip.max(mid)));
    }
    let out = stroke_outline(h, &pts);
    if !caps {
        // Cut out of something, the round ends would overlap the line and fill back in.
        return out;
    }
    out.add(&[circle(pts[0].x, pts[0].y, h).solid(), circle(pts[N].x, pts[N].y, h).solid()])
}

/// The body, features and dot of a design other than the monogram.
pub(crate) fn more_concepts(c: Concept, prod: Product, small: bool) -> (Path, Path, Path) {
    if c == Concept::OrbitW && (prod == Product::Player || prod == Product::Reader) {
        let k = if small { 1.25 } else { 1.0 };
        let (ring, moon) = orbit_ring(pt(512.0, 512.0), 300.0, 66.0 * k);
        if prod == Product::Player {
            return (
                ring.add(&[triangle(22.0, pt(446.0, 404.0), pt(626.0, 512.0), pt(446.0, 620.0))]),
                Path::default(),
                moon,
            );
        }
        // An open book: two pages meeting at the spine.
        let book = poly(18.0, &[pt(352.0, 430.0), pt(500.0, 460.0), pt(500.0, 640.0), pt(352.0, 610.0)])
            .solid()
            .add(&[poly(18.0, &[pt(524.0, 460.0), pt(672.0, 430.0), pt(672.0, 610.0), pt(524.0, 640.0)]).solid()]);
        return (ring.add(&[book]), Path::default(), moon);
    }
    if prod == Product::Player || prod == Product::Reader {
        return disc_and_book(prod);
    }
    let server = prod == Product::Server;
    let k = if small { 1.25 } else { 1.0 };
    match c {
        Concept::Orbit => {
            if server {
                let (ring, moon) = orbit_ring(pt(512.0, 530.0), 280.0, 74.0 * k);
                return (circle(512.0, 530.0, 140.0).add(&[ring]), Path::default(), moon);
            }
            let (ring, moon) = orbit_ring(pt(512.0, 490.0), 140.0, 46.0 * k);
            (screen(), circle(512.0, 490.0, 62.0).add(&[ring]), moon)
        }
        Concept::OrbitW => {
            if server {
                let (ring, moon) = orbit_ring(pt(512.0, 512.0), 300.0, 66.0 * k);
                return (ring.add(&[w_path(352.0, 410.0, 320.0, 220.0, 80.0 * k)]), Path::default(), moon);
            }
            let (ring, moon) = orbit_ring(pt(512.0, 490.0), 150.0, 40.0 * k);
            if small {
                // Too few pixels for the W inside: the ring and its moon carry it.
                return (screen(), ring, moon);
            }
            (screen(), ring.add(&[w_path(450.0, 452.0, 124.0, 86.0, 27.0 * k)]), moon)
        }
        Concept::Nodes => {
            let (r, w) = (58.0 * k, 44.0 * k);
            if server {
                let pts = w_points(260.0, 300.0, 504.0, 400.0);
                let mut body = Path::default();
                for (i, p) in pts[..4].iter().enumerate() {
                    body = body.add(&[circle(p.x, p.y, r).solid(), gapped(*p, pts[i + 1], r + 22.0, w).solid()]);
                }
                return (body, Path::default(), circle(pts[4].x, pts[4].y, r));
            }
            let (a, b, c) = (pt(360.0, 560.0), pt(512.0, 420.0), pt(664.0, 560.0));
            let ink = circle(a.x, a.y, 44.0 * k).add(&[
                circle(b.x, b.y, 44.0 * k),
                gapped(a, b, 44.0 * k + 18.0, 30.0 * k),
                gapped(b, c, 44.0 * k + 18.0, 30.0 * k),
            ]);
            (screen(), ink, circle(c.x, c.y, 44.0 * k))
        }
        Concept::Wave => {
            if server {
                let body = wave(262.0, 250.0, 500.0, 360.0, 50.0 * k, true)
                    .add(&[rect(250.0, 700.0, 524.0, 124.0, 50.0).solid()]);
                return (body, capsule(320.0, 762.0, 560.0, 762.0, 34.0 * k), circle(696.0, 762.0, 30.0 * k));
            }
            (screen(), wave(350.0, 400.0, 324.0, 190.0, 30.0 * k, false), circle(232.0, 250.0, 46.0))
        }
        Concept::Dial => {
            if server {
                let c = pt(512.0, 512.0);
                let body = circle(c.x, c.y, 300.0);
                let ink = stroke_arc(c.x, c.y, 196.0, 44.0 * k, PI_075, PI_225).add(&[capsule(
                    512.0,
                    512.0,
                    600.0,
                    424.0,
                    44.0 * k,
                )]);
                return (body, ink, circle(c.x + 250.0, c.y - 250.0, 60.0));
            }
            let c = pt(512.0, 490.0);
            let ink = stroke_arc(c.x, c.y, 120.0, 34.0 * k, PI_075, PI_225).add(&[capsule(
                512.0,
                490.0,
                566.0,
                436.0,
                34.0 * k,
            )]);
            (screen(), ink, circle(232.0, 250.0, 46.0))
        }
        Concept::Pills => {
            // Bar tops: high, low, middle, low, high, a W's outline.
            let tops = [0.0, 1.0, 0.42, 1.0, 0.0];
            if server {
                let mut body = Path::default();
                for (i, t) in tops.iter().enumerate() {
                    let x = 290.0 + i as f64 * 111.0;
                    body = body.add(&[capsule(x, 330.0 + t * 230.0, x, 780.0, 76.0 * k).solid()]);
                }
                return (body, Path::default(), circle(512.0, 250.0, 50.0));
            }
            let mut ink = Path::default();
            for (i, t) in tops.iter().enumerate() {
                let x = 392.0 + i as f64 * 60.0;
                ink = ink.add(&[capsule(x, 390.0 + t * 110.0, x, 610.0, 36.0 * k)]);
            }
            (screen(), ink, circle(232.0, 250.0, 46.0))
        }
        Concept::Monogram => (Path::default(), Path::default(), Path::default()),
    }
}
