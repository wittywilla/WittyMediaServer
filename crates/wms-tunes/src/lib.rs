// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! SID and AdLib (OPL) tunes read and played: no ROMs, no other program, no download.
//!
//! [`Tune::read`] reads a `.sid` file (PSID or RSID) or an OPL tune (`.dro`, `.imf`, `.wlf`, `.hsc`,
//! `.cmf`, `.rad`) and works out how long it plays. [`Tune::write_wav`] writes it as a WAV file. A SID
//! file's songs follow one another in that file, the one the file starts with first, each a
//! [`Chapter`] of its own, so all of them can be reached.
//!
//! Files are hostile: their size, their songs, their length and the work spent on them are all bounded.
//! The computer's own ROMs are not included, so a tune that calls them is refused.

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod adlib;
#[cfg(feature = "sid")]
mod sid;

use std::io::{self, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::{Duration, Instant};

/// Frames a second in the rendered sound.
pub const SAMPLE_RATE: u32 = 44_100;
/// The longest a whole file plays. A SID file's songs share it.
pub const MAX_SECONDS: u32 = 60 * 60;
/// The largest file read. A SID tune fits the computer's 64 KiB; OPL tunes are a few hundred KiB at most.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// The longest making one file's sound may take. A tune that needs longer is given up.
const RENDER_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Why a file can't be played.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The file couldn't be read.
    #[error("the file couldn't be read: {0}")]
    Io(#[from] io::Error),
    /// Not a tune of a kind that is read.
    #[error("this isn't a SID or AdLib tune")]
    NotATune,
    /// A tune whose contents make no sense, or that plays nothing.
    #[error("this tune is damaged")]
    Damaged,
    /// Larger than any tune.
    #[error("this tune is too large")]
    TooLarge,
    /// A SID tune that runs the computer's own programs.
    #[error("this SID tune needs the computer's own ROMs, which aren't included, so it can't be played")]
    NeedsRom,
}

/// Which chips a tune is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// The SID chip.
    Sid,
    /// The OPL chips of AdLib and compatible sound cards.
    Adlib,
}

/// One song within the sound of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    /// The song's number as the file counts them, from 1.
    pub song: u16,
    /// Where it starts.
    pub start: Duration,
    /// Where it ends.
    pub end: Duration,
}

/// What a file says about itself, and how long it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Empty when the file doesn't say.
    pub title: String,
    /// Empty when the file doesn't say.
    pub author: String,
    /// The year it was released, when the file says one.
    pub year: Option<u16>,
    /// All of it: every song, one after another.
    pub duration: Duration,
    /// One for each song of a file with several; empty for a file with one.
    pub chapters: Vec<Chapter>,
}

/// A tune read and measured.
#[derive(Debug)]
pub struct Tune {
    info: Info,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    #[cfg(feature = "sid")]
    Sid(Box<sid::Sid>),
    Adlib(adlib::Adlib),
}

/// Which chips a file's name says it is for.
#[must_use]
pub fn family(path: &Path) -> Option<Family> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "sid" | "psid" | "rsid" if cfg!(feature = "sid") => Some(Family::Sid),
        "dro" | "imf" | "wlf" | "hsc" | "cmf" | "rad" => Some(Family::Adlib),
        _ => None,
    }
}

/// Whether a file's name says it is a tune read here.
#[must_use]
pub fn is_tune_name(path: &Path) -> bool {
    family(path).is_some()
}

impl Tune {
    /// Reads and measures a file.
    pub fn read(path: &Path) -> Result<Tune, Error> {
        let family = family(path).ok_or(Error::NotATune)?;
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(Error::NotATune);
        }
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Tune::parse(family, &name, bytes)
    }

    /// Reads and measures a file's bytes. `name` tells the OPL formats that have no signature.
    pub fn parse(family: Family, name: &str, bytes: Vec<u8>) -> Result<Tune, Error> {
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(Error::TooLarge);
        }
        // A fault in a reader is a damaged file, never a fallen server.
        guarded(|| match family {
            #[cfg(not(feature = "sid"))]
            Family::Sid => Err(Error::NotATune),
            #[cfg(feature = "sid")]
            Family::Sid => {
                let (sid, info) = sid::Sid::parse(&bytes)?;
                Ok(Tune { info, kind: Kind::Sid(Box::new(sid)) })
            }
            Family::Adlib => {
                let (adlib, info) = adlib::Adlib::parse(name, bytes)?;
                Ok(Tune { info, kind: Kind::Adlib(adlib) })
            }
        })
    }

    /// The title, author and length.
    #[must_use]
    pub fn info(&self) -> &Info {
        &self.info
    }

    /// Which chips it is for.
    #[must_use]
    pub fn family(&self) -> Family {
        match self.kind {
            #[cfg(feature = "sid")]
            Kind::Sid(_) => Family::Sid,
            Kind::Adlib(_) => Family::Adlib,
        }
    }

    /// Channels in the sound: the SID is one speaker, the OPL3 two.
    #[must_use]
    pub fn channels(&self) -> u16 {
        match self.kind {
            #[cfg(feature = "sid")]
            Kind::Sid(_) => 1,
            Kind::Adlib(_) => 2,
        }
    }

    /// Writes the tune as a WAV file of 16-bit samples. It stops at the first write that fails.
    pub fn write_wav(&self, mut to: impl Write) -> Result<(), Error> {
        let mut to = Deadline { to: &mut to, until: Instant::now() + RENDER_LIMIT };
        guarded(|| {
            match &self.kind {
                #[cfg(feature = "sid")]
                Kind::Sid(sid) => sid.write_wav(&mut to)?,
                Kind::Adlib(adlib) => adlib.write_wav(&mut to)?,
            }
            to.flush()?;
            Ok(())
        })
    }
}

/// A writer that refuses once its time is up, which ends the player writing to it.
struct Deadline<W> {
    to: W,
    until: Instant,
}

impl<W: Write> Write for Deadline<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if Instant::now() >= self.until {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "this tune takes too long to play"));
        }
        self.to.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

fn guarded<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(Error::Damaged))
}

fn wav_header(frames: u32, channels: u16) -> [u8; 44] {
    let frame = u32::from(channels) * 2;
    let data = frames * frame;
    let mut h = [0; 44];
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(data + 36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(SAMPLE_RATE * frame).to_le_bytes());
    h[32..34].copy_from_slice(&(frame as u16).to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

fn time(frames: u64) -> Duration {
    Duration::from_millis(frames * 1000 / u64::from(SAMPLE_RATE))
}

/// Latin-1 up to the first NUL or end of line, without control characters.
fn latin1(bytes: &[u8]) -> String {
    let text = bytes.iter().take_while(|&&b| !matches!(b, 0 | b'\r' | b'\n')).map(|&b| char::from(b));
    text.filter(|c| !c.is_control()).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests;
