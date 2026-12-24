// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A photo's own picture: the photo itself, small and upright, written again from its pixels so that nothing the camera
//! noted goes with it. A camera's RAW file is shown by the picture the camera put inside it.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::frames::FrameRunner;
use crate::shared::{MAX_SHARED_SOURCE_PIXELS, turned, upright, upright_from, write_jpeg};
use crate::{PictureError, SHARED_MAX_WIDTH, fit_width, foreign_input, read_header};

/// The most of a file that is searched for pictures inside it.
const MAX_SEARCHED: u64 = 256 << 20;
/// The most places in a file that are looked at as the start of a picture.
const MAX_STARTS: usize = 512;

/// Writes a photo's picture to `out`, turned by `turn` degrees clockwise, no wider than `width` and no taller than
/// `height`. `run` is FFmpeg, for a phone's HEIC and what else this crate can't read. Call from a thread that may block.
pub fn photo_copy(
    source: &Path,
    out: &Path,
    turn: u32,
    width: Option<u32>,
    height: Option<u32>,
    run: Option<FrameRunner<'_>>,
) -> Result<(), PictureError> {
    let picture = match upright(source) {
        Ok(picture) => picture,
        Err(why) => match inside(source)? {
            Some(picture) => picture,
            None => read_by_ffmpeg(source, out, run.ok_or(why)?)?,
        },
    };
    let picture = turned(picture, turn);
    let wide = fit_width(picture.width(), picture.height(), width, height).unwrap_or(picture.width());
    let wide = wide.min(picture.width());
    write_jpeg(out, picture, wide)
}

fn read_by_ffmpeg(source: &Path, out: &Path, run: FrameRunner<'_>) -> Result<image::DynamicImage, PictureError> {
    let input = foreign_input(source).ok_or(PictureError::NotAPicture)?;
    let made = out.with_extension("read.jpg");
    let fit = format!("scale='min({},iw)':-2,format=yuvj444p", SHARED_MAX_WIDTH * 2);
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-protocol_whitelist", "file"]
        .into_iter()
        .chain(input.iter().copied())
        .map(str::to_owned)
        .collect();
    args.extend(["-i".to_owned(), source.to_string_lossy().into_owned()]);
    args.extend(["-an", "-sn", "-frames:v", "1", "-vf", &fit, "-q:v", "2", "-update", "1"].map(str::to_owned));
    args.push(made.to_string_lossy().into_owned());
    let read = run(&args).map_err(PictureError::Failed).and_then(|()| upright(&made));
    let _ = std::fs::remove_file(&made);
    read
}

/// The largest picture a camera's RAW file holds, the right way up. None for a file that is no RAW, or holds none that
/// can be read: a RAW's own pixels may be a JPEG too, of a kind nothing shows.
fn inside(source: &Path) -> Result<Option<image::DynamicImage>, PictureError> {
    let mut file = File::open(source)?;
    let mut head = [0u8; 16];
    if file.read_exact(&mut head).is_err() || !is_raw(&head) {
        return Ok(None);
    }
    let held = held(&mut file)?;
    let mut found: Vec<(u64, u64)> = Vec::new();
    for at in starts(&mut file)? {
        if let Ok(header) = read_header(Part::new(&file, at)?)
            && header.pixels() <= MAX_SHARED_SOURCE_PIXELS
        {
            found.push((header.pixels(), at));
        }
    }
    found.sort_unstable_by(|a, b| b.cmp(a));
    for (_, at) in found {
        if let Ok((mut picture, noted)) = upright_from(Part::new(&file, at)?) {
            // The picture inside may not say how the camera was held; the file does.
            if noted == image::metadata::Orientation::NoTransforms {
                picture.apply_orientation(held);
            }
            return Ok(Some(picture));
        }
    }
    Ok(None)
}

