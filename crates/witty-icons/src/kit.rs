// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Everything needed to draw the family in one concept: the app icons for each platform, and the wide pictures (TV
//! icons and their layers, banners, Top Shelf, splash and installer art, the website's hero and social picture). Each
//! is an `Art` in pixels of its own size, or on the 1024 page.

use crate::art::{Art, Colour, Layer, Paint, fill, glow, linear, map_layers, mix};
use crate::font::{Run, run, text_art, text_width};
use crate::geom::{Path, Pt, capsule, circle, pt, rect, stroke_arc, triangle};
use crate::marks::{Concept, Mark, PAGE, Product, design};
use crate::palette::Palette;
use std::f64::consts::PI;

/// A rectangle kept clear of the scene's stars and dots.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Box4 {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

/// A clear box.
pub(crate) fn clear_box(x0: f64, y0: f64, x1: f64, y1: f64) -> Box4 {
    Box4 { x0, y0, x1, y1 }
}

/// Everything needed to draw the family in one concept.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kit {
    pub concept: Concept,
    pub pal: Palette,
}

/// The mark's layers moved about the centre of the page: scaled by `k`.
pub(crate) fn glyph_at(layers: &[Layer], k: f64) -> Vec<Layer> {
    let c = pt(PAGE / 2.0, PAGE / 2.0);
    map_layers(layers, &|q| c.add(q.sub(c).mul(k)))
}

fn square() -> Path {
    rect(0.0, 0.0, PAGE, PAGE, 0.0)
}

/// The app's background painted inside `outline`.
fn back_on(m: &Mark, outline: &Path) -> Vec<Layer> {
    m.back.iter().map(|p| Layer { path: outline.clone(), paint: p.clone() }).collect()
}

fn concat(a: Vec<Layer>, b: Vec<Layer>) -> Vec<Layer> {
    let mut a = a;
    a.extend(b);
    a
}

impl Kit {
    /// The family in `concept` with the house palette.
    pub(crate) fn new(concept: Concept) -> Kit {
        Kit { concept, pal: Palette::house() }
    }

    /// One app's mark at a size: small below 48 pixels.
    pub(crate) fn mark(&self, p: Product, px: usize) -> Mark {
        design(self.concept, p, &self.pal, px > 0 && px < 48)
    }

    fn page(layers: Vec<Layer>) -> Art {
        Art { w: PAGE, h: PAGE, layers }
    }

    /// The mark filling its whole square, for platforms that cut their own shape (iOS, Android's launcher, the App
    /// Store, tvOS).
    pub(crate) fn full(&self, p: Product, px: usize) -> Art {
        let m = self.mark(p, px);
        Kit::page(concat(back_on(&m, &square()), m.glyph()))
    }

    /// Only the background of the full square.
    pub(crate) fn back(&self, p: Product) -> Art {
        let m = self.mark(p, 0);
        Kit::page(back_on(&m, &square()))
    }

    /// The mark with no background, at scale `s` of the safe area.
    pub(crate) fn glyph(&self, p: Product, px: usize, s: f64) -> Art {
        let m = self.mark(p, px);
        Kit::page(glyph_at(&m.glyph(), s))
    }

    /// The mark in one colour with no background.
    pub(crate) fn mono(&self, p: Product, px: usize, c: Colour, s: f64) -> Art {
        let m = self.mark(p, px);
        Kit::page(glyph_at(&[Layer { path: m.mono_path(), paint: fill(c) }], s))
    }

    /// The mark on its own rounded square, for the places that show the picture as it is: the web, Windows, Linux, the
    /// docs.
    pub(crate) fn tile(&self, p: Product, px: usize) -> Art {
        let m = self.mark(p, px);
        let (mut margin, mut radius, mut scale) = (PAGE * 0.03, PAGE * 0.22, 1.36);
        if px > 0 && px < 48 {
            // The smallest sizes use every pixel: no margin, a smaller radius, a bigger glyph.
            (margin, radius, scale) = (0.0, PAGE * 0.2, 1.08);
        }
        let outline = rect(margin, margin, PAGE - 2.0 * margin, PAGE - 2.0 * margin, radius);
        Kit::page(concat(back_on(&m, &outline), glyph_at(&m.glyph(), scale)))
    }

