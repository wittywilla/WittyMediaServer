// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The encryption guard: every input is looked at before FFmpeg opens it.
//!
//! An encrypted disc, stream or file is refused. Nothing here removes encryption or reads past it: it looks for the
//! marks that a protected input carries, and the answer is always the same sentence. There are no settings and no
//! extension point.
//!
//! The types enforce it. A [`Checked`] input can only be made by [`check`], [`check_stream`] or [`check_disc`], so
//! the transcoder takes only `Checked` and an unchecked input can't reach FFmpeg.
//!
//! The check is cautious in one direction only: a mark that is really there refuses the input, and an input that
//! can't be read has nothing to say (FFmpeg will meet the same trouble). Every read has a budget, so a hostile file
//! can neither hang the check nor make it allocate without limit.

mod disc;
mod matroska;
mod mp4;
mod reader;
mod source;
mod stream;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use wms_media::MediaInfo;

pub use crate::reader::{
    Container, ExtentError, ExtentPlan, GuardedReader, MAX_EXTENTS, MAX_PEEK, MAX_ZERO_FILL, refused_from,
};
use crate::source::{FileSource, Source, read_up_to};

/// What a person is told about a protected file or stream.
pub const REFUSAL: &str = "This file is copy-protected, so it can't be converted. Encrypted media isn't supported, and nothing here bypasses copy protection.";

/// What a person is told about a protected disc.
pub const DISC_REFUSAL: &str = "This disc is encrypted, so it can't be played: encrypted media isn't supported, and nothing here bypasses copy protection.";

/// How much of a file's start is looked at.
const SCAN_HEAD: u64 = 2 << 20;

/// What gave encryption away. For logs and tests; a person only ever sees the fixed sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mark {
    /// The probe says the input is encrypted.
    ProbeEncrypted,
    /// A stream's codec tag is an encrypted sample entry or a DRM scheme.
    ProbeCodecTag,
    /// An MP4 encrypted sample entry, a key box or a sample-encryption box.
    Mp4,
    /// A Matroska content encryption.
    Matroska,
    /// An ASF content encryption object.
    Asf,
    /// MPEG transport stream packets with their scrambling bits set.
    TransportScrambling,
    /// An MPEG program stream scrambled with CSS.
    ProgramScrambling,
    /// A TiVo recording.
    TiVo,
    /// Encrypted Blu-ray stream units (AACS).
    Aacs,
    /// A Blu-ray disc with an AACS folder and no stream that could be read to show it is clear.
    AacsFolder,
    /// A DVD whose video is CSS-scrambled.
    Css,
}

/// An input that was refused because it is encrypted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub struct Refused {
    mark: Mark,
    disc: bool,
}

impl Refused {
    pub(crate) fn file(mark: Mark) -> Self {
        Self { mark, disc: false }
    }

    pub(crate) fn disc(mark: Mark) -> Self {
        Self { mark, disc: true }
    }

    /// The fixed sentence a person is told.
    #[must_use]
    pub fn message(&self) -> &'static str {
        if self.disc { DISC_REFUSAL } else { REFUSAL }
    }

    /// What gave the encryption away, for logs.
    #[must_use]
    pub fn mark(&self) -> Mark {
        self.mark
    }
}

/// An input the guard has looked at and passed. It has no public constructor: only [`check`], [`check_stream`] and
/// [`check_disc`] make one, so whatever takes a `Checked` takes only inputs that were looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    input: OsString,
}

impl Checked {
    fn new(input: impl Into<OsString>) -> Self {
        Self { input: input.into() }
    }

    /// What to hand to FFmpeg: the path or locator that was checked.
    #[must_use]
    pub fn as_os_str(&self) -> &OsStr {
        &self.input
    }

    /// The input as a path, for local files.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        Path::new(&self.input)
    }
}

/// Looks at a local input before FFmpeg does: a file, a disc folder or a disc image. `info` is what the probe found
/// in it, when it has been probed.
///
/// # Errors
/// [`Refused`] when the probe or the input itself carries a mark of encryption.
pub fn check(path: &Path, info: Option<&MediaInfo>) -> Result<Checked, Refused> {
    if let Some(info) = info {
        info_check(info)?;
    }
    if path.is_dir() {
        return disc::check_folder(path).map(|()| Checked::new(path));
    }
    if disc::is_image(path) {
        return disc::check_image(path).map(|()| Checked::new(path));
    }
    let Some(src) = FileSource::open(path) else { return Ok(Checked::new(path)) };
    let m2ts = path
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| e.eq_ignore_ascii_case("m2ts") || e.eq_ignore_ascii_case("mts"));
    head_check(&src, m2ts).map(|()| Checked::new(path))
}