/// Whether these are the first bytes of a RAW file: TIFF and its cousins, or a maker's own.
fn is_raw(head: &[u8; 16]) -> bool {
    matches!(head, [b'I', b'I', b'*' | b'U', 0, ..] | [b'I', b'I', b'R', b'O' | b'S', ..] | [b'M', b'M', 0, b'*', ..])
        || head.starts_with(b"FUJIFILM")
        || head.starts_with(b"II\x1a\0\0\0HEAPCCDR")
        || head.starts_with(b"FOVb")
        || head.starts_with(b"\0MRM")
        || &head[4..12] == b"ftypcrx "
}

/// How the camera was held, as a TIFF-like file's first list says it.
fn held(file: &mut File) -> io::Result<image::metadata::Orientation> {
    let plain = image::metadata::Orientation::NoTransforms;
    let mut head = [0u8; 8];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut head)?;
    let big = head[0] == b'M';
    if !matches!(&head[..2], b"II" | b"MM") {
        return Ok(plain);
    }
    let short = |b: &[u8]| if big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) };
    let long = [head[4], head[5], head[6], head[7]];
    file.seek(SeekFrom::Start(u64::from(if big { u32::from_be_bytes(long) } else { u32::from_le_bytes(long) })))?;
    let mut count = [0u8; 2];
    if file.read_exact(&mut count).is_err() {
        return Ok(plain);
    }
    let mut entry = [0u8; 12];
    for _ in 0..short(&count) {
        if file.read_exact(&mut entry).is_err() {
            break;
        }
        if short(&entry) == 0x0112 {
            let value = u8::try_from(short(&entry[8..])).ok();
            return Ok(value.and_then(image::metadata::Orientation::from_exif).unwrap_or(plain));
        }
    }
    Ok(plain)
}

/// Where a JPEG may start in a file.
fn starts(file: &mut File) -> io::Result<Vec<u64>> {
    file.seek(SeekFrom::Start(0))?;
    let mut reader = BufReader::with_capacity(1 << 20, file.take(MAX_SEARCHED));
    let (mut out, mut at, mut last) = (Vec::new(), 0u64, [0u8; 2]);
    loop {
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() || out.len() >= MAX_STARTS {
            return Ok(out);
        }
        for (n, b) in bytes.iter().enumerate() {
            if *b == 0xFF && last == [0xFF, 0xD8] {
                out.push((at + n as u64).saturating_sub(2));
            }
            last = [last[1], *b];
        }
        let n = bytes.len();
        at += n as u64;
        reader.consume(n);
    }
}

/// A file from one place on, as a file of its own.
struct Part {
    file: BufReader<File>,
    from: u64,
}

impl Part {
    fn new(file: &File, from: u64) -> io::Result<Part> {
        let mut file = BufReader::new(file.try_clone()?);
        file.seek(SeekFrom::Start(from))?;
        Ok(Part { file, from })
    }
}

impl Read for Part {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl BufRead for Part {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.file.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        self.file.consume(n);
    }
}

impl Seek for Part {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(n) => SeekFrom::Start(self.from + n),
            other => other,
        };
        Ok(self.file.seek(to)?.saturating_sub(self.from))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::decode::test_pictures::jpeg;

    #[test]
    fn a_raw_file_is_shown_by_the_largest_picture_in_it_the_way_the_camera_was_held() {
        let dir = tempfile::tempdir().unwrap();
        let (raw, out) = (dir.path().join("a.nef"), dir.path().join("a.jpg"));
        // One list with one entry: held a quarter to the right.
        let mut bytes = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
        bytes.extend(jpeg(160, 120));
        bytes.extend(jpeg(640, 480));
        bytes.extend([0xFF, 0xD8, 0xFF, 0xC3, 0, 0]);
        std::fs::write(&raw, bytes).unwrap();
        photo_copy(&raw, &out, 0, None, None, None).unwrap();
        assert_eq!(image::image_dimensions(&out).unwrap(), (480, 640));
        photo_copy(&raw, &out, 90, Some(320), None, None).unwrap();
        assert_eq!(image::image_dimensions(&out).unwrap(), (320, 240));
        std::fs::write(&raw, b"not a picture at all").unwrap();
        assert!(photo_copy(&raw, &out, 0, None, None, None).is_err());
    }
}
