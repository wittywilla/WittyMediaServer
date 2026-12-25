// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title poster: a title's own words on a colour of its own, or over a frame from its video. Made here as a
//! picture, so every app and device shows the same thing.

use ab_glyph::{Font, FontRef, PxScale, PxScaleFont, ScaleFont, point};
use image::{DynamicImage, ImageEncoder, Rgb, RgbImage, imageops};
use sha2::{Digest, Sha256};

use crate::PictureError;

/// The font the words are drawn in: Inter Bold, under the SIL Open Font License (`assets/Inter-OFL.txt`).
/// Cut down to Latin, Greek and Cyrillic (the letters Go's own fonts had) to keep the program small: 131 KB, not 420.
pub(crate) static FONT: &[u8] = include_bytes!("../assets/Inter-Bold.ttf");

const W: u32 = 1000;
const H: u32 = 1500;
const MAX_TITLE: usize = 120;
const MAX_LINE: usize = 60;
/// Part of the file name: a change to the drawing makes new files.
const VERSION: &str = "3";
const TITLE_SIZE: f32 = 132.0;
const MIN_SIZE: f32 = 56.0;
const MAX_LINES: usize = 6;
const MARGIN_X: f32 = 90.0;
const LINE_FACTOR: f32 = 1.12;
const SMALL_SIZE: f32 = 52.0;

/// What a film or video with no poster of its own gets: the "noPoster" setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoPoster {
    /// A frame from the video (the default).
    #[default]
    Frame,
    /// Its title, made into a poster.
    Title,
    /// Nothing: apps draw their own placeholder.
    None,
}

impl NoPoster {
    /// Reads the setting's text; anything unknown is the default.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "title" => Self::Title,
            "none" => Self::None,
            _ => Self::Frame,
        }
    }
}

/// What to do for a title with no poster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PosterFallback {
    /// Take a frame from the video (see [`crate::grab_frame`]).
    Frame,
    /// Draw this title poster.
    Title(TitlePoster),
    /// Leave it without.
    Nothing,
}

impl NoPoster {
    /// Decides what a title with no poster gets. A disc whose picture is scrambled has no frame to take, so it
    /// gets nothing (not a title poster: that is a choice the setting did not make).
    pub fn fallback(self, title: &str, year: Option<i32>, scrambled_disc: bool) -> PosterFallback {
        match self {
            Self::Title => PosterFallback::Title(TitlePoster {
                title: title.to_string(),
                line: year.filter(|y| *y > 0).map(|y| y.to_string()).unwrap_or_default(),
                hue: None,
                frame: false,
            }),
            Self::Frame if !scrambled_disc => PosterFallback::Frame,
            _ => PosterFallback::Nothing,
        }
    }
}

/// What a made poster says and how it looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitlePoster {
    /// The title, up to 120 letters.
    pub title: String,
    /// A second, smaller line such as the year, up to 60 letters.
    pub line: String,
    /// 0 to 359; [`None`] is the title's own colour ([`hue_of`]).
    pub hue: Option<u16>,
    /// Set over a frame from the video, which is passed to [`render_title_poster`]. Part of the file's name.
    pub frame: bool,
}

/// A title's own colour, worked out from its words as the web app's card does (a letter at a time, by its first
/// UTF-16 unit), so a made poster and a card agree.
pub fn hue_of(title: &str) -> u16 {
    let mut h: u32 = 0;
    for c in title.chars() {
        let mut units = [0u16; 2];
        let first = c.encode_utf16(&mut units)[0];
        h = (h * 31 + u32::from(first)) % 360;
    }
    h as u16
}

/// A poster this server made by itself because there was none (a frame, or an automatic title poster), which a
/// picture from a source or beside the file may replace. One a person made and chose is theirs, like any other
/// choice.
pub fn is_made_poster(reference: &str) -> bool {
    reference.starts_with("cache:thumb-") || reference.starts_with("cache:auto-")
}

/// Whether a poster has its title painted into it by this server, whoever asked for it, so that a page doesn't write
/// the name again beside it.
pub fn has_painted_title(reference: &str) -> bool {
    reference.starts_with("cache:auto-") || reference.starts_with("cache:made-")
}

fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of a made poster in the image cache. The same words and look always give the same name. `auto` is a
/// poster the scan made, not chosen by anyone: named apart, so a real poster replaces it.
pub fn made_poster_name(p: &TitlePoster, auto: bool) -> String {
    let title = words(&p.title);
    let hue = p.hue.filter(|h| *h < 360).unwrap_or_else(|| hue_of(&title));
    let key = [VERSION, &title, &words(&p.line), &hue.to_string(), if p.frame { "frame" } else { "" }].join("\0");
    let h = Sha256::digest(key);
    let hex = data_encoding::HEXLOWER.encode(&h[..10]);
    format!("{}-{hex}.jpg", if auto { "auto" } else { "made" })
}

fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [(r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0]
}

pub(crate) fn width_of(font: &PxScaleFont<&FontRef<'_>>, s: &str) -> f32 {
    let mut w = 0.0;
    let mut prev = None;
    for c in s.chars() {
        let id = font.glyph_id(c);
        if let Some(p) = prev {
            w += font.kern(p, id);
        }
        w += font.h_advance(id);
        prev = Some(id);
    }
    w
}

/// Breaks words into lines no wider than `max`. A word longer than a line is left whole, for the caller to try a
/// smaller size.
pub(crate) fn wrap(font: &PxScaleFont<&FontRef<'_>>, text: &str, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for w in text.split_whitespace() {
        let next = if cur.is_empty() { w.to_string() } else { format!("{cur} {w}") };
        if !cur.is_empty() && width_of(font, &next) > max {
            lines.push(std::mem::take(&mut cur));
            cur = w.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Draws a line centred, with a soft shadow so it reads over any picture. `alpha` is how solid the white is.
pub(crate) fn say(img: &mut RgbImage, font: &PxScaleFont<&FontRef<'_>>, s: &str, baseline: f32, alpha: f32) {
    let (w, h) = img.dimensions();
    let x0 = (w as f32 - width_of(font, s)) / 2.0;
    for (dy, a, shade) in [(4.0, 0.35, 0.0), (0.0, alpha, 255.0)] {
        let mut x = x0;
        let mut prev = None;
        for c in s.chars() {
            let id = font.glyph_id(c);
            if let Some(p) = prev {
                x += font.kern(p, id);
            }
            let glyph = id.with_scale_and_position(font.scale(), point(x, baseline + dy));
            if let Some(o) = font.outline_glyph(glyph) {
                let b = o.px_bounds();
                o.draw(|gx, gy, cov| {
                    let (px, py) = (b.min.x as i64 + i64::from(gx), b.min.y as i64 + i64::from(gy));
                    if px >= 0 && py >= 0 && px < i64::from(w) && py < i64::from(h) {
                        let p = img.get_pixel_mut(px as u32, py as u32);
                        let k = (cov * a).clamp(0.0, 1.0);
                        for ch in &mut p.0 {
                            *ch = (f32::from(*ch) * (1.0 - k) + shade * k) as u8;
                        }
                    }
                });
            }
            x += font.h_advance(id);
            prev = Some(id);
        }
    }
}

/// Draws a title poster, 1000 by 1500, as a JPEG. `under` is the frame of the video to set the words over (cover
/// fitted, darkened towards the bottom); without it the words sit in the middle of a colour of their own, lighter
/// at the top left and darker below, the same as a card without a poster.
pub fn render_title_poster(p: &TitlePoster, under: Option<&DynamicImage>) -> Result<Vec<u8>, PictureError> {
    let title = words(&p.title);
    let line = words(&p.line);
    if title.is_empty() {
        return Err(PictureError::BadPoster("a title poster needs some words".into()));
    }
    if title.chars().count() > MAX_TITLE || line.chars().count() > MAX_LINE {
        return Err(PictureError::BadPoster(format!(
            "a title poster holds up to {MAX_TITLE} letters, and {MAX_LINE} on its second line"
        )));
    }
    let hue = f32::from(p.hue.filter(|h| *h < 360).unwrap_or_else(|| hue_of(&title)));
    let font = FontRef::try_from_slice(FONT).map_err(|e| PictureError::Encode(e.to_string()))?;

    let mut img = RgbImage::new(W, H);
    let mut text_top = 0.0f32; // where the words sit: the middle, or low over a picture
    match under {
        None => {
            let top = hsl(hue, 0.32, 0.32);
            let bottom = hsl((hue + 40.0) % 360.0, 0.38, 0.15);
            for (x, y, px) in img.enumerate_pixels_mut() {
                let t = (y as f32 * 0.94 + x as f32 * 0.34) / (H as f32 * 0.94 + W as f32 * 0.34);
                *px = Rgb([0, 1, 2].map(|i| (top[i] + (bottom[i] - top[i]) * t) as u8));
            }
        }
        Some(frame) => {
            // Cover the poster with the frame, then darken it towards the bottom for the words.
            let (fw, fh) = (frame.width().max(1) as f32, frame.height().max(1) as f32);
            let scale = (W as f32 / fw).max(H as f32 / fh);
            let (nw, nh) = (((fw * scale).ceil() as u32).max(W), ((fh * scale).ceil() as u32).max(H));
            let big = imageops::resize(&frame.to_rgb8(), nw, nh, imageops::FilterType::Triangle);
            img = imageops::crop_imm(&big, (nw - W) / 2, (nh - H) / 2, W, H).to_image();
            for (_, y, px) in img.enumerate_pixels_mut() {
                let a = (70.0 + 150.0 * (y as f32 / H as f32).powf(1.6)) / 255.0;
                for ch in &mut px.0 {
                    *ch = (f32::from(*ch) * (1.0 - a)) as u8;
                }
            }
            text_top = 0.58;
        }
    }

    // The biggest size that fits in a few lines.
    let avail = W as f32 - 2.0 * MARGIN_X;
    let mut size = TITLE_SIZE;
    let (scaled, lines) = loop {
        let scaled = font.as_scaled(PxScale::from(size));
        let lines = wrap(&scaled, &title, avail);
        let widest = lines.iter().map(|l| width_of(&scaled, l)).fold(0.0, f32::max);
        if (lines.len() <= MAX_LINES && widest <= avail) || size <= MIN_SIZE {
            break (scaled, lines);
        }
        size -= 8.0;
    };
    let line_h = size * LINE_FACTOR;
    let small = font.as_scaled(PxScale::from(SMALL_SIZE));
    let small_h = if line.is_empty() { 0.0 } else { SMALL_SIZE * 2.1 };
    let block = line_h * lines.len() as f32 + small_h;
    let mut y = (H as f32 - block) / 2.0;
    if text_top > 0.0 {
        y = (H as f32 * text_top).min(H as f32 - block - 110.0);
    }
    for l in &lines {
        say(&mut img, &scaled, l, y + scaled.ascent(), 1.0);
        y += line_h;
    }
    if !line.is_empty() {
        say(&mut img, &small, &line, y + SMALL_SIZE * 1.6, 0.85);
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88)
        .write_image(img.as_raw(), W, H, image::ExtendedColorType::Rgb8)
        .map_err(|e| PictureError::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PictureKind, read_header};
    use std::io::Cursor;

    fn poster(title: &str) -> TitlePoster {
        TitlePoster { title: title.into(), line: "2011".into(), hue: None, frame: false }
    }

    #[test]
    fn the_hue_is_the_web_cards() {
        assert_eq!(hue_of(""), 0);
        assert_eq!(hue_of("A"), 65);
        assert_eq!(hue_of("AB"), (65 * 31 + 66) % 360);
        // A letter outside the basic plane counts by its first UTF-16 unit.
        assert_eq!(hue_of("\u{1F600}"), 0xD83D % 360);
        assert!(hue_of("The Paper Lantern") < 360);
    }

    // Ported from the Go test: the setting says what a title with no poster gets.
    #[test]
    fn the_fallback_poster_follows_the_setting() {
        assert_eq!(NoPoster::parse(""), NoPoster::Frame);
        assert_eq!(NoPoster::parse("Title"), NoPoster::Title);
        assert_eq!(NoPoster::parse("none"), NoPoster::None);
        assert_eq!(NoPoster::parse("rubbish"), NoPoster::Frame);
        assert_eq!(NoPoster::Frame.fallback("T", None, false), PosterFallback::Frame);
        assert_eq!(NoPoster::Frame.fallback("T", None, true), PosterFallback::Nothing);
        assert_eq!(NoPoster::None.fallback("T", Some(2011), false), PosterFallback::Nothing);
        let PosterFallback::Title(t) = NoPoster::Title.fallback("The Paper Lantern", Some(2011), false) else {
            panic!()
        };
        assert_eq!((t.title.as_str(), t.line.as_str(), t.hue), ("The Paper Lantern", "2011", None));
        let PosterFallback::Title(t) = NoPoster::Title.fallback("X", None, false) else { panic!() };
        assert_eq!(t.line, "");
    }

    #[test]
    fn a_poster_is_a_picture_of_the_right_size() {
        let b = render_title_poster(&poster("The Paper Lantern"), None).unwrap();
        let h = read_header(Cursor::new(&b)).unwrap();
        assert_eq!((h.kind, h.width, h.height), (PictureKind::Jpeg, 1000, 1500));
        // The words are there: the middle is lighter than the bare colour beside it.
        let img = image::load_from_memory(&b).unwrap().to_rgb8();
        let bright = (400..600)
            .flat_map(|x| (600..900).map(move |y| (x, y)))
            .filter(|&(x, y)| img.get_pixel(x, y).0.iter().all(|&c| c > 200))
            .count();
        assert!(bright > 200, "no words drawn ({bright})");
        let corner = img.get_pixel(5, 5).0;
        assert!(corner.iter().all(|&c| c < 150));
    }

    #[test]
    fn the_colour_follows_the_name() {
        let a = image::load_from_memory(&render_title_poster(&poster("Alpha"), None).unwrap()).unwrap().to_rgb8();
        let b = image::load_from_memory(
            &render_title_poster(&TitlePoster { hue: Some(200), ..poster("Alpha") }, None).unwrap(),
        )
        .unwrap()
        .to_rgb8();
        assert_ne!(a.get_pixel(20, 20), b.get_pixel(20, 20));
    }

    #[test]
    fn long_and_odd_words_still_fit() {
        for t in [
            "Supercalifragilisticexpialidocious and the Unreasonably Long Subtitle of the Third Part of the Trilogy",
            "Ünïcödé Tïtle 日本語のタイトル ✓",
            "A",
            "Pneumonoultramicroscopicsilicovolcanoconiosis",
        ] {
            let b = render_title_poster(&poster(t), None).unwrap();
            assert!(read_header(Cursor::new(&b)).is_ok(), "{t}");
        }
    }

    #[test]
    fn empty_and_too_long_words_are_refused() {
        assert!(render_title_poster(&poster("   "), None).is_err());
        assert!(render_title_poster(&poster(&"x".repeat(121)), None).is_err());
        assert!(render_title_poster(&TitlePoster { line: "y".repeat(61), ..poster("T") }, None).is_err());
        assert!(render_title_poster(&poster(&"x".repeat(120)), None).is_ok());
    }

    #[test]
    fn over_a_frame_the_words_sit_low_and_the_frame_shows() {
        let frame = DynamicImage::ImageRgb8(RgbImage::from_pixel(640, 360, Rgb([200, 40, 40])));
        let p = TitlePoster { frame: true, ..poster("The Paper Lantern") };
        let img = image::load_from_memory(&render_title_poster(&p, Some(&frame)).unwrap()).unwrap().to_rgb8();
        let top = img.get_pixel(500, 20).0;
        assert!(top[0] > top[1] + 50, "the frame's red shows at the top: {top:?}");
        let bottom = img.get_pixel(5, 1490).0;
        assert!(u32::from(bottom[0]) < u32::from(top[0]), "darker towards the bottom");
        let bright_low = (300..700)
            .flat_map(|x| (870..1100).map(move |y| (x, y)))
            .filter(|&(x, y)| img.get_pixel(x, y).0.iter().all(|&c| c > 200))
            .count();
        assert!(bright_low > 100, "words low on the poster ({bright_low})");
    }

    #[test]
    fn the_same_words_give_the_same_name_and_auto_is_named_apart() {
        let a = poster("The  Paper   Lantern");
        let b = poster("The Paper Lantern");
        assert_eq!(made_poster_name(&a, false), made_poster_name(&b, false));
        assert_ne!(made_poster_name(&a, false), made_poster_name(&TitlePoster { hue: Some(10), ..b.clone() }, false));
        assert_ne!(made_poster_name(&b, false), made_poster_name(&TitlePoster { frame: true, ..b.clone() }, false));
        assert!(made_poster_name(&b, true).starts_with("auto-") && made_poster_name(&b, false).starts_with("made-"));
        assert!(is_made_poster("cache:auto-ab.jpg") && is_made_poster("cache:thumb-ab.jpg"));
        assert!(has_painted_title("cache:auto-ab.jpg") && has_painted_title("cache:made-ab.jpg"));
        assert!(!has_painted_title("cache:thumb-ab.jpg") && !has_painted_title("/m/poster.jpg"));
        assert!(!is_made_poster("cache:made-ab.jpg") && !is_made_poster("/m/poster.jpg"));
    }
}
