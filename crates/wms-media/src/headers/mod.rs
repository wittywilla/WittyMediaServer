// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Rust readers for the headers of the common kinds of file (RUST-SERVER.md, "Scanning", step 2): Matroska and WebM,
//! MP4 and QuickTime, FLAC and MP3. They give a [`MediaInfo`] without starting ffprobe.
//!
//! The rule: **anything a reader doesn't fully understand returns `None`**, and the caller asks ffprobe. A reader
//! never guesses. What each leaves to ffprobe:
//!
//! - Video other than H.264, and HEVC without the colour facts in the container (HDR, Dolby Vision, HDR10+ can't be
//!   told from a header); interlaced H.264; VP9, AV1 and the rest.
//! - E-AC-3, TrueHD, DTS (they may carry object sound), HE-AAC, anything with a channel map it can't name.
//! - Attachments, covers in Matroska and MP4, chapters in MP4, fragmented MP4, encrypted or compressed tracks.
//! - A file whose length the header doesn't give.
//!
//! What it fills only partly, by design: a channel layout is named only for mono and stereo; stream bitrates are
//! left empty for Matroska and MP4; tags are the common ones (title, artist, album, date, genre, track, encoder...).

mod flac;
mod h264;
mod mkv;
mod mp3;
mod mp4;

pub use h264::{H264Picture, h264_picture};

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::info::MediaInfo;

/// The most one box or element that is read whole may be. Bigger means the file isn't an ordinary one.
pub(crate) const MAX_BLOCK: u64 = 24 << 20;

/// A file read in small pieces from where they are.
pub(crate) struct Src {
    file: File,
    pub len: u64,
}

impl Src {
    /// Reads `n` bytes at `off`; `None` past the end or when `n` is more than `MAX_BLOCK`.
    pub fn read_at(&mut self, off: u64, n: u64) -> Option<Vec<u8>> {
        if n > MAX_BLOCK || off.checked_add(n)? > self.len {
            return None;
        }
        self.file.seek(SeekFrom::Start(off)).ok()?;
        let mut v = vec![0u8; n as usize];
        self.file.read_exact(&mut v).ok()?;
        Some(v)
    }

    /// Reads up to `n` bytes at `off`, fewer at the end of the file.
    pub fn read_upto(&mut self, off: u64, n: u64) -> Option<Vec<u8>> {
        let n = n.min(self.len.checked_sub(off)?);
        self.read_at(off, n)
    }
}

/// Reads what the headers say about a file, or `None` when it's not a kind this knows or isn't fully understood.
/// Opens the file and reads a few small pieces of it; never the whole.
pub fn read_headers_sync(path: &Path) -> Option<MediaInfo> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut src = Src { file, len: meta.len() };
    let head = src.read_upto(0, 4096)?;
    let mut info = if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        mkv::read(&mut src)?
    } else if head.len() >= 12
        && (&head[4..8] == b"ftyp" || &head[4..8] == b"moov" || &head[4..8] == b"mdat" || &head[4..8] == b"free")
    {
        mp4::read(&mut src)?
    } else if head.starts_with(b"fLaC") || (head.starts_with(b"ID3") && flac::after_id3_is_flac(&mut src)) {
        flac::read(&mut src)?
    } else if head.starts_with(b"ID3") || (head.len() > 2 && head[0] == 0xFF && head[1] & 0xE0 == 0xE0) {
        mp3::read(&mut src)?
    } else {
        return None;
    };
    info.size = Some(src.len as i64);
    if info.bitrate.is_none() {
        info.bitrate = match info.duration_ms {
            Some(ms) if ms > 0 => Some((src.len as u128 * 8000 / ms as u128) as i64),
            _ => None,
        };
    }
    Some(info)
}

/// As [`read_headers_sync`], off the async runtime's threads.
pub async fn read_headers(path: &Path) -> Option<MediaInfo> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || read_headers_sync(&path)).await.ok().flatten()
}

/// Picture size from the start of a JPEG or PNG, for covers.
pub(crate) fn image_size(b: &[u8]) -> Option<(u32, u32, &'static str)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 24 {
        return Some((
            u32::from_be_bytes(b[16..20].try_into().ok()?),
            u32::from_be_bytes(b[20..24].try_into().ok()?),
            "png",
        ));
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 4 <= b.len() {
            if b[i] != 0xFF {
                return None;
            }
            let marker = b[i + 1];
            if marker == 0xFF {
                i += 1;
                continue;
            }
            let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                if i + 9 > b.len() {
                    return None;
                }
                let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
                let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
                return Some((w, h, "mjpeg"));
            }
            i += 2 + len;
        }
    }
    None
}

/// "mono" and "stereo" are the only layouts a header names without a channel map.
pub(crate) fn simple_layout(channels: u32) -> Option<String> {
    match channels {
        1 => Some("mono".into()),
        2 => Some("stereo".into()),
        _ => None,
    }
}

/// The pixel format name for a chroma format and a bit depth, as FFmpeg writes them.
pub(crate) fn pixel_format(chroma: u32, depth: u8) -> Option<String> {
    let base = match chroma {
        0 => "gray",
        1 => "yuv420p",
        2 => "yuv422p",
        3 => "yuv444p",
        _ => return None,
    };
    match depth {
        8 if chroma == 0 => Some("gray".into()),
        8 => Some(base.into()),
        9 | 10 | 12 | 14 | 16 => Some(format!("{base}{depth}le")),
        _ => None,
    }
}

/// The greatest common divisor, for fractions.
pub(crate) fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Names ffprobe gives colour transfers, primaries (ITU-T H.273 numbers).
pub(crate) fn transfer_name(n: u8) -> Option<&'static str> {
    Some(match n {
        1 => "bt709",
        4 => "bt470m",
        5 => "bt470bg",
        6 => "smpte170m",
        7 => "smpte240m",
        8 => "linear",
        9 => "log100",
        10 => "log316",
        11 => "iec61966-2-4",
        12 => "bt1361e",
        13 => "iec61966-2-1",
        14 => "bt2020-10",
        15 => "bt2020-12",
        16 => "smpte2084",
        17 => "smpte428",
        18 => "arib-std-b67",
        _ => return None,
    })
}

/// See [`transfer_name`].
pub(crate) fn primaries_name(n: u8) -> Option<&'static str> {
    Some(match n {
        1 => "bt709",
        4 => "bt470m",
        5 => "bt470bg",
        6 => "smpte170m",
        7 => "smpte240m",
        8 => "film",
        9 => "bt2020",
        10 => "smpte428",
        11 => "smpte431",
        12 => "smpte432",
        22 => "ebu3213",
        _ => return None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
