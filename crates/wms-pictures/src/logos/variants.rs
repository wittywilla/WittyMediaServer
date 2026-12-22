// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Making a picture safe, and white and dark versions of it.
//!
//! A logo is read from anywhere and written again from its pixels as a PNG, so nothing but pixels survives: no
//! metadata, no trailing data, no script. From its pixels the logo's shape is worked out (the matte), and painted
//! in one colour for a light surface and a dark one. A picture whose background cannot be taken off, such as a
//! photo, stays as it is, to be shown on a plate of its own.

use std::collections::{BTreeSet, VecDeque};
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use image::imageops::{self, FilterType};
use image::{GrayImage, ImageEncoder, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use super::LogoError;
use crate::{PictureError, decode};

/// The most bytes of a picture that is taken as a logo.
pub const MAX_LOGO_BYTES: usize = 8 << 20;
/// The most pixels a logo may have.
pub const MAX_LOGO_PIXELS: u64 = 25_000_000;
/// The width a larger logo is shrunk to.
pub const LOGO_WIDTH: u32 = 640;

/// The lowest and highest `cut` an administrator may choose.
pub const MIN_CUT: u8 = 5;
/// See [`MIN_CUT`].
pub const MAX_CUT: u8 = 60;

/// How a logo's white and dark versions are drawn. An administrator can choose one for a logo whose automatic
/// drawing came out wrong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Draw {
    /// The automatic cut: what is set inside the logo in another colour is cut out.
    #[default]
    #[serde(rename = "")]
    Auto,
    /// The whole shape in one colour, nothing cut out.
    #[serde(rename = "shape")]
    Shape,
    /// The other way round: what is set inside stays, what is around it is cut.
    #[serde(rename = "invert")]
    Invert,
    /// Not recoloured: the original, shown on a plate of its own.
    #[serde(rename = "colour")]
    Colour,
}

impl Draw {
    /// The word it is stored and sent as (`""` for the automatic cut).
    pub fn as_str(self) -> &'static str {
        match self {
            Draw::Auto => "",
            Draw::Shape => "shape",
            Draw::Invert => "invert",
            Draw::Colour => "colour",
        }
    }

    /// Reads a stored word. Anything unknown is the automatic cut.
    pub fn from_stored(s: &str) -> Draw {
        Draw::parse(s).unwrap_or_default()
    }

    /// Reads a word an administrator sent.
    pub fn parse(s: &str) -> Result<Draw, LogoError> {
        match s {
            "" => Ok(Draw::Auto),
            "shape" => Ok(Draw::Shape),
            "invert" => Ok(Draw::Invert),
            "colour" => Ok(Draw::Colour),
            _ => Err(LogoError::Invalid("draw must be \"\", shape, invert or colour".into())),
        }
    }
}

/// How one logo is drawn: the choice, and how different a colour must be (in percent) to count as another layer.
/// A lower `cut` cuts out fainter detail; 0 is the usual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawing {
    /// The choice.
    pub draw: Draw,
    /// The layer gap in percent, 0 or [`MIN_CUT`] to [`MAX_CUT`].
    pub cut: u8,
}

impl Drawing {
    /// Checks a drawing an administrator chose.
    pub fn valid(draw: &str, cut: i64) -> Result<Drawing, LogoError> {
        let draw = Draw::parse(draw)?;
        if cut != 0 && !(i64::from(MIN_CUT)..=i64::from(MAX_CUT)).contains(&cut) {
            return Err(LogoError::Invalid(format!("cut must be 0, or from {MIN_CUT} to {MAX_CUT}")));
        }
        Ok(Drawing { draw, cut: cut as u8 })
    }

    /// How different two colours must be to be different layers.
    fn gap(self) -> f64 {
        if self.cut > 0 { f64::from(self.cut) / 100.0 } else { LAYER_GAP }
    }
}

