// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tunes made here, a few bytes each, rendered into memory. Nothing is played.

use std::time::Duration;

use super::*;

/// A PSID or RSID of `songs` songs with `code` loaded at $1000; the set-up routine is at its start.
fn sid(magic: &[u8], play: u16, songs: u16, code: &[u8]) -> Vec<u8> {
    let mut out = magic.to_vec();
    let load = 0x1000u16;
    for word in [2, 0x7c, 0, load, play, songs, 1] {
        out.extend(u16::to_be_bytes(word));
    }
    out.extend([0; 4]);
    for text in ["Two Beeps", "A Tester", "1987 Nobody"] {
        let mut field = [0; 32];
        field[..text.len()].copy_from_slice(text.as_bytes());
        out.extend(field);
    }
    out.extend([0, 0x14, 0, 0, 0, 0]);
    // The load address, before the program.
    out.extend(load.to_le_bytes());
    out.extend(code);
    out
}

/// Volume up, a voice set and started.
const VOICE_ON: [u8; 25] = [
    0xa9, 0x0f, 0x8d, 0x18, 0xd4, // volume
    0xa9, 0x00, 0x8d, 0x05, 0xd4, // attack and decay
    0xa9, 0xf0, 0x8d, 0x06, 0xd4, // sustain
    0xa9, 0x25, 0x8d, 0x01, 0xd4, // pitch
    0xa9, 0x11, 0x8d, 0x04, 0xd4, // a triangle, started
];
/// Count $FB down, and stop the voice when it reaches nothing.
const COUNT_AND_STOP: [u8; 9] = [0xc6, 0xfb, 0xd0, 0x05, 0xa9, 0x10, 0x8d, 0x04, 0xd4];

/// Two songs, called once a picture: the first sounds for one second, the second for two.
fn two_beeps() -> Vec<u8> {
    // The song's number is in A: 50 pictures for the first, 100 for the other.
    let mut code = vec![0xc9, 0x00, 0xd0, 0x04, 0xa9, 50, 0xd0, 0x02, 0xa9, 100, 0x85, 0xfb];
    code.extend(VOICE_ON);
    code.push(0x60);
    let play = 0x1000 + code.len() as u16;
    code.extend(COUNT_AND_STOP);
    code.push(0x60);
    sid(b"PSID", play, 2, &code)
}

/// The same second of sound, run by the computer's own timer interrupt (60 a second).
fn own_interrupt() -> Vec<u8> {
    let mut code = vec![0xa9, 60, 0x85, 0xfb];
    let handler = 0x1000 + code.len() as u16 + 10 + VOICE_ON.len() as u16 + 1;
    let [low, high] = handler.to_le_bytes();
    code.extend([0xa9, low, 0x8d, 0x14, 0x03, 0xa9, high, 0x8d, 0x15, 0x03]);
    code.extend(VOICE_ON);
    code.push(0x60);
    code.extend(COUNT_AND_STOP);
    code.extend([0x4c, 0x31, 0xea]);
    sid(b"RSID", 0, 1, &code)
}

fn read(name: &str, bytes: Vec<u8>) -> Result<Tune, Error> {
    Tune::parse(family(Path::new(name)).ok_or(Error::NotATune)?, name, bytes)
}

fn samples(tune: &Tune) -> Vec<i16> {
    let mut wav = Vec::new();
    tune.write_wav(&mut wav).unwrap();
    assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
    assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, wav.len() - 44);
    let frames = (wav.len() - 44) / (2 * usize::from(tune.channels()));
    let says = tune.info().duration.as_millis() as i64;
    assert!((says - frames as i64 * 1000 / i64::from(SAMPLE_RATE)).abs() <= 2, "{says} {frames}");
    wav[44..].as_chunks::<2>().0.iter().map(|&s| i16::from_le_bytes(s)).collect()
}

