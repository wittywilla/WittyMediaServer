// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Module icons: each module's own white mark on the family's tile, in its category's colour, with the server's amber
//! dot in the corner. The marks are signed-distance shapes (a function of x, y that is negative inside), measured on a
//! 128 grid, as they were in WittyModuleCatalog's old `scripts/make-icons.mjs`. Each is an original drawing: never a
//! brand's, console's, disc format's, service's or studio's logo, or anything like one.

use crate::art::{Art, Colour, Layer, fill, glow, linear, mix};
use crate::geom::{Path, Pt, circle, poly, pt, rect};
use crate::gomath::{atan2, cos, hypot, sin};
use crate::image::Rgba;
use crate::kit::Kit;
use std::f64::consts::PI;

/// A distance field: negative inside the shape.
pub(crate) type Sdf = Box<dyn Fn(f64, f64) -> f64>;

fn sd_circle(cx: f64, cy: f64, r: f64) -> Sdf {
    Box::new(move |x, y| hypot(x - cx, y - cy) - r)
}

fn sd_ring(cx: f64, cy: f64, r: f64, w: f64) -> Sdf {
    Box::new(move |x, y| (hypot(x - cx, y - cy) - r).abs() - w)
}

fn sd_box(cx: f64, cy: f64, hw: f64, hh: f64, r: f64) -> Sdf {
    Box::new(move |x, y| {
        let (qx, qy) = ((x - cx).abs() - hw + r, (y - cy).abs() - hh + r);
        hypot(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0) - r
    })
}

fn sd_line(ax: f64, ay: f64, bx: f64, by: f64, r: f64) -> Sdf {
    Box::new(move |x, y| {
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        hypot(x - ax - t * dx, y - ay - t * dy) - r
    })
}

fn sd_arc(cx: f64, cy: f64, r: f64, w: f64, from: f64, to: f64) -> Sdf {
    let (a, b) = (from * PI / 180.0, to * PI / 180.0);
    let e0 = pt(cx + r * cos(a), cy + r * sin(a));
    let e1 = pt(cx + r * cos(b), cy + r * sin(b));
    Box::new(move |x, y| {
        let mut t = atan2(y - cy, x - cx);
        if t < a {
            t += 2.0 * PI;
        }
        if t <= b {
            return (hypot(x - cx, y - cy) - r).abs() - w;
        }
        hypot(x - e0.x, y - e0.y).min(hypot(x - e1.x, y - e1.y)) - w
    })
}

fn sd_poly(round: f64, pts: Vec<Pt>) -> Sdf {
    Box::new(move |x, y| {
        let mut d = f64::INFINITY;
        let mut inside = false;
        let mut j = pts.len() - 1;
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[j]);
            let (ex, ey) = (b.x - a.x, b.y - a.y);
            let t = (((x - a.x) * ex + (y - a.y) * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
            d = d.min(hypot(x - a.x - t * ex, y - a.y - t * ey));
            if (a.y > y) != (b.y > y) && x < a.x + (y - a.y) / (b.y - a.y) * ex {
                inside = !inside;
            }
            j = i;
        }
        if inside {
            d = -d;
        }
        d - round
    })
}

fn sd_union(s: Vec<Sdf>) -> Sdf {
    Box::new(move |x, y| s.iter().fold(f64::INFINITY, |d, f| d.min(f(x, y))))
}

fn sd_cut(base: Sdf, holes: Vec<Sdf>) -> Sdf {
    Box::new(move |x, y| holes.iter().fold(base(x, y), |d, h| d.max(-h(x, y))))
}

fn sd_both(a: Sdf, b: Sdf) -> Sdf {
    Box::new(move |x, y| a(x, y).max(b(x, y)))
}

fn sd_moved(s: Sdf, dx: f64, dy: f64) -> Sdf {
    Box::new(move |x, y| s(x - dx, y - dy))
}

fn sd_burst(cx: f64, cy: f64, outer: f64, inner: f64, n: usize) -> Sdf {
    let mut pts = Vec::new();
    for i in 0..n * 2 {
        let a = i as f64 * PI / n as f64 - PI / 2.0;
        let r = if i % 2 == 1 { inner } else { outer };
        pts.push(pt(cx + r * cos(a), cy + r * sin(a)));
    }
    sd_poly(1.5, pts)
}

