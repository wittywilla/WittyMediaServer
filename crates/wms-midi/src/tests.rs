// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Songs built byte by byte, rendered, and the samples measured. Nothing is played.

use std::f64::consts::TAU;
use std::io::{self, Read, Write};
use std::time::Duration;

use super::*;
use crate::synth::Synth;

const RATE: usize = SAMPLE_RATE as usize;
/// Ticks in a quarter note: at the default tempo, a tick is half a millisecond.
const PPQ: u16 = 1000;

fn var(mut n: u32) -> Vec<u8> {
    let mut out = vec![(n & 0x7F) as u8];
    n >>= 7;
    while n > 0 {
        out.insert(0, (n & 0x7F) as u8 | 0x80);
        n >>= 7;
    }
    out
}

/// A track from `(ticks after the last, event bytes)`.
fn track(events: &[(u32, &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (delta, bytes) in events {
        body.extend(var(*delta));
        body.extend_from_slice(bytes);
    }
    body.extend([0, 0xFF, 0x2F, 0]);
    let mut out = b"MTrk".to_vec();
    out.extend((body.len() as u32).to_be_bytes());
    out.extend(body);
    out
}

fn file(format: u16, division: u16, tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06".to_vec();
    for n in [format, tracks.len() as u16, division] {
        out.extend(n.to_be_bytes());
    }
    tracks.iter().for_each(|t| out.extend(t));
    out
}

fn one(events: &[(u32, &[u8])]) -> Song {
    Song::parse(&file(0, PPQ, &[track(events)])).unwrap()
}

/// A flute note of a second.
fn note(key: u8, extra: &[(u32, &[u8])]) -> Song {
    let on = [0x90, key, 100];
    let off = [0x80, key, 0];
    let mut events: Vec<(u32, &[u8])> = vec![(0, &[0xC0, 73])];
    events.extend_from_slice(extra);
    events.push((0, &on));
    events.push((2000, &off));
    one(&events)
}

fn frames(song: &Song) -> Vec<[i16; 2]> {
    let mut sound = song.render();
    let mut out = vec![[0; 2]; sound.total_frames() as usize];
    assert_eq!(sound.frames(&mut out), out.len());
    assert_eq!(sound.frames(&mut [[0; 2]; 8]), 0);
    out
}

/// One side of the sound between two times, in seconds.
fn side(sound: &[[i16; 2]], channel: usize, from: f64, to: f64) -> Vec<f64> {
    let at = |s: f64| (s * RATE as f64) as usize;
    sound[at(from)..at(to)].iter().map(|f| f64::from(f[channel]) / 32768.0).collect()
}

fn rms(samples: &[f64]) -> f64 {
    (samples.iter().map(|x| x * x).sum::<f64>() / samples.len() as f64).sqrt()
}

/// The strength of one frequency in a windowed stretch.
fn strength(samples: &[f64], hz: f64) -> f64 {
    let n = samples.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in samples.iter().enumerate() {
        let window = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let angle = TAU * hz * i as f64 / RATE as f64;
        re += x * window * angle.cos();
        im += x * window * angle.sin();
    }
    re.hypot(im)
}

/// The strongest frequency within a third of an octave of `near`.
fn pitch(samples: &[f64], near: f64) -> f64 {
    (-200..=200)
        .map(|cents| near * (f64::from(cents) * 2.0 / 1200.0).exp2())
        .max_by(|a, b| strength(samples, *a).total_cmp(&strength(samples, *b)))
        .unwrap()
}

/// The pitch early in the note, before any vibrato.
fn early_pitch(song: &Song, near: f64) -> f64 {
    pitch(&side(&frames(song), 0, 0.08, 0.3), near)
}

fn within(got: f64, want: f64, part: f64) -> bool {
    (got / want - 1.0).abs() < part
}

/// The first frame after `from` seconds that isn't near silence, in seconds.
fn onset(sound: &[[i16; 2]], from: f64) -> f64 {
    let start = (from * RATE as f64) as usize;
    let found = sound[start..].iter().position(|f| f[0].unsigned_abs() > 60 || f[1].unsigned_abs() > 60);
    (start + found.unwrap()) as f64 / RATE as f64
}

#[test]
fn notes_sound_at_their_pitch() {
    for (key, hz) in [(45, 110.0), (60, 261.63), (69, 440.0), (81, 880.0), (96, 2093.0)] {
        let got = early_pitch(&note(key, &[]), hz);
        assert!(within(got, hz, 0.006), "key {key}: {got} Hz");
    }
}

#[test]
fn every_instrument_family_is_in_tune_and_audible() {
    for program in (0..128).step_by(4) {
        let song = one(&[(0, &[0xC0, program]), (0, &[0x90, 57, 110]), (2000, &[0x80, 57, 0])]);
        let early = side(&frames(&song), 0, 0.02, 0.5);
        assert!(rms(&early) > 0.004, "program {program} is silent: {}", rms(&early));
        // The note, or an overtone of it, stands far above a neighbour no instrument here has.
        let note = (1..=4).map(|n| strength(&early, 220.0 * f64::from(n))).fold(0.0, f64::max);
        assert!(note > 4.0 * strength(&early, 220.0 * 1.0293 * 1.0293 * 1.0293), "program {program}");
    }
}

#[test]
fn tempo_changes_move_the_notes() {
    // A quarter at 0.5 s, then a quarter at 0.25 s, then at 1 s.
    let song = one(&[
        (1000, &[0x90, 69, 100]),
        (100, &[0x80, 69, 0]),
        (900, &[0xFF, 0x51, 3, 0x03, 0xD0, 0x90]),
        (1000, &[0x90, 69, 100]),
        (100, &[0x80, 69, 0]),
        (900, &[0xFF, 0x51, 3, 0x0F, 0x42, 0x40]),
        (1000, &[0x90, 69, 100]),
        (1000, &[0x80, 69, 0]),
    ]);
    // 0.5 + 0.5 + 0.25 + 0.25 + 1 + 1
    assert_eq!(song.info().duration, Duration::from_millis(3500));
    let sound = frames(&song);
    assert_eq!(sound.len(), RATE * 7 / 2 + 2 * RATE);
    for (from, at) in [(0.0, 0.5), (1.0, 1.25), (2.0, 2.5)] {
        let got = onset(&sound, from);
        assert!(got >= at && got < at + 0.004, "a note due at {at} s came at {got} s");
    }
}

#[test]
fn smpte_time_ignores_tempo() {
    // 25 frames a second, 40 ticks each: a tick is a millisecond.
    let events: &[(u32, &[u8])] = &[(0, &[0xFF, 0x51, 3, 1, 0, 0]), (750, &[0x90, 60, 100]), (250, &[0x80, 60, 0])];
    let song = Song::parse(&file(0, 0xE728, &[track(events)])).unwrap();
    assert_eq!(song.info().duration, Duration::from_secs(1));
    let got = onset(&frames(&song), 0.0);
    assert!((0.75..0.754).contains(&got), "{got}");
}

#[test]
fn tracks_play_together_or_in_turn() {
    let a = track(&[(0, &[0x90, 60, 100]), (2000, &[0x80, 60, 0])]);
    let b = track(&[(0, &[0x91, 64, 100]), (1000, &[0x81, 64, 0])]);
    let together = Song::parse(&file(1, PPQ, &[a.clone(), b.clone()])).unwrap();
    assert_eq!(together.info().duration, Duration::from_secs(1));
    let in_turn = Song::parse(&file(2, PPQ, &[a, b])).unwrap();
    assert_eq!(in_turn.info().duration, Duration::from_millis(1500));
}

#[test]
fn riff_wrapped_files_are_read_and_the_title_is_cleaned() {
    let inner =
        file(0, PPQ, &[track(&[(0, b"\xFF\x03\x09 Caf\xE9\x07 A "), (0, &[0x90, 60, 90]), (10, &[0x80, 60, 0])])]);
    let mut wrapped = b"RIFF".to_vec();
    wrapped.extend((inner.len() as u32 + 12).to_le_bytes());
    wrapped.extend(b"RMIDdata");
    wrapped.extend((inner.len() as u32).to_le_bytes());
    wrapped.extend(&inner);
    let song = Song::parse(&wrapped).unwrap();
    assert_eq!(song.info().title, "Café A");
    assert_eq!(frames(&song), frames(&Song::parse(&inner).unwrap()));
}

#[test]
fn files_are_known_by_name() {
    for name in ["a.mid", "a.MIDI", "b/c.rmi"] {
        assert!(is_midi_name(name.as_ref()), "{name}");
    }
    assert!(!is_midi_name("mid.mp3".as_ref()));
}

#[test]
fn pitch_bend_and_its_range() {
    // Full up, two semitones by default.
    let up = note(69, &[(0, &[0xE0, 0x7F, 0x7F])]);
    let got = early_pitch(&up, 493.88);
    assert!(within(got, 493.88, 0.006), "{got}");
    // RPN 0 sets the range to an octave; full down is then an octave down.
    let range: &[(u32, &[u8])] = &[(0, &[0xB0, 101, 0]), (0, &[0xB0, 100, 0]), (0, &[0xB0, 6, 12]), (0, &[0xE0, 0, 0])];
    let got = early_pitch(&note(69, range), 220.0);
    assert!(within(got, 220.0, 0.006), "{got}");
}

/// The level of a flute note with these controls set first.
fn level(extra: &[(u32, &[u8])]) -> f64 {
    rms(&side(&frames(&note(69, extra)), 0, 0.2, 0.8))
}

#[test]
fn velocity_volume_and_expression() {
    let full = level(&[]);
    // Volume 100 is the default; halving it quarters the strength (the square curve).
    let half = level(&[(0, &[0xB0, 7, 50])]);
    assert!(within(full / half, 4.0, 0.1), "{}", full / half);
    let expressed = level(&[(0, &[0xB0, 11, 64])]);
    assert!(within(full / expressed, (127.0f64 / 64.0).powi(2), 0.1), "{}", full / expressed);
    assert!(level(&[(0, &[0xB0, 7, 0])]) < 1e-4);
    let struck = |velocity| {
        let song = one(&[(0, &[0xC0, 73]), (0, &[0x90, 69, velocity]), (2000, &[0x80, 69, 0])]);
        rms(&side(&frames(&song), 0, 0.2, 0.8))
    };
    assert!(struck(120) > 2.5 * struck(60));
}

#[test]
fn pan_places_the_sound() {
    for (pan, left_loud) in [(0, true), (127, false)] {
        let sound = frames(&note(69, &[(0, &[0xB0, 10, pan])]));
        let (left, right) = (rms(&side(&sound, 0, 0.1, 0.5)), rms(&side(&sound, 1, 0.1, 0.5)));
        let (loud, quiet) = if left_loud { (left, right) } else { (right, left) };
        assert!(loud > 0.02 && quiet < loud / 100.0, "pan {pan}: {left} {right}");
    }
    let sound = frames(&note(69, &[]));
    assert!(sound.iter().all(|f| f[0].abs_diff(f[1]) <= 1), "the middle is the middle");
}

#[test]
fn a_note_let_go_dies_and_the_pedal_holds_it() {
    let after = |events: &[(u32, &[u8])]| rms(&side(&frames(&one(events)), 0, 1.0, 1.4));
    let plain = after(&[(0, &[0xC0, 19]), (0, &[0x90, 69, 100]), (1000, &[0x80, 69, 0]), (2000, &[0xB0, 7, 100])]);
    assert!(plain < 1e-4, "{plain}");
    let held = after(&[
        (0, &[0xC0, 19]),
        (0, &[0xB0, 64, 127]),
        (0, &[0x90, 69, 100]),
        (1000, &[0x80, 69, 0]),
        (2000, &[0xB0, 64, 0]),
    ]);
    assert!(held > 0.02, "{held}");
    // A pedal never lifted is let go when the song ends.
    let stuck = one(&[(0, &[0xC0, 19]), (0, &[0xB0, 64, 127]), (0, &[0x90, 69, 100]), (100, &[0x80, 69, 0])]);
    assert!(rms(&side(&frames(&stuck), 0, 1.0, 2.0)) < 1e-4);
}

#[test]
fn drums_are_on_the_tenth_channel() {
    let hit = |key, extra: &[(u32, &[u8])]| {
        let on = [0x99, key, 110];
        let mut events: Vec<(u32, &[u8])> = extra.to_vec();
        events.push((0, &on));
        events.push((2000, &[0x89, 36, 0]));
        frames(&one(&events))
    };
    let kick = hit(36, &[]);
    let hat = hit(42, &[]);
    // The kick is low and the hat high.
    let low = side(&kick, 0, 0.05, 0.2);
    let low_hz = (30..200).map(f64::from).max_by(|a, b| strength(&low, *a).total_cmp(&strength(&low, *b))).unwrap();
    assert!((40.0..90.0).contains(&low_hz), "{low_hz}");
    let high = side(&hat, 0, 0.0, 0.05);
    let crossings = high.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
    assert!(crossings > 700, "{crossings}");
    // Every key of the map makes a sound and is over.
    for key in 35..=81 {
        let sound = hit(key, &[]);
        assert!(rms(&side(&sound, 0, 0.0, 0.05)) + rms(&side(&sound, 1, 0.0, 0.05)) > 0.002, "drum {key}");
        assert!(rms(&side(&sound, 0, 2.5, 3.0)) < 1e-4, "drum {key} rings on");
    }
    // The program doesn't change the kit.
    assert_eq!(hit(38, &[(0, &[0xC9, 40])]), hit(38, &[]));
}

#[test]
fn closing_the_hat_stops_the_open_one() {
    let after = |second: u8| {
        let on = [0x99, second, 1];
        let song = one(&[(0, &[0x99, 46, 120]), (200, &on), (600, &[0x89, 46, 0])]);
        rms(&side(&frames(&song), 0, 0.15, 0.3))
    };
    assert!(after(42) * 5.0 < after(39), "{} {}", after(42), after(39));
}

#[test]
fn voices_are_bounded() {
    let mut synth = Synth::new();
    for key in 0..=127 {
        for channel in 0..4 {
            synth.apply(channel, song::Action::On { key, velocity: 100 });
        }
    }
    assert_eq!(synth.voices(), MAX_VOICES);
    synth.apply(0, song::Action::Control { number: 120, value: 0 });
    assert!(synth.voices() < MAX_VOICES);
    // All of them at once stay inside 16 bits without wrapping.
    let mut block = [[0; 2]; 64];
    for _ in 0..200 {
        synth.render(&mut block);
    }
}

#[test]
fn bytes_are_the_frames_however_they_are_read() {
    let song = note(69, &[]);
    let want: Vec<u8> = frames(&song).iter().flat_map(|f| [f[0].to_le_bytes(), f[1].to_le_bytes()].concat()).collect();
    let mut got: Vec<u8> = Vec::new();
    let mut sound = song.render();
    for size in [1, 3, 7, 4096, 2, 5].into_iter().cycle() {
        let mut buf = vec![0; size];
        let n = sound.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        got.extend(&buf[..n]);
    }
    assert_eq!(got, want);
    let mut wav = Vec::new();
    song.write_wav(&mut wav).unwrap();
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), SAMPLE_RATE);
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, want.len());
    assert_eq!(&wav[44..], want);
}

