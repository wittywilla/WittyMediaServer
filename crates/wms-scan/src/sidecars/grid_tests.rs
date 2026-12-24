// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every picture here is drawn by the test: no artwork is kept with the code.

use image::{GrayImage, Luma};

use super::{is_scene_grid, looks_like_grid};

/// Numbers that look random and are the same every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: u32) -> u32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as u32) % below.max(1)
    }
}

fn block(img: &mut GrayImage, x: u32, y: u32, w: u32, h: u32, v: u8) {
    for yy in y..(y + h).min(img.height()) {
        for xx in x..(x + w).min(img.width()) {
            img.put_pixel(xx, yy, Luma([v]));
        }
    }
}

/// Something like a frame of a film: a sloped ground with shapes on it and a little grain.
fn scene(img: &mut GrayImage, x: u32, y: u32, w: u32, h: u32, seed: u64) {
    let mut d = Dice(seed * 977 + 13);
    // Scenes beside and under one another are of different brightness, as frames far apart in a film mostly are.
    let base = 30 + (seed * 67 % 150) as u32;
    for yy in 0..h {
        for xx in 0..w {
            let v = base + xx * 40 / w.max(1) + yy * 30 / h.max(1) + d.next(8);
            img.put_pixel(x + xx, y + yy, Luma([v.min(255) as u8]));
        }
    }
    for _ in 0..7 {
        let (bw, bh) = (w / 8 + d.next(w / 3), h / 8 + d.next(h / 3));
        let v = d.next(256) as u8;
        block(img, x + d.next(w - bw), y + d.next(h - bh), bw, bh, v);
    }
}

/// Columns by rows of scenes. `gutter` wide lines of `colour` part them and frame them, under a heading `head` tall.
struct Sheet {
    across: u32,
    down: u32,
    cell: (u32, u32),
    gutter: u32,
    colour: u8,
    head: u32,
}

impl Sheet {
    fn draw(&self) -> GrayImage {
        let (cw, ch) = self.cell;
        let width = self.across * cw + (self.across + 1) * self.gutter;
        let height = self.head + self.down * ch + (self.down + 1) * self.gutter;
        let mut img = GrayImage::from_pixel(width, height, Luma([self.colour]));
        if self.head > 0 {
            // Lines of lettering of different lengths.
            for (i, len) in [2, 3, 1].into_iter().enumerate() {
                let y = self.head / 6 + i as u32 * self.head / 4;
                for letter in 0..len * 9 {
                    let ink = if self.colour > 128 { 20 } else { 230 };
                    block(&mut img, 8 + letter * width / 40, y, width / 60, self.head / 9, ink);
                }
            }
        }
        for row in 0..self.down {
            for col in 0..self.across {
                let x = self.gutter + col * (cw + self.gutter);
                let y = self.head + self.gutter + row * (ch + self.gutter);
                scene(&mut img, x, y, cw, ch, u64::from(row * self.across + col + 1));
                // The time printed on a frame.
                block(&mut img, x + cw - cw / 4, y + ch - ch / 8, cw / 5, ch / 16 + 1, 255);
            }
        }
        img
    }
}

fn sheet(across: u32, down: u32, cell: (u32, u32), gutter: u32, colour: u8, head: u32) -> GrayImage {
    Sheet { across, down, cell, gutter, colour, head }.draw()
}

#[test]
fn grids_with_gutters_are_found() {
    for (name, img) in [
        ("2x3 white", sheet(2, 3, (290, 290), 6, 255, 0)),
        ("3x2 black", sheet(3, 2, (320, 180), 8, 0, 0)),
        ("3x3", sheet(3, 3, (196, 290), 4, 255, 0)),
        ("3x8 upright", sheet(3, 8, (200, 112), 5, 0, 0)),
        ("4x6", sheet(4, 6, (240, 135), 6, 255, 0)),
        ("thin lines on a big sheet", sheet(4, 9, (480, 270), 3, 255, 0)),
        ("heading, white", sheet(3, 6, (260, 146), 6, 255, 180)),
        ("heading, black", sheet(4, 8, (200, 112), 4, 0, 220)),
    ] {
        assert!(looks_like_grid(&img), "{name}");
    }
}

#[test]
fn grids_without_gutters_are_found() {
    for (name, img) in [
        ("3x3", sheet(3, 3, (200, 280), 0, 0, 0)),
        ("3x8", sheet(3, 8, (240, 135), 0, 0, 0)),
        ("4x6", sheet(4, 6, (192, 108), 0, 0, 0)),
        ("under a heading", sheet(3, 7, (240, 135), 0, 250, 170)),
    ] {
        assert!(looks_like_grid(&img), "{name}");
    }
}

fn poster() -> GrayImage {
    let mut img = GrayImage::new(600, 900);
    scene(&mut img, 0, 0, 600, 900, 5);
    img
}