fn p(x: f64, y: f64) -> Pt {
    pt(x, y)
}

fn module_disc() -> Sdf {
    sd_circle(64.0, 64.0, 40.0)
}

/// A module's mark, by module id.
pub(crate) fn module_mark(id: &str) -> Option<Sdf> {
    Some(match id {
        // The reader under the disc engines: plain concentric rings.
        "wittydisc" => {
            sd_union(vec![sd_ring(64.0, 64.0, 35.0, 6.0), sd_ring(64.0, 64.0, 18.0, 5.0), sd_circle(64.0, 64.0, 4.5)])
        }
        // A disc you can play.
        "wittydvd" => sd_cut(module_disc(), vec![sd_poly(3.0, vec![p(52.0, 44.0), p(52.0, 84.0), p(86.0, 64.0)])]),
        // A disc with its hole and a glint, for its bright, high-resolution pictures.
        "wittybluray" => sd_cut(
            module_disc(),
            vec![
                sd_circle(64.0, 64.0, 9.0),
                sd_poly(
                    0.5,
                    vec![
                        p(81.0, 34.0),
                        p(84.5, 44.5),
                        p(95.0, 48.0),
                        p(84.5, 51.5),
                        p(81.0, 62.0),
                        p(77.5, 51.5),
                        p(67.0, 48.0),
                        p(77.5, 44.5),
                    ],
                ),
            ],
        ),
        // A disc with a music note.
        "wittycd" => sd_cut(
            module_disc(),
            vec![
                sd_circle(57.0, 80.0, 10.0),
                sd_box(64.0, 60.0, 3.5, 21.0, 1.0),
                sd_poly(1.0, vec![p(63.0, 39.0), p(83.0, 47.0), p(83.0, 59.0), p(63.0, 51.0)]),
            ],
        ),
        // An open book.
        "wittyebook" => sd_union(vec![
            sd_poly(3.0, vec![p(25.0, 40.0), p(60.0, 48.0), p(60.0, 94.0), p(25.0, 86.0)]),
            sd_poly(3.0, vec![p(103.0, 40.0), p(68.0, 48.0), p(68.0, 94.0), p(103.0, 86.0)]),
        ]),
        // A page with a turned corner and lines of text.
        "wittypdf" => sd_cut(
            sd_poly(3.0, vec![p(41.0, 27.0), p(70.0, 27.0), p(90.0, 47.0), p(90.0, 101.0), p(41.0, 101.0)]),
            vec![
                sd_line(69.0, 29.0, 69.0, 49.0, 2.2),
                sd_line(69.0, 49.0, 90.0, 49.0, 2.2),
                sd_line(51.0, 62.0, 80.0, 62.0, 3.2),
                sd_line(51.0, 74.0, 80.0, 74.0, 3.2),
                sd_line(51.0, 86.0, 68.0, 86.0, 3.2),
            ],
        ),
        // A comic's burst with an exclamation mark.
        "wittycomics" => sd_cut(
            sd_burst(64.0, 64.0, 49.0, 32.0, 11),
            vec![
                sd_poly(1.0, vec![p(59.0, 42.0), p(69.0, 42.0), p(67.0, 70.0), p(61.0, 70.0)]),
                sd_circle(64.0, 81.0, 5.5),
            ],
        ),
        // A pen nib.
        "wittyink" => sd_union(vec![
            sd_box(64.0, 28.0, 15.0, 5.0, 2.0),
            sd_cut(
                sd_poly(2.0, vec![p(50.0, 38.0), p(78.0, 38.0), p(90.0, 64.0), p(64.0, 104.0), p(38.0, 64.0)]),
                vec![sd_circle(64.0, 64.0, 6.5), sd_line(64.0, 66.0, 64.0, 106.0, 1.8)],
            ),
        ]),
        // A folder.
        "wittyintegratedfilebrowser" => sd_cut(
            sd_union(vec![sd_box(46.0, 40.0, 20.0, 10.0, 5.0), sd_box(64.0, 68.0, 42.0, 30.0, 7.0)]),
            vec![sd_line(16.0, 52.0, 112.0, 52.0, 2.2)],
        ),
        // A jigsaw-like piece.
        "wittymodule" => sd_moved(
            sd_cut(
                sd_union(vec![
                    sd_box(58.0, 70.0, 28.0, 28.0, 5.0),
                    sd_circle(58.0, 37.0, 11.0),
                    sd_circle(91.0, 70.0, 11.0),
                ]),
                vec![sd_circle(30.0, 70.0, 9.0), sd_circle(58.0, 98.0, 9.0)],
            ),
            -2.0,
            -2.0,
        ),
        // Mountains and the sun, in a picture's frame.
        "wittyphotos" => sd_union(vec![
            sd_cut(sd_box(64.0, 64.0, 44.0, 36.0, 9.0), vec![sd_box(64.0, 64.0, 36.0, 28.0, 4.0)]),
            sd_circle(83.0, 48.0, 7.0),
            sd_both(
                sd_box(64.0, 64.0, 36.0, 28.0, 4.0),
                sd_poly(0.0, vec![p(28.0, 94.0), p(52.0, 58.0), p(66.0, 78.0), p(77.0, 66.0), p(104.0, 94.0)]),
            ),
        ]),
        // A D-pad's cross.
        "wittyplay" => sd_cut(
            sd_union(vec![sd_box(64.0, 64.0, 15.0, 42.0, 6.0), sd_box(64.0, 64.0, 42.0, 15.0, 6.0)]),
            vec![sd_circle(64.0, 64.0, 7.5)],
        ),
        // A sofa.
        "wittycouch" => sd_union(vec![
            sd_box(64.0, 49.0, 28.0, 16.0, 7.0),
            sd_box(23.0, 69.0, 10.0, 20.0, 7.0),
            sd_box(105.0, 69.0, 10.0, 20.0, 7.0),
            sd_box(64.0, 78.0, 28.0, 11.0, 3.0),
            sd_box(32.0, 94.0, 5.0, 6.0, 1.5),
            sd_box(96.0, 94.0, 5.0, 6.0, 1.5),
        ]),
        // A source, and what it passes on.
        "wittycouchhost" => sd_union(vec![
            sd_line(27.0, 38.0, 27.0, 90.0, 6.5),
            sd_line(49.0, 38.0, 73.0, 64.0, 6.5),
            sd_line(73.0, 64.0, 49.0, 90.0, 6.5),
            sd_line(75.0, 38.0, 99.0, 64.0, 6.5),
            sd_line(99.0, 64.0, 75.0, 90.0, 6.5),
        ]),
        // A graphics card with two fans.
        "wittyrigs" => sd_union(vec![
            sd_cut(sd_box(71.0, 58.0, 38.0, 25.0, 5.0), vec![sd_circle(53.0, 58.0, 16.0), sd_circle(89.0, 58.0, 16.0)]),
            sd_circle(53.0, 58.0, 6.0),
            sd_circle(89.0, 58.0, 6.0),
            sd_box(23.0, 64.0, 5.0, 36.0, 2.0),
            sd_box(65.0, 90.0, 24.0, 4.5, 1.0),
        ]),
        // A tower with waves.
        "wittytuner" => sd_moved(
            sd_union(vec![
                sd_line(64.0, 48.0, 46.0, 100.0, 4.5),
                sd_line(64.0, 48.0, 82.0, 100.0, 4.5),
                sd_line(54.0, 80.0, 74.0, 80.0, 4.0),
                sd_circle(64.0, 44.0, 8.0),
                sd_arc(64.0, 44.0, 22.0, 4.5, -45.0, 45.0),
                sd_arc(64.0, 44.0, 36.0, 4.5, -45.0, 45.0),
                sd_arc(64.0, 44.0, 22.0, 4.5, 135.0, 225.0),
                sd_arc(64.0, 44.0, 36.0, 4.5, 135.0, 225.0),
            ]),
            0.0,
            4.0,
        ),
        // Sound levels around a centre line.
        "wittyvisualizer" => sd_union(vec![
            sd_line(28.0, 54.0, 28.0, 74.0, 6.0),
            sd_line(46.0, 40.0, 46.0, 88.0, 6.0),
            sd_line(64.0, 26.0, 64.0, 102.0, 6.0),
            sd_line(82.0, 44.0, 82.0, 84.0, 6.0),
            sd_line(100.0, 56.0, 100.0, 72.0, 6.0),
        ]),
        // A bar chart on its baseline.
        "wittystats" => sd_union(vec![
            sd_box(36.0, 76.0, 9.0, 18.0, 2.0),
            sd_box(64.0, 60.0, 9.0, 34.0, 2.0),
            sd_box(92.0, 46.0, 9.0, 48.0, 2.0),
            sd_box(64.0, 101.0, 41.0, 3.5, 1.5),
        ]),
        _ => return None,
    })
}

