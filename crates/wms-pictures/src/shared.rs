// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A picture to hand to someone outside: always written again from its pixels, so nothing the camera or the phone
//! wrote down about it (where, when, with what) goes with it.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use image::{DynamicImage, ImageDecoder, ImageEncoder};

use crate::cache::{touch_if_old, write_atomic};
use crate::thumbs::shrink;
use crate::{PictureError, Rounding, Slots, fit_width, read_header, small_copy_name, snap_width};

/// The widest copy handed out.
pub const SHARED_MAX_WIDTH: u32 = 1920;

/// The largest picture that is opened to be copied: a 50 megapixel camera's, decoded one at a time.
pub const MAX_SHARED_SOURCE_PIXELS: u64 = 52_000_000;

/// The JPEG quality of the copy.
const QUALITY: u8 = 85;

/// The width a copy is made at for an ask: one of the fixed widths, never more than [`SHARED_MAX_WIDTH`]. Anything
/// that is no width gets the widest.
pub fn shared_width(ask: Option<i64>) -> u32 {
    match ask.and_then(|w| u32::try_from(w).ok()) {
        Some(w) if (1..SHARED_MAX_WIDTH).contains(&w) => snap_width(w, Rounding::Up).min(SHARED_MAX_WIDTH),
        _ => SHARED_MAX_WIDTH,
    }
}

/// A JPEG copy of a picture at most `width` wide, upright, holding the pixels and nothing else, kept in
/// `images_dir`. Call from a thread that may block.
pub fn shared_copy(source: &Path, images_dir: &Path, width: u32, slots: &Slots) -> Result<PathBuf, PictureError> {
    shared_copy_from(source, source, images_dir, width, 0, slots)
}

/// As [`shared_copy`], with the pixels read from `readable`: what FFmpeg made of a source this crate can't read. It is
/// written again all the same, since FFmpeg may carry over what the camera noted. `turn` turns it that many degrees
/// clockwise (0, 90, 180 or 270).
pub fn shared_copy_from(
    source: &Path,
    readable: &Path,
    images_dir: &Path,
    width: u32,
    turn: u32,
    slots: &Slots,
) -> Result<PathBuf, PictureError> {
    let meta = fs::metadata(source)?;
    let mut key = format!("shared:{}|{}", source.display(), meta.len());
    if turn != 0 {
        key.push_str(&format!("|r{turn}"));
    }
    let name = small_copy_name(&key, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), width);
    let out = images_dir.join(name);
    if fs::metadata(&out).is_ok_and(|m| m.is_file() && m.len() > 0) {
        touch_if_old(&out);
        return Ok(out);
    }
    let _turn = slots.take();
    let picture = turned(upright(readable)?, turn);
    let width = width.min(picture.width());
    write_jpeg(&out, picture, width)?;
    Ok(out)
}

/// A JPEG copy of a picture turned by `turn` degrees clockwise (90, 180 or 270) from how it is meant to be seen, no
/// wider than `ask_width` and no taller than `ask_height` of the turned picture. Kept in `images_dir`; the source is
/// left as it is. Call from a thread that may block.
pub fn turned_copy(
    source: &Path,
    images_dir: &Path,
    turn: u32,
    ask_width: Option<u32>,
    ask_height: Option<u32>,
    slots: &Slots,
) -> Result<PathBuf, PictureError> {
    let meta = fs::metadata(source)?;
    let key = format!("turned:{}|{}|r{turn}|{ask_width:?}x{ask_height:?}", source.display(), meta.len());
    let out = images_dir.join(small_copy_name(&key, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), 0));
    if fs::metadata(&out).is_ok_and(|m| m.is_file() && m.len() > 0) {
        touch_if_old(&out);
        return Ok(out);
    }
    let _turn = slots.take();
    let picture = turned(upright(source)?, turn);
    let width = fit_width(picture.width(), picture.height(), ask_width, ask_height)
        .unwrap_or(picture.width())
        .min(picture.width());
    write_jpeg(&out, picture, width)?;
    Ok(out)
}

/// The picture of a file, the right way up as the camera noted it. Too big is refused before a pixel is read.
pub(crate) fn upright(readable: &Path) -> Result<DynamicImage, PictureError> {
    Ok(upright_from(BufReader::new(File::open(readable)?))?.0)
}

/// The same from anything that can be read, with how the picture itself said it was held.
pub(crate) fn upright_from<R: BufRead + Seek>(
    mut file: R,
) -> Result<(DynamicImage, image::metadata::Orientation), PictureError> {
    // By the bytes, never the name.
    let header = read_header(&mut file)?;
    if header.pixels() > MAX_SHARED_SOURCE_PIXELS {
        return Err(PictureError::TooManyPixels(MAX_SHARED_SOURCE_PIXELS / 1_000_000));
    }
    file.seek(SeekFrom::Start(0))?;
    let format = header.kind.format().ok_or(PictureError::NotAPicture)?;
    let mut reader = image::ImageReader::with_format(file, format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_SHARED_SOURCE_PIXELS * 8);
    reader.limits(limits);
    let damaged = |e: image::ImageError| PictureError::Decode(e.to_string());
    let mut decoder = reader.into_decoder().map_err(damaged)?;
    // Which way up it was held is in what gets left behind, so it is turned first.
    let orientation = decoder.orientation().map_err(damaged)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(damaged)?;
    picture.apply_orientation(orientation);
    Ok((picture, orientation))
}