fn loud(samples: &[i16]) -> bool {
    let (low, high) = samples.iter().fold((i16::MAX, i16::MIN), |(l, h), &s| (l.min(s), h.max(s)));
    i32::from(high) - i32::from(low) > 1000
}

#[cfg(feature = "sid")]
fn about(time: Duration, seconds: f64) -> bool {
    (time.as_secs_f64() - seconds).abs() < 0.1
}

#[cfg(feature = "sid")]
#[test]
fn each_song_of_a_sid_file_has_its_place_and_length() {
    let tune = read("tune.sid", two_beeps()).unwrap();
    let info = tune.info();
    assert_eq!((info.title.as_str(), info.author.as_str(), info.year), ("Two Beeps", "A Tester", Some(1987)));
    assert_eq!(info.chapters.iter().map(|c| c.song).collect::<Vec<_>>(), [1, 2]);
    // A second or two of sound, and what is kept of the quiet after it.
    assert!(about(info.chapters[0].end, 4.0), "{info:?}");
    assert!(about(info.duration - info.chapters[1].start, 5.0), "{info:?}");
    let sound = samples(&tune);
    let rate = SAMPLE_RATE as usize;
    assert!(loud(&sound[rate / 4..rate / 2]));
    assert!(loud(&sound[4 * rate + rate * 3 / 2..4 * rate + rate * 7 / 4]), "the second song");
    assert!(!loud(&sound[2 * rate..3 * rate]), "stopped");
}

#[cfg(feature = "sid")]
#[test]
fn a_tune_with_its_own_interrupt_is_played() {
    let tune = read("tune.sid", own_interrupt()).unwrap();
    assert!(about(tune.info().duration, 4.0), "{:?}", tune.info());
    assert!(tune.info().chapters.is_empty());
    assert!(loud(&samples(&tune)[10_000..20_000]));
}

#[cfg(feature = "sid")]
#[test]
fn a_tune_that_never_stops_plays_three_minutes() {
    let mut code = VOICE_ON.to_vec();
    code.push(0x60);
    let play = 0x1000 + code.len() as u16;
    code.push(0x60);
    let tune = read("tune.sid", sid(b"PSID", play, 1, &code)).unwrap();
    assert_eq!(tune.info().duration, Duration::from_secs(180));
    // However many songs it says it has, all of them fit in the hour.
    let all = read("tune.sid", sid(b"PSID", play, 256, &code)).unwrap();
    assert_eq!(all.info().chapters.len(), 256);
    assert!(all.info().duration <= Duration::from_secs(u64::from(MAX_SECONDS)));
}

#[cfg(feature = "sid")]
#[test]
fn a_tune_that_needs_the_roms_says_so() {
    // Calls the ROM's routine that writes a letter.
    let program = sid(b"RSID", 0, 1, &[0x20, 0xd2, 0xff, 0x60]);
    let refused = read("tune.sid", program).unwrap_err();
    assert!(matches!(refused, Error::NeedsRom), "{refused}");
    assert!(refused.to_string().contains("ROMs"));
    let mut basic = sid(b"RSID", 0, 1, &[0x60]);
    basic[0x77] |= 2;
    assert!(matches!(read("tune.sid", basic), Err(Error::NeedsRom)));
}

/// A Creative Music Format file: one note for a second, with a title and author.
fn cmf() -> Vec<u8> {
    let mut out = b"CTMF".to_vec();
    let (instruments, music, title, author) = (40u16, 56u16, 69u16, 79u16);
    out.extend([0x01, 0x01]);
    for word in [instruments, music, 96, 192, title, author, 0] {
        out.extend(word.to_le_bytes());
    }
    out.extend([0; 16]);
    for word in [1u16, 120] {
        out.extend(word.to_le_bytes());
    }
    out.extend([0x01, 0x01, 0x10, 0x00, 0xf0, 0xf0, 0x07, 0x07, 0, 0, 0, 0, 0, 0, 0, 0]);
    // Start a note, 192 ticks later let it go.
    out.extend([0x00, 0x90, 60, 100, 0x81, 0x40, 0x80, 60, 0, 0x00, 0xff, 0x2f, 0x00]);
    out.extend(b"Small one\0");
    out.extend(b"A Tester\0");
    out
}

