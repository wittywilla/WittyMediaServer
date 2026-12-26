// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures without what a camera or a program wrote into them: where and when a photo was taken, with what, by whom.
//! What a picture needs to look right stays: its colour profile, its size on paper, its movement.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use img_parts::jpeg::{Jpeg, markers};
use img_parts::png::Png;
use img_parts::riff::{RiffChunk, RiffContent};
use img_parts::webp::{CHUNK_VP8X, WebP};

/// PNG chunks that say how to show the picture. Every other one that may be left out is.
const PNG_KEPT: [&[u8; 4]; 15] = [
    b"iCCP", b"sRGB", b"gAMA", b"cHRM", b"cICP", b"mDCV", b"cLLI", b"sBIT", b"tRNS", b"bKGD", b"hIST", b"pHYs",
    b"acTL", b"fcTL", b"fdAT",
];
/// The same for WebP.
const WEBP_KEPT: [&[u8; 4]; 7] = [b"VP8 ", b"VP8L", b"VP8X", b"ALPH", b"ANIM", b"ANMF", b"ICCP"];
/// The bits of a WebP's header that say it has EXIF and XMP.
const WEBP_NOTES: u8 = 0b0000_1100;

const DAMAGED: &str = "not a picture that can be read";

/// Where a JPEG ends. Phones put a second picture or a film after it, with notes of their own.
fn jpeg_end(data: &[u8]) -> usize {
    let mut at = 2;
    while let (Some(&a), Some(&b)) = (data.get(at), data.get(at + 1)) {
        at += match (a, b) {
            (markers::P, markers::EOI) => return at + 2,
            (markers::P, markers::P) => 1,
            // Inside the picture's own data, or a mark without a length.
            (markers::P, markers::Z | 0x01 | markers::RST0..=markers::SOI) => 2,
            (markers::P, _) => {
                2 + data.get(at + 2..at + 4).map_or(0, |l| usize::from(u16::from_be_bytes([l[0], l[1]])))
            }
            _ => 1,
        };
    }
    data.len()
}

/// The picture turned the way it was held, for the note that says so is taken out; none when it stands upright.
fn upright(data: &[u8], format: ImageFormat) -> image::ImageResult<Option<Vec<u8>>> {
    let mut decoder = ImageReader::with_format(Cursor::new(data), format).into_decoder()?;
    let held = decoder.orientation()?;
    if held == Orientation::NoTransforms {
        return Ok(None);
    }
    let profile = decoder.icc_profile()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(held);
    let mut out = Vec::new();
    fn write(mut to: impl ImageEncoder, picture: &DynamicImage, icc: Option<Vec<u8>>) -> image::ImageResult<()> {
        if let Some(icc) = icc {
            // Every encoder here takes one.
            let _ = to.set_icc_profile(icc);
        }
        picture.write_with_encoder(to)
    }
    match format {
        ImageFormat::Jpeg => write(JpegEncoder::new_with_quality(&mut out, 92), &picture, profile)?,
        ImageFormat::Png => write(PngEncoder::new(&mut out), &picture, profile)?,
        _ if picture.color().has_alpha() => {
            write(WebPEncoder::new_lossless(&mut out), &picture.into_rgba8().into(), profile)?;
        }
        _ => write(WebPEncoder::new_lossless(&mut out), &picture.into_rgb8().into(), profile)?,
    }
    Ok(Some(out))
}

