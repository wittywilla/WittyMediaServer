// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Each app's mark in each design.

use crate::art::{Art, Colour, Layer, Paint, fill, glow, linear, mix};
use crate::geom::{Path, Pt, capsule, circle, cut, poly, pt, rect, spark};
use crate::gomath::hypot;
use crate::palette::Palette;

/// One app of the family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Product {
    /// WittyMediaServer.
    Server,
    /// WittyMediaClient.
    Client,
    /// WittyMediaPlayer.
    Player,
    /// WittyReader.
    Reader,
}

/// Every app with a mark.
pub(crate) const PRODUCTS: [Product; 4] = [Product::Server, Product::Client, Product::Player, Product::Reader];

impl Product {
    /// The id used in file names.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Product::Server => "server",
            Product::Client => "client",
            Product::Player => "player",
            Product::Reader => "reader",
        }
    }

    /// The name as people see it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Product::Server => "WittyMediaServer",
            Product::Client => "WittyMediaClient",
            Product::Player => "WittyMediaPlayer",
            Product::Reader => "WittyReader",
        }
    }
}

/// One of the family's designs. OrbitW is the one in use; the others are kept, complete, so the owner can switch with
/// one flag (`--concept`, or `WITTY_BRAND_CONCEPT` for `scripts/sync-brand.sh`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Concept {
    /// The W inside the orbit, its moon in the gap.
    OrbitW,
    /// A heavy rounded W, set on a server rack, inside a screen, on a disc, on a book.
    Monogram,
    /// A core with a thick orbit and its moon. The client is a screen with the same cut in.
    Orbit,
    /// The W as five dots joined by short links, the last dot lit: your devices, linked.
    Nodes,
    /// The W as one smooth wave, like a sound or a signal, standing on the rack.
    Wave,
    /// A knob with a gauge around it and a lit dot, the way you turn a volume up.
    Dial,
    /// Five rounded bars whose tops trace a W, like a sound meter, a dot over the middle.
    Pills,
}

/// Every design, the one in use first.
pub(crate) const CONCEPTS: [Concept; 7] =
    [Concept::OrbitW, Concept::Monogram, Concept::Orbit, Concept::Nodes, Concept::Wave, Concept::Dial, Concept::Pills];

/// The family's mark in use: the owner picked the W in its orbit.
pub(crate) const DEFAULT_CONCEPT: Concept = Concept::OrbitW;

impl Concept {
    /// The name used on the command line and in folder names.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Concept::OrbitW => "orbitw",
            Concept::Monogram => "monogram",
            Concept::Orbit => "orbit",
            Concept::Nodes => "nodes",
            Concept::Wave => "wave",
            Concept::Dial => "dial",
            Concept::Pills => "pills",
        }
    }

    /// Checks a name.
    pub(crate) fn parse(s: &str) -> Result<Concept, String> {
        CONCEPTS
            .iter()
            .copied()
            .find(|c| c.id() == s)
            .ok_or_else(|| format!("no concept {s:?} (have {})", CONCEPTS.map(Concept::id).join(", ")))
    }
}

/// The size every mark is designed on.
pub(crate) const PAGE: f64 = 1024.0;

/// One app's mark, in parts, so each platform can stack them its own way (tvOS parallax layers, Android's adaptive
/// foreground and background, a flat tile, a one-colour tray icon).
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    /// Painted in order over whatever outline the platform gives the icon.
    pub back: Vec<Paint>,
    /// The character's body: the middle depth.
    pub body: Layer,
    /// Its features, painted on the body: holes in the one-colour version.
    pub ink: Layer,
    /// Small touches in the app's colour on the body (front depth).
    pub accents: Vec<Layer>,
    /// The app's dot (or a design's spark), in the app's own colour (front depth).
    pub spark: Layer,
}

