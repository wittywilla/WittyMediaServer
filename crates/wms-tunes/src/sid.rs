// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! SID files (PSID and RSID): the header, the songs and how long each plays.
//!
//! The files say nothing about length, so each song is run once without making sound until it has
//! been quiet for a while, and plays [`DEFAULT_SECONDS`] when it never is.

mod machine;

use std::io::Write;

use machine::{Machine, Setup};

use crate::{Chapter, Error, Info, MAX_SECONDS, SAMPLE_RATE, latin1, time, wav_header};

/// How long a song that never falls quiet plays.
const DEFAULT_SECONDS: u32 = 3 * 60;
/// The most songs a file says it has.
const MAX_SONGS: u16 = 256;
/// A song this long quiet, after it made a sound, has ended.
const QUIET_SECONDS: u32 = 5;
/// What is kept of that quiet, for the last note to die away in.
const TAIL_SECONDS: u32 = 3;
/// A song with no sound at all for this long has none.
const SILENT_SECONDS: u32 = 10;
/// The fade at the end of a song cut off while it plays.
const FADE_FRAMES: u32 = SAMPLE_RATE * 2;
/// The most processor cycles spent measuring one file. Songs past it play the default length.
const MEASURE_CYCLES: u64 = 400_000_000;

#[derive(Debug)]
pub(crate) struct Sid {
    setup: Setup,
    /// Each song and its length in frames, in the order they are heard.
    songs: Vec<(u16, u32)>,
}

impl Sid {
    pub(crate) fn parse(bytes: &[u8]) -> Result<(Sid, Info), Error> {
        let (setup, count, first, text) = header(bytes)?;
        let order = std::iter::once(first).chain((1..=count).filter(|&s| s != first));
        // Every song gets a share of the longest a file plays, so that all of them are reached.
        let longest = DEFAULT_SECONDS.min(MAX_SECONDS / u32::from(count));
        let mut budget = MEASURE_CYCLES;
        let mut songs = Vec::with_capacity(usize::from(count));
        for song in order {
            let frames = match measure(&setup, song, longest, &mut budget) {
                Ok(frames) => frames,
                // The song the file starts with decides whether the file is played at all.
                Err(e) if songs.is_empty() => return Err(e),
                Err(_) => continue,
            };
            songs.push((song, frames));
        }
        let mut start = 0;
        let chapters = songs
            .iter()
            .map(|&(song, frames)| {
                let chapter = Chapter { song, start: time(start), end: time(start + u64::from(frames)) };
                start += u64::from(frames);
                chapter
            })
            .collect::<Vec<_>>();
        let [title, author, released] = text;
        let info = Info {
            title,
            author,
            year: released.get(..4).and_then(|y| y.parse().ok()).filter(|y| (1900..2200).contains(y)),
            duration: time(start),
            chapters: if songs.len() > 1 { chapters } else { Vec::new() },
        };
        Ok((Sid { setup, songs }, info))
    }

    pub(crate) fn write_wav(&self, to: &mut impl Write) -> Result<(), Error> {
        let total = self.songs.iter().map(|s| s.1).sum();
        to.write_all(&wav_header(total, 1))?;
        let mut bytes = Vec::new();
        for &(song, frames) in &self.songs {
            let mut machine = Machine::start(&self.setup, song, true)?;
            let mut made = 0;
            while made < frames {
                machine.step()?;
                let samples = machine.sound();
                let take = samples.len().min((frames - made) as usize);
                bytes.clear();
                for &sample in &samples[..take] {
                    let left = frames - made;
                    let sample = if left < FADE_FRAMES {
                        (i64::from(sample) * i64::from(left) / i64::from(FADE_FRAMES)) as i16
                    } else {
                        sample
                    };
                    bytes.extend_from_slice(&sample.to_le_bytes());
                    made += 1;
                }
                samples.clear();
                to.write_all(&bytes)?;
            }
        }
        Ok(())
    }
}