/// A logo made safe, with its white and dark versions. All three are PNG.
#[derive(Clone, Debug)]
pub struct LogoVariants {
    /// The logo as it is, trimmed and sized.
    pub original: Vec<u8>,
    /// Painted white, for a dark surface.
    pub white: Vec<u8>,
    /// Painted dark, for a light surface.
    pub dark: Vec<u8>,
    /// The picture has a background of its own that could not be taken off, so all three are the same picture,
    /// to be shown on its own plate.
    pub opaque: bool,
}

/// Reads a picture from anywhere and writes it again from its pixels, with its white and dark versions. Anything
/// that is not a picture (a script, a page, an SVG), or is too big, is refused.
pub fn make_variants(bytes: &[u8], drawing: Drawing) -> Result<LogoVariants, LogoError> {
    // Decoders see whatever was downloaded.
    catch_unwind(AssertUnwindSafe(|| make(bytes, drawing)))
        .unwrap_or_else(|_| Err(LogoError::Invalid("could not read this picture".into())))
}

fn make(bytes: &[u8], d: Drawing) -> Result<LogoVariants, LogoError> {
    if bytes.len() > MAX_LOGO_BYTES {
        return Err(LogoError::Invalid("the picture is too big: the limit is 8 MB".into()));
    }
    let img = decode(Cursor::new(bytes), MAX_LOGO_PIXELS).map_err(|e| match e {
        PictureError::NotAPicture => LogoError::Invalid("use a PNG, JPEG, WebP or GIF picture".into()),
        PictureError::TooManyPixels(_) | PictureError::TooLarge => LogoError::Invalid("the picture is too big".into()),
        _ => LogoError::Invalid("this picture couldn't be read".into()),
    })?;
    let mut full = img.into_rgba8();
    let (mut matte, mut opaque) = logo_matte(&full, d);
    if !opaque && let Some((x, y, w, h)) = alpha_bounds(&matte) {
        // Trim the empty margin, so logos line up on a card by what can be seen.
        full = imageops::crop_imm(&full, x, y, w, h).to_image();
        matte = matte.crop(x, y, w, h);
    }
    (full, matte) = fit(full, matte);
    if d.draw == Draw::Colour {
        opaque = true;
    }
    let encode = |m: &RgbaImage| encode_png(m).map_err(|e| LogoError::Invalid(e.to_string()));
    let original = encode(&full)?;
    let (white, dark) = if opaque {
        (original.clone(), original.clone())
    } else {
        (encode(&matte.paint([255, 255, 255]))?, encode(&matte.paint([16, 18, 24]))?)
    };
    Ok(LogoVariants { original, white, dark, opaque })
}

/// Writes a picture as PNG, as small as it goes.
pub(crate) fn encode_png(m: &RgbaImage) -> Result<Vec<u8>, PictureError> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut out,
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(m.as_raw(), m.width(), m.height(), image::ExtendedColorType::Rgba8)
    .map_err(|e| PictureError::Encode(e.to_string()))?;
    Ok(out)
}

/// Readies a kept original to be drawn again. Only a logo cut out by its transparency changes when the drawing
/// does, so anything with no clear pixel is left alone (`None`). The kept original was trimmed to the logo's edges,
/// so it gets a clear margin back, to be read again as a logo on a clear background.
pub fn with_clear_margin(bytes: &[u8]) -> Result<Option<Vec<u8>>, LogoError> {
    let img = decode(Cursor::new(bytes), MAX_LOGO_PIXELS).map_err(|e| LogoError::Invalid(e.to_string()))?;
    let m = img.into_rgba8();
    if !m.pixels().any(|p| p.0[3] < 250) {
        return Ok(None);
    }
    let (w, h) = m.dimensions();
    let pad = w.max(h) / 10 + 1;
    let mut big = RgbaImage::new(w + 2 * pad, h + 2 * pad);
    imageops::replace(&mut big, &m, i64::from(pad), i64::from(pad));
    encode_png(&big).map(Some).map_err(|e| LogoError::Invalid(e.to_string()))
}

/// How solid each pixel of a logo is, which pixels are the logo.
struct Matte {
    w: u32,
    h: u32,
    a: Vec<u8>,
}

