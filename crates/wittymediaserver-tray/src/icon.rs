// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The tray icon, drawn here at run time: a coloured tile with a play mark, grey while the server is stopped, and a
//! one-colour template for the macOS menu bar, which that bar paints in its own colour. Nothing is shipped as a file
//! except the Windows `.ico`, which [`ico`] writes for the installer. The art is this project's own and plain on
//! purpose: a rounded square and a triangle.

/// How the icon looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Full colour: the server is running.
    Colour,
    /// Grey: the server is stopped.
    Grey,
    /// Black on nothing, for the macOS menu bar. Stopped is the same shape, fainter.
    Template {
        /// True while the server is stopped.
        faint: bool,
    },
}

impl Look {
    /// The look for a server that is running or stopped, in the menu bar's template form or not.
    pub fn of(running: bool, template: bool) -> Look {
        match (template, running) {
            (true, running) => Look::Template { faint: !running },
            (false, true) => Look::Colour,
            (false, false) => Look::Grey,
        }
    }
}

/// A picture: 8-bit red, green, blue and alpha for each pixel, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Four bytes a pixel, not premultiplied.
    pub rgba: Vec<u8>,
}

/// Samples along each side of a pixel, for smooth edges.
const SAMPLES: usize = 3;

/// Draws the icon `size` pixels square.
pub fn draw(size: u32, look: Look) -> Picture {
    let size = size.max(1);
    let n = size as usize;
    let mut rgba = vec![0u8; n * n * 4];
    let all = (SAMPLES * SAMPLES) as f32;
    for y in 0..n {
        for x in 0..n {
            let (mut tile, mut ring, mut mark) = (0u32, 0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let u = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / n as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / n as f32;
                    let outer = in_tile(u, v, 0.46, 0.2);
                    tile += u32::from(outer);
                    ring += u32::from(outer && !in_tile(u, v, 0.37, 0.12));
                    mark += u32::from(in_mark(u, v));
                }
            }
            let (tile, ring, mark) = (tile as f32 / all, ring as f32 / all, mark as f32 / all);
            let px = pixel(look, tile, ring, mark, y as f32 / n as f32);
            rgba[(y * n + x) * 4..][..4].copy_from_slice(&px);
        }
    }
    Picture { width: size, height: size, rgba }
}

/// Whether a point of the unit square is in the rounded square of this half width and corner radius.
fn in_tile(u: f32, v: f32, half: f32, radius: f32) -> bool {
    let (dx, dy) = ((u - 0.5).abs() - (half - radius), (v - 0.5).abs() - (half - radius));
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    outside + dx.max(dy).min(0.0) <= radius
}

/// The play mark: a triangle pointing right, a little left of centre so that it looks centred.
fn in_mark(u: f32, v: f32) -> bool {
    let (left, right, half) = (0.38, 0.70, 0.2);
    (left..=right).contains(&u) && (v - 0.5).abs() <= half * (right - u) / (right - left)
}

fn pixel(look: Look, tile: f32, ring: f32, mark: f32, v: f32) -> [u8; 4] {
    let alpha = |a: f32| (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    match look {
        // The tile as a ring and the mark filled: the menu bar's colour shows through the gaps.
        Look::Template { faint } => [0, 0, 0, alpha((ring + mark).min(1.0) * if faint { 0.45 } else { 1.0 })],
        Look::Colour | Look::Grey => {
            // Deep blue at the top to teal at the bottom, with the mark in white.
            let (top, bottom) = ([46.0f32, 62.0, 150.0], [24.0f32, 150.0, 160.0]);
            let mut rgb = [0.0f32; 3];
            for i in 0..3 {
                let base = top[i] + (bottom[i] - top[i]) * v;
                rgb[i] = (base + (255.0 - base) * mark).round();
            }
            if look == Look::Grey {
                rgb = [((0.3 * rgb[0] + 0.59 * rgb[1] + 0.11 * rgb[2]) * 0.85).round(); 3];
            }
            [rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, alpha(tile)]
        }
    }
}

/// A Windows icon file holding the icon at the sizes the tray picks from. Each size is a 32-bit bitmap, the form
/// every Windows version reads, so no PNG encoder is needed.
pub fn ico(sizes: &[u32], grey: bool) -> Vec<u8> {
    let look = if grey { Look::Grey } else { Look::Colour };
    let images: Vec<(u32, Vec<u8>)> =
        sizes.iter().map(|&s| (s.clamp(1, 256), dib(&draw(s.clamp(1, 256), look)))).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend_from_slice(&data);
    }
    out
}