    /// The mark on macOS's icon grid: an 824 rounded square centred on 1024, with the soft shadow under it that macOS
    /// icons have.
    pub(crate) fn mac_tile(&self, p: Product, px: usize) -> Art {
        let m = self.mark(p, px);
        const SIDE: f64 = 824.0;
        const R: f64 = 185.0;
        let o = (PAGE - SIDE) / 2.0;
        let outline = rect(o, o, SIDE, SIDE, R);
        let mut layers = Vec::new();
        for (i, a) in [0.10, 0.08, 0.06].iter().enumerate() {
            let g = (i + 1) as f64 * 8.0;
            layers.push(Layer {
                path: rect(o - g / 2.0, o + g, SIDE + g, SIDE + g / 2.0, R + g / 2.0),
                paint: fill(Colour::hex("#000000").with_alpha(*a)),
            });
        }
        layers.extend(back_on(&m, &outline));
        Kit::page(concat(layers, glyph_at(&m.glyph(), SIDE / PAGE * 1.3)))
    }

    /// The mark in a circle (Android's legacy round launcher icon).
    pub(crate) fn round(&self, p: Product, px: usize) -> Art {
        let m = self.mark(p, px);
        Kit::page(concat(back_on(&m, &circle(PAGE / 2.0, PAGE / 2.0, PAGE / 2.0 * 0.92)), glyph_at(&m.glyph(), 1.16)))
    }

    /// An app's name in the brand's way: "Media" (or "Reader") in the accent, the rest in `c`.
    pub(crate) fn wordmark(&self, p: Product, c: Colour, accent: Colour) -> Vec<Run> {
        match p {
            Product::Reader => vec![run("Witty", c), run("Reader", accent)],
            Product::Client => vec![run("Witty", c), run("Media", accent), run("Client", c)],
            Product::Player => vec![run("Witty", c), run("Media", accent), run("Player", c)],
            Product::Server => vec![run("Witty", c), run("Media", accent), run("Server", c)],
        }
    }

    /// The tile and the wordmark side by side, height `h`, starting at (`x`, `y`). It returns the layers and the width
    /// used.
    pub(crate) fn lockup(&self, p: Product, x: f64, y: f64, h: f64, text: Colour, accent: Colour) -> (Vec<Layer>, f64) {
        let tile = self.tile(p, h as usize).placed(0.0, 0.0, pt(x + h / 2.0, y + h / 2.0), h / PAGE);
        let size = h * 0.5;
        let runs = self.wordmark(p, text, accent);
        let (words, w) = text_art(&runs, x + h * 1.22, y + h / 2.0 + size * 0.36, size, true);
        (concat(tile.layers, words), h * 1.22 + w)
    }