/// How many frames a song plays, found without making its sound. A song with none is an error.
fn measure(setup: &Setup, song: u16, longest: u32, budget: &mut u64) -> Result<u32, Error> {
    let whole = longest * SAMPLE_RATE;
    if *budget == 0 {
        return Ok(whole);
    }
    let mut machine = Machine::start(setup, song, false)?;
    let clock = u64::from(setup.clock_hz());
    let end = u64::from(longest) * clock;
    while machine.now() < end {
        machine.step()?;
        if machine.ran() >= *budget {
            *budget = 0;
            return Ok(whole);
        }
        if !machine.heard() && machine.now() >= u64::from(SILENT_SECONDS) * clock {
            *budget = budget.saturating_sub(machine.ran());
            return Err(Error::Damaged);
        }
        if let Some(last) = machine.quiet_since()
            && machine.now() - last >= u64::from(QUIET_SECONDS) * clock
        {
            *budget -= machine.ran();
            let frames = (last + u64::from(TAIL_SECONDS) * clock) * u64::from(SAMPLE_RATE) / clock;
            return Ok(u32::try_from(frames).map_or(whole, |f| f.min(whole)));
        }
    }
    *budget = budget.saturating_sub(machine.ran());
    Ok(whole)
}

/// The header: how to set the computer up, the songs, the first one, and title, author and release.
fn header(bytes: &[u8]) -> Result<(Setup, u16, u16, [String; 3]), Error> {
    let rsid = match bytes.get(..4) {
        Some(b"PSID") => false,
        Some(b"RSID") => true,
        _ => return Err(Error::NotATune),
    };
    if bytes.len() < 0x76 {
        return Err(Error::Damaged);
    }
    let word = |at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
    let version = word(4);
    let data = usize::from(word(6));
    let (mut load, mut init, play) = (word(8), word(10), word(12));
    let songs = word(14);
    if !(1..=4).contains(&version) || data < 0x76 || data > bytes.len() || songs == 0 {
        return Err(Error::Damaged);
    }
    let songs = songs.min(MAX_SONGS);
    let first = if (1..=songs).contains(&word(16)) { word(16) } else { 1 };
    let speed = u32::from_be_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let text = [0x16, 0x36, 0x56].map(|at| {
        let text = latin1(&bytes[at..at + 32]);
        // What the files write where nobody knows.
        if text == "<?>" { String::new() } else { text }
    });
    let flags = if version >= 2 && bytes.len() >= 0x7c && data >= 0x7c { word(0x76) } else { 0 };
    // Bit 0: the notes of another program's editor, not a program. Bit 1 in an RSID: a BASIC program.
    if flags & 1 != 0 {
        return Err(Error::NotATune);
    }
    if rsid && flags & 2 != 0 {
        return Err(Error::NeedsRom);
    }
    let mut body = &bytes[data..];
    if load == 0 {
        let [low, high, rest @ ..] = body else { return Err(Error::Damaged) };
        load = u16::from_le_bytes([*low, *high]);
        body = rest;
    }
    if body.is_empty() || usize::from(load) + body.len() > 0x1_0000 {
        return Err(Error::Damaged);
    }
    if init == 0 {
        init = load;
    }
    let model_8580 = |shift: u16| (flags >> shift) & 3 == 2;
    let mut chips = vec![(0xd400, model_8580(4))];
    // Where a second and third chip sit, from version 3 and 4.
    for (from, at, shift) in [(3, 0x7a, 6), (4, 0x7b, 8)] {
        if version >= from && data >= 0x7c {
            let place = bytes[at];
            if place & 1 == 0 && matches!(place, 0x42..=0x7f | 0xe0..=0xfe) {
                let model = if (flags >> shift) & 3 == 0 { model_8580(4) } else { model_8580(shift) };
                chips.push((0xd000 | u16::from(place) << 4, model));
            }
        }
    }
    let setup = Setup {
        rsid,
        load,
        init,
        play: if rsid { 0 } else { play },
        speed: if rsid { 0 } else { speed },
        ntsc: (flags >> 2) & 3 == 2,
        chips,
        data: body.to_vec(),
    };
    Ok((setup, songs, first, text))
}