pub(crate) fn turned(picture: DynamicImage, turn: u32) -> DynamicImage {
    match turn % 360 {
        90 => picture.rotate90(),
        180 => picture.rotate180(),
        270 => picture.rotate270(),
        _ => picture,
    }
}

pub(crate) fn write_jpeg(out: &Path, picture: DynamicImage, width: u32) -> Result<(), PictureError> {
    let small = shrink(picture, width);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .write_image(small.as_raw(), small.width(), small.height(), image::ExtendedColorType::Rgb8)
        .map_err(|e| PictureError::Encode(e.to_string()))?;
    write_atomic(out, &jpeg)?;
    Ok(())
}

/// The ways to have FFmpeg write a picture this crate can't read to `out` as a JPEG, upright and no wider than `width`:
/// each is a whole set of arguments, to be tried in order until one works. Empty for a file that is no such picture.
pub fn foreign_reads(source: &Path, out: &Path, width: u32) -> Vec<Vec<String>> {
    let fit = format!("scale='min({width},iw)':-2,format=yuvj444p");
    let joined = format!("[0:g:0]{fit}[whole]");
    let way = |input: &[&str], pick: &[&str]| -> Vec<String> {
        let (from, to) = (source.to_string_lossy(), out.to_string_lossy());
        let start = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-protocol_whitelist", "file"];
        let end = ["-an", "-sn", "-frames:v", "1", "-q:v", "2", "-update", "1", &*to];
        [&start[..], input, &["-i", &*from], pick, &end].concat().into_iter().map(str::to_owned).collect()
    };
    let mut ways = Vec::new();
    for input in foreign_inputs(source) {
        // A phone stores a photo as tiles, which FFmpeg joins only when the whole is asked for by its group. A picture
        // of one piece has no group.
        if input.contains(&"mov") {
            ways.push(way(input, &["-filter_complex", &joined, "-map", "[whole]"]));
        }
        ways.push(way(input, &["-vf", &fit]));
    }
    ways
}

/// How FFmpeg is to read a picture this crate can't: its input arguments, by what the file's first bytes say, each to be
/// tried in order. None for anything else: a file that only calls itself a picture could send FFmpeg to other files.
fn foreign_inputs(source: &Path) -> &'static [&'static [&'static str]] {
    // A JPEG XL that moves has a reader of its own, which refuses one that doesn't.
    const JPEG_XL: &[&[&str]] = &[&["-f", "jpegxl_pipe"], &["-f", "jpegxl_anim"]];
    let mut head = [0u8; 12];
    let read = File::open(source).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head));
    if read.is_err() {
        return &[];
    }
    match &head {
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] => {
            let known = [b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1", b"avif", b"avis"];
            if known.contains(&brand) { &[&["-f", "mov"]] } else { &[] }
        }
        [b'I', b'I', b'*', 0, ..] | [b'M', b'M', 0, b'*', ..] => &[&["-f", "image2", "-c:v", "tiff"]],
        [0xFF, 0x0A, ..] | [0, 0, 0, 12, b'J', b'X', b'L', b' ', 13, 10, 0x87, 10] => JPEG_XL,
        // Read at half its size: only one too large for this crate comes here.
        [0xFF, 0xD8, 0xFF, ..] => &[&["-f", "image2", "-c:v", "mjpeg", "-lowres", "1"]],
        _ => &[],
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod turn_tests {
    use super::*;

    #[test]
    fn a_phones_photo_is_asked_for_whole_and_then_as_one_piece() {
        let dir = tempfile::tempdir().unwrap();
        let (source, out) = (dir.path().join("a.heic"), dir.path().join("a.jpg"));
        fs::write(&source, b"\0\0\0\x18ftypheic\0\0\0\0").unwrap();
        let ways = foreign_reads(&source, &out, 2048);
        assert_eq!(ways.len(), 2);
        assert!(ways[0].iter().any(|a| a.starts_with("[0:g:0]")) && !ways[0].contains(&"-vf".to_owned()));
        assert!(ways[1].contains(&"-vf".to_owned()) && !ways[1].contains(&"-map".to_owned()));
        // JPEG XL, bare and in its box, may move or not.
        for start in [&b"\xFF\x0A\xF8\xBE\x01\0\x2D\x88\x02\0\x68\xD7"[..], b"\0\0\0\x0CJXL \r\n\x87\n"] {
            fs::write(&source, start).unwrap();
            assert_eq!(foreign_reads(&source, &out, 2048).len(), 2);
        }
        fs::write(&source, b"#EXTM3U\nhttp://example.com/").unwrap();
        assert!(foreign_reads(&source, &out, 2048).is_empty(), "a file that only calls itself a picture");
    }

    #[test]
    fn a_turned_copy_changes_shape_and_leaves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("wide.png");
        image::RgbImage::new(8, 4).save(&source).unwrap();
        let before = fs::read(&source).unwrap();
        let slots = Slots::new(1);
        let made = turned_copy(&source, dir.path(), 90, None, None, &slots).unwrap();
        assert_eq!(image::image_dimensions(made).unwrap(), (4, 8));
        let small = turned_copy(&source, dir.path(), 180, Some(4), None, &slots).unwrap();
        assert_eq!(image::image_dimensions(small).unwrap(), (4, 2));
        assert_eq!(fs::read(&source).unwrap(), before);
    }
}