    /// A backdrop of the family's world, kept quiet so it never competes with what is in front of it: the deep night of
    /// the house theme, one soft violet light, a few thin orbits like the logo's ring (each open at a gap with its small
    /// dot in it, in the apps' dot colours), and a sparse field of tiny, dim stars. Wide pictures (Top Shelf, banners,
    /// installers, the website, the TV's connect screen) all start from it. `seed` turns the orbits and places the
    /// stars; no star or dot falls inside a clear box (where words or icons go).
    pub(crate) fn scene(&self, w: f64, h: f64, seed: u32, light: bool, clear: &[Box4]) -> Art {
        let pal = &self.pal;
        let mut a = Art { w, h, layers: Vec::new() };
        let (unit, far) = (w.min(h), w.max(h));
        let (mut bg1, mut bg2) = (mix(pal.night, pal.raised, 0.35), pal.night);
        let (mut ring, mut glow_c) = (pal.accent_lite.with_alpha(0.10), pal.accent.with_alpha(0.30));
        let mut star_c = pal.text;
        if light {
            (bg1, bg2) = (mix(pal.paper, Colour::hex("#ffffff"), 0.6), pal.paper);
            (ring, glow_c) = (pal.accent.with_alpha(0.12), pal.accent.with_alpha(0.10));
            star_c = pal.accent;
        }
        let r0 = rect(0.0, 0.0, w, h, 0.0);
        // The orbits' centre sits right of middle, so the left (where screens put words) stays calmest.
        let c = pt(w * 0.74, h * 0.56);
        a.layers.push(Layer { path: r0.clone(), paint: linear(pt(0.0, 0.0), pt(0.0, h), bg1, bg2) });
        a.layers.push(Layer { path: r0, paint: glow(c.x, c.y, far * 0.5, glow_c) });
        // Wraps the same on 32-bit and 64-bit.
        let mut r: u32 = seed.wrapping_mul(2654435761).wrapping_add(12345);
        let mut next = move || -> f64 {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            f64::from(r % 10000) / 10000.0
        };
        let free = |x: f64, y: f64, s: f64| -> bool {
            !clear.iter().any(|b| x + s > b.x0 && x - s < b.x1 && y + s > b.y0 && y - s < b.y1)
        };
        let dots = [pal.amber, pal.mint, pal.sky, pal.coral];
        let turn = next() * 2.0 * PI;
        for (i, rr) in [0.30, 0.52, 0.78, 1.08].iter().enumerate() {
            let rad = unit * rr;
            let width = (unit * 0.0035).max(1.2);
            let gap = 0.32 - i as f64 * 0.05; // radians each side of the dot
            let at = turn + i as f64 * 2.1;
            a.layers.push(Layer {
                path: stroke_arc(c.x, c.y, rad, width, at + gap, at + 2.0 * PI - gap).solid(),
                paint: fill(ring),
            });
            let d = crate::geom::polar(c, rad, at);
            let ds = (unit * 0.009).max(1.5);
            if free(d.x, d.y, ds) {
                let alpha = if light { 0.7 } else { 0.55 };
                a.layers.push(Layer {
                    path: circle(d.x, d.y, ds).solid(),
                    paint: fill(dots[i % dots.len()].with_alpha(alpha)),
                });
            }
        }
        // Stars: few, tiny, dim, never twinkling shapes.
        for _ in 0..(40.0_f64).min(w * h / 40000.0) as i64 {
            let (x, y) = (next() * w, next() * h);
            let s = (unit * (0.0012 + next() * 0.0018)).max(0.6);
            if !free(x, y, s * 4.0) {
                continue;
            }
            a.layers
                .push(Layer { path: circle(x, y, s).solid(), paint: fill(star_c.with_alpha(0.10 + next() * 0.18)) });
        }
        a
    }

    // ---- The wide pictures ----

    /// An app icon for tvOS (`w` by `h`, 400 by 240 or 1280 by 768) as its parallax layers, back to front: the
    /// background with a glow, the character's body, and its face with the spark. The system moves them apart as the
    /// icon is focused, so the face floats in front of the body.
    pub(crate) fn tv_layers(&self, p: Product, w: f64, h: f64) -> Vec<Art> {
        let m = self.mark(p, 0);
        let gh = h * 0.80;
        let c = pt(w / 2.0, h / 2.0);
        let mut back = Art { w, h, layers: back_paints(&m, w, h) };
        // A second, larger glow behind the character makes the depth readable when it tilts.
        back.layers.push(Layer {
            path: rect(0.0, 0.0, w, h, 0.0),
            paint: glow(w / 2.0, h / 2.0, h * 0.75, Colour::hex("#ffffff").with_alpha(0.10)),
        });
        let body = Art { w, h, layers: place_glyph(std::slice::from_ref(&m.body), c, gh) };
        let front = Art { w, h, layers: place_glyph(&m.front(), c, gh) };
        vec![back, body, front]
    }

    /// A 16 by 9 launcher banner (Android TV's 320 by 180): the mark and the app's name on the app's background.
    pub(crate) fn banner(&self, p: Product, w: f64, h: f64) -> Art {
        let m = self.mark(p, 0);
        let a = Art { w, h, layers: back_paints(&m, w, h) };
        let mark = h * 0.52;
        let mut size = h * 0.17;
        let runs = self.wordmark(p, self.pal.text, self.pal.accent_lite);
        let mut tw = text_width(&runs, size, true);
        if tw > w * 0.86 {
            size *= w * 0.86 / tw;
            tw = w * 0.86;
        }
        let top = (h - mark - size * 1.5) / 2.0;
        let a = a.with(place_glyph(&m.glyph(), pt(w / 2.0, top + mark / 2.0), mark * 0.92));
        let (words, _) = text_art(&runs, (w - tw) / 2.0, top + mark + size * 1.25, size, true);
        a.with(words)
    }