/// The top and bottom of each catalogue category's gradient, all dark enough for a white mark.
fn category_colours(category: &str) -> Option<[&'static str; 2]> {
    Some(match category {
        "discs" => ["#5B57E8", "#3B2FA8"],
        "games" => ["#17A34A", "#14622F"],
        "tv" => ["#E0651E", "#A23A0C"],
        "read" => ["#0F8C80", "#0B5A55"],
        "photos" => ["#DD3A82", "#9B1650"],
        "listen" => ["#A63CD6", "#6A1C96"],
        "watch" => ["#2F6FEB", "#1C3FA0"],
        "tools" => ["#1686A6", "#125C75"],
        "stats" => ["#5E8C14", "#3D5E0D"],
        "system" => ["#566579", "#28323F"],
        _ => return None,
    })
}

impl Kit {
    /// The tile every module icon sits on, `s` units square: the family's dark tile with a glow of the category's
    /// colour and the amber dot in the corner.
    fn module_backdrop(&self, colour: &str, s: f64) -> Art {
        let tile = rect(0.0, 0.0, s, s, s * 0.22);
        let dark = self.pal.tile_colour();
        let bottom = Colour::hex(colour);
        Art {
            w: s,
            h: s,
            layers: vec![
                Layer {
                    path: tile.clone(),
                    paint: linear(
                        pt(0.0, 0.0),
                        pt(0.0, s),
                        mix(dark, self.pal.raised, 0.5),
                        mix(dark, self.pal.night, 0.5),
                    ),
                },
                Layer { path: tile, paint: glow(s / 2.0, s * 0.45, s * 0.6, bottom.with_alpha(0.28)) },
                Layer { path: circle(s * 0.86, s * 0.14, s * 0.05).solid(), paint: fill(self.pal.amber) },
            ],
        }
    }

