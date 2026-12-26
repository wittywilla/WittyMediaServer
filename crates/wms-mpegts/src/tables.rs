// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The programme guide tables: DVB EIT and ATSC PSIP (MGT, EIT), and their text.

use std::time::Duration;

/// A programme from the broadcast's own guide.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Event {
    /// The DVB service, or the ATSC source id when `atsc` is set.
    pub service_id: u16,
    /// The event comes from ATSC tables.
    pub atsc: bool,
    /// When it starts, in seconds since 1970-01-01 UTC.
    pub start: i64,
    /// How long it runs.
    pub duration: Duration,
    /// Its title.
    pub title: String,
    /// Its description.
    pub desc: String,
    /// The minimum age of its rating, as text; empty for none.
    pub rating: String,
}

/// An entry of ATSC's channel table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualChannel {
    /// The channel's name.
    pub name: String,
    /// Its major number.
    pub major: u16,
    /// Its minor number.
    pub minor: u16,
    /// The programme number.
    pub program: u16,
    /// The source id its events are listed under.
    pub source_id: u16,
    /// Access controlled: encrypted.
    pub encrypted: bool,
    /// Hidden from channel lists.
    pub hidden: bool,
    /// The service type.
    pub typ: u8,
}

fn for_descriptors(mut b: &[u8], mut f: impl FnMut(u8, &[u8])) {
    while b.len() >= 2 {
        let n = usize::from(b[1]);
        if 2 + n > b.len() {
            return;
        }
        f(b[0], &b[2..2 + n]);
        b = &b[2 + n..];
    }
}

/// The end of a section's data (before its CRC), from the length it states.
fn section_end(s: &[u8]) -> usize {
    (3 + (usize::from(s[1] & 0x0f) << 8 | usize::from(s[2]))).saturating_sub(4)
}

/// Reads a DVB Event Information Table section.
#[must_use]
pub fn parse_eit(s: &[u8]) -> Vec<Event> {
    let mut out = Vec::new();
    if s.len() < 18 || s[0] < 0x4e || s[0] > 0x6f {
        return out;
    }
    let end = section_end(s);
    if end > s.len() {
        return out;
    }
    let service = u16::from(s[3]) << 8 | u16::from(s[4]);
    let mut i = 14;
    while i + 12 <= end {
        let mut e = Event { service_id: service, ..Event::default() };
        let start = mjd_time(&s[i + 2..i + 7]);
        e.duration = bcd_duration(&s[i + 7..i + 10]);
        let n = usize::from(s[i + 10] & 0x0f) << 8 | usize::from(s[i + 11]);
        i += 12;
        if i + n > end {
            break;
        }
        for_descriptors(&s[i..i + n], |tag, d| match tag {
            // Short event.
            0x4d if d.len() >= 5 => {
                let tl = usize::from(d[3]);
                if 4 + tl < d.len() {
                    e.title = dvb_text(&d[4..4 + tl]);
                    let dl = usize::from(d[4 + tl]);
                    if 5 + tl + dl <= d.len() {
                        e.desc = dvb_text(&d[5 + tl..5 + tl + dl]);
                    }
                }
            }
            // Parental rating: minimum age = value + 3.
            0x55 if d.len() >= 4 && d[3] > 0 && d[3] <= 0x0f => {
                e.rating = (u32::from(d[3]) + 3).to_string();
            }
            _ => {}
        });
        i += n;
        if let (false, Some(st)) = (e.title.is_empty(), start) {
            e.start = st;
            out.push(e);
        }
    }
    out
}

/// A DVB start time (MJD and BCD time of day) as seconds since 1970, `None` when undefined.
fn mjd_time(b: &[u8]) -> Option<i64> {
    let mjd = i64::from(b[0]) << 8 | i64::from(b[1]);
    if mjd == 0xffff {
        return None;
    }
    let (h, m, s) = (bcd(b[2]), bcd(b[3]), bcd(b[4]));
    // MJD 40587 is 1970-01-01.
    Some((mjd - 40587) * 86400 + h * 3600 + m * 60 + s)
}

fn bcd(b: u8) -> i64 {
    i64::from(b >> 4) * 10 + i64::from(b & 0x0f)
}

fn bcd_duration(b: &[u8]) -> Duration {
    // BCD digits can say up to 99 hours, 99 minutes, 99 seconds, never negative.
    Duration::from_secs((bcd(b[0]) * 3600 + bcd(b[1]) * 60 + bcd(b[2])) as u64)
}

/// Decodes a Go-style UTF-8 string: every invalid byte becomes one U+FFFD.
fn lossy_utf8(mut b: &[u8], out: &mut String) {
    loop {
        match std::str::from_utf8(b) {
            Ok(s) => {
                out.push_str(s);
                return;
            }
            Err(e) => {
                let (good, rest) = b.split_at(e.valid_up_to());
                if let Ok(s) = std::str::from_utf8(good) {
                    out.push_str(s);
                }
                out.push('\u{fffd}');
                b = &rest[1..];
            }
        }
    }
}

