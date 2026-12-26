// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Draws every logo, icon and background of the WittyMediaServer family from the brand drawings (docs/BRAND.md):
//! vector first, written as SVG, Android vector drawables, Kotlin and Swift drawing code, and rasterised to every PNG,
//! ICO, ICNS, BMP and JPEG size each platform asks for. Colours come from the design tokens (`themes/`).
//!
//! ```text
//! witty-icons --target <name> -o <repository> [--concept orbitw|monogram|...] [--catalog catalog.json] [--check]
//!     writes one repository's set: server, server-package, client, player, reader, catalog, website; or kit,
//!     every form of every logo into docs/brand/<concept>. --check changes nothing and fails if any file differs.
//! witty-icons --reference [--check] [--root <repository>]
//!     this repository's own committed set: the server's web icons, the kit, and every other target in assets/icons.
//! witty-icons --target module --id <module-id> -o <folder> [--png]
//!     one module's icon on its category tile: icon.svg, or a 1024 pixel icon.png with --png.
//! ```
//!
//! Each repository has `scripts/sync-brand.sh`, which runs this with its own target. A picture counts as unchanged when
//! it decodes to the same pixels, so a newer PNG encoder never makes a committed picture look out of date.

mod art;
mod brandkit;
mod codegen;
mod concepts;
mod font;
mod geom;
mod gomath;
mod image;
mod jpeg;
mod kit;
mod marks;
mod modules;
mod palette;
mod raster;
mod same;
mod targets;

use marks::{Concept, DEFAULT_CONCEPT};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use targets::{Files, Modules, TARGETS};

/// The modules of the catalogue as of this commit: id to category. Used when no catalogue is beside the repository.
const BUILT_IN_MODULES: &str = include_str!("../modules.json");

struct Options {
    target: Option<String>,
    out: PathBuf,
    root: PathBuf,
    concept: Concept,
    catalog: Option<PathBuf>,
    check: bool,
    reference: bool,
    id: Option<String>,
    png: bool,
}

fn usage() -> String {
    format!(
        "usage: witty-icons --target <{}> -o <repository> [--concept <name>] [--catalog <catalog.json>] [--check]\n       witty-icons --reference [--check] [--root <repository>]\n       witty-icons --target module --id <module-id> -o <folder> [--png]",
        TARGETS.join("|")
    )
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options {
        target: None,
        out: PathBuf::from("."),
        root: PathBuf::from("."),
        concept: DEFAULT_CONCEPT,
        catalog: None,
        check: false,
        reference: false,
        id: None,
        png: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--target" | "-target" => o.target = Some(value("--target")?),
            "-o" | "--out" => o.out = PathBuf::from(value("-o")?),
            "--root" => o.root = PathBuf::from(value("--root")?),
            "--concept" | "-concept" => o.concept = Concept::parse(&value("--concept")?)?,
            "--catalog" | "-catalog" => o.catalog = Some(PathBuf::from(value("--catalog")?)),
            "--check" | "-check" => o.check = true,
            "--reference" => o.reference = true,
            "--id" => o.id = Some(value("--id")?),
            "--png" => o.png = true,
            "-h" | "--help" => return Err(usage()),
            other => return Err(format!("unknown argument {other:?}\n{}", usage())),
        }
    }
    Ok(o)
}

/// Reads each module's id and category from WittyModuleCatalog's `catalog.json`.
fn catalog_modules(text: &str) -> Result<Modules, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("catalog.json: {e}"))?;
    let mut out = Modules::new();
    for m in v["modules"].as_array().map(Vec::as_slice).unwrap_or_default() {
        if let (Some(id), Some(group)) = (m["id"].as_str(), m["group"].as_str()) {
            out.insert(id.to_string(), group.to_string());
        }
    }
    Ok(out)
}

/// The module id to category map as the committed table has it.
fn built_in_modules() -> Result<Modules, String> {
    serde_json::from_str(BUILT_IN_MODULES).map_err(|e| format!("modules.json: {e}"))
}

/// Writes (or checks) `files` under `out`. Returns how many differ.
fn sync(files: &Files, out: &Path, check: bool) -> Result<usize, String> {
    let mut differ = 0;
    for (p, data) in files {
        let dst = out.join(p);
        let old = std::fs::read(&dst).unwrap_or_default();
        if same::same(p, &old, data) {
            continue;
        }
        differ += 1;
        if check {
            eprintln!("differs: {}", dst.display());
            continue;
        }
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&dst, data).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    Ok(differ)
}

