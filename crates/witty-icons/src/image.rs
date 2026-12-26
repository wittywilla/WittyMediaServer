// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pixels and the picture formats: PNG, ICO, ICNS, BMP and JPEG, written the way Go's image libraries wrote them, so
//! the pictures decode to the same pixels.

use crate::art::Colour;
use crate::jpeg;

/// A picture: 8-bit red, green, blue and alpha (premultiplied) for each pixel, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rgba {
    pub w: usize,
    pub h: usize,
    pub pix: Vec<u8>,
}

impl Rgba {
    pub(crate) fn new(w: usize, h: usize) -> Rgba {
        Rgba { w, h, pix: vec![0; w * h * 4] }
    }

    pub(crate) fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        [self.pix[i], self.pix[i + 1], self.pix[i + 2], self.pix[i + 3]]
    }

    /// Every pixel set to an opaque colour.
    fn fill(&mut self, c: Colour) {
        for p in self.pix.as_chunks_mut::<4>().0 {
            p.copy_from_slice(&[c.r, c.g, c.b, 255]);
        }
    }

    /// Puts `src` on top at (`x`, `y`), the way Go's `draw.Over` does.
    pub(crate) fn draw_over(&mut self, src: &Rgba, x: i64, y: i64) {
        const M: u32 = 0xffff;
        for sy in 0..src.h {
            let dy = y + sy as i64;
            if dy < 0 || dy >= self.h as i64 {
                continue;
            }
            for sx in 0..src.w {
                let dx = x + sx as i64;
                if dx < 0 || dx >= self.w as i64 {
                    continue;
                }
                let s = &src.pix[(sy * src.w + sx) * 4..][..4];
                let (sr, sg, sb, sa) = (
                    u32::from(s[0]) * 0x101,
                    u32::from(s[1]) * 0x101,
                    u32::from(s[2]) * 0x101,
                    u32::from(s[3]) * 0x101,
                );
                let a = (M - sa) * 0x101;
                let i = (dy as usize * self.w + dx as usize) * 4;
                let d = &mut self.pix[i..i + 4];
                d[0] = ((u32::from(d[0]) * a / M + sr) >> 8) as u8;
                d[1] = ((u32::from(d[1]) * a / M + sg) >> 8) as u8;
                d[2] = ((u32::from(d[2]) * a / M + sb) >> 8) as u8;
                d[3] = ((u32::from(d[3]) * a / M + sa) >> 8) as u8;
            }
        }
    }

    /// Puts `src` at (`x`, `y`), replacing what was there.
    pub(crate) fn draw_src(&mut self, src: &Rgba, x: usize, y: usize) {
        for sy in 0..src.h.min(self.h.saturating_sub(y)) {
            let n = src.w.min(self.w.saturating_sub(x)) * 4;
            let from = sy * src.w * 4;
            let to = ((y + sy) * self.w + x) * 4;
            self.pix[to..to + n].copy_from_slice(&src.pix[from..from + n]);
        }
    }

    fn is_opaque(&self) -> bool {
        self.pix.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
    }
}

/// `img` over a solid colour: for formats and stores that refuse transparency (the App Store's icon, BMPs).
pub(crate) fn opaque(img: &Rgba, under: Colour) -> Rgba {
    let mut out = Rgba::new(img.w, img.h);
    out.fill(under);
    out.draw_over(img, 0, 0);
    out
}

/// Writes the picture as a PNG, with the colours not premultiplied, as Go's encoder writes them.
pub(crate) fn encode_png(img: &Rgba) -> Vec<u8> {
    let opaque = img.is_opaque();
    let mut raw = Vec::with_capacity(img.pix.len());
    for p in img.pix.as_chunks::<4>().0 {
        if opaque {
            raw.extend_from_slice(&p[..3]);
        } else if p[3] == 0 {
            raw.extend_from_slice(&[0, 0, 0, 0]);
        } else if p[3] == 255 {
            raw.extend_from_slice(p);
        } else {
            const M: u32 = 0x101 * 0xffff;
            let a = u32::from(p[3]) * 0x101;
            raw.push(((u32::from(p[0]).wrapping_mul(M) / a) >> 8) as u8);
            raw.push(((u32::from(p[1]).wrapping_mul(M) / a) >> 8) as u8);
            raw.push(((u32::from(p[2]).wrapping_mul(M) / a) >> 8) as u8);
            raw.push(p[3]);
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.w as u32, img.h as u32);
        enc.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        enc.set_filter(png::Filter::Adaptive);
        // Writing into a Vec cannot fail, and a picture of the wrong size is a bug that shows up in every test.
        if let Ok(mut w) = enc.write_header() {
            let _ = w.write_image_data(&raw);
        }
    }
    out
}