/// One bitmap as an icon holds it: a header, the pixels bottom row first as blue, green, red, alpha, and an empty
/// mask (the alpha channel does the work).
fn dib(p: &Picture) -> Vec<u8> {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut out = Vec::with_capacity(40 + w * h * 4 + h * w.div_ceil(32) * 4);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&((h * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for y in (0..h).rev() {
        for x in 0..w {
            let [r, g, b, a] = [0, 1, 2, 3].map(|i| p.rgba[(y * w + x) * 4 + i]);
            out.extend_from_slice(&[b, g, r, a]);
        }
    }
    out.resize(out.len() + h * w.div_ceil(32) * 4, 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &Picture, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.width + x) * 4) as usize;
        [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2], p.rgba[i + 3]]
    }

    #[test]
    fn the_picture_is_the_size_asked_with_clear_corners() {
        let p = draw(64, Look::Colour);
        assert_eq!((p.width, p.height, p.rgba.len()), (64, 64, 64 * 64 * 4));
        assert_eq!(at(&p, 0, 0)[3], 0);
        assert_eq!(at(&p, 63, 63)[3], 0);
        assert_eq!(at(&p, 32, 8)[3], 255, "inside the tile");
    }

    #[test]
    fn the_mark_is_white_in_colour() {
        assert_eq!(&at(&draw(64, Look::Colour), 28, 32)[..3], &[255, 255, 255]);
    }

    #[test]
    fn grey_has_no_colour_and_colour_has() {
        let g = draw(32, Look::Grey);
        assert!(g.rgba.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]));
        let c = draw(32, Look::Colour);
        assert!(c.rgba.chunks(4).any(|p| p[0] != p[2]));
    }

    #[test]
    fn the_template_is_black_with_only_alpha_changing() {
        let t = draw(44, Look::Template { faint: false });
        assert!(t.rgba.chunks(4).all(|p| p[..3] == [0, 0, 0]));
        let max = t.rgba.chunks(4).map(|p| p[3]).max();
        assert_eq!(max, Some(255));
        let faint = draw(44, Look::Template { faint: true });
        let max = faint.rgba.chunks(4).map(|p| p[3]).max();
        assert!(max.is_some_and(|m| (100..=120).contains(&m)), "{max:?}");
        // The inside of the tile is clear, so the bar shows through.
        assert_eq!(at(&t, 14, 8)[3], 0);
    }

    #[test]
    fn the_look_follows_the_state_and_the_platform() {
        assert_eq!(Look::of(true, false), Look::Colour);
        assert_eq!(Look::of(false, false), Look::Grey);
        assert_eq!(Look::of(true, true), Look::Template { faint: false });
        assert_eq!(Look::of(false, true), Look::Template { faint: true });
    }

    #[test]
    fn the_icon_file_lists_each_size_and_points_at_its_data() {
        let file = ico(&[16, 32, 256], false);
        assert_eq!(&file[..6], &[0, 0, 1, 0, 3, 0]);
        let entry = |i: usize| &file[6 + 16 * i..6 + 16 * (i + 1)];
        assert_eq!((entry(0)[0], entry(1)[0], entry(2)[0]), (16, 32, 0), "256 is written as 0");
        let (len, at) = {
            let e = entry(1);
            (
                u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize,
                u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize,
            )
        };
        assert_eq!(&file[at..at + 4], &40u32.to_le_bytes());
        assert_eq!(len, 40 + 32 * 32 * 4 + 32 * 4);
        let last = entry(2);
        let end = u32::from_le_bytes([last[12], last[13], last[14], last[15]]) as usize
            + u32::from_le_bytes([last[8], last[9], last[10], last[11]]) as usize;
        assert_eq!(end, file.len());
    }
}