/// Lines of lettering, as wide as `widths` of the picture.
fn lettering(img: &mut GrayImage, top: u32, widths: &[u32], ink: u8) {
    for (i, letters) in widths.iter().enumerate() {
        let y = top + i as u32 * 60;
        for letter in 0..*letters {
            let x = 300 - letters * 14 + letter * 28;
            block(img, x, y, 20, 34, ink);
            block(img, x + 6, y + 8, 8, 10, 128);
        }
    }
}

#[test]
fn posters_are_kept() {
    let mut titled = poster();
    block(&mut titled, 0, 640, 600, 260, 12);
    lettering(&mut titled, 660, &[14, 9, 17, 6], 240);

    let mut bordered = GrayImage::from_pixel(600, 900, Luma([245]));
    scene(&mut bordered, 30, 30, 540, 840, 8);

    let mut boxed = GrayImage::new(600, 900);
    scene(&mut boxed, 0, 150, 600, 600, 9);

    let mut two = GrayImage::new(600, 900);
    scene(&mut two, 0, 0, 600, 450, 1);
    scene(&mut two, 0, 450, 600, 450, 2);

    let mut three = GrayImage::from_pixel(600, 900, Luma([255]));
    for i in 0..3 {
        scene(&mut three, 0, i * 303, 600, 294, u64::from(i) + 3);
    }

    let mut upright_three = GrayImage::new(600, 900);
    for i in 0..3 {
        scene(&mut upright_three, i * 200, 0, 200, 900, u64::from(i) + 20);
    }

    let mut lettered = GrayImage::from_pixel(600, 900, Luma([15]));
    lettering(&mut lettered, 80, &[12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12], 235);

    let mut bars = GrayImage::from_pixel(600, 900, Luma([230]));
    for i in 0..9 {
        block(&mut bars, 40, 40 + i * 95, 520, 55, 40);
    }

    let mut squares = GrayImage::from_pixel(600, 900, Luma([255]));
    for row in 0..6 {
        for col in 0..4 {
            block(&mut squares, col * 150, row * 150, 150, 150, if (row + col) % 2 == 0 { 40 } else { 200 });
        }
    }

    let mut grain = GrayImage::new(600, 900);
    let mut d = Dice(4);
    for p in grain.pixels_mut() {
        *p = Luma([d.next(256) as u8]);
    }

    let collage = sheet(2, 2, (300, 440), 6, 255, 0);
    let flat = GrayImage::from_pixel(600, 900, Luma([60]));
    for (name, img) in [
        ("one picture", poster()),
        ("title block", titled),
        ("border", bordered),
        ("letterbox", boxed),
        ("split in two", two),
        ("three across", three),
        ("three down", upright_three),
        ("rows of text", lettered),
        ("bars", bars),
        ("checkered design", squares),
        ("grain", grain),
        ("four panels", collage),
        ("one colour", flat),
    ] {
        assert!(!looks_like_grid(&img), "{name}");
    }
}

#[test]
fn the_verdict_is_of_the_file_as_it_is_now() {
    let d = tempfile::tempdir().unwrap();
    let at = d.path().join("poster.jpg");
    sheet(3, 8, (200, 112), 5, 0, 0).save_with_format(&at, image::ImageFormat::Png).unwrap();
    assert!(is_scene_grid(&at));
    assert!(is_scene_grid(&at), "remembered");
    poster().save_with_format(&at, image::ImageFormat::Jpeg).unwrap();
    assert!(!is_scene_grid(&at));
    // One that can't be decoded is taken as before.
    std::fs::write(&at, b"\x89PNG\r\n\x1a\nrest").unwrap();
    assert!(!is_scene_grid(&at));
}

#[test]
fn a_sheet_saved_as_a_jpeg_is_found_and_a_poster_is_not() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a.jpg"), d.path().join("b.jpg"));
    sheet(4, 10, (320, 180), 4, 0, 160).save_with_format(&a, image::ImageFormat::Jpeg).unwrap();
    poster().save_with_format(&b, image::ImageFormat::Jpeg).unwrap();
    assert!(is_scene_grid(&a));
    assert!(!is_scene_grid(&b));
}

#[test]
#[ignore = "prints how long one look takes"]
fn time_of_one_look() {
    let d = tempfile::tempdir().unwrap();
    for (name, img) in [
        ("sheet", sheet(4, 8, (480, 270), 6, 0, 200)),
        ("poster", {
            let mut big = GrayImage::new(2000, 3000);
            scene(&mut big, 0, 0, 2000, 3000, 7);
            big
        }),
    ] {
        let at = d.path().join(format!("{name}.jpg"));
        img.save_with_format(&at, image::ImageFormat::Jpeg).unwrap();
        let started = std::time::Instant::now();
        let verdict = is_scene_grid(&at);
        eprintln!("{name} {}x{} {verdict} {:?}", img.width(), img.height(), started.elapsed());
    }
}