/// Takes `room` bytes, then is gone.
struct Leaves {
    room: usize,
    taken: usize,
}

impl Write for Leaves {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.taken >= self.room {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.taken += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn rendering_stops_when_the_reader_goes_away() {
    // An hour of song: finishing it would take far longer than the one buffer that is taken.
    let song = one(&[(0, &[0x90, 60, 100]), (7_200_000, &[0x80, 60, 0])]);
    let mut reader = Leaves { room: 100_000, taken: 0 };
    assert_eq!(song.write_wav(&mut reader).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    assert!(reader.taken < 300_000, "{}", reader.taken);
}

#[test]
fn an_endless_song_is_cut_at_the_limit() {
    let late: &[(u32, &[u8])] = &[(0, &[0x90, 60, 100]), (0x0FFF_FFFF, &[0x80, 60, 0])];
    let song = Song::parse(&file(0, 1, &[track(late)])).unwrap();
    assert!(song.info().duration <= Duration::from_secs(u64::from(MAX_SECONDS)));
    assert!(song.render().total_frames() <= (MAX_SECONDS + 2) * SAMPLE_RATE);
}

#[test]
fn damaged_files_are_refused() {
    let silent = file(0, PPQ, &[track(&[(0, &[0xB0, 7, 1])])]);
    let notes: &[(u32, &[u8])] = &[(0, &[0x90, 60, 100])];
    for (name, bytes) in [
        ("empty", Vec::new()),
        ("not midi", b"hello there, world".to_vec()),
        ("another RIFF", b"RIFF\x04\0\0\0WAVE".to_vec()),
        ("half a header", b"MThd\0\0\0\x06\0".to_vec()),
        ("no tracks", file(0, PPQ, &[])),
        ("no time", file(0, 0, &[track(notes)])),
        ("no subframes", file(0, 0xE700, &[track(notes)])),
        ("impossible frame rate", file(0, 0x8028, &[track(notes)])),
        ("unknown format", file(9, PPQ, &[track(notes)])),
        ("no notes", silent),
    ] {
        assert!(Song::parse(&bytes).is_err(), "{name}");
    }
    let many: Vec<Vec<u8>> = (0..=MAX_TRACKS).map(|_| track(notes)).collect();
    assert!(matches!(Song::parse(&file(1, PPQ, &many)), Err(Error::TooLarge)));
    let mut huge = file(0, PPQ, &[track(notes)]);
    huge.resize(MAX_FILE_BYTES as usize + 1, 0);
    assert!(matches!(Song::parse(&huge), Err(Error::TooLarge)));
    assert!(matches!(Song::read("/nonexistent.mid".as_ref()), Err(Error::Io(_))));
}

#[test]
fn a_cut_off_file_plays_what_is_there() {
    let whole = file(0, PPQ, &[track(&[(0, &[0x90, 60, 100]), (1000, &[0x80, 60, 0]), (0, &[0x90, 62, 100])])]);
    let song = Song::parse(&whole[..whole.len() - 6]).unwrap();
    assert_eq!(song.info().duration, Duration::from_millis(500));
}

#[test]
fn spoilt_files_never_break_the_reader() {
    let base = file(
        1,
        PPQ,
        &[
            track(&[(0, &[0xFF, 0x51, 3, 7, 0xA1, 0x20]), (0, b"\xFF\x03\x04Tune")]),
            track(&[(0, &[0xC0, 40]), (0, &[0x90, 60, 100]), (96, &[0x80, 60, 0]), (0, &[0xE0, 1, 2])]),
        ],
    );
    // A fixed run of pseudo-random spoiling: bytes overwritten, then the end cut off.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for round in 0..30_000 {
        let mut bytes = base.clone();
        for _ in 0..=random(6) {
            let at = random(bytes.len());
            bytes[at] = random(256) as u8;
        }
        if round % 3 == 0 {
            bytes.truncate(random(bytes.len()));
        }
        if let Ok(song) = Song::parse(&bytes) {
            song.render().frames(&mut [[0; 2]; 512]);
        }
    }
}

/// How fast a busy song renders. Run with `--release -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, for a release build"]
fn render_speed() {
    for (name, parts, notes) in [("a band: 5 parts and drums", 5u8, 2u8), ("every voice busy", 15, 5)] {
        let mut events: Vec<(u32, Vec<u8>)> = Vec::new();
        for (part, channel) in (0..16u8).filter(|&c| c != 9).take(usize::from(parts)).enumerate() {
            events.push((0, vec![0xC0 | channel, [0, 33, 48, 61, 89][part % 5]]));
        }
        // Sixty seconds of half-second chords and a drum on every eighth note.
        for beat in 0..120u32 {
            for channel in (0..16u8).filter(|&c| c != 9).take(usize::from(parts)) {
                for n in 0..notes {
                    events.push((beat * 1000, vec![0x90 | channel, 40 + channel + n * 7 + (beat % 5) as u8, 90]));
                    events.push((beat * 1000 + 900, vec![0x80 | channel, 40 + channel + n * 7 + (beat % 5) as u8, 0]));
                }
            }
            for (at, key) in [(0, 36), (250, 42), (500, 38), (750, 46)] {
                events.push((beat * 1000 + at, vec![0x99, key, 100]));
            }
        }
        events.sort_by_key(|e| e.0);
        let mut last = 0;
        let timed: Vec<(u32, &[u8])> = events
            .iter()
            .map(|(at, bytes)| {
                let delta = at - last;
                last = *at;
                (delta, bytes.as_slice())
            })
            .collect();
        let song = one(&timed);
        let began = std::time::Instant::now();
        let bytes = io::copy(&mut song.render(), &mut io::sink()).unwrap();
        let took = began.elapsed().as_secs_f64();
        let seconds = bytes as f64 / 4.0 / RATE as f64;
        println!("{name}: {seconds:.1} s of sound in {took:.3} s, {:.0}x real time", seconds / took);
    }
}