impl Mark {
    /// The mark without its background.
    pub(crate) fn glyph(&self) -> Vec<Layer> {
        let mut v = vec![self.body.clone(), self.ink.clone()];
        v.extend(self.accents.iter().cloned());
        v.push(self.spark.clone());
        v
    }

    /// The nearest depth: features, accents and the dot.
    pub(crate) fn front(&self) -> Vec<Layer> {
        let mut v = vec![self.ink.clone()];
        v.extend(self.accents.iter().cloned());
        v.push(self.spark.clone());
        v
    }

    /// The mark in one colour: the body with its features cut out, and the dot. A dot that sits on the body (the
    /// client's, on its screen) is cut out too, or it would vanish.
    pub(crate) fn mono_path(&self) -> Path {
        if self.dot_on_body() {
            cut(&self.body.path, &[&self.ink.path, &self.spark.path])
        } else {
            cut(&self.body.path, &[&self.ink.path]).add(&[self.spark.path.solid()])
        }
    }

    /// Whether the body covers the dot's centre (drawn small to find out).
    fn dot_on_body(&self) -> bool {
        let (lo, hi) = self.spark.path.bounds();
        if self.spark.path.subs.is_empty() {
            return false;
        }
        const PX: usize = 128;
        let art = Art {
            w: PAGE,
            h: PAGE,
            layers: vec![Layer { path: self.body.path.clone(), paint: fill(Colour::hex("#000000")) }],
        };
        let img = art.image(PX, PX);
        let (x, y) =
            (((lo.x + hi.x) / 2.0 / PAGE * PX as f64) as usize, ((lo.y + hi.y) / 2.0 / PAGE * PX as f64) as usize);
        img.at(x, y)[3] > 128
    }
}

/// The mark's gradient and its dot, for one app. Each app's dot is its own colour (server amber, client mint, player
/// sky, reader coral), so the four tell apart at a glance even where their shapes are small. Every tile is the
/// website's: the house theme's dark slate with a soft glow of the app's colour, and the mark itself in that colour,
/// as the site's own icon is.
fn look(prod: Product, p: &Palette) -> (Colour, Colour, Colour) {
    match prod {
        // Violet, the house colour, for the server; an amber dot like a status light.
        Product::Server => (mix(p.accent_lite, Colour::hex("#ffffff"), 0.12), p.accent, p.amber),
        // The client: violet into the Midnight theme's sky, a mint dot.
        Product::Client => (p.accent_lite, p.sky, p.mint),
        // The player: coral into violet, a sky-blue dot.
        Product::Player => (p.coral, p.accent, p.sky),
        // The reader: mint into sky, a coral dot.
        Product::Reader => (p.mint, p.sky, p.coral),
    }
}

/// One app's mark in one concept, fitted inside the circle every launcher mask shows. `small` thickens the features
/// for 16 to 32 pixel icons.
pub(crate) fn design(c: Concept, prod: Product, pal: &Palette, small: bool) -> Mark {
    let (from, to, spark_c) = look(prod, pal);
    let tile = pal.tile_colour();
    let back = vec![
        linear(pt(0.0, 0.0), pt(0.0, PAGE), mix(tile, pal.raised, 0.5), mix(tile, pal.night, 0.5)),
        glow(PAGE / 2.0, PAGE * 0.45, PAGE * 0.6, to.with_alpha(0.22)),
    ];
    let (body, ink, spark_path, accents) = match c {
        Concept::Monogram => monogram(prod, spark_c, small),
        _ => {
            let (b, i, s) = crate::concepts::more_concepts(c, prod, small);
            (b, i, s, Vec::new())
        }
    };
    let (lo, hi) = body.bounds();
    let m = Mark {
        back,
        body: Layer { path: body.solid(), paint: linear(lo, hi, from, to) },
        ink: Layer { path: ink, paint: fill(tile) },
        accents,
        spark: Layer { path: spark_path.solid(), paint: fill(spark_c) },
    };
    m.fitted(small)
}