    /// A module's icon as vector art on a 128 grid: the same tile and mark as `module_icon`, with the mark's outline
    /// traced from its distance field.
    pub(crate) fn module_art(&self, id: &str, category: &str) -> Option<Art> {
        let mark = module_mark(id)?;
        let cols = category_colours(category)?;
        let (top, bottom) = (mix(Colour::hex(cols[0]), Colour::hex("#ffffff"), 0.25), Colour::hex(cols[0]));
        let art = self.module_backdrop(cols[0], 128.0);
        Some(art.with(vec![Layer { path: trace(&mark), paint: linear(pt(0.0, 0.0), pt(0.0, 128.0), top, bottom) }]))
    }

    /// Draws a module's icon at `px` by `px` the way the apps' icons are drawn: the family's dark tile with a glow of
    /// the module's category colour, its mark in that colour, and the family's amber dot in the corner.
    pub(crate) fn module_icon(&self, id: &str, category: &str, px: usize) -> Option<Rgba> {
        let mark = module_mark(id)?;
        let cols = category_colours(category)?;
        let s = px as f64;
        let (top, bottom) = (mix(Colour::hex(cols[0]), Colour::hex("#ffffff"), 0.25), Colour::hex(cols[0]));
        let art = self.module_backdrop(cols[0], s);
        let mut img = art.image(px, px);
        let g = 128.0 / s;
        let cover = |d: f64| (0.5 - d).clamp(0.0, 1.0);
        for y in 0..px {
            for x in 0..px {
                let c = img.at(x, y);
                if c[3] == 0 {
                    continue;
                }
                let (mx, my) = ((x as f64 + 0.5) * g, (y as f64 + 0.5) * g);
                let on = cover(mark(mx, my) / g);
                if on == 0.0 {
                    continue;
                }
                let ink = mix(top, bottom, y as f64 / s);
                let f = |v: u8, m: u8| -> u8 {
                    (f64::from(v) + (f64::from(m) * f64::from(c[3]) / 255.0 - f64::from(v)) * on).round() as u8
                };
                let i = (y * px + x) * 4;
                img.pix[i] = f(c[0], ink.r);
                img.pix[i + 1] = f(c[1], ink.g);
                img.pix[i + 2] = f(c[2], ink.b);
            }
        }
        Some(img)
    }
}