/// Looks at the first bytes of a network input (an HTTP body, a tuner stream, anything a module hands over) before
/// FFmpeg opens it. `locator` is what FFmpeg will be given; `head` is what the stream started with, as much as was
/// read (up to 2 MiB is used). Checks that need the middle of a file can't be made on a head, so a module's stream
/// is checked on what it starts with and again by the transcoder's own pipe as it runs.
///
/// # Errors
/// [`Refused`] when the probe or the head carries a mark of encryption.
pub fn check_stream(locator: &str, head: &[u8], info: Option<&MediaInfo>) -> Result<Checked, Refused> {
    if let Some(info) = info {
        info_check(info)?;
    }
    let head = &head[..head.len().min(SCAN_HEAD as usize)];
    head_check(&head, false).map(|()| Checked::new(locator))
}

/// Looks at a disc folder or image. [`check`] does the same for a path; this is for callers that know it is a disc.
///
/// # Errors
/// [`Refused`] when the disc's video is scrambled, or it has AACS and nothing shows it clear.
pub fn check_disc(path: &Path) -> Result<Checked, Refused> {
    if path.is_dir() { disc::check_folder(path) } else { disc::check_image(path) }.map(|()| Checked::new(path))
}

/// A stretch of a file: `length` bytes from `offset`. A disc module names its streams this way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    /// The file.
    pub file: PathBuf,
    /// Where the stretch starts, in bytes.
    pub offset: u64,
    /// How long it is, in bytes.
    pub length: u64,
}

/// The most stretches [`check_ranges`] looks at: the first, the last and others spread between, so a long list costs
/// no more than a few reads.
const MOST_SAMPLED: usize = 8;

/// Looks at the stretches of files a list for FFmpeg reads, before FFmpeg does: the packs of each are checked as a
/// stream of its own. `list` is what FFmpeg will be given, and passes only when the stretches do.
///
/// # Errors
/// [`Refused`] (as a disc) when a stretch carries a mark of encryption.
pub fn check_ranges(list: &Path, ranges: &[Range]) -> Result<Checked, Refused> {
    let n = ranges.len();
    let picked: Vec<usize> = if n <= MOST_SAMPLED {
        (0..n).collect()
    } else {
        let mut v: Vec<usize> = (0..MOST_SAMPLED).map(|i| i * (n - 1) / (MOST_SAMPLED - 1)).collect();
        v.dedup();
        v
    };
    for r in picked.into_iter().filter_map(|i| ranges.get(i)) {
        let Some(file) = FileSource::open(&r.file) else { continue };
        let m2ts = r
            .file
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|e| e.eq_ignore_ascii_case("m2ts") || e.eq_ignore_ascii_case("mts"));
        let w = Window { src: &file, offset: r.offset, length: r.length.min(file.size().saturating_sub(r.offset)) };
        head_check(&w, m2ts).map_err(|e| Refused::disc(e.mark))?;
    }
    Ok(Checked::new(list))
}

/// A stretch of a file, read as if it were the whole of it.
struct Window<'a> {
    src: &'a FileSource,
    offset: u64,
    length: u64,
}

impl Source for Window<'_> {
    fn size(&self) -> u64 {
        self.length
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.length.saturating_sub(off);
        let n = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        if n == 0 {
            return Ok(0);
        }
        self.src.read_at(self.offset + off, &mut buf[..n])
    }
}

/// What the probe already says.
fn info_check(info: &MediaInfo) -> Result<(), Refused> {
    if info.encrypted {
        return Err(Refused::file(Mark::ProbeEncrypted));
    }
    let tagged = info.streams.iter().any(|s| {
        matches!(
            s.codec_tag.to_ascii_lowercase().as_str(),
            "encv" | "enca" | "enct" | "encs" | "drms" | "drmi" | "sinf" | "cenc" | "cbcs"
        )
    });
    if tagged { Err(Refused::file(Mark::ProbeCodecTag)) } else { Ok(()) }
}

/// Reads the head of a source and looks for the marks of whatever it is.
fn head_check(src: &dyn Source, m2ts: bool) -> Result<(), Refused> {
    let Some(head) = read_up_to(src, 0, SCAN_HEAD) else { return Ok(()) };
    let (mark, found) = if mp4::is_mp4_head(&head) {
        (Mark::Mp4, mp4::protected(src))
    } else if matroska::is_ebml_head(&head) {
        (Mark::Matroska, matroska::protected(src, &head))
    } else if stream::is_asf_head(&head) {
        (Mark::Asf, stream::asf_protected(&head))
    } else if stream::is_transport_stream(&head, 188) || stream::is_transport_stream(&head, 192) {
        (Mark::TransportScrambling, stream::ts_protected(src, &head))
    } else if stream::is_ps_head(&head) {
        (Mark::ProgramScrambling, stream::ps_protected(src))
    } else if head.starts_with(b"TiVo") {
        // A .TiVo file that hasn't been decoded by its owner's own tools.
        (Mark::TiVo, true)
    } else if m2ts {
        // AACS leaves no sync bytes, so an encrypted Blu-ray stream isn't seen as a transport stream above.
        (Mark::Aacs, stream::m2ts_scrambled(src) == Some(true))
    } else {
        (Mark::Mp4, false)
    };
    if found { Err(Refused::file(mark)) } else { Ok(()) }
}