/// Decodes a DVB text field (EN 300 468 annex A). UTF-8 and the Latin-1 family are
/// read; the default table is close enough to Latin-1 for names and titles. Other
/// character tables come through with the unknown characters dropped.
#[must_use]
pub fn dvb_text(mut b: &[u8]) -> String {
    let Some(&c) = b.first() else {
        return String::new();
    };
    match c {
        0x15 => {
            let mut s = String::new();
            lossy_utf8(&b[1..], &mut s);
            return clean_text(s);
        }
        0x10 if b.len() >= 3 => b = &b[3..],
        0x11 => {
            let s: String =
                char::decode_utf16(b[1..].as_chunks::<2>().0.iter().map(|p| u16::from(p[0]) << 8 | u16::from(p[1])))
                    .map(|r| r.unwrap_or('\u{fffd}'))
                    .collect();
            return clean_text(s);
        }
        c if c < 0x20 => b = &b[1..],
        _ => {}
    }
    let mut s = String::with_capacity(b.len());
    for &c in b {
        match c {
            0x8a => s.push('\n'),
            0x80..=0x9f => {}
            _ => s.push(char::from(c)),
        }
    }
    clean_text(s)
}

fn clean_text(mut s: String) -> String {
    s.retain(|c| c >= ' ' || c == '\n');
    while s.ends_with([' ', '\n']) {
        s.pop();
    }
    s
}

/// Lists the PIDs of the ATSC event tables (EIT-0, EIT-1, ...) an MGT names.
#[must_use]
pub fn parse_mgt(s: &[u8]) -> Vec<u16> {
    let mut out = Vec::new();
    if s.len() < 17 || s[0] != 0xc7 {
        return out;
    }
    let end = section_end(s);
    if end > s.len() {
        return out;
    }
    let n = usize::from(s[9]) << 8 | usize::from(s[10]);
    let mut i = 11;
    for _ in 0..n {
        if i + 11 > end {
            break;
        }
        let typ = u16::from(s[i]) << 8 | u16::from(s[i + 1]);
        let pid = u16::from(s[i + 2] & 0x1f) << 8 | u16::from(s[i + 3]);
        let dl = usize::from(s[i + 9] & 0x0f) << 8 | usize::from(s[i + 10]);
        i += 11 + dl;
        if (0x0100..=0x017f).contains(&typ) {
            out.push(pid);
        }
    }
    out
}

/// ATSC times count seconds from 1980-01-06, ahead of UTC by the leap seconds since
/// then (18 today; the broadcast also states the number in the STT, and a few
/// seconds matter little in a guide).
pub(crate) const GPS_EPOCH: i64 = 315_964_800 - 18;

/// Reads an ATSC Event Information Table section.
#[must_use]
pub fn parse_atsc_eit(s: &[u8]) -> Vec<Event> {
    let mut out = Vec::new();
    if s.len() < 14 || s[0] != 0xcb {
        return out;
    }
    let end = section_end(s);
    if end > s.len() {
        return out;
    }
    let source = u16::from(s[3]) << 8 | u16::from(s[4]);
    let n = s[9];
    let mut i = 10;
    for _ in 0..n {
        if i + 10 > end {
            break;
        }
        let start = u32::from_be_bytes([s[i + 2], s[i + 3], s[i + 4], s[i + 5]]);
        let length = u64::from(s[i + 6] & 0x0f) << 16 | u64::from(s[i + 7]) << 8 | u64::from(s[i + 8]);
        let tl = usize::from(s[i + 9]);
        i += 10;
        if i + tl + 2 > end {
            break;
        }
        let title = multiple_string(&s[i..i + tl]);
        i += tl;
        let dl = usize::from(s[i] & 0x0f) << 8 | usize::from(s[i + 1]);
        i += 2 + dl;
        if !title.is_empty() {
            out.push(Event {
                service_id: source,
                atsc: true,
                start: i64::from(start) + GPS_EPOCH,
                duration: Duration::from_secs(length),
                title,
                ..Event::default()
            });
        }
    }
    out
}