/// A JPEG, PNG or WebP picture without EXIF, XMP, comments and anything else that isn't the picture, the right way up.
/// One that has none of it keeps its bytes. Check its size first ([`crate::archive::check_member`]): a turned one is
/// unpacked.
pub fn clean(data: Vec<u8>) -> Result<Vec<u8>, String> {
    let format = image::guess_format(&data).map_err(|_| DAMAGED)?;
    let data = upright(&data, format).map_err(|_| DAMAGED)?.unwrap_or(data);
    let out = match format {
        ImageFormat::Jpeg => {
            let end = jpeg_end(&data);
            let mut p = Jpeg::from_bytes(data[..end].to_vec().into()).map_err(|_| DAMAGED)?;
            p.segments_mut().retain(|s| match s.marker() {
                markers::APP0 => s.contents().starts_with(b"JFIF\0"),
                markers::APP2 => s.contents().starts_with(b"ICC_PROFILE\0"),
                markers::APP14 => s.contents().starts_with(b"Adobe"),
                markers::APP1..=markers::APP15 | markers::COM => false,
                _ => true,
            });
            p.encoder().bytes()
        }
        ImageFormat::Png => {
            let mut p = Png::from_bytes(data.clone().into()).map_err(|_| DAMAGED)?;
            // A capital first letter: the picture can't be shown without it.
            p.chunks_mut().retain(|c| c.kind()[0].is_ascii_uppercase() || PNG_KEPT.contains(&&c.kind()));
            p.encoder().bytes()
        }
        ImageFormat::WebP => {
            let mut p = WebP::from_bytes(data.clone().into()).map_err(|_| DAMAGED)?;
            p.chunks_mut().retain(|c| WEBP_KEPT.contains(&&c.id()));
            for c in p.chunks_mut().iter_mut().filter(|c| c.id() == CHUNK_VP8X) {
                if let Some([flags, rest @ ..]) = c.content().data().map(|d| d.as_ref()) {
                    let head = [&[flags & !WEBP_NOTES], rest].concat();
                    *c = RiffChunk::new(CHUNK_VP8X, RiffContent::Data(head.into()));
                }
            }
            p.encoder().bytes()
        }
        _ => return Err("pictures have to be .jpg, .png or .webp".into()),
    };
    Ok(if out == data { data } else { out.to_vec() })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"SOMEWHERE";

    fn has(data: &[u8], what: &[u8]) -> bool {
        data.windows(what.len()).any(|w| w == what)
    }

    fn drawn(format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbImage::from_fn(8, 4, |x, _| image::Rgb([x as u8 * 30, 9, 9])).write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    /// EXIF that says how the picture was held, and a secret.
    fn exif(held: u8) -> Vec<u8> {
        let mut t = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
        t.extend_from_slice(&[held, 0, 0, 0, 0, 0, 0]);
        t.extend_from_slice(SECRET);
        t
    }

    fn noted(format: ImageFormat, held: u8) -> Vec<u8> {
        let (plain, notes) = (drawn(format), exif(held));
        use img_parts::{ImageEXIF, jpeg::JpegSegment, png::PngChunk};
        match format {
            ImageFormat::Jpeg => {
                let mut p = Jpeg::from_bytes(plain.into()).unwrap();
                p.set_exif(Some(notes.into()));
                p.segments_mut().insert(1, JpegSegment::new_with_contents(markers::COM, SECRET.into()));
                // A second picture after the end, as phones do.
                [p.encoder().bytes().as_ref(), SECRET].concat()
            }
            ImageFormat::Png => {
                let mut p = Png::from_bytes(plain.into()).unwrap();
                p.set_exif(Some(notes.into()));
                p.chunks_mut().insert(1, PngChunk::new(*b"tEXt", SECRET.into()));
                p.encoder().bytes().to_vec()
            }
            _ => {
                let mut p = WebP::from_bytes(plain.into()).unwrap();
                p.set_exif(Some(notes.into()));
                p.chunks_mut().push(RiffChunk::new(*b"XMP ", RiffContent::Data(SECRET.into())));
                p.encoder().bytes().to_vec()
            }
        }
    }

    #[test]
    fn notes_go_and_the_picture_stays() {
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
            let plain = drawn(format);
            assert_eq!(clean(plain.clone()).unwrap(), plain, "{format:?}: a clean one keeps its bytes");
            let before = noted(format, 1);
            assert!(has(&before, SECRET));
            let after = clean(before).unwrap();
            assert!(!has(&after, SECRET), "{format:?}");
            let see = |d: &[u8]| image::load_from_memory_with_format(d, format).unwrap();
            assert_eq!(see(&after), see(&plain), "{format:?}");
            assert_eq!(clean(after.clone()).unwrap(), after, "{format:?}: once is enough");
            // Held sideways: turned, for the note that said so is gone.
            let turned = clean(noted(format, 6)).unwrap();
            assert!(!has(&turned, SECRET));
            assert_eq!((see(&turned).width(), see(&turned).height()), (4, 8), "{format:?}");
        }
    }

    #[test]
    fn damaged_pictures_are_refused_or_cleaned_never_worse() {
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
            let whole = noted(format, 6);
            let name = format!("images/a.{}", format.extensions_str()[0]);
            for i in 0..whole.len() {
                let _ = crate::archive::cleaned_member(&name, whole[..i].to_vec());
                let mut bent = whole.clone();
                bent[i] ^= 0xFF;
                let _ = crate::archive::cleaned_member(&name, bent);
            }
        }
    }
}