impl Mark {
    /// Scales and centres the glyph. Full size, its farthest point sits 0.325 of the page from the centre: inside the
    /// 72-of-108 circle every Android launcher mask shows, and clear of iOS's and tvOS's corners. Small (16 to 32
    /// pixels, no mask) its box fills 0.80 of the page.
    fn fitted(mut self, small: bool) -> Mark {
        let all = self.body.path.add(std::slice::from_ref(&self.spark.path));
        let (lo, hi) = all.bounds();
        let c = pt((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
        let k = if small {
            PAGE * 0.80 / (hi.x - lo.x).max(hi.y - lo.y)
        } else {
            let mut far = 0.0_f64;
            for s in &all.subs {
                for q in s.flatten(12) {
                    far = far.max(hypot(q.x - c.x, q.y - c.y));
                }
            }
            PAGE * 0.325 / far
        };
        let f = move |q: Pt| pt(PAGE / 2.0 + (q.x - c.x) * k, PAGE / 2.0 + (q.y - c.y) * k);
        let fix = |l: &Layer| -> Layer {
            let mut p = l.paint.clone();
            p.from = f(p.from);
            p.to = f(p.to);
            Layer { path: l.path.map(&f), paint: p }
        };
        self.body = fix(&self.body);
        self.ink = fix(&self.ink);
        self.spark = fix(&self.spark);
        self.accents = self.accents.iter().map(fix).collect();
        self
    }
}

// ---- Monogram ----

/// The family's W: a thick zigzag of width `t` through five points, with flat-cut ends and bevelled bottoms, as one
/// outline.
pub(crate) fn w_path(x: f64, y: f64, w: f64, h: f64, t: f64) -> Path {
    let pts = [pt(x, y), pt(x + w * 0.25, y + h), pt(x + w * 0.5, y + h * 0.36), pt(x + w * 0.75, y + h), pt(x + w, y)];
    stroke_outline(t / 2.0, &pts)
}

fn monogram(prod: Product, spark_c: Colour, small: bool) -> (Path, Path, Path, Vec<Layer>) {
    let t = if small { 120.0 } else { 92.0 };
    match prod {
        Product::Server => {
            // The W on a rack unit with one slot and a light.
            let body = w_path(250.0, 250.0, 524.0, 400.0, t).add(&[rect(250.0, 700.0, 524.0, 130.0, 44.0)]);
            let ink = capsule(320.0, 765.0, 520.0, 765.0, 34.0);
            let accents = vec![Layer { path: circle(690.0, 765.0, 24.0), paint: fill(spark_c) }];
            (body, ink, spark(800.0, 228.0, 88.0, 0.6), accents)
        }
        Product::Client => {
            // The W on a screen with a stand.
            let body = rect(200.0, 260.0, 624.0, 470.0, 96.0)
                .add(&[rect(477.0, 700.0, 70.0, 80.0, 8.0), capsule(412.0, 790.0, 612.0, 790.0, 46.0)]);
            let ink = w_path(300.0, 360.0, 424.0, 280.0, (t * 0.8).min(84.0));
            (body, ink, spark(222.0, 222.0, 88.0, 0.6), Vec::new())
        }
        Product::Player => {
            let body = circle(512.0, 540.0, 300.0);
            let ink = w_path(352.0, 430.0, 320.0, 230.0, t * 0.75);
            (body, ink, spark(780.0, 262.0, 88.0, 0.6), Vec::new())
        }
        Product::Reader => {
            let body = poly(
                46.0,
                &[
                    pt(224.0, 300.0),
                    pt(512.0, 360.0),
                    pt(800.0, 300.0),
                    pt(800.0, 720.0),
                    pt(512.0, 790.0),
                    pt(224.0, 720.0),
                ],
            );
            let ink = w_path(332.0, 420.0, 360.0, 270.0, t * 0.8);
            (body, ink, spark(790.0, 212.0, 88.0, 0.6), Vec::new())
        }
    }
}

/// The outline of a thick line of half-width `h` through `pts`: square ends, mitred joins, and joins sharper than about
/// 50 degrees bevelled flat so the points don't spike.
pub(crate) fn stroke_outline(h: f64, pts: &[Pt]) -> Path {
    let n = pts.len();
    let normal = |a: Pt, b: Pt| -> Pt {
        let d = b.sub(a);
        let l = hypot(d.x, d.y);
        pt(-d.y / l, d.x / l)
    };
    let side = |sign: f64| -> Vec<Pt> {
        let mut out = vec![pts[0].add(normal(pts[0], pts[1]).mul(sign * h))];
        for i in 1..n - 1 {
            let (n1, n2) = (normal(pts[i - 1], pts[i]).mul(sign), normal(pts[i], pts[i + 1]).mul(sign));
            // The two offset lines, a1 to pts[i] and pts[i] onwards, meet at the mitre.
            let a1 = pts[i - 1].add(n1.mul(h));
            let d1 = pts[i].sub(pts[i - 1]);
            let a2 = pts[i].add(n2.mul(h));
            let d2 = pts[i + 1].sub(pts[i]);
            let cross = d1.x * d2.y - d1.y * d2.x;
            if cross.abs() < 1e-9 {
                out.push(a2);
                continue;
            }
            let t = ((a2.x - a1.x) * d2.y - (a2.y - a1.y) * d2.x) / cross;
            let m = a1.add(d1.mul(t));
            if hypot(m.x - pts[i].x, m.y - pts[i].y) > 1.6 * h {
                out.push(pts[i].add(n1.mul(h)));
                out.push(a2);
            } else {
                out.push(m);
            }
        }
        out.push(pts[n - 1].add(normal(pts[n - 2], pts[n - 1]).mul(sign * h)));
        out
    };
    let (left, right) = (side(1.0), side(-1.0));
    let mut all = left;
    for p in right.iter().rev() {
        all.push(*p);
    }
    poly(h * 0.35, &untangle(all)).solid()
}

/// Removes the small loops a thick line's inside corners make when the line is thick for its length (the offset lines
/// cross before they meet): each crossing becomes one corner. Filled, a loop is invisible; cut out of something, it
/// would show as a stray triangle.
fn untangle(mut pts: Vec<Pt>) -> Vec<Pt> {
    let mut changed = true;
    while changed {
        changed = false;
        let n = pts.len();
        let mut i = 0;
        while i < n && !changed {
            let mut j = i + 2;
            while j < n && !changed {
                if i == 0 && j == n - 1 {
                    j += 1;
                    continue; // neighbours across the closing edge
                }
                let Some(p) = crossing(pts[i], pts[i + 1], pts[j], pts[(j + 1) % n]) else {
                    j += 1;
                    continue;
                };
                // Keep the longer way round; the loop is the shorter.
                if j - i <= n - (j - i) {
                    let mut v = pts[..=i].to_vec();
                    v.push(p);
                    v.extend_from_slice(&pts[j + 1..]);
                    pts = v;
                } else {
                    let mut v = vec![p];
                    v.extend_from_slice(&pts[i + 1..=j]);
                    pts = v;
                }
                changed = true;
            }
            i += 1;
        }
    }
    pts
}

/// Where segments `a` to `b` and `c` to `d` cross, if they do (touching ends don't count).
fn crossing(a: Pt, b: Pt, c: Pt, d: Pt) -> Option<Pt> {
    let (r, s) = (b.sub(a), d.sub(c));
    let den = r.x * s.y - r.y * s.x;
    if den.abs() < 1e-9 {
        return None;
    }
    let q = c.sub(a);
    let t = (q.x * s.y - q.y * s.x) / den;
    let u = (q.x * r.y - q.y * r.x) / den;
    const E: f64 = 1e-6;
    if t <= E || t >= 1.0 - E || u <= E || u >= 1.0 - E {
        return None;
    }
    Some(a.add(r.mul(t)))
}
