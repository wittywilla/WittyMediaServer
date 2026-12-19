// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Colours, paints and drawings: layers of filled shapes on a page, rasterised to pixels or written as SVG and Android
//! vector drawables.

use crate::geom::{Path, Pt, pt};
use crate::gomath::hypot;
use crate::image::Rgba;
use crate::raster::Rasterizer;
use std::fmt::Write as _;

/// A straight (not premultiplied) sRGB colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Colour {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Colour {
    /// Reads `#rrggbb` or `#rrggbbaa`.
    pub(crate) fn hex(s: &str) -> Colour {
        let s = s.strip_prefix('#').unwrap_or(s);
        let v = u32::from_str_radix(s, 16).unwrap_or(0);
        if s.len() == 6 {
            Colour { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8, a: 255 }
        } else {
            Colour { r: (v >> 24) as u8, g: (v >> 16) as u8, b: (v >> 8) as u8, a: v as u8 }
        }
    }

    pub(crate) fn hex_string(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// `#AARRGGBB`.
    pub(crate) fn android(self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", self.a, self.r, self.g, self.b)
    }

    /// The colour at opacity `a` (0 to 1).
    pub(crate) fn with_alpha(self, a: f64) -> Colour {
        Colour { a: (f64::from(self.a) * a).round() as u8, ..self }
    }
}

/// `a + (b - a) * t`.
pub(crate) fn mix(a: Colour, b: Colour, t: f64) -> Colour {
    let f = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
    Colour { r: f(a.r, b.r), g: f(a.g, b.g), b: f(a.b, b.b), a: f(a.a, b.a) }
}

/// One colour of a gradient, at offset 0 to 1.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stop {
    pub at: f64,
    pub c: Colour,
}

/// Fills a shape: one colour, or a gradient (linear from `from` to `to`, or radial around `from` reaching `to`'s
/// distance).
#[derive(Clone, Debug, Default)]
pub(crate) struct Paint {
    pub solid: Colour,
    pub stops: Vec<Stop>,
    pub radial: bool,
    pub from: Pt,
    pub to: Pt,
}

/// A one-colour paint.
pub(crate) fn fill(c: Colour) -> Paint {
    Paint { solid: c, ..Paint::default() }
}

/// A two-colour gradient along `from` to `to`.
pub(crate) fn linear(from: Pt, to: Pt, a: Colour, b: Colour) -> Paint {
    Paint { stops: vec![Stop { at: 0.0, c: a }, Stop { at: 1.0, c: b }], from, to, ..Paint::default() }
}

/// A radial gradient from `c` at the centre to transparent at radius `r`.
pub(crate) fn glow(cx: f64, cy: f64, r: f64, c: Colour) -> Paint {
    Paint {
        radial: true,
        from: pt(cx, cy),
        to: pt(cx + r, cy),
        stops: vec![Stop { at: 0.0, c }, Stop { at: 1.0, c: c.with_alpha(0.0) }],
        ..Paint::default()
    }
}

impl Paint {
    fn at(&self, q: Pt) -> Colour {
        if self.stops.is_empty() {
            return self.solid;
        }
        let t = if self.radial {
            hypot(q.x - self.from.x, q.y - self.from.y) / hypot(self.to.x - self.from.x, self.to.y - self.from.y)
        } else {
            let d = self.to.sub(self.from);
            ((q.x - self.from.x) * d.x + (q.y - self.from.y) * d.y) / (d.x * d.x + d.y * d.y)
        };
        let t = t.clamp(0.0, 1.0);
        let s = &self.stops;
        if t <= s[0].at {
            return s[0].c;
        }
        for i in 1..s.len() {
            if t <= s[i].at {
                return mix(s[i - 1].c, s[i].c, (t - s[i - 1].at) / (s[i].at - s[i - 1].at));
            }
        }
        s[s.len() - 1].c
    }
}

/// One filled shape of a drawing.
#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub path: Path,
    pub paint: Paint,
}

/// A drawing: layers painted in order on a `w` by `h` page.
#[derive(Clone, Debug, Default)]
pub(crate) struct Art {
    pub w: f64,
    pub h: f64,
    pub layers: Vec<Layer>,
}

fn move_paint(p: &Paint, f: &dyn Fn(Pt) -> Pt) -> Paint {
    let mut p = p.clone();
    p.from = f(p.from);
    p.to = f(p.to);
    p
}

/// The layers with every shape and paint moved through `f`.
pub(crate) fn map_layers(layers: &[Layer], f: &dyn Fn(Pt) -> Pt) -> Vec<Layer> {
    layers.iter().map(|l| Layer { path: l.path.map(f), paint: move_paint(&l.paint, f) }).collect()
}