/// An IMF file: a voice started, held for a second, and let go.
fn imf() -> Vec<u8> {
    let mut out = vec![0, 0, 0, 0];
    for (register, value, wait) in [
        (0x20u8, 0x01u8, 0u16),
        (0x23, 0x01, 0),
        (0x60, 0xf0, 0),
        (0x63, 0xf0, 0),
        (0xa0, 0x44, 0),
        (0xb0, 0x32, 560),
        (0xb0, 0x12, 56),
    ] {
        out.extend([register, value]);
        out.extend(wait.to_le_bytes());
    }
    out
}

#[test]
fn adlib_tunes_are_measured_and_played() {
    for (name, bytes, title) in [("tune.imf", imf(), ""), ("tune.cmf", cmf(), "Small one")] {
        let tune = read(name, bytes).unwrap();
        assert_eq!(tune.info().title, title, "{name}");
        assert!((1.0..2.0).contains(&tune.info().duration.as_secs_f64()), "{name} {:?}", tune.info());
        assert!(loud(&samples(&tune)), "{name}");
    }
    assert_eq!(read("tune.cmf", cmf()).unwrap().info().author, "A Tester");
}

#[test]
fn broken_files_are_refused_and_never_take_the_reader_down() {
    let mut wholes = vec![("t.cmf", cmf()), ("t.imf", imf())];
    if cfg!(feature = "sid") {
        wholes.extend([("t.sid", two_beeps()), ("t.sid", own_interrupt())]);
    }
    for (name, whole) in wholes {
        for cut in (0..whole.len()).step_by(7) {
            let _ = read(name, whole[..cut].to_vec());
        }
        for at in (0..whole.len()).step_by(13) {
            let mut bytes = whole.clone();
            bytes[at] ^= 0xff;
            let _ = read(name, bytes);
        }
    }
    // Noise under every name and signature.
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut noise = |len: usize| -> Vec<u8> {
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        };
        (0..len).map(|_| next()).collect()
    };
    for name in ["t.dro", "t.imf", "t.wlf", "t.hsc", "t.cmf", "t.rad", "t.sid"] {
        for signature in [&b""[..], b"DBRAWOPL\x02\x00\x00\x00", b"CTMF\x01\x01", b"RAD by REALiTY!!\x21"] {
            let mut bytes = signature.to_vec();
            bytes.extend(noise(4000));
            if let Ok(tune) = read(name, bytes) {
                assert!(tune.info().duration <= Duration::from_secs(u64::from(MAX_SECONDS)));
            }
        }
    }
    // A program of noise, and one the processor stops on.
    for code in [noise(2000), vec![0x02]] {
        let _ = read("t.sid", sid(b"PSID", 0x1001, 3, &code));
        let _ = read("t.sid", sid(b"RSID", 0, 3, &code));
    }
    assert!(matches!(read("t.sid", b"a picture".to_vec()), Err(Error::NotATune)));
    assert!(matches!(read("t.imf", vec![0; MAX_FILE_BYTES as usize + 1]), Err(Error::TooLarge)));
    assert!(matches!(read("t.imf", b"Vgm \0\0\0\0".to_vec()), Err(Error::NotATune)));
}

#[test]
fn names_say_which_chip() {
    assert_eq!(family(Path::new("a/B.SID")), cfg!(feature = "sid").then_some(Family::Sid));
    assert_eq!(family(Path::new("a.wlf")), Some(Family::Adlib));
    assert_eq!(family(Path::new("a.vgm")), None);
}

#[test]
fn making_the_sound_stops_when_its_time_is_up() {
    let mut out = Deadline { to: Vec::new(), until: Instant::now() };
    assert_eq!(out.write(&[1]).unwrap_err().kind(), std::io::ErrorKind::TimedOut);
}
