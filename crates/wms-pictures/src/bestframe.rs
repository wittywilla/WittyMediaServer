// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A poster for a film that has none anywhere: the best of a few frames, or else its wide picture cut to a poster's
//! shape with the name on it.
//!
//! Ten moments are looked at, away from the start and the end, one at a time, each a keyframe read on one thread.
//! Black bars are cut off, and a frame that is dark, blurred, nearly one colour or mostly lettering is left out.

use std::fs;
use std::path::Path;

use image::{DynamicImage, ImageEncoder, RgbImage, imageops};

use crate::{FrameRunner, PictureError, TitlePoster, grab_frame, render_title_poster};

/// How far into the film the frames are taken, as parts of its length.
const MOMENTS: [f64; 10] = [0.09, 0.16, 0.23, 0.30, 0.38, 0.46, 0.54, 0.62, 0.70, 0.78];

/// The moments, in seconds, of a film whose length isn't known.
const EARLY: [f64; 5] = [1.0, 30.0, 90.0, 180.0, 300.0];

/// The width frames are read at: enough for a poster's shape cut from the middle of one.
const READ_WIDTH: u32 = 1280;

/// The widest a poster made from a frame is.
const POSTER_WIDTH: u32 = 600;

/// What looking through a film's frames found.
pub enum Frames {
    /// The best of the frames worth showing, its bars cut off.
    Good(RgbImage),
    /// Frames were read, and none was worth showing.
    Poor,
    /// No frame could be read at all.
    Unreadable,
}

/// A row or column that is part of a black bar.
fn black(mut pixels: impl Iterator<Item = [u8; 3]>) -> bool {
    let mut bright = 0u32;
    let mut all = 0u32;
    pixels.all(|p| {
        all += 1;
        bright += u32::from(p.iter().any(|&c| c > 40));
        // A logo or a subtitle's letter in a bar is let be.
        bright * 100 <= all.max(100)
    })
}

/// The picture without the black bars above, below and at its sides. Never more than two fifths is taken from a side:
/// a picture that is dark there isn't barred.
pub fn crop_bars(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let row = |y: u32| black((0..w).map(|x| img.get_pixel(x, y).0));
    let column = |x: u32| black((0..h).map(|y| img.get_pixel(x, y).0));
    let count = |most: u32, is: &dyn Fn(u32) -> bool| (0..most).take_while(|&i| is(i)).count() as u32;
    let (most_y, most_x) = (h * 2 / 5, w * 2 / 5);
    let mut top = count(most_y, &row);
    let mut bottom = count(most_y, &|i| row(h - 1 - i));
    let mut left = count(most_x, &column);
    let mut right = count(most_x, &|i| column(w - 1 - i));
    // All the way to the limit is a dark picture, not a bar.
    if top == most_y || bottom == most_y {
        (top, bottom) = (0, 0);
    }
    if left == most_x || right == most_x {
        (left, right) = (0, 0);
    }
    // A pixel or two more where a bar was, for the soft edge it leaves.
    let more = |n: u32| if n > 0 { n + 2 } else { 0 };
    let (top, bottom, left, right) = (more(top), more(bottom), more(left), more(right));
    imageops::crop_imm(img, left, top, w - left - right, h - top - bottom).to_image()
}

/// How good a frame is as a picture of its film, or `None` when it shouldn't be one.
pub fn judge(img: &RgbImage) -> Option<f64> {
    let grey = imageops::grayscale(img);
    let (w, h) = grey.dimensions();
    if w < 32 || h < 32 {
        return None;
    }
    let small = if w > 320 { imageops::thumbnail(&grey, 320, (h * 320 / w).max(1)) } else { grey };
    let (w, h) = small.dimensions();
    let at = |x: u32, y: u32| i32::from(small.get_pixel(x, y).0[0]);
    let n = f64::from(w * h);
    let mut levels = [0u32; 256];
    for p in small.pixels() {
        levels[usize::from(p.0[0])] += 1;
    }
    let mean = levels.iter().enumerate().map(|(v, &c)| v as f64 * f64::from(c)).sum::<f64>() / n;
    let spread =
        (levels.iter().enumerate().map(|(v, &c)| (v as f64 - mean).powi(2) * f64::from(c)).sum::<f64>() / n).sqrt();
    // The most pixels near one level: lettering sits on a plain ground.
    let plain = levels.windows(17).map(|w| w.iter().sum::<u32>()).max().unwrap_or(0);
    let edges = (0..h - 1)
        .flat_map(|y| (0..w - 1).map(move |x| (x, y)))
        .filter(|&(x, y)| (at(x + 1, y) - at(x, y)).abs() + (at(x, y + 1) - at(x, y)).abs() > 14)
        .count() as f64
        / n;
    let dark = mean < 45.0;
    let flat = spread < 28.0 || f64::from(plain) > 0.55 * n;
    let blurred = edges < 0.04;
    if dark || flat || blurred {
        return None;
    }
    let colour =
        img.pixels().step_by(7).map(|p| f64::from(p.0.iter().max().unwrap_or(&0) - p.0.iter().min().unwrap_or(&0)));
    let (sum, count) = colour.fold((0.0, 0u32), |(s, c), v| (s + v, c + 1));
    // Neither washed out nor murky.
    let light = 1.0 - (mean - 115.0).abs() / 200.0;
    Some((spread + edges.min(0.3) * 200.0 + sum / f64::from(count.max(1)) * 0.5) * light)
}