/// Reads ATSC's `multiple_string_structure`: the first string, in the modes that are
/// plain text. Huffman-compressed strings need tables this reader does not carry,
/// and give an empty result.
#[must_use]
pub fn multiple_string(b: &[u8]) -> String {
    if b.is_empty() || b[0] == 0 {
        return String::new();
    }
    let mut i = 1;
    if i + 4 > b.len() {
        return String::new();
    }
    let segs = b[i + 3];
    i += 4;
    let mut out = String::new();
    for _ in 0..segs {
        if i + 3 > b.len() {
            break;
        }
        let (comp, mode, n) = (b[i], b[i + 1], usize::from(b[i + 2]));
        i += 3;
        if i + n > b.len() {
            break;
        }
        let data = &b[i..i + n];
        i += n;
        if comp != 0 {
            continue;
        }
        match mode {
            0x3f => out.extend(
                char::decode_utf16(data.as_chunks::<2>().0.iter().map(|p| u16::from(p[0]) << 8 | u16::from(p[1])))
                    .map(|r| r.unwrap_or('\u{fffd}')),
            ),
            0x00..=0x07 | 0x09..=0x10 | 0x20..=0x27 | 0x30..=0x33 => {
                for &c in data {
                    let v = u32::from(mode) << 8 | u32::from(c);
                    out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                }
            }
            _ => {}
        }
    }
    clean_text(out)
}

#[cfg(test)]
mod tests {
    use super::{Duration, Event, GPS_EPOCH, bcd_duration, mjd_time};
    use crate::demux::MAX_SECTION;
    use crate::packet::valid_section;
    use crate::testutil::{Rng, atsc_ev, eit, eit_event, multiple, section, short_event};

    const START: [u8; 5] = [0xc0, 0x79, 0x12, 0x45, 0x00];
    // 1993-10-13 12:45:00 UTC.
    const START_UNIX: i64 = 750_516_300;

    #[test]
    fn times() {
        // EN 300 468 annex C's example: 93/10/13 12:45:00 is MJD 0xC079, time 0x124500.
        assert_eq!(mjd_time(&START), Some(START_UNIX));
        assert_eq!(mjd_time(&[0xff, 0xff, 0, 0, 0]), None, "an undefined start");
        assert_eq!(bcd_duration(&[0x01, 0x45, 0x30]), Duration::from_secs(3600 + 45 * 60 + 30));
    }

    #[test]
    fn parse_eit() {
        let s = eit(
            0x0203,
            &[
                eit_event(
                    1,
                    &START,
                    &[0x00, 0x30, 0x00],
                    &[&short_event("News", "The day's news"), &[0x55, 4, b'G', b'B', b'R', 0x09]],
                ),
                // Left out: no time.
                eit_event(2, &[0xff, 0xff, 0, 0, 0], &[0, 0, 0], &[&short_event("No start", "")]),
                // Left out: no title.
                eit_event(3, &START, &[0x01, 0x00, 0x00], &[]),
            ],
        );
        let want = vec![Event {
            service_id: 0x0203,
            start: START_UNIX,
            duration: Duration::from_secs(30 * 60),
            title: "News".into(),
            desc: "The day's news".into(),
            rating: "12".into(),
            ..Event::default()
        }];
        assert_eq!(super::parse_eit(&s), want);
        let not_eit = section(0x42, &s[3..s.len() - 4]);
        for (name, bad) in
            [("not an EIT", not_eit.as_slice()), ("too short", &s[..17]), ("length past end", &s[..s.len() - 10])]
        {
            assert!(super::parse_eit(bad).is_empty(), "{name}");
        }
        // A descriptor loop longer than the section stops the reading, it doesn't run past it.
        let mut cut = eit(1, &[eit_event(1, &START, &[0, 0, 0], &[&short_event("A", "")])]);
        cut[3 + 11 + 10] = 0x8f; // descriptors_loop_length high bits: far past the end
        assert!(super::parse_eit(&cut).is_empty(), "a loop past the end");
    }

    #[test]
    fn dvb_text() {
        let mut utf8 = vec![0x15];
        utf8.extend_from_slice("Café ✓".as_bytes());
        let mut iso = vec![0x10, 0x00, 0x05];
        iso.extend_from_slice(b"Abc");
        let mut table = vec![0x05];
        table.extend_from_slice(b"Greek");
        let cases: [(&str, &[u8], &str); 9] = [
            ("empty", &[], ""),
            ("default table", b"Film night", "Film night"),
            ("Latin-1 by default", &[b'C', b'a', b'f', 0xe9], "Café"),
            ("UTF-8", &utf8, "Café ✓"),
            ("ISO 8859 by number", &iso, "Abc"),
            ("UCS-2", &[0x11, 0x00, b'H', 0x00, b'i', 0x26, 0x3a], "Hi☺"),
            ("a table byte dropped", &table, "Greek"),
            ("line break and controls", &[b'a', 0x8a, b'b', 0x86, b'c', 0x01], "a\nbc"),
            ("trailing spaces and breaks", &[b'x', b' ', 0x8a, b' '], "x"),
        ];
        for (name, input, want) in cases {
            assert_eq!(super::dvb_text(input), want, "{name}");
        }
        // Invalid UTF-8: one replacement character for each bad byte, as Go does.
        assert_eq!(super::dvb_text(&[0x15, b'a', 0xe2, 0x82, b'b']), "a\u{fffd}\u{fffd}b");
    }