    /// The Apple TV's Top Shelf picture (1920 by 720, or 2320 by 720 wide): the family's scene, the client's mark and
    /// its name, kept inside the middle where every TV shows it.
    pub(crate) fn top_shelf(&self, w: f64, h: f64) -> Art {
        let (mut lock, lw) = self.lockup(Product::Client, 0.0, 0.0, h * 0.30, self.pal.text, self.pal.accent_lite);
        let x = (w - lw) / 2.0;
        let y = (h - h * 0.30) / 2.0;
        let a = self.scene(w, h, 7, false, &[clear_box(x - h * 0.08, y - h * 0.08, x + lw + h * 0.08, y + h * 0.38)]);
        for l in &mut lock {
            *l = shift(l, x, y);
        }
        a.with(lock)
    }

    /// A full-screen scene with nothing written on it, for behind a sign-in or connect screen on a TV (1920 by 1080) or
    /// a phone. At the centre of the scene's orbits sits the family's W in its ring, faint, so whatever the app draws
    /// on the left stays readable.
    pub(crate) fn backdrop(&self, w: f64, h: f64, light: bool) -> Art {
        let a = self.scene(w, h, 3, light, &[]);
        let m = self.mark(Product::Server, 0);
        let ghost = if light { self.pal.accent.with_alpha(0.07) } else { self.pal.accent_lite.with_alpha(0.07) };
        a.with(place_glyph(
            &[Layer { path: m.mono_path(), paint: fill(ghost) }],
            pt(w * 0.74, h * 0.56),
            w.min(h) * 0.42,
        ))
    }

    /// A launch picture: the mark alone, centred, size `s`, on nothing (the platform paints the background colour).
    pub(crate) fn splash(&self, p: Product, s: f64) -> Art {
        let m = self.mark(p, 0);
        Art { w: s, h: s, layers: place_glyph(&m.glyph(), pt(s / 2.0, s / 2.0), s) }
    }

    /// A wide picture with an app's lockup and a line under it: the 1200 by 630 picture link previews show, Google
    /// Play's 1024 by 500 feature graphic.
    pub(crate) fn social(&self, p: Product, w: f64, h: f64, line: &str) -> Art {
        let lh = h * 0.24;
        let (mut lock, lw) = self.lockup(p, 0.0, 0.0, lh, self.pal.text, self.pal.accent_lite);
        let (x, y) = ((w - lw) / 2.0, h * 0.32);
        let a = self.scene(
            w,
            h,
            11,
            false,
            &[clear_box(x.min(w * 0.06) - 10.0, y - lh * 0.25, (x + lw).max(w * 0.94) + 10.0, y + lh + h * 0.2)],
        );
        for l in &mut lock {
            *l = shift(l, x, y);
        }
        let a = a.with(lock);
        let size = h * 0.055;
        let runs = vec![run(line, mix(self.pal.text, self.pal.night, 0.2))];
        let tw = text_width(&runs, size, false);
        let (words, _) = text_art(&runs, (w - tw) / 2.0, y + lh + h * 0.14, size, false);
        a.with(words)
    }

    /// The website's background picture behind its first section: the scene, no words, no mark (the page draws its
    /// own).
    pub(crate) fn hero(&self, w: f64, h: f64, light: bool) -> Art {
        self.scene(w, h, 5, light, &[])
    }

    /// A tall picture for an installer's first and last pages (Windows Installer's 164 by 312 strip, NSIS's 164 by
    /// 314): the scene and the mark near the top.
    pub(crate) fn installer_panel(&self, p: Product, w: f64, h: f64) -> Art {
        let s = w * 0.6;
        let name_at = h * 0.24 + s / 2.0 + h * 0.08;
        let a = self.scene(w, h, 13, false, &[clear_box(w * 0.1, h * 0.06, w * 0.9, name_at + h * 0.04)]);
        let t = self.tile(p, s as usize).placed(0.0, 0.0, pt(w / 2.0, h * 0.24), s / PAGE);
        let a = a.with(t.layers);
        // The product's name under the mark, in the wordmark's colours, as wide as the panel allows.
        let runs = self.wordmark(p, self.pal.text, self.pal.accent_lite);
        let size = (w * 0.105).min(w * 0.86 / text_width(&runs, 1.0, true));
        let (words, _) = text_art(&runs, (w - text_width(&runs, size, true)) / 2.0, name_at, size, true);
        a.with(words)
    }