impl Art {
    /// The drawing with layers added on top.
    pub(crate) fn with(&self, layers: impl IntoIterator<Item = Layer>) -> Art {
        let mut out = self.clone();
        out.layers.extend(layers);
        out
    }

    /// `self` drawn on top of `b` (same page size).
    pub(crate) fn over(&self, b: &Art) -> Art {
        b.with(self.layers.iter().cloned())
    }

    /// Scaled by `k` about its centre and moved so its centre is at `c`, on a `w` by `h` page.
    pub(crate) fn placed(&self, w: f64, h: f64, c: Pt, k: f64) -> Art {
        let src = pt(self.w / 2.0, self.h / 2.0);
        let mut out = Art { w, h, layers: map_layers(&self.layers, &|q| c.add(q.sub(src).mul(k))) };
        out.w = w;
        out.h = h;
        out
    }

    /// Rasterises the drawing to `w` by `h` pixels.
    pub(crate) fn image(&self, w: usize, h: usize) -> Rgba {
        let mut img = Rgba::new(w, h);
        let (sx, sy) = (w as f64 / self.w, h as f64 / self.h);
        for l in &self.layers {
            let mut z = Rasterizer::new(w, h);
            let mut any = false;
            for s in &l.path.subs {
                any = true;
                z.move_to((s.start.x * sx) as f32, (s.start.y * sy) as f32);
                for e in &s.elems {
                    if e.curve {
                        z.cube_to(
                            (e.c1.x * sx) as f32,
                            (e.c1.y * sy) as f32,
                            (e.c2.x * sx) as f32,
                            (e.c2.y * sy) as f32,
                            (e.to.x * sx) as f32,
                            (e.to.y * sy) as f32,
                        );
                    } else {
                        z.line_to((e.to.x * sx) as f32, (e.to.y * sy) as f32);
                    }
                }
                z.close_path();
            }
            if !any {
                continue;
            }
            if l.paint.stops.is_empty() {
                let c = l.paint.solid;
                z.draw_uniform(&mut img.pix, [c.r, c.g, c.b, c.a]);
                continue;
            }
            // A gradient: the shape's coverage first, then the colour worked out only where it covers, blended
            // straight into the pixels.
            let mask = z.coverage8();
            for y in 0..h {
                for x in 0..w {
                    let cov = u32::from(mask[y * w + x]);
                    if cov == 0 {
                        continue;
                    }
                    let c = l.paint.at(pt((x as f64 + 0.5) / sx, (y as f64 + 0.5) / sy));
                    let a = u32::from(c.a) * cov / 255;
                    if a == 0 {
                        continue;
                    }
                    let i = (y * w + x) * 4;
                    let d = &mut img.pix[i..i + 4];
                    let inv = 255 - a;
                    d[0] = ((u32::from(c.r) * a + u32::from(d[0]) * inv + 127) / 255) as u8;
                    d[1] = ((u32::from(c.g) * a + u32::from(d[1]) * inv + 127) / 255) as u8;
                    d[2] = ((u32::from(c.b) * a + u32::from(d[2]) * inv + 127) / 255) as u8;
                    d[3] = ((255 * a + u32::from(d[3]) * inv + 127) / 255) as u8;
                }
            }
        }
        img
    }

    /// The drawing as a PNG of `w` by `h` pixels.
    pub(crate) fn png(&self, w: usize, h: usize) -> Vec<u8> {
        crate::image::encode_png(&self.image(w, h))
    }

    /// Every layer painted in one colour: the monochrome versions.
    pub(crate) fn recoloured(&self, c: Colour) -> Art {
        Art { w: self.w, h: self.h, layers: self.layers.iter().map(|l| Layer { path: l.path.clone(), paint: fill(c) }).collect() }
    }
}

// ---- Vector ----

/// A number written the short way: two decimals at most.
pub(crate) fn num(v: f64) -> String {
    let s = format!("{}", (v * 100.0).round() / 100.0);
    if s == "-0" { "0".to_string() } else { s }
}

impl Path {
    /// The SVG path data.
    pub(crate) fn d(&self) -> String {
        let mut b = String::new();
        for s in &self.subs {
            let _ = write!(b, "M{} {}", num(s.start.x), num(s.start.y));
            for e in &s.elems {
                if e.curve {
                    let _ = write!(
                        b,
                        "C{} {} {} {} {} {}",
                        num(e.c1.x),
                        num(e.c1.y),
                        num(e.c2.x),
                        num(e.c2.y),
                        num(e.to.x),
                        num(e.to.y)
                    );
                } else {
                    let _ = write!(b, "L{} {}", num(e.to.x), num(e.to.y));
                }
            }
            b.push('Z');
        }
        b
    }
}