/// How far apart the distance field is sampled when tracing it, in grid units.
const STEP: f64 = 0.25;

/// A corner of the sampling grid, a point on its edges.
type Edge = (usize, usize, bool);

/// The outline of the shape where `mark` is negative, as closed polygons, found by marching squares. The inside
/// is always on the same side of each loop, so the non-zero fill leaves holes where the field has them.
fn trace(mark: &Sdf) -> Path {
    let n = (132.0 / STEP) as usize;
    let at = |i: usize| i as f64 * STEP - 2.0;
    let mut v = vec![0.0_f64; (n + 1) * (n + 1)];
    for j in 0..=n {
        for i in 0..=n {
            v[j * (n + 1) + i] = mark(at(i), at(j));
        }
    }
    let val = |i: usize, j: usize| v[j * (n + 1) + i];
    // Each cell's crossings, walked clockwise from its top edge, join an edge where the walk goes from outside to
    // inside to the next edge where it goes from inside to outside.
    let mut next: std::collections::HashMap<Edge, Edge> = std::collections::HashMap::new();
    for j in 0..n {
        for i in 0..n {
            let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let edges: [Edge; 4] = [(i, j, true), (i + 1, j, false), (i, j + 1, true), (i, j, false)];
            let inside: Vec<bool> = corners.iter().map(|&(x, y)| val(x, y) < 0.0).collect();
            for k in 0..4 {
                if inside[k] || !inside[(k + 1) % 4] {
                    continue;
                }
                // Edge k goes outside to inside: find the next edge that goes inside to outside.
                let mut m = (k + 1) % 4;
                while !inside[m] || inside[(m + 1) % 4] {
                    m = (m + 1) % 4;
                }
                next.insert(edges[k], edges[m]);
            }
        }
    }
    let point = |e: Edge| -> Pt {
        let (i, j, horizontal) = e;
        let (a, b) = if horizontal { ((i, j), (i + 1, j)) } else { ((i, j), (i, j + 1)) };
        let (da, db) = (val(a.0, a.1), val(b.0, b.1));
        let t = if da == db { 0.5 } else { da / (da - db) };
        pt(at(a.0) + (at(b.0) - at(a.0)) * t, at(a.1) + (at(b.1) - at(a.1)) * t)
    };
    let mut starts: Vec<Edge> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut seen = std::collections::HashSet::new();
    let mut loops = Vec::new();
    for s in starts {
        if seen.contains(&s) {
            continue;
        }
        let mut pts = Vec::new();
        let mut e = s;
        while seen.insert(e) {
            pts.push(point(e));
            match next.get(&e) {
                Some(&n) => e = n,
                None => break,
            }
        }
        let pts = thin(pts);
        if pts.len() >= 3 {
            loops.push(poly(0.0, &pts));
        }
    }
    match loops.split_first() {
        Some((first, rest)) => first.add(rest),
        None => Path::default(),
    }
}

/// `pts` (a closed loop) with the points dropped that stay within a hair of the line between the points kept
/// either side of them, so a smooth arc keeps enough points to stay smooth.
fn thin(pts: Vec<Pt>) -> Vec<Pt> {
    const TOLERANCE: f64 = 0.02;
    let n = pts.len();
    if n < 4 {
        return pts;
    }
    let off = |a: Pt, b: Pt, q: Pt| -> f64 {
        let len = hypot(b.x - a.x, b.y - a.y).max(1e-9);
        ((b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x)).abs() / len
    };
    let mut kept = vec![pts[0]];
    let mut anchor = 0;
    while anchor < n {
        // The farthest point the anchor can reach in a straight line.
        let mut end = anchor + 1;
        while end <= n && (anchor + 1..end).all(|k| off(pts[anchor], pts[end % n], pts[k]) <= TOLERANCE) {
            end += 1;
        }
        let end = end - 1;
        if end >= n {
            break;
        }
        kept.push(pts[end]);
        anchor = end;
    }
    kept
}