impl Matte {
    fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Matte {
        let mut a = Vec::with_capacity((w * h) as usize);
        for row in y..y + h {
            let start = (row * self.w + x) as usize;
            a.extend_from_slice(&self.a[start..start + w as usize]);
        }
        Matte { w, h, a }
    }

    /// The logo painted in one colour, as solid as the matte says.
    fn paint(&self, c: [u8; 3]) -> RgbaImage {
        RgbaImage::from_fn(self.w, self.h, |x, y| Rgba([c[0], c[1], c[2], self.a[(y * self.w + x) as usize]]))
    }
}

/// The patches a logo is made of, for cutting it out in one colour.
const PATCH_STEP: f64 = 0.12; // pixels this close in colour to where a patch began are in it
const LAYER_GAP: f64 = 0.2; // patches further apart than this in colour are drawn as different layers

fn fit(m: RgbaImage, matte: Matte) -> (RgbaImage, Matte) {
    let (w, h) = m.dimensions();
    if w <= LOGO_WIDTH {
        return (m, matte);
    }
    let nh = (u64::from(h) * u64::from(LOGO_WIDTH) / u64::from(w)).max(1) as u32;
    let small = imageops::resize(&m, LOGO_WIDTH, nh, FilterType::CatmullRom);
    let gray = GrayImage::from_raw(matte.w, matte.h, matte.a).unwrap_or_else(|| GrayImage::new(w, h));
    let sm = imageops::resize(&gray, LOGO_WIDTH, nh, FilterType::CatmullRom);
    (small, Matte { w: LOGO_WIDTH, h: nh, a: sm.into_raw() })
}