    /// A strip along the top of installer pages (Windows Installer's 493 by 58, NSIS's 150 by 57). The installer writes
    /// each page's title and words over its left part, in black, so that stays white; the scene comes in from the
    /// right, behind the mark. Too narrow for that (NSIS), it is white with the mark at the right.
    pub(crate) fn installer_banner(&self, p: Product, w: f64, h: f64) -> Art {
        let white = Colour::hex("#ffffff");
        let a = Art { w, h, layers: vec![Layer { path: rect(0.0, 0.0, w, h, 0.0), paint: fill(white) }] };
        let s = h * 0.76;
        let t = self.tile(p, s as usize).placed(0.0, 0.0, pt(w - s / 2.0 - h * 0.12, h / 2.0), s / PAGE);
        if w < h * 5.0 {
            return a.with(t.layers);
        }
        let band = h * 3.2; // how far in from the right the scene reaches
        let scene = self.scene(w, h, 21, false, &[clear_box(w - s - h * 0.3, 0.0, w, h)]);
        let a = a.with(scene.layers);
        // White over everything left of the band, then fading into the scene across its first part.
        let fade = band * 0.55;
        // The white runs a little under the fade, so no seam shows where they meet.
        let a = a.with([
            Layer { path: rect(0.0, 0.0, w - band + 2.0, h, 0.0), paint: fill(white) },
            Layer {
                path: rect(w - band, 0.0, fade, h, 0.0),
                paint: linear(pt(w - band, 0.0), pt(w - band + fade, 0.0), white, white.with_alpha(0.0)),
            },
        ]);
        a.with(t.layers)
    }

    /// A macOS disk image window's background (540 by 400 points, drawn at 2x): the scene, light, with an arrow from
    /// where the app sits to where Applications sits.
    pub(crate) fn disk_image(&self, w: f64, h: f64, scale: f64, app_x: f64, link_x: f64, icon_y: f64) -> Art {
        let y = icon_y * scale;
        let clear = |cx: f64, cy: f64| {
            clear_box((cx - 80.0) * scale, (cy - 80.0) * scale, (cx + 80.0) * scale, (cy + 100.0) * scale)
        };
        let a = self.scene(
            w * scale,
            h * scale,
            17,
            true,
            &[
                clear(app_x, icon_y),
                clear(link_x, icon_y),
                clear((app_x + link_x) / 2.0, h - 100.0),
                clear_box((app_x + 64.0) * scale, y - 40.0 * scale, (link_x - 64.0) * scale, y + 40.0 * scale),
            ],
        );
        let (x0, x1) = ((app_x + 64.0) * scale, (link_x - 64.0) * scale);
        let arrow = capsule(x0, y, x1 - 14.0 * scale, y, 10.0 * scale).add(&[triangle(
            4.0 * scale,
            pt(x1 - 26.0 * scale, y - 18.0 * scale),
            pt(x1, y),
            pt(x1 - 26.0 * scale, y + 18.0 * scale),
        )]);
        a.with([Layer { path: arrow.solid(), paint: fill(self.pal.accent.with_alpha(0.75)) }])
    }
}

/// Puts layers designed on the 1024 page at centre `c`, so that the glyph's circle (0.65 of the page) is `h` high.
fn place_glyph(layers: &[Layer], c: Pt, h: f64) -> Vec<Layer> {
    let k = h / (PAGE * 0.65);
    let src = pt(PAGE / 2.0, PAGE / 2.0);
    map_layers(layers, &|q| c.add(q.sub(src).mul(k)))
}

/// Stretches the app's background paints over a `w` by `h` rectangle.
fn back_paints(m: &Mark, w: f64, h: f64) -> Vec<Layer> {
    let (sx, sy) = (w / PAGE, h / PAGE);
    let f = |q: Pt| pt(q.x * sx, q.y * sy);
    m.back
        .iter()
        .map(|p| {
            let mut p: Paint = p.clone();
            p.from = f(p.from);
            p.to = f(p.to);
            if p.radial {
                // Keep a glow round: its reach is measured across the longer side.
                let r = crate::gomath::hypot(p.to.x - p.from.x, p.to.y - p.from.y) / sx * sx.max(sy);
                p.to = pt(p.from.x + r, p.from.y);
            }
            Layer { path: rect(0.0, 0.0, w, h, 0.0), paint: p }
        })
        .collect()
}

fn shift(l: &Layer, dx: f64, dy: f64) -> Layer {
    let mut p = l.paint.clone();
    p.from = pt(p.from.x + dx, p.from.y + dy);
    p.to = pt(p.to.x + dx, p.to.y + dy);
    Layer { path: l.path.moved(dx, dy), paint: p }
}