/// The picture cut to two by three around what is in it: the busiest and most colourful part, the middle when
/// nothing tells them apart.
pub fn poster_crop(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let wide = w * 3 > h * 2;
    if !wide {
        let tall = (w * 3 / 2).min(h);
        // People's faces are more often high up than low.
        return imageops::crop_imm(img, 0, (h - tall) / 3, w, tall).to_image();
    }
    let take = (h * 2 / 3).max(1).min(w);
    let weight: Vec<f64> = (0..w)
        .map(|x| {
            (1..h)
                .step_by(3)
                .map(|y| {
                    let (p, above) = (img.get_pixel(x, y).0, img.get_pixel(x, y - 1).0);
                    let near = img.get_pixel(x.saturating_sub(1), y).0;
                    let step: i32 = (0..3)
                        .map(|c| {
                            (i32::from(p[c]) - i32::from(above[c])).abs() + (i32::from(p[c]) - i32::from(near[c])).abs()
                        })
                        .sum();
                    let colour = p.iter().max().unwrap_or(&0) - p.iter().min().unwrap_or(&0);
                    f64::from(step) + f64::from(colour) * 0.5
                })
                .sum()
        })
        .collect();
    let spare = w - take;
    let mut sum: f64 = weight[..take as usize].iter().sum();
    let mut best = (f64::MIN, spare / 2);
    for x in 0..=spare {
        let off = if spare == 0 { 0.0 } else { (f64::from(x) / f64::from(spare) - 0.5).abs() * 2.0 };
        let score = sum * (1.0 - 0.25 * off);
        if score > best.0 || (score == best.0 && x.abs_diff(spare / 2) < best.1.abs_diff(spare / 2)) {
            best = (score, x);
        }
        if x < spare {
            sum += weight[(x + take) as usize] - weight[x as usize];
        }
    }
    imageops::crop_imm(img, best.1, 0, take, h).to_image()
}

/// Looks through a film's frames for the best. `work` is where one frame at a time is written, and `stop` is asked
/// before each (someone started to watch): `None` then.
pub fn best_frame(
    run: FrameRunner<'_>,
    input: &[String],
    runtime_sec: f64,
    work: &Path,
    stop: &dyn Fn() -> bool,
) -> Option<Frames> {
    let moments: Vec<f64> =
        if runtime_sec > 0.0 { MOMENTS.iter().map(|m| m * runtime_sec).collect() } else { EARLY.to_vec() };
    let mut best: Option<(f64, RgbImage)> = None;
    let mut read = 0;
    for at in moments {
        if stop() {
            return None;
        }
        let _ = fs::remove_file(work);
        if grab_frame(run, input, at, READ_WIDTH, work).is_err() {
            // A file that fails twice and gave nothing is not asked eight times more.
            if read == 0 && at > runtime_sec * 0.2 {
                break;
            }
            continue;
        }
        let Ok(frame) = image::open(work).map(DynamicImage::into_rgb8) else { continue };
        read += 1;
        let frame = crop_bars(&frame);
        if let Some(score) = judge(&frame)
            && best.as_ref().is_none_or(|b| score > b.0)
        {
            best = Some((score, frame));
        }
    }
    let _ = fs::remove_file(work);
    Some(match best {
        Some((_, frame)) => Frames::Good(frame),
        None if read > 0 => Frames::Poor,
        None => Frames::Unreadable,
    })
}

/// A poster made of a good frame, as a JPEG.
pub fn frame_poster(frame: &RgbImage) -> Result<Vec<u8>, PictureError> {
    let mut img = poster_crop(frame);
    if img.width() > POSTER_WIDTH {
        let tall = img.height() * POSTER_WIDTH / img.width();
        img = imageops::resize(&img, POSTER_WIDTH, tall, imageops::FilterType::Triangle);
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88)
        .write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgb8)
        .map_err(|e| PictureError::Encode(e.to_string()))?;
    Ok(out)
}

/// A poster made of a title's wide picture: cut to a poster's shape around what matters, the name set over it.
pub fn wide_poster(wide: &DynamicImage, p: &TitlePoster) -> Result<Vec<u8>, PictureError> {
    let cut = DynamicImage::ImageRgb8(poster_crop(&crop_bars(&wide.to_rgb8())));
    render_title_poster(&TitlePoster { frame: true, ..p.clone() }, Some(&cut))
}

#[cfg(test)]
#[path = "bestframe_tests.rs"]
mod tests;