fn alpha_bounds(m: &Matte) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    let mut any = false;
    for y in 0..m.h {
        for x in 0..m.w {
            if m.a[(y * m.w + x) as usize] > 8 {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    any.then(|| (x0, y0, x1 - x0, y1 - y0))
}

type Px = [u8; 4];

fn colour_dist(a: Px, b: Px) -> f64 {
    let d = |x: u8, y: u8| (f64::from(x) - f64::from(y)).abs();
    (d(a[0], b[0]) + d(a[1], b[1]) + d(a[2], b[2])) / (3.0 * 255.0)
}

/// Works out which pixels are the logo, for painting it in one colour.
///
/// - A transparent background goes by its transparency. Inside it, a patch of colour closed in by a clearly
///   different one is cut out (see [`layers_by_colour`]), so light letters on a dark disc, or red letters on a
///   black backdrop, stay readable once everything is one colour. A patch that reaches the clear background is a
///   piece of the logo of its own (an emblem beside a word, a frame, an outline) and stays.
/// - A plain background (all four corners alike) goes by how far each pixel is from it.
/// - Anything else, such as a photo, cannot be cut out: `opaque` is true and the picture stays as it is.
fn logo_matte(m: &RgbaImage, d: Drawing) -> (Matte, bool) {
    let (w, h) = m.dimensions();
    let mut matte = Matte { w, h, a: vec![0; (w * h) as usize] };
    let see = m.pixels().filter(|p| p.0[3] < 250).count() as u64;
    if see * 50 >= u64::from(w) * u64::from(h) {
        // At least 2% can be seen through.
        let depth = (d.draw != Draw::Shape).then(|| layers_by_colour(m, d.gap()));
        for (i, p) in m.pixels().enumerate() {
            let mut a = p.0[3];
            if let Some(depth) = &depth
                && cut_layer(depth[i], d.draw)
            {
                a = 0;
            }
            matte.a[i] = a;
        }
        return (matte, false);
    }
    let at = |x: u32, y: u32| m.get_pixel(x, y).0;
    let bg = at(0, 0);
    for c in [at(w - 1, 0), at(0, h - 1), at(w - 1, h - 1)] {
        if colour_dist(bg, c) > 0.08 {
            return (matte, true);
        }
    }
    for (i, p) in m.pixels().enumerate() {
        matte.a[i] = (((colour_dist(p.0, bg) - 0.06) * 3.0).clamp(0.0, 1.0) * 255.0) as u8;
    }
    (matte, false)
}

/// Whether a pixel this many layers in is cut out: the second, fourth and so on, or with [`Draw::Invert`] the
/// first, third and so on. 0 is clear already.
fn cut_layer(depth: i32, draw: Draw) -> bool {
    if depth <= 0 {
        return false;
    }
    if draw == Draw::Invert { depth % 2 == 1 } else { depth % 2 == 0 }
}

/// Says how many layers in each solid pixel of a logo on a clear background is (0 for a clear one), for cutting
/// it out so it keeps its shape in one colour.
///
/// The solid pixels fall into patches of one colour (a blend falls into bands), and the thin slivers along each
/// edge, where one colour fades into the next, go with the patch they are nearest in colour. A patch that reaches
/// the clear background is the logo's outside and stays. Going inward, each clear change of colour is one layer
/// deeper: the second layer is cut out (red letters on a black backdrop, light letters on a dark disc), the third
/// stays (the middle of an O), and so on. Neighbouring patches of nearly the same colour are one layer.
fn layers_by_colour(m: &RgbaImage, gap: f64) -> Vec<i32> {
    let (w, h) = (m.width() as usize, m.height() as usize);
    let raw = m.as_raw();
    let at = |i: usize| -> Px { [raw[i * 4], raw[i * 4 + 1], raw[i * 4 + 2], raw[i * 4 + 3]] };
    let solid = |i: usize| raw[i * 4 + 3] > 128;
    // The four neighbours; None is outside the picture.
    let near = |i: usize| -> [Option<usize>; 4] {
        let (x, y) = (i % w, i / w);
        [(x + 1 < w).then(|| i + 1), (x > 0).then(|| i - 1), (y + 1 < h).then(|| i + w), (y > 0).then(|| i - w)]
    };

    // The patches.
    let mut label = vec![-1i32; w * h];
    let mut stack: Vec<usize> = Vec::new();
    let mut n = 0i32;
    for start in 0..w * h {
        if label[start] >= 0 || !solid(start) {
            continue;
        }
        label[start] = n;
        let seed = at(start);
        stack.clear();
        stack.push(start);
        while let Some(i) = stack.pop() {
            for j in near(i).into_iter().flatten() {
                if label[j] < 0 && solid(j) && colour_dist(seed, at(j)) < PATCH_STEP {
                    label[j] = n;
                    stack.push(j);
                }
            }
        }
        n += 1;
    }
    let n = n as usize;

    // Each patch's colour, and whether it is more than a sliver: some pixel of it has the patch all round.
    let mut sum = vec![[0f64; 4]; n];
    let mut thick = vec![false; n];
    for (i, &p) in label.iter().enumerate() {
        if p < 0 {
            continue;
        }
        let p = p as usize;
        let c = at(i);
        sum[p][0] += f64::from(c[0]);
        sum[p][1] += f64::from(c[1]);
        sum[p][2] += f64::from(c[2]);
        sum[p][3] += 1.0;
        if !thick[p] {
            thick[p] = near(i).iter().all(|j| j.is_some_and(|j| label[j] == p as i32));
        }
    }
    let mean: Vec<Px> =
        sum.iter().map(|s| [(s[0] / s[3]) as u8, (s[1] / s[3]) as u8, (s[2] / s[3]) as u8, 255]).collect();

    // Slivers go with the neighbouring patch nearest in colour.
    let mut root: Vec<usize> = (0..n).collect();
    let mut nearest = vec![2.0f64; n];
    for (i, &p) in label.iter().enumerate() {
        if p < 0 || thick[p as usize] {
            continue;
        }
        let p = p as usize;
        for j in near(i).into_iter().flatten() {
            let q = label[j];
            if q >= 0 && q as usize != p && thick[q as usize] {
                let d = colour_dist(mean[p], mean[q as usize]);
                if d < nearest[p] {
                    nearest[p] = d;
                    root[p] = q as usize;
                }
            }
        }
    }

    // Which patches reach the clear background, and which meet which.
    let mut outside = vec![false; n];
    let mut next: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for (i, &p) in label.iter().enumerate() {
        if p < 0 {
            continue;
        }
        let p = root[p as usize];
        for j in near(i) {
            match j {
                Some(j) if label[j] >= 0 => {
                    let q = root[label[j] as usize];
                    if q != p {
                        next[p].insert(q);
                    }
                }
                _ => outside[p] = true,
            }
        }
    }

    // How deep each patch is: a clear change of colour is a step, a near one is not.
    let mut depth = vec![-1i32; n];
    let mut deque: VecDeque<usize> = VecDeque::new();
    for p in 0..n {
        if root[p] == p && outside[p] {
            depth[p] = 1;
            deque.push_back(p);
        }
    }
    while let Some(p) = deque.pop_front() {
        for &q in &next[p] {
            let step = i32::from(colour_dist(mean[p], mean[q]) >= gap);
            let d = depth[p] + step;
            if depth[q] < 0 || d < depth[q] {
                depth[q] = d;
                if step == 0 {
                    deque.push_front(q);
                } else {
                    deque.push_back(q);
                }
            }
        }
    }
    label.iter().map(|&p| if p >= 0 { depth[root[p as usize]].max(1) } else { 0 }).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::ImageReader;

    pub fn png_of(m: &RgbaImage) -> Vec<u8> {
        encode_png(m).unwrap()
    }

    fn decoded(b: &[u8]) -> RgbaImage {
        ImageReader::new(Cursor::new(b)).with_guessed_format().unwrap().decode().unwrap().into_rgba8()
    }

    /// How solid a variant is at a point.
    pub fn alpha_at(b: &[u8], x: u32, y: u32) -> u8 {
        decoded(b).get_pixel(x, y).0[3]
    }

    fn filled(m: &mut RgbaImage, x0: u32, x1: u32, y0: u32, y1: u32, c: [u8; 4]) {
        for y in y0..y1 {
            for x in x0..x1 {
                m.put_pixel(x, y, Rgba(c));
            }
        }
    }

    /// A dark disc with a light bar in its middle, drawn in code.
    pub fn disc_with_letter() -> RgbaImage {
        let mut m = RgbaImage::new(100, 100);
        for y in 0..100i32 {
            for x in 0..100i32 {
                if (x - 50).pow(2) + (y - 50).pow(2) <= 40 * 40 {
                    m.put_pixel(x as u32, y as u32, Rgba([10, 10, 10, 255]));
                }
            }
        }
        filled(&mut m, 45, 55, 40, 60, [250, 250, 250, 255]);
        m
    }

    /// A logo on a clear background keeps its shape, painted one colour.
    #[test]
    fn variants_from_transparency() {
        let mut m = RgbaImage::new(40, 20);
        filled(&mut m, 10, 30, 5, 15, [200, 20, 20, 255]);
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        assert!(!set.opaque, "a transparent picture was treated as opaque");
        let w = decoded(&set.white);
        assert_eq!(w.dimensions(), (20, 10), "the empty margin wasn't trimmed");
        assert_eq!(w.get_pixel(5, 5).0, [255, 255, 255, 255], "the white version isn't white");
        let d = decoded(&set.dark);
        let p = d.get_pixel(5, 5).0;
        assert!(p[3] != 0 && p[0] <= 40, "the dark version isn't dark: {p:?}");
    }

    /// Black letters on a white rectangle are cut out of the rectangle.
    #[test]
    fn variants_from_plain_background() {
        let mut m = RgbaImage::from_pixel(40, 20, Rgba([255, 255, 255, 255]));
        filled(&mut m, 10, 30, 5, 15, [0, 0, 0, 255]);
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        assert!(!set.opaque, "a plain background should come off");
        assert_eq!(decoded(&set.white).dimensions(), (20, 10), "wanted only the letters");
    }

    /// A dark disc with thin light letters: the letters are only a few percent of the picture, and still come out
    /// as holes, not a plain white disc.
    #[test]
    fn variants_keep_small_light_letters() {
        let size = 100u32;
        let mut m = RgbaImage::new(size, size);
        for y in 0..size as i32 {
            for x in 0..size as i32 {
                if (x - 50).pow(2) + (y - 50).pow(2) <= 49 * 49 {
                    m.put_pixel(x as u32, y as u32, Rgba([10, 10, 10, 255]));
                }
            }
        }
        for x0 in [30, 47, 64] {
            filled(&mut m, x0, x0 + 4, 40, 60, [250, 250, 250, 255]);
        }
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        assert!(!set.opaque, "a two-tone logo was treated as opaque");
        for (name, b) in [("white", &set.white), ("dark", &set.dark)] {
            assert!(alpha_at(b, 49, 49) <= 40, "{name}: a letter was filled in");
            assert!(alpha_at(b, 49, 20) >= 200, "{name}: the disc lost its body");
        }
    }

    /// Two colours of similar brightness with white shapes inside: the white shapes are cut out, and the coloured
    /// body stays solid.
    #[test]
    fn variants_cut_white_shapes_from_colour() {
        let mut m = RgbaImage::new(120, 60);
        for y in 0..60 {
            for x in 0..120 {
                let mut c = if x >= 60 { [30, 90, 200, 255] } else { [240, 120, 20, 255] };
                if ((15..35).contains(&x) || (80..100).contains(&x)) && (20..40).contains(&y) {
                    c = [255, 255, 255, 255];
                }
                m.put_pixel(x, y, Rgba(c));
            }
        }
        // A transparent notch, so it reads as a logo on a clear background.
        filled(&mut m, 50, 70, 0, 10, [0, 0, 0, 0]);
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        assert!(!set.opaque, "this logo can keep its shape in one colour");
        assert!(alpha_at(&set.white, 25, 30) <= 40, "the white shape on orange was filled in");
        assert!(alpha_at(&set.white, 90, 30) <= 40, "the white shape on blue was filled in");
        assert!(alpha_at(&set.white, 5, 50) >= 200, "the orange body was lost");
        assert!(alpha_at(&set.white, 115, 50) >= 200, "the blue body was lost");
    }

    /// Red letters on a black backdrop, with a light piece and a grey shadow reaching the clear background: the
    /// letters are cut out, while the light piece and the shadow stay.
    #[test]
    fn variants_cut_coloured_letters_from_backdrop() {
        let mut m = RgbaImage::new(120, 100);
        filled(&mut m, 10, 100, 10, 90, [20, 20, 20, 255]); // the backdrop
        filled(&mut m, 100, 108, 14, 94, [190, 190, 195, 255]); // its shadow
        filled(&mut m, 104, 120, 0, 10, [255, 230, 0, 255]); // a light piece
        for x0 in [25, 50, 75] {
            filled(&mut m, x0, x0 + 12, 30, 70, [225, 35, 35, 255]); // three red letters
        }
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        assert!(!set.opaque, "a logo on a clear background was treated as opaque");
        // The empty margin on the left is trimmed: x is 10 less than drawn.
        assert!(alpha_at(&set.white, 45, 50) <= 40, "a red letter was filled in");
        assert!(alpha_at(&set.white, 5, 50) >= 200, "the backdrop was lost");
        assert!(alpha_at(&set.white, 93, 50) >= 200, "the shadow was lost");
        assert!(alpha_at(&set.white, 100, 5) >= 200, "the light piece was lost");
    }

    /// A light emblem beside a dark word is a piece of the logo of its own, not a hole: it reaches the clear
    /// background, so it stays.
    #[test]
    fn variants_keep_separate_pieces() {
        let mut m = RgbaImage::new(100, 30);
        filled(&mut m, 0, 20, 0, 30, [250, 220, 40, 255]); // a light emblem
        filled(&mut m, 25, 100, 0, 30, [20, 20, 30, 255]); // a dark word, larger
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        assert!(!set.opaque, "a transparent logo was treated as opaque");
        assert!(alpha_at(&set.white, 10, 15) >= 200, "the emblem was cut out");
        assert!(alpha_at(&set.white, 60, 15) >= 200, "the word was lost");
    }

    /// A photo has no background to take off: it stays whole.
    #[test]
    fn variants_of_an_opaque_photo() {
        let m = RgbaImage::from_fn(40, 40, |x, y| Rgba([(x * 6) as u8, (y * 6) as u8, (x * y % 255) as u8, 255]));
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        assert!(set.opaque && set.white == set.original, "a picture that can't be cut out should stay as it is");
    }

    /// Whatever comes in, only pixels come out; anything that is not a picture is refused.
    #[test]
    fn refuses_what_is_not_a_picture() {
        let huge = vec![0u8; MAX_LOGO_BYTES + 1];
        let cases: [(&str, &[u8]); 4] = [
            ("svg", br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#),
            ("html", b"<html><script>alert(1)</script></html>"),
            ("empty", b""),
            ("huge", &huge),
        ];
        for (name, b) in cases {
            assert!(make_variants(b, Drawing::default()).is_err(), "{name} was accepted");
        }
        // Trailing data on a real picture does not survive being written again.
        let mut m = RgbaImage::new(8, 8);
        m.put_pixel(3, 3, Rgba([9, 9, 9, 255]));
        let mut evil = png_of(&m);
        evil.extend_from_slice(b"<script>alert(1)</script>");
        let set = make_variants(&evil, Drawing::default()).unwrap();
        for out in [&set.original, &set.white, &set.dark] {
            assert!(!out.windows(6).any(|w| w == b"script"), "trailing data survived");
        }
    }

    /// Each drawing an administrator can choose draws what it says.
    #[test]
    fn each_drawing_draws_what_it_says() {
        let b = png_of(&disc_with_letter());
        // (draw, solid in the middle (the bar), solid in the disc's body, opaque)
        let cases = [
            (Draw::Auto, false, true, false),
            (Draw::Shape, true, true, false),
            (Draw::Invert, true, false, false),
            (Draw::Colour, true, true, true),
        ];
        for (draw, middle, body, opaque) in cases {
            let set = make_variants(&b, Drawing { draw, cut: 0 }).unwrap();
            assert_eq!(set.opaque, opaque, "{draw:?}: opaque");
            if draw == Draw::Invert {
                // Only the bar is left, and the picture is trimmed to it.
                assert_eq!(decoded(&set.white).dimensions(), (10, 20), "invert: wanted only the bar");
                assert!(alpha_at(&set.white, 5, 10) >= 200);
                continue;
            }
            // The disc is trimmed to 81 pixels across from 9: the middle is at 40, the body at 40,12.
            assert_eq!(alpha_at(&set.white, 40, 40) > 128, middle, "{draw:?}: the middle");
            assert_eq!(alpha_at(&set.white, 40, 12) > 128, body, "{draw:?}: the body");
        }
        assert!(Drawing::valid("sparkly", 0).is_err(), "an unknown drawing was allowed");
        assert!(Drawing::valid("", 99).is_err(), "a cut out of range was allowed");
        assert_eq!(Drawing::valid("shape", 20).unwrap(), Drawing { draw: Draw::Shape, cut: 20 });
    }

    #[test]
    fn a_wide_logo_is_shrunk_and_a_kept_original_gets_its_margin_back() {
        let mut m = RgbaImage::new(1400, 100);
        filled(&mut m, 0, 1400, 0, 100, [20, 20, 200, 255]);
        filled(&mut m, 0, 4, 0, 100, [0, 0, 0, 0]);
        let set = make_variants(&png_of(&m), Drawing::default()).unwrap();
        let o = decoded(&set.original);
        assert_eq!(o.width(), LOGO_WIDTH);
        assert!(o.height() >= 1);
        // A logo with a clear pixel gets a margin; a solid picture is left alone.
        let padded = with_clear_margin(&set.original).unwrap().unwrap();
        assert!(decoded(&padded).width() > LOGO_WIDTH);
        let solid = png_of(&RgbaImage::from_pixel(8, 8, Rgba([1, 2, 3, 255])));
        assert!(with_clear_margin(&solid).unwrap().is_none());
    }
}