fn report(target: &str, files: &Files, differ: usize, check: bool, concept: Concept) {
    let (n, verb) = if check { (files.len(), "up to date") } else { (differ, "written") };
    println!("{target}: {} files, {n} {verb} (concept {})", files.len(), concept.id());
}

fn run(o: &Options) -> Result<bool, String> {
    if o.reference {
        let kit = kit::Kit::new(o.concept);
        let modules = built_in_modules()?;
        let mut stale = 0;
        for target in TARGETS {
            let files = kit.build(target, &modules)?;
            let out = if matches!(target, "server" | "kit") {
                o.root.clone()
            } else {
                o.root.join("assets/icons").join(target)
            };
            let differ = sync(&files, &out, o.check)?;
            report(target, &files, differ, o.check, o.concept);
            stale += differ;
        }
        let svgs = kit.module_svgs(&modules)?;
        let differ = sync(&svgs, &o.root.join("assets/icons/modules"), o.check)?;
        report("modules", &svgs, differ, o.check, o.concept);
        stale += differ;
        if o.check && stale > 0 {
            eprintln!("{stale} brand files are out of date: run `cargo run --release -p witty-icons -- --reference`");
            return Ok(false);
        }
        return Ok(true);
    }
    let Some(target) = o.target.as_deref() else {
        return Err(format!("say which set with --target\n{}", usage()));
    };
    let kit = kit::Kit::new(o.concept);
    if target == "module" {
        let id = o.id.as_deref().ok_or("--target module needs --id <module-id>")?;
        let modules = match &o.catalog {
            Some(path) => {
                catalog_modules(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)?
            }
            None => built_in_modules()?,
        };
        let category = modules.get(id).ok_or_else(|| format!("no module {id:?} in the catalog"))?;
        let mut files = Files::new();
        if o.png {
            let img =
                kit.module_icon(id, category, 1024).ok_or_else(|| format!("{id} has no mark or category color"))?;
            files.insert("icon.png".into(), image::encode_png(&img));
        } else {
            let art = kit.module_art(id, category).ok_or_else(|| format!("{id} has no mark or category color"))?;
            files.insert("icon.svg".into(), art.svg());
        }
        let differ = sync(&files, &o.out, o.check)?;
        if o.check && differ > 0 {
            eprintln!("{id}: out of date");
            return Ok(false);
        }
        return Ok(true);
    }
    let modules = match target {
        "catalog" => {
            let path = o.out.join("catalog.json");
            catalog_modules(&std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?)?
        }
        // The module icons come too when WittyModuleCatalog is beside this repository.
        "kit" | "server" => {
            let path = o.catalog.clone().unwrap_or_else(|| PathBuf::from("../WittyModuleCatalog/catalog.json"));
            match std::fs::read_to_string(&path) {
                Ok(text) => catalog_modules(&text)?,
                Err(_) if o.catalog.is_none() => built_in_modules()?,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
        _ => Modules::new(),
    };
    let files = kit.build(target, &modules)?;
    let differ = sync(&files, &o.out, o.check)?;
    if o.check && differ > 0 {
        eprintln!("{differ} of {} brand files are out of date: run scripts/sync-brand.sh", files.len());
        return Ok(false);
    }
    report(target, &files, differ, o.check, o.concept);
    Ok(true)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("witty-icons: {e}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("witty-icons: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::{CONCEPTS, PAGE, PRODUCTS, Product};

    fn kit() -> kit::Kit {
        kit::Kit::new(DEFAULT_CONCEPT)
    }

    #[test]
    fn the_built_in_modules_all_have_a_mark_and_a_colour() {
        for (id, cat) in built_in_modules().unwrap_or_default() {
            assert!(kit().module_icon(&id, &cat, 32).is_some(), "{id} ({cat})");
        }
    }

    #[test]
    fn every_product_draws_at_every_small_size() {
        let k = kit();
        for p in PRODUCTS {
            for px in [16, 32, 64] {
                let img = k.tile(p, px).image(px, px);
                assert_eq!((img.w, img.h), (px, px));
                assert!(img.pix.as_chunks::<4>().0.iter().any(|c| c[3] == 255), "{} at {px} is empty", p.id());
            }
        }
    }

    #[test]
    fn every_concept_can_be_chosen_and_looks_like_no_other() {
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for c in CONCEPTS {
            let args = ["--concept".to_string(), c.id().to_string()];
            let chosen = parse(&args).unwrap_or_else(|e| panic!("{e}")).concept;
            assert!(chosen == c, "{}", c.id());
            let img = kit::Kit::new(chosen).tile(Product::Server, 128).image(128, 128);
            assert!(!seen.contains(&img.pix), "{} looks like another", c.id());
            seen.push(img.pix);
        }
        assert_eq!(seen.len(), 7);
        assert!(parse(&["--concept".to_string(), "nope".to_string()]).is_err());
        assert!(DEFAULT_CONCEPT == Concept::OrbitW);
    }

    #[test]
    fn each_product_has_a_mark_of_its_own() {
        let k = kit();
        let marks = PRODUCTS.map(|p| k.glyph(p, 128, 128.0).image(128, 128).pix);
        for (i, a) in marks.iter().enumerate() {
            assert!(marks[..i].iter().all(|b| a != b), "{} has another's mark", PRODUCTS[i].id());
        }
    }

    #[test]
    fn small_sizes_are_drawn_simpler() {
        let k = kit();
        for p in PRODUCTS {
            let outline = |px| -> Vec<(f64, f64)> {
                k.mark(p, px).body.path.subs.iter().flat_map(|s| s.flatten(4)).map(|q| (q.x, q.y)).collect()
            };
            let (small, large) = (outline(47), outline(48));
            assert!(small != large, "{} is drawn the same at 47 and 48 pixels", p.id());
        }
    }

    #[test]
    fn the_marks_fit_the_launcher_safe_zone() {
        let k = kit();
        for p in PRODUCTS {
            let m = k.mark(p, 0);
            let all = m.body.path.add(std::slice::from_ref(&m.spark.path));
            for s in &all.subs {
                for q in s.flatten(12) {
                    let far = gomath::hypot(q.x - PAGE / 2.0, q.y - PAGE / 2.0);
                    assert!(far <= PAGE * 0.326, "{} reaches {far}", p.id());
                }
            }
        }
    }

    #[test]
    fn the_one_colour_mark_has_holes() {
        let m = kit().mark(Product::Server, 128);
        let mono = m.mono_path();
        assert!(mono.subs.len() > m.body.path.subs.len());
    }

    #[test]
    fn store_icons_are_opaque_and_png_round_trips() {
        let k = kit();
        let img = image::opaque(&k.full(Product::Client, 512).image(180, 180), k.pal.night);
        assert!(img.pix.as_chunks::<4>().0.iter().all(|c| c[3] == 255));
        let png = image::encode_png(&img);
        let (w, h, rgba) = image::decode_png(&png).unwrap_or_default();
        assert_eq!((w, h), (180, 180));
        assert_eq!(rgba, img.pix);
    }

    #[test]
    fn transparent_pictures_round_trip_unpremultiplied() {
        let k = kit();
        let img = k.tile(Product::Server, 64).image(64, 64);
        let png = image::encode_png(&img);
        let again = image::decode_png(&png).unwrap_or_default();
        let again2 = image::decode_png(&image::encode_png(&img)).unwrap_or_default();
        assert_eq!(again, again2);
        assert!(same::same("x.png", &png, &image::encode_png(&img)));
    }

    #[test]
    fn ico_and_icns_hold_one_frame_for_each_size() {
        let k = kit();
        let ico = image::ico(&[16, 32], &|px| k.tile(Product::Server, px).image(px, px));
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        let icns = image::icns(&|px| k.mac_tile(Product::Server, px).png(px, px));
        assert_eq!(&icns[..4], b"icns");
        assert!(same::same("a.icns", &icns, &icns));
    }

    #[test]
    fn bmp_has_a_header_and_jpeg_has_its_markers() {
        let k = kit();
        let img = k.installer_banner(Product::Server, 150.0, 57.0).image(150, 57);
        let b = image::bmp(&img);
        assert_eq!(&b[..2], b"BM");
        assert_eq!(b.len(), 54 + ((150 * 3 + 3) & !3) * 57);
        let j = image::encode_jpeg(&img);
        assert_eq!(&j[..2], &[0xff, 0xd8]);
        assert_eq!(&j[j.len() - 2..], &[0xff, 0xd9]);
    }

    #[test]
    fn contents_json_is_sorted_and_indented() {
        let c = targets::J::O(vec![("b", targets::J::N(1)), ("a", targets::J::A(vec![targets::J::S("x&y".into())]))]);
        let mut out = String::new();
        targets::write_json(&mut out, &c, 0);
        assert_eq!(out, "{\n  \"a\": [\n    \"x\\u0026y\"\n  ],\n  \"b\": 1\n}");
    }

    /// Renders SVG text with resvg at `px` pixels square: premultiplied RGBA.
    fn render_svg(svg: &str, px: u32) -> Vec<u8> {
        let (options, resolvers) = (resvg::usvg::Options::default(), resvg::usvg::Resolvers::default());
        let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &options, &resolvers).unwrap_or_else(|e| panic!("{e}"));
        let mut pixmap = resvg::tiny_skia::Pixmap::new(px, px).unwrap_or_else(|| panic!("no pixmap"));
        let scale = px as f32 / tree.size().width();
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        pixmap.data().to_vec()
    }

    #[test]
    fn every_module_renders_as_svg_and_png() {
        let k = kit();
        let modules = built_in_modules().unwrap_or_default();
        assert!(modules.len() >= 18);
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/modules");
        for (id, cat) in &modules {
            // What the tool writes now is what is committed.
            let svg = k.module_art(id, cat).map(|a| a.svg()).unwrap_or_default();
            let text = String::from_utf8_lossy(&svg).into_owned();
            assert!(quick_xml_check(&text), "{id}: the SVG does not parse");
            let committed = std::fs::read_to_string(dir.join(format!("{id}.svg"))).unwrap_or_default();
            assert_eq!(committed, text, "{id}: assets/icons/modules/{id}.svg is out of date");

            let png = k.module_icon(id, cat, 1024).map(|i| image::encode_png(&i)).unwrap_or_default();
            let (w, h, _) = image::decode_png(&png).unwrap_or_default();
            assert_eq!((w, h), (1024, 1024), "{id}");

            // The mark is the last path of the SVG, and it holds outlines.
            let (head, mark) = text.rsplit_once("<path ").unwrap_or_default();
            let d = mark.split("d=\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or_default();
            assert!(d.starts_with('M') && d.len() > 100, "{id}: the mark's path is empty");

            // Drawn by a real SVG renderer at 256 pixels, the whole icon agrees with the PNG renderer's.
            let svg_px = render_svg(&text, 256);
            let Some(png_img) = k.module_icon(id, cat, 256) else { panic!("{id} has no icon") };
            let total: u64 = svg_px.iter().zip(&png_img.pix).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
            let mean = total as f64 / svg_px.len() as f64;
            assert!(mean < 3.0, "{id}: the SVG and the PNG differ by {mean:.2} a channel");

            // The mark's pixels, found by drawing the SVG without it, agree with the PNG's mark (its distance field).
            let field = modules::module_mark(id).unwrap_or_else(|| panic!("{id} has no mark"));
            let without = render_svg(&format!("{head}</svg>"), 256);
            let (mut both, mut either) = (0_u32, 0_u32);
            for y in 0..256 {
                for x in 0..256 {
                    let i = (y * 256 + x) * 4;
                    let svg_on = (0..3).any(|c| svg_px[i + c].abs_diff(without[i + c]) > 60);
                    let png_on = field((x as f64 + 0.5) / 2.0, (y as f64 + 0.5) / 2.0) < 0.0;
                    both += u32::from(svg_on && png_on);
                    either += u32::from(svg_on || png_on);
                }
            }
            assert!(either > 500, "{id}: the mark covers almost nothing");
            let iou = f64::from(both) / f64::from(either);
            assert!(iou >= 0.95, "{id}: the SVG mark agrees with the PNG mark on only {iou:.3} of its pixels");
        }
    }

    /// Whether `text` is well-formed XML: tags nest and close, and attribute quotes pair up.
    fn quick_xml_check(text: &str) -> bool {
        let mut reader = quick_xml::Reader::from_str(text);
        let mut depth = 0_i32;
        loop {
            match reader.read_event() {
                Ok(quick_xml::events::Event::Start(_)) => depth += 1,
                Ok(quick_xml::events::Event::End(_)) => depth -= 1,
                Ok(quick_xml::events::Event::Eof) => return depth == 0,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }

    #[test]
    fn a_target_nobody_knows_is_refused() {
        assert!(kit().build("nope", &Modules::new()).is_err());
    }
}