/// A PNG's pixels as 8-bit RGBA, with the colours not premultiplied, or `None` if it is not a PNG this tool could write.
pub(crate) fn decode_png(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => {
            buf.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        png::ColorType::Indexed => return None,
    };
    Some((info.width, info.height, rgba))
}

/// A Windows icon holding one PNG frame for each size. (PNG inside ICO works from Vista on and is what the Windows
/// tray and installers take.)
pub(crate) fn ico(sizes: &[usize], draw: &dyn Fn(usize) -> Rgba) -> Vec<u8> {
    let frames: Vec<Vec<u8>> = sizes.iter().map(|&s| encode_png(&draw(s))).collect();
    let mut b = Vec::new();
    for v in [0_u16, 1, sizes.len() as u16] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    let mut offset = 6 + 16 * sizes.len();
    for (i, &s) in sizes.iter().enumerate() {
        let d = if s >= 256 { 0 } else { s as u8 };
        b.extend_from_slice(&[d, d, 0, 0]);
        b.extend_from_slice(&1_u16.to_le_bytes());
        b.extend_from_slice(&32_u16.to_le_bytes());
        b.extend_from_slice(&(frames[i].len() as u32).to_le_bytes());
        b.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += frames[i].len();
    }
    for f in &frames {
        b.extend_from_slice(f);
    }
    b
}

/// The sizes Windows asks an icon for (shell, taskbar, tray, Explorer views).
pub(crate) const WINDOWS_SIZES: [usize; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

/// A macOS icon file with every size macOS picks from, each a PNG.
pub(crate) fn icns(draw: &dyn Fn(usize) -> Vec<u8>) -> Vec<u8> {
    const ENTRIES: [(&str, usize); 11] = [
        ("icp4", 16),
        ("icp5", 32),
        ("icp6", 48),
        ("ic07", 128),
        ("ic08", 256),
        ("ic09", 512),
        ("ic10", 1024),
        ("ic11", 32),
        ("ic12", 64),
        ("ic13", 256),
        ("ic14", 512),
    ];
    let mut cache: Vec<(usize, Vec<u8>)> = Vec::new();
    let mut body = Vec::new();
    for (kind, px) in ENTRIES {
        let at = match cache.iter().position(|(p, _)| *p == px) {
            Some(i) => i,
            None => {
                cache.push((px, draw(px)));
                cache.len() - 1
            }
        };
        let data = &cache[at].1;
        body.extend_from_slice(kind.as_bytes());
        body.extend_from_slice(&((8 + data.len()) as u32).to_be_bytes());
        body.extend_from_slice(data);
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&((8 + body.len()) as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// The 24-bit, bottom-up bitmap Windows Installer and NSIS take for wizard pictures.
pub(crate) fn bmp(img: &Rgba) -> Vec<u8> {
    let img = opaque(img, Colour::hex("#ffffff"));
    let (w, h) = (img.w, img.h);
    let stride = (w * 3 + 3) & !3;
    let mut out = b"BM".to_vec();
    for v in [(54 + stride * h) as u32, 0, 54, 40] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&24_u16.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&((stride * h) as u32).to_le_bytes());
    out.extend_from_slice(&2835_i32.to_le_bytes());
    out.extend_from_slice(&2835_i32.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    let mut row = vec![0_u8; stride];
    for y in (0..h).rev() {
        for x in 0..w {
            let c = img.at(x, y);
            row[x * 3] = c[2];
            row[x * 3 + 1] = c[1];
            row[x * 3 + 2] = c[0];
        }
        out.extend_from_slice(&row);
    }
    out
}

/// A picture with no transparency (the big backdrops, where PNG would be megabytes).
pub(crate) fn encode_jpeg(img: &Rgba) -> Vec<u8> {
    jpeg::encode(&opaque(img, Colour::hex("#000000")), 90)
}