impl Art {
    /// The drawing as a standalone SVG file.
    pub(crate) fn svg(&self) -> Vec<u8> {
        let mut defs = String::new();
        let mut body = String::new();
        for (i, l) in self.layers.iter().enumerate() {
            let mut fill = l.paint.solid.hex_string();
            let mut op = f64::from(l.paint.solid.a) / 255.0;
            if !l.paint.stops.is_empty() {
                let id = format!("g{i}");
                fill = format!("url(#{id})");
                op = 1.0;
                if l.paint.radial {
                    let r = hypot(l.paint.to.x - l.paint.from.x, l.paint.to.y - l.paint.from.y);
                    let _ = write!(
                        defs,
                        r#"<radialGradient id="{id}" gradientUnits="userSpaceOnUse" cx="{}" cy="{}" r="{}">"#,
                        num(l.paint.from.x),
                        num(l.paint.from.y),
                        num(r)
                    );
                } else {
                    let _ = write!(
                        defs,
                        r#"<linearGradient id="{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">"#,
                        num(l.paint.from.x),
                        num(l.paint.from.y),
                        num(l.paint.to.x),
                        num(l.paint.to.y)
                    );
                }
                for s in &l.paint.stops {
                    let _ = write!(defs, r#"<stop offset="{}" stop-color="{}""#, num(s.at), s.c.hex_string());
                    if s.c.a < 255 {
                        let _ = write!(defs, r#" stop-opacity="{}""#, num(f64::from(s.c.a) / 255.0));
                    }
                    defs.push_str("/>");
                }
                defs.push_str(if l.paint.radial { "</radialGradient>" } else { "</linearGradient>" });
            }
            let _ = write!(body, r#"<path fill="{fill}""#);
            if op < 1.0 {
                let _ = write!(body, r#" fill-opacity="{}""#, num(op));
            }
            let _ = write!(body, r#" d="{}"/>"#, l.path.d());
        }
        let mut out = String::new();
        let _ = write!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}" width="{}" height="{}">"#,
            num(self.w),
            num(self.h),
            num(self.w),
            num(self.h)
        );
        if !defs.is_empty() {
            out.push_str(&format!("<defs>{defs}</defs>"));
        }
        out.push_str(&body);
        out.push_str("</svg>\n");
        out.into_bytes()
    }

    /// The drawing as an Android vector drawable of `wdp` by `hdp`.
    pub(crate) fn vector_drawable(&self, wdp: f64, hdp: f64, comment: &str) -> Vec<u8> {
        let mut b = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
        if !comment.is_empty() {
            let _ = writeln!(b, "<!-- {comment} -->");
        }
        let _ = write!(
            b,
            "<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n    xmlns:aapt=\"http://schemas.android.com/aapt\"\n    android:width=\"{}dp\"\n    android:height=\"{}dp\"\n    android:viewportWidth=\"{}\"\n    android:viewportHeight=\"{}\">\n",
            num(wdp),
            num(hdp),
            num(self.w),
            num(self.h)
        );
        for l in &self.layers {
            if l.paint.stops.is_empty() {
                let _ = writeln!(b, "    <path android:fillColor=\"{}\" android:pathData=\"{}\" />", l.paint.solid.android(), l.path.d());
                continue;
            }
            let _ = write!(b, "    <path android:pathData=\"{}\">\n        <aapt:attr name=\"android:fillColor\">\n", l.path.d());
            if l.paint.radial {
                let r = hypot(l.paint.to.x - l.paint.from.x, l.paint.to.y - l.paint.from.y);
                let _ = writeln!(
                    b,
                    "            <gradient android:type=\"radial\" android:centerX=\"{}\" android:centerY=\"{}\" android:gradientRadius=\"{}\">",
                    num(l.paint.from.x),
                    num(l.paint.from.y),
                    num(r)
                );
            } else {
                let _ = writeln!(
                    b,
                    "            <gradient android:type=\"linear\" android:startX=\"{}\" android:startY=\"{}\" android:endX=\"{}\" android:endY=\"{}\">",
                    num(l.paint.from.x),
                    num(l.paint.from.y),
                    num(l.paint.to.x),
                    num(l.paint.to.y)
                );
            }
            for s in &l.paint.stops {
                let _ = writeln!(b, "                <item android:offset=\"{}\" android:color=\"{}\" />", num(s.at), s.c.android());
            }
            b.push_str("            </gradient>\n        </aapt:attr>\n    </path>\n");
        }
        b.push_str("</vector>\n");
        b.into_bytes()
    }
}
