// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::io::{BufRead, Cursor, Seek, SeekFrom};

use image::{DynamicImage, ImageEncoder, ImageReader, Limits};

use crate::{PictureError, PictureKind, sniff};

/// The largest picture an upload or a picture from the web may be, in pixels: big enough for any poster or
/// backdrop, small enough to decode on a modest machine.
pub const MAX_ART_PIXELS: u64 = 25_000_000;

/// A picture bigger than this is not shrunk: decoding it could take all the memory a small machine has.
pub const MAX_THUMB_SOURCE_PIXELS: u64 = 16 << 20;

/// The most bytes of a picture that are read to be kept (a download, an upload).
pub const MAX_PICTURE_BYTES: usize = 20 << 20;

/// The side of the widest picture any decoder is allowed to start on (a hostile header can claim far more).
const MAX_SIDE: u32 = 16_384;

/// What a picture's header says, read without decoding it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The kind, by the bytes.
    pub kind: PictureKind,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Header {
    /// Width times height.
    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

fn limits(max_pixels: u64) -> Limits {
    let mut l = Limits::default();
    l.max_image_width = Some(MAX_SIDE);
    l.max_image_height = Some(MAX_SIDE);
    // A decoded picture is four bytes a pixel at most, and one working copy of it besides.
    l.max_alloc = Some(max_pixels.saturating_mul(8).min(u64::from(u32::MAX)));
    l
}

fn reader<R: BufRead + Seek>(mut r: R) -> Result<(ImageReader<R>, PictureKind), PictureError> {
    let mut head = [0u8; 32];
    let mut n = 0;
    while n < head.len() {
        match r.read(&mut head[n..])? {
            0 => break,
            k => n += k,
        }
    }
    r.seek(SeekFrom::Start(0))?;
    let kind = sniff(&head[..n]).ok_or(PictureError::NotAPicture)?;
    let format = kind.format().ok_or(PictureError::NotAPicture)?;
    Ok((ImageReader::with_format(r, format), kind))
}

/// Reads a picture's size from its header, by its bytes and never its name. A kind that is recognised but not
/// decoded here (BMP, AVIF) is [`PictureError::NotAPicture`] too: only a picture that can be decoded is shrunk.
pub fn read_header<R: BufRead + Seek>(r: R) -> Result<Header, PictureError> {
    let (mut rd, kind) = reader(r)?;
    rd.limits(limits(MAX_ART_PIXELS));
    let (width, height) = rd.into_dimensions().map_err(|e| PictureError::Decode(e.to_string()))?;
    Ok(Header { kind, width, height })
}

/// Decodes a picture, first frame only (an animated PNG named .jpg is read as the PNG it is). The header is
/// checked against `max_pixels` before any pixel is, and the decoder runs under limits of its own, so a header that
/// lies cannot cost more memory than the limit.
pub fn decode<R: BufRead + Seek>(mut r: R, max_pixels: u64) -> Result<DynamicImage, PictureError> {
    let (mut probe, _) = reader(&mut r)?;
    probe.limits(limits(max_pixels));
    let (w, h) = probe.into_dimensions().map_err(|e| PictureError::Decode(e.to_string()))?;
    if u64::from(w) * u64::from(h) > max_pixels {
        return Err(PictureError::TooManyPixels(max_pixels / 1_000_000));
    }
    r.seek(SeekFrom::Start(0))?;
    let (mut rd, _) = reader(r)?;
    rd.limits(limits(max_pixels));
    rd.decode().map_err(|e| PictureError::Decode(e.to_string()))
}

/// Reads an uploaded or fetched picture and writes it again from its pixels, so nothing but the picture survives:
/// no location or camera details, no trailing data. A picture with see-through parts (a logo) becomes a PNG, which
/// keeps them; anything else a JPEG, which keeps a large photo small. Returns the bytes and their extension.
pub fn clean_picture(bytes: &[u8]) -> Result<(Vec<u8>, &'static str), PictureError> {
    if crate::picture_ext(bytes).is_none() {
        return Err(PictureError::NotAPicture);
    }
    let kind = sniff(bytes).ok_or(PictureError::NotAPicture)?;
    let img = decode(Cursor::new(bytes), MAX_ART_PIXELS)?;
    let mut out = Vec::new();
    if kind == PictureKind::Jpeg || is_opaque(&img) {
        let rgb = img.into_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
            .write_image(rgb.as_raw(), rgb.width(), rgb.height(), image::ExtendedColorType::Rgb8)
            .map_err(|e| PictureError::Encode(e.to_string()))?;
        Ok((out, ".jpg"))
    } else {
        let rgba = img.into_rgba8();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(rgba.as_raw(), rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
            .map_err(|e| PictureError::Encode(e.to_string()))?;
        Ok((out, ".png"))
    }
}

/// Nothing in the picture can be seen through.
pub(crate) fn is_opaque(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return true;
    }
    match img {
        DynamicImage::ImageRgba8(i) => i.pixels().all(|p| p.0[3] == 255),
        DynamicImage::ImageLumaA8(i) => i.pixels().all(|p| p.0[1] == 255),
        _ => false,
    }
}

#[cfg(test)]
pub(crate) mod test_pictures {
    use image::{ImageEncoder, RgbImage, RgbaImage};

    pub fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 120]));
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
            .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
            .unwrap();
        out
    }

    pub fn png_rgba(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img = RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x % 251) as u8, (y % 241) as u8, 120, alpha]));
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .unwrap();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_pictures::*;
    use super::*;

    #[test]
    fn header_by_bytes_not_by_name() {
        let h = read_header(Cursor::new(png_rgba(30, 20, 255))).unwrap();
        assert_eq!((h.kind, h.width, h.height), (PictureKind::Png, 30, 20));
        assert!(matches!(read_header(Cursor::new(b"%PDF-1.7 not a picture".to_vec())), Err(PictureError::NotAPicture)));
        // Recognised, never decoded here.
        let bmp = b"BM\x36\0\0\0\0\0\0\0\x36\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        assert!(read_header(Cursor::new(bmp)).is_err());
    }

    #[test]
    fn too_many_pixels_is_refused_before_decoding() {
        let big = jpeg(400, 300);
        assert!(matches!(decode(Cursor::new(&big), 100_000), Err(PictureError::TooManyPixels(_))));
        assert!(decode(Cursor::new(&big), 1_000_000).is_ok());
    }

    #[test]
    fn a_hostile_header_cannot_start_a_decoder() {
        // A PNG whose header claims 60000 x 60000.
        let mut p = png_rgba(4, 4, 255);
        p[16..20].copy_from_slice(&60_000u32.to_be_bytes());
        p[20..24].copy_from_slice(&60_000u32.to_be_bytes());
        assert!(decode(Cursor::new(&p), MAX_ART_PIXELS).is_err());
    }

    #[test]
    fn a_picture_that_is_cut_short_is_an_error_not_a_panic() {
        let j = jpeg(64, 64);
        assert!(decode(Cursor::new(&j[..20]), MAX_ART_PIXELS).is_err());
    }

    #[test]
    fn cleaning_keeps_see_through_parts_as_png_and_the_rest_as_jpeg() {
        let (b, ext) = clean_picture(&png_rgba(20, 20, 128)).unwrap();
        assert_eq!(ext, ".png");
        assert_eq!(crate::sniff(&b), Some(PictureKind::Png));
        let (b, ext) = clean_picture(&png_rgba(20, 20, 255)).unwrap();
        assert_eq!((ext, crate::sniff(&b)), (".jpg", Some(PictureKind::Jpeg)));
        let (_, ext) = clean_picture(&jpeg(20, 20)).unwrap();
        assert_eq!(ext, ".jpg");
        assert!(matches!(clean_picture(b"<html></html>"), Err(PictureError::NotAPicture)));
    }

    #[test]
    fn nothing_but_pixels_survives_cleaning() {
        let mut j = jpeg(20, 20);
        j.extend_from_slice(b"SECRET-TRAILING-DATA");
        let (b, _) = clean_picture(&j).unwrap();
        assert!(!b.windows(6).any(|w| w == b"SECRET"));
    }
}
