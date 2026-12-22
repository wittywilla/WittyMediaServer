// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a file into its events, each on the sample it sounds at.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use midly::{Format, MetaMessage, MidiMessage, Timing, TrackEventKind};

use crate::SAMPLE_RATE;

/// The largest file read. Songs are a few hundred kilobytes.
pub const MAX_FILE_BYTES: u64 = 16 << 20;
/// The most tracks read.
pub const MAX_TRACKS: usize = 1024;
/// The most events (notes, controls and tempo changes) a file may hold.
pub const MAX_EVENTS: usize = 2_000_000;
/// The longest a song plays: what comes later is left out.
pub const MAX_SECONDS: u32 = 60 * 60;

/// Microseconds in a quarter note until the file says otherwise.
const DEFAULT_TEMPO: u32 = 500_000;
/// The longest title kept, in bytes of the file.
const MAX_TITLE: usize = 256;

/// Why a file can't be played.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The file couldn't be read.
    #[error("the file couldn't be read: {0}")]
    Io(#[from] std::io::Error),
    /// Not a MIDI file at all.
    #[error("this isn't a MIDI file")]
    NotMidi,
    /// A MIDI file whose contents make no sense, or that holds no notes.
    #[error("this MIDI file is damaged")]
    Damaged,
    /// Larger, or with more tracks or events, than any song.
    #[error("this MIDI file is too large")]
    TooLarge,
}

/// What a file says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// The first track name, without control characters. Empty when there is none.
    pub title: String,
    /// From the start to the last note let go or control moved.
    pub duration: Duration,
}

/// One thing that happens on a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    On {
        key: u8,
        velocity: u8,
    },
    Off {
        key: u8,
    },
    Program(u8),
    Control {
        number: u8,
        value: u8,
    },
    /// -8192 to 8191.
    Bend(i16),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Event {
    /// The frame it happens at.
    pub frame: u32,
    pub channel: u8,
    pub action: Action,
}

/// A parsed file: every event in the order it sounds.
#[derive(Debug, Clone)]
pub struct Song {
    info: Info,
    pub(crate) events: Arc<[Event]>,
    /// The frame the last event is at.
    pub(crate) end: u32,
}

/// An event before its time is known.
#[derive(Clone, Copy)]
enum Raw {
    Tempo(u32),
    Channel(u8, Action),
}

impl Song {
    /// Reads and parses a file.
    pub fn read(path: &Path) -> Result<Song, Error> {
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(Error::NotMidi);
        }
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
        Song::parse(&bytes)
    }

    /// Parses a Standard MIDI File, bare or wrapped in RIFF. A track cut off or garbled part way
    /// plays up to there; a file with nothing to play is refused.
    pub fn parse(bytes: &[u8]) -> Result<Song, Error> {
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(Error::TooLarge);
        }
        if !(bytes.starts_with(b"MThd") || bytes.starts_with(b"RIFF")) {
            return Err(Error::NotMidi);
        }
        // A frame rate of -128 overflows inside the parser, so no header may claim it.
        if bytes.windows(13).any(|w| w.starts_with(b"MThd") && w[12] == 0x80) {
            return Err(Error::Damaged);
        }
        let (header, tracks) = midly::parse(bytes).map_err(|_| Error::Damaged)?;
        let ticks_per_quarter = match header.timing {
            Timing::Metrical(t) if t.as_int() > 0 => Some(u64::from(t.as_int())),
            Timing::Timecode(_, sub) if sub > 0 => None,
            _ => return Err(Error::Damaged),
        };

        let mut raw: Vec<(u64, Raw)> = Vec::new();
        let mut title = String::new();
        let mut start = 0u64;
        for (number, track) in tracks.enumerate() {
            if number >= MAX_TRACKS {
                return Err(Error::TooLarge);
            }
            let Ok(track) = track else { break };
            let mut tick = start;
            for event in track {
                let Ok(event) = event else { break };
                tick = tick.saturating_add(u64::from(event.delta.as_int()));
                let found = match event.kind {
                    TrackEventKind::Midi { channel, message } => {
                        action(message).map(|a| Raw::Channel(channel.as_int(), a))
                    }
                    TrackEventKind::Meta(MetaMessage::Tempo(t)) if t.as_int() > 0 => Some(Raw::Tempo(t.as_int())),
                    TrackEventKind::Meta(MetaMessage::TrackName(name)) if title.is_empty() => {
                        title = clean_text(&name[..name.len().min(MAX_TITLE)]);
                        None
                    }
                    TrackEventKind::Meta(MetaMessage::EndOfTrack) => break,
                    _ => None,
                };
                if let Some(found) = found {
                    if raw.len() >= MAX_EVENTS {
                        return Err(Error::TooLarge);
                    }
                    raw.push((tick, found));
                }
            }
            // Format 2 holds one song after another; the others play their tracks together.
            if header.format == Format::Sequential {
                start = tick;
            }
        }
        // Stable: events on one tick stay in the order the file has them.
        raw.sort_by_key(|&(tick, _)| tick);

        // Seconds are counted from the last tempo change, so rounding doesn't build up.
        let mut tempo = DEFAULT_TEMPO;
        let (mut anchor_tick, mut anchor_seconds) = (0u64, 0f64);
        let seconds_per_tick = |tempo: u32| match (header.timing, ticks_per_quarter) {
            (_, Some(per_quarter)) => f64::from(tempo) / 1e6 / per_quarter as f64,
            (Timing::Timecode(fps, sub), None) => 1.0 / (f64::from(fps.as_f32()) * f64::from(sub)),
            (Timing::Metrical(_), None) => 0.0,
        };
        let limit = f64::from(MAX_SECONDS);
        let mut events = Vec::with_capacity(raw.len());
        let mut notes = false;
        for (tick, found) in raw {
            let seconds = anchor_seconds + (tick - anchor_tick) as f64 * seconds_per_tick(tempo);
            if seconds > limit {
                break;
            }
            match found {
                Raw::Tempo(t) => {
                    (anchor_tick, anchor_seconds, tempo) = (tick, seconds, t);
                }
                Raw::Channel(channel, action) => {
                    notes |= matches!(action, Action::On { .. });
                    let frame = (seconds * f64::from(SAMPLE_RATE)).round() as u32;
                    events.push(Event { frame, channel, action });
                }
            }
        }
        if !notes {
            return Err(Error::Damaged);
        }
        let end = events.last().map_or(0, |e| e.frame);
        let duration = Duration::from_secs_f64(f64::from(end) / f64::from(SAMPLE_RATE));
        Ok(Song { info: Info { title, duration }, events: events.into(), end })
    }

    /// The title and length.
    #[must_use]
    pub fn info(&self) -> &Info {
        &self.info
    }
}

fn action(message: MidiMessage) -> Option<Action> {
    Some(match message {
        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
            Action::On { key: key.as_int(), velocity: vel.as_int() }
        }
        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => Action::Off { key: key.as_int() },
        MidiMessage::ProgramChange { program } => Action::Program(program.as_int()),
        MidiMessage::Controller { controller, value } => {
            Action::Control { number: controller.as_int(), value: value.as_int() }
        }
        MidiMessage::PitchBend { bend } => Action::Bend(bend.as_int()),
        MidiMessage::Aftertouch { .. } | MidiMessage::ChannelAftertouch { .. } => return None,
    })
}

/// UTF-8 as it is; anything else read as Latin-1, which old files mostly are.
fn clean_text(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    };
    text.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()
}
