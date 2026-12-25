// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A slate: the still a channel shows between two programmes, a picture with a few words on it. Drawn here, with the
//! server's own font, so it looks the same whatever fonts the computer has.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{DynamicImage, ImageEncoder, Rgb, RgbImage, imageops};

use crate::PictureError;
use crate::titleposter::{FONT, say, width_of, wrap};

/// The size a slate is drawn at.
pub const SLATE_SIZE: (u32, u32) = (1280, 720);
const W: u32 = SLATE_SIZE.0;
const H: u32 = SLATE_SIZE.1;
/// The colour behind the words when there is no picture.
const DARK: Rgb<u8> = Rgb([16, 16, 18]);
const MARGIN: f32 = 110.0;
const BIG: f32 = 68.0;
const LEAST: f32 = 34.0;
const SMALL: f32 = 32.0;
const MOST_LINES: usize = 3;

/// What a slate says. Everything may be empty: then it is the picture alone, or a dark frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Slate {
    /// A small line over the title, such as "Next at 20:30".
    pub over: String,
    /// The big words.
    pub title: String,
    /// A small line under them, such as "Then 21:00 · The Long Way". Empty for none.
    pub then: String,
}

/// Draws a slate as a JPEG of [`SLATE_SIZE`]. `under` fills the frame, darkened when there are words to read over it.
pub fn render_slate(s: &Slate, under: Option<&DynamicImage>) -> Result<Vec<u8>, PictureError> {
    let clean = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>();
    let (over, title, then) = (clean(&s.over), clean(&s.title), clean(&s.then));
    let words = !over.is_empty() || !title.is_empty() || !then.is_empty();
    let mut img = match under {
        None => RgbImage::from_pixel(W, H, DARK),
        Some(p) => {
            let (pw, ph) = (p.width().max(1) as f32, p.height().max(1) as f32);
            let scale = (W as f32 / pw).max(H as f32 / ph);
            let (nw, nh) = (((pw * scale).ceil() as u32).max(W), ((ph * scale).ceil() as u32).max(H));
            let big = imageops::resize(&p.to_rgb8(), nw, nh, imageops::FilterType::Triangle);
            let mut img = imageops::crop_imm(&big, (nw - W) / 2, (nh - H) / 2, W, H).to_image();
            if words {
                for px in img.pixels_mut() {
                    px.0 = px.0.map(|c| (u16::from(c) * 2 / 5) as u8);
                }
            }
            img
        }
    };
    if words {
        let font = FontRef::try_from_slice(FONT).map_err(|e| PictureError::Encode(e.to_string()))?;
        let room = W as f32 - 2.0 * MARGIN;
        let mut size = BIG;
        let (big, mut lines) = loop {
            let f = font.as_scaled(PxScale::from(size));
            let lines = wrap(&f, &title, room);
            let fits = lines.len() <= MOST_LINES && lines.iter().all(|l| width_of(&f, l) <= room);
            if fits || size <= LEAST {
                break (f, lines);
            }
            size -= 6.0;
        };
        lines.truncate(MOST_LINES);
        let small = font.as_scaled(PxScale::from(SMALL));
        let over_h = if over.is_empty() { 0.0 } else { SMALL * 1.9 };
        let line_h = size * 1.15;
        let then_h = if then.is_empty() { 0.0 } else { SMALL * 1.9 };
        let mut y = (H as f32 - over_h - then_h - line_h * lines.len() as f32) / 2.0;
        if !over.is_empty() {
            say(&mut img, &small, &over, y + small.ascent(), 0.8);
            y += over_h;
        }
        for l in &lines {
            say(&mut img, &big, l, y + big.ascent(), 1.0);
            y += line_h;
        }
        if !then.is_empty() {
            let line = wrap(&small, &then, room).into_iter().next().unwrap_or_default();
            say(&mut img, &small, &line, y + SMALL * 0.9 + small.ascent(), 0.8);
        }
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .write_image(img.as_raw(), W, H, image::ExtendedColorType::Rgb8)
        .map_err(|e| PictureError::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn drawn(s: &Slate, under: Option<&DynamicImage>) -> RgbImage {
        image::load_from_memory(&render_slate(s, under).unwrap()).unwrap().to_rgb8()
    }

    fn bright(i: &RgbImage) -> usize {
        i.pixels().filter(|p| p.0[0] > 200).count()
    }

    #[test]
    fn a_slate_says_what_comes_next_on_its_picture() {
        let empty = drawn(&Slate::default(), None);
        assert_eq!((empty.dimensions(), bright(&empty)), (SLATE_SIZE, 0), "a dark frame");
        let said = Slate {
            over: "Next at 20:30".into(),
            title: "The Paper Lantern".into(),
            then: "Then 21:00 · After".into(),
        };
        assert!(bright(&drawn(&said, None)) > 1000, "the words are there");
        let white = DynamicImage::ImageRgb8(RgbImage::from_pixel(300, 400, Rgb([250, 250, 250])));
        assert!(drawn(&said, Some(&white)).get_pixel(5, 5).0[0] < 120, "darkened behind the words");
        assert!(drawn(&Slate::default(), Some(&white)).get_pixel(5, 5).0[0] > 230, "and as it is without any");
    }

    #[test]
    fn long_words_are_kept_inside() {
        let s = Slate { over: String::new(), title: "Extraordinarily ".repeat(40), then: String::new() };
        assert!(bright(&drawn(&s, None)) > 1000);
    }
}