    #[test]
    fn multiple_string() {
        let mut short_seg = multiple(0, 0, b"abc");
        short_seg.truncate(9);
        short_seg.push(b'a');
        let cases: [(&str, Vec<u8>, &str); 9] = [
            ("empty", vec![], ""),
            ("no strings", vec![0], ""),
            ("cut short", vec![1, b'e', b'n'], ""),
            ("Latin", multiple(0, 0, b"Evening news"), "Evening news"),
            ("UTF-16", multiple(0, 0x3f, &[0x00, b'O', 0x00, b'K']), "OK"),
            ("another page", multiple(0, 0x01, &[0x00]), "Ā"),
            ("compressed, which isn't read", multiple(1, 0, b"xx"), ""),
            ("a mode not read", multiple(0, 0x08, b"xx"), ""),
            ("segment past the end", short_seg, ""),
        ];
        for (name, input, want) in &cases {
            assert_eq!(super::multiple_string(input), *want, "{name}");
        }
    }

    #[test]
    fn atsc_tables() {
        // MGT: two tables, an EIT-0 at 0x1d00 and a channel table at 0x1ffb (not an EIT).
        let mut mgt = vec![0, 0, 0xc1, 0, 0, 0, 0, 2];
        mgt.extend_from_slice(&[0x01, 0x00, 0xe0 | 0x1d, 0x00, 0xe0, 0, 0, 0, 0, 0xf0, 0x00]);
        mgt.extend_from_slice(&[0x00, 0x02, 0xff, 0xfb, 0xe0, 0, 0, 0, 0, 0xf0, 0x00]);
        mgt.extend_from_slice(&[0xf0, 0x00]);
        assert_eq!(super::parse_mgt(&section(0xc7, &mgt)), vec![0x1d00]);
        assert!(super::parse_mgt(&section(0xc8, &mgt)).is_empty(), "not an MGT");

        // EIT: one event with a title, one without.
        let title = multiple(0, 0, b"Weather");
        let mut body = vec![0x00, 0x05, 0xc1, 0, 0, 0, 2];
        body.extend_from_slice(&atsc_ev(1, 1_000_000_000, 1800, &title));
        body.extend_from_slice(&atsc_ev(2, 1_000_001_800, 600, &[]));
        let sec = section(0xcb, &body);
        let want = vec![Event {
            service_id: 5,
            atsc: true,
            start: 1_000_000_000 + GPS_EPOCH,
            duration: Duration::from_secs(30 * 60),
            title: "Weather".into(),
            ..Event::default()
        }];
        assert_eq!(super::parse_atsc_eit(&sec), want);
        assert!(super::parse_atsc_eit(&sec[..20]).is_empty(), "cut short");
    }

    /// Whatever a tuner sends, the table readers don't panic, and what they give back is sane.
    fn check_tables(b: &[u8]) {
        for events in [super::parse_eit(b), super::parse_atsc_eit(b)] {
            for e in events {
                assert!(!e.title.is_empty(), "an event with a bad title: {e:?}");
            }
        }
        for pid in super::parse_mgt(b) {
            assert!(pid <= 0x1fff, "PID {pid}");
        }
        let _ = super::dvb_text(b);
        let _ = super::multiple_string(b);
        if b.len() >= 3 {
            let _ = valid_section(b);
        }
    }

    #[test]
    fn fuzz_tables() {
        let mut seeds: Vec<Vec<u8>> = vec![
            eit(
                1,
                &[eit_event(
                    1,
                    &START,
                    &[0, 0x30, 0],
                    &[&short_event("News", "Today"), &[0x55, 4, b'G', b'B', b'R', 0x09]],
                )],
            ),
            section(
                0xc7,
                &[0, 0, 0xc1, 0, 0, 0, 0, 1, 0x01, 0x00, 0xfd, 0x00, 0xe0, 0, 0, 0, 0, 0xf0, 0x00, 0xf0, 0x00],
            ),
            vec![0x11, 0x00, b'H'],
            multiple(0, 0x3f, &[0xd8, 0x00]),
        ];
        let mut atsc = vec![0, 5, 0xc1, 0, 0, 0, 1, 0xc0, 1, 0, 0, 0, 1, 0xc0, 0, 60, 8];
        atsc.extend_from_slice(&multiple(0, 0, b"abc"));
        atsc.extend_from_slice(&[0xf0, 0]);
        seeds.push(section(0xcb, &atsc));
        let mut rng = Rng::new(0x5eed);
        for seed in &seeds {
            check_tables(seed);
            for _ in 0..3000 {
                check_tables(&rng.mutate(seed, MAX_SECTION));
            }
        }
    }
}
