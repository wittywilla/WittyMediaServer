// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The brand kit: every form of every logo, rendered, for anyone who needs one (a press page, a sticker, a slide, a
//! store listing, a partner's site). Written by `--target kit` into `docs/brand/<concept>/`, with a generated README
//! showing them all.

use crate::art::{Art, Colour, Layer, fill};
use crate::font::text_art;
use crate::geom::pt;
use crate::image::{Rgba, encode_jpeg, encode_png, opaque};
use crate::kit::{Kit, glyph_at};
use crate::marks::{PAGE, PRODUCTS, Product};
use crate::targets::{Files, Modules};
use std::fmt::Write as _;

/// The square sizes every mark and tile is rendered at.
const KIT_PNG_SIZES: [usize; 9] = [16, 24, 32, 48, 64, 128, 256, 512, 1024];

/// The heights the name-beside-mark lockups are rendered at.
const KIT_LOCKUP_HEIGHTS: [usize; 4] = [64, 128, 256, 512];

/// The kit's marks have no tile to sit in: the glyph fits 0.92 of its square.
const MARK_SCALE: f64 = 0.92 / 0.65;

/// The backgrounds a variant's JPEGs are made on.
type Backgrounds = Vec<(&'static str, Colour)>;

/// Draws a variant of a product at a size in pixels.
type Draw = Box<dyn Fn(&Kit, Product, usize) -> Art>;

struct Variant {
    name: &'static str,
    what: &'static str,
    /// A square mark (sizes from `KIT_PNG_SIZES`) or a lockup.
    square: bool,
    art: Draw,
    jpeg_on: fn(&Kit) -> Backgrounds,
}

impl Kit {
    fn lockup_art(&self, p: Product, h: usize, text: Colour, accent: Colour, mono: Option<Colour>) -> Art {
        let hh = h as f64;
        let m = self.mark(p, h);
        let (mut layers, mut text, mut accent) = (glyph_at(&m.glyph(), MARK_SCALE), text, accent);
        if let Some(c) = mono {
            layers = glyph_at(&[Layer { path: m.mono_path(), paint: fill(c) }], MARK_SCALE);
            text = c;
            accent = c;
        }
        let mark = Art { w: PAGE, h: PAGE, layers }.placed(0.0, 0.0, pt(hh / 2.0, hh / 2.0), hh / PAGE);
        let size = hh * 0.5;
        let (words, w) = text_art(&self.wordmark(p, text, accent), hh * 1.18, hh / 2.0 + size * 0.36, size, true);
        let mut layers = mark.layers;
        layers.extend(words);
        Art { w: hh * 1.18 + w + hh * 0.06, h: hh, layers }
    }
}

fn on_both(k: &Kit) -> Backgrounds {
    vec![("on-dark", k.pal.night), ("on-light", k.pal.paper)]
}

fn on_light(k: &Kit) -> Backgrounds {
    vec![("on-light", k.pal.paper), ("on-white", Colour::hex("#ffffff"))]
}

fn on_dark(k: &Kit) -> Backgrounds {
    vec![("on-dark", k.pal.night), ("on-black", Colour::hex("#000000"))]
}

fn variants() -> Vec<Variant> {
    let black = Colour::hex("#000000");
    let white = Colour::hex("#ffffff");
    vec![
        Variant {
            name: "icon",
            what: "The app icon: the mark on its dark tile. Use it wherever the app itself is meant (a download button, a list of apps).",
            square: true,
            art: Box::new(|k, p, px| k.tile(p, px)),
            jpeg_on: on_both,
        },
        Variant {
            name: "mark-colour",
            what: "The mark alone in its colours, on transparency. Reads on dark and light backgrounds.",
            square: true,
            art: Box::new(|k, p, px| k.glyph(p, px, MARK_SCALE)),
            jpeg_on: on_both,
        },
        Variant {
            name: "mark-black",
            what: "The mark in black on transparency (cuts are holes): for light backgrounds, print, engraving, one-colour use.",
            square: true,
            art: Box::new(move |k, p, px| k.mono(p, px, black, MARK_SCALE)),
            jpeg_on: on_light,
        },
        Variant {
            name: "mark-white",
            what: "The mark in white on transparency (cuts are holes): for dark backgrounds and photographs.",
            square: true,
            art: Box::new(move |k, p, px| k.mono(p, px, white, MARK_SCALE)),
            jpeg_on: on_dark,
        },
        Variant {
            name: "lockup-dark",
            what: "The mark and the name, for dark backgrounds: light text with \"Media\" (or \"Reader\") in the accent, as on the website.",
            square: false,
            art: Box::new(|k, p, px| k.lockup_art(p, px, k.pal.text, k.pal.accent_lite, None)),
            jpeg_on: on_dark,
        },
        Variant {
            name: "lockup-light",
            what: "The mark and the name, for light backgrounds: dark text with the accent part in violet.",
            square: false,
            art: Box::new(|k, p, px| k.lockup_art(p, px, k.pal.night, k.pal.accent, None)),
            jpeg_on: on_light,
        },
        Variant {
            name: "lockup-black",
            what: "The mark and the name in black on transparency.",
            square: false,
            art: Box::new(move |k, p, px| k.lockup_art(p, px, black, black, Some(black))),
            jpeg_on: on_light,
        },
        Variant {
            name: "lockup-white",
            what: "The mark and the name in white on transparency.",
            square: false,
            art: Box::new(move |k, p, px| k.lockup_art(p, px, white, white, Some(white))),
            jpeg_on: on_dark,
        },
    ]
}

fn sizes_text(s: &[usize]) -> String {
    let words: Vec<String> = s.iter().map(ToString::to_string).collect();
    format!("{} and {}", words[..words.len() - 1].join(", "), words[words.len() - 1])
}

impl Kit {
    /// Renders every variant of every product's logo in every format, the module icons, and the README that shows them.
    pub(crate) fn build_kit(&self, modules: &Modules) -> Files {
        let mut f = Files::new();
        let dir = format!("docs/brand/{}/", self.concept.id());
        let mut readme = format!("# The {} logos, every form\n\n", self.concept.id());
        readme.push_str("Generated by `cargo run -p witty-icons -- --target kit` (see [../../BRAND.md](../../BRAND.md)). Do not edit: change the drawings in `crates/witty-icons` and run it again.\n\n");
        let _ = write!(
            readme,
            "Every variant comes as **SVG** (vector, any size), **PNG** (transparent where it says so) and **JPEG** (no transparency, so on a stated background). Square marks are rendered at {} pixels; the 16 to 32 pixel ones are drawn with heavier lines and fewer details, not shrunk. Lockups are rendered {} pixels high.\n\n",
            sizes_text(&KIT_PNG_SIZES),
            sizes_text(&KIT_LOCKUP_HEIGHTS)
        );
        let variants = variants();
        for p in PRODUCTS {
            let _ = write!(readme, "## {}\n\n", p.name());
            for v in &variants {
                let base = format!("{dir}{}/{}/{}-{}", p.id(), v.name, p.id(), v.name);
                let rel = format!("{}/{}/{}-{}", p.id(), v.name, p.id(), v.name);
                let (preview, sizes): (usize, &[usize]) =
                    if v.square { (256, &KIT_PNG_SIZES) } else { (128, &KIT_LOCKUP_HEIGHTS) };
                let reference = if v.square { (v.art)(self, p, 0) } else { (v.art)(self, p, 256) };
                f.insert(format!("{base}.svg"), reference.svg());
                let mut pngs = Vec::new();
                for &s in sizes {
                    let a = (v.art)(self, p, s);
                    let w = if v.square { s } else { (s as f64 * a.w / a.h) as usize };
                    f.insert(format!("{base}-{s}.png"), a.png(w, s));
                    pngs.push(format!("[{s}]({rel}-{s}.png)"));
                }
                let mut jpegs = Vec::new();
                for (bg_name, bg) in (v.jpeg_on)(self) {
                    let s = if v.square { 1024 } else { 512 };
                    let a = (v.art)(self, p, s);
                    let w = if v.square { s } else { (s as f64 * a.w / a.h) as usize };
                    let pad = s / 8;
                    let mut img = Rgba::new(w + 2 * pad, s + 2 * pad);
                    img.draw_over(&a.image(w, s), pad as i64, pad as i64);
                    f.insert(format!("{base}-{bg_name}-{s}.jpg"), encode_jpeg(&opaque(&img, bg)));
                    jpegs.push(format!("[{bg_name}]({rel}-{bg_name}-{s}.jpg)"));
                }
                let _ = write!(readme, "**{}**: {}\n\n", v.name, v.what);
                let _ = write!(
                    readme,
                    "<img src=\"{rel}-{preview}.png\" height=\"{}\" alt=\"{} {}\">\n\n",
                    preview / 2,
                    p.name(),
                    v.name
                );
                let tail = rel.rsplit('/').next().unwrap_or(&rel);
                let _ = write!(
                    readme,
                    "SVG: [{tail}.svg]({rel}.svg) · PNG: {} · JPEG: {}\n\n",
                    pngs.join(" "),
                    jpegs.join(" ")
                );
            }
        }
        if !modules.is_empty() {
            readme.push_str("## Modules\n\nEach module's icon (the catalogue shows them at 128). PNG only: the marks are drawn as distance fields.\n\n| Module | 128 | 512 |\n|---|---|---|\n");
            for (id, cat) in modules {
                for s in [128, 512] {
                    if let Some(img) = self.module_icon(id, cat, s) {
                        f.insert(format!("{dir}modules/{id}-{s}.png"), encode_png(&img));
                    }
                }
                let _ = writeln!(
                    readme,
                    "| {id} | <img src=\"modules/{id}-128.png\" width=\"64\" alt=\"\"> | [512](modules/{id}-512.png) |"
                );
            }
            readme.push('\n');
        }
        f.insert(format!("{dir}README.md"), readme.into_bytes());
        f
    }
}
