// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Streams made packet by packet, so that what goes in and comes out is known exactly.

#![allow(clippy::unwrap_used)]

use super::*;

const PICTURE: u16 = 0x100;
const SOUND: u16 = 0x101;
const MAP: u16 = 0x1000;
const S: i64 = 90_000;
/// A delimiter and a parameter set: a picture that can be decoded on its own.
const KEY: &[u8] = &[0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 0x67, 0x64];
/// A delimiter and a slice that leans on another picture.
const INTER: &[u8] = &[0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 0x41, 0x9a];

/// One packet with this payload; the rest is stuffing.
fn packet(pid: u16, start: bool, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0x47, (pid >> 8) as u8 | u8::from(start) << 6, (pid & 0xff) as u8, 0x10];
    p.extend_from_slice(payload);
    p.resize(PACKET, 0xff);
    p
}

fn table(pid: u16, kind: u8, body: &[u8]) -> Vec<u8> {
    let mut s = vec![kind, 0xb0, (body.len() + 4) as u8];
    s.extend_from_slice(body);
    s.extend(crc(&s).to_be_bytes());
    s.insert(0, 0);
    packet(pid, true, &s)
}

fn list(service: u8, map: u16) -> Vec<u8> {
    table(PAT, 0, &[0, 1, 0xc1, 0, 0, 0, service, 0xe0 | (map >> 8) as u8, (map & 0xff) as u8])
}

fn map(service: u8, pid: u16, streams: &[(u8, u16)]) -> Vec<u8> {
    let clock = streams[0].1;
    let mut body = vec![0, service, 0xc1, 0, 0, 0xe0 | (clock >> 8) as u8, (clock & 0xff) as u8, 0xf0, 0];
    for (kind, pid) in streams {
        body.extend([*kind, 0xe0 | (pid >> 8) as u8, (pid & 0xff) as u8, 0xf0, 0]);
    }
    table(pid, 2, &body)
}

/// The start of a picture or of sound at this time.
fn pes(pid: u16, id: u8, time: i64, data: &[u8]) -> Vec<u8> {
    let mut b = vec![0, 0, 1, id, 0, 0, 0x80, 0x80, 5, 0x20, 0, 0, 0, 0];
    write_time(&mut b[9..14], time);
    b.extend_from_slice(data);
    packet(pid, true, &b)
}

fn key(pid: u16, time: i64) -> Vec<u8> {
    pes(pid, 0xe0, time, KEY)
}

fn inter(pid: u16, time: i64) -> Vec<u8> {
    pes(pid, 0xe0, time, INTER)
}

fn sound(pid: u16, time: i64) -> Vec<u8> {
    pes(pid, 0xc0, time, &[0xff, 0xf1])
}

fn programme() -> Vec<u8> {
    [list(1, MAP), map(1, MAP, &[(0x1b, PICTURE), (0x0f, SOUND)])].concat()
}

/// What comes out of a stream given in pieces of awkward sizes.
fn tuned(stream: &[u8]) -> Vec<u8> {
    let (mut tuned, mut out, mut rest) = (Tuned::default(), Vec::new(), stream);
    for size in [100, 7, 500, 188, 3, 1000].iter().cycle() {
        let (piece, after) = rest.split_at(rest.len().min(*size));
        tuned.push(piece, &mut out);
        rest = after;
        if rest.is_empty() {
            break;
        }
    }
    assert_eq!(out.len() % PACKET, 0, "whole packets");
    out
}

/// Each packet: its PID, and the time of what starts in it.
fn listed(stream: &[u8]) -> Vec<(u16, Option<i64>)> {
    let read = |p| parse(p).unwrap();
    stream
        .chunks(PACKET)
        .map(read)
        .map(|h| (h.pid, h.payload.filter(|_| h.start && h.pid != PAT).and_then(pes_time)))
        .collect()
}

fn times(stream: &[u8], pid: u16) -> Vec<i64> {
    listed(stream).into_iter().filter(|(p, _)| *p == pid).filter_map(|(_, time)| time).collect()
}

/// Joined part way: the picture is sent a second ahead of its sound, and its first keyframe is at 2.5 s. What comes
/// out starts with the keyframe, and the sound from 2.5 s.
#[test]
fn a_stream_starts_at_its_first_keyframe_with_the_sound_from_there() {
    let mut stream = programme();
    for (n, time) in [20, 22, 25, 27, 30, 32, 35, 40].into_iter().enumerate() {
        let time = time * S / 10;
        stream.extend(if time == 5 * S / 2 { key(PICTURE, time) } else { inter(PICTURE, time) });
        stream.extend(packet(PICTURE, false, &[1, 2, 3]));
        stream.extend(sound(SOUND, S + n as i64 * S / 2));
    }
    let out = tuned(&stream);
    assert_eq!(listed(&out)[0].0, PAT);
    let (pictures, sounds) = (times(&out, PICTURE), times(&out, SOUND));
    assert_eq!((pictures[0], pictures.len()), (5 * S / 2, 6));
    assert_eq!((sounds[0], sounds.len()), (5 * S / 2, 5));
}

/// The packet's own mark of a start counts, whatever the data looks like.
#[test]
fn a_marked_start_is_a_start() {
    let mut marked = pes(PICTURE, 0xe0, 12_000, &[0, 0, 1, 0]);
    marked.splice(4..4, [1, 0x40]);
    marked.truncate(PACKET);
    marked[3] = 0x30;
    let stream = [programme(), pes(PICTURE, 0xe0, 9000, &[0, 0, 1, 0]), marked, sound(SOUND, 12_000)].concat();
    let out = tuned(&stream);
    assert_eq!((times(&out, PICTURE), times(&out, SOUND)), (vec![12_000], vec![12_000]));
}

#[test]
fn what_a_decoder_can_start_from() {
    for (kind, data, want) in [
        (0x02, &[0, 0, 1, 0xb3, 1][..], true),
        (0x02, &[0, 0, 1, 0x00, 1], false),
        (0x1b, KEY, true),
        (0x1b, &[0, 0, 1, 0x65, 0x88], true),
        (0x1b, INTER, false),
        (0x24, &[0, 0, 1, 0x40, 1], true),
        (0x24, &[0, 0, 1, 0x26, 1], true),
        (0x24, &[0, 0, 1, 0x02, 1], false),
        (0x1b, &[0, 0, 1], false),
    ] {
        assert_eq!(decodable_start(kind, data), want, "{kind:#x} {data:x?}");
    }
}

#[test]
fn sound_alone_passes_at_once() {
    let mut stream = [list(1, MAP), map(1, MAP, &[(0x0f, SOUND)])].concat();
    (0..5).for_each(|n| stream.extend(sound(SOUND, n * 1800)));
    assert_eq!(tuned(&stream), stream);
}

#[test]
fn the_tables_say_whether_there_is_a_picture() {
    assert_eq!(has_picture(&[&programme()[..], &inter(PICTURE, S)].concat()), Some(true));
    let radio = [&[1, 2][..], &list(1, MAP), &map(1, MAP, &[(0x0f, SOUND)])].concat();
    assert_eq!(has_picture(&radio), Some(false), "also when it starts inside a packet");
    assert_eq!(has_picture(&radio[..300]), None);
    assert_eq!(has_picture(&[]), None);
}

/// A picture with no start to be found passes anyway, after a few seconds of looking.
#[test]
fn the_look_for_a_start_ends() {
    let mut stream = programme();
    for n in 0..i64::from(KEYFRAME_GIVE_UP) + 20 {
        stream.extend(inter(PICTURE, S + n * 1500));
        stream.extend(sound(SOUND, S + n * 1500));
    }
    let out = tuned(&stream);
    assert!((1..=21).contains(&times(&out, PICTURE).len()) && !times(&out, SOUND).is_empty());
}

/// Sound just before the picture waits for it; sound on another clock altogether isn't held back for ever.
#[test]
fn sound_on_another_clock_passes() {
    let stream = [programme(), key(PICTURE, 10 * S), sound(SOUND, S), sound(SOUND, 40 * S)].concat();
    assert_eq!(times(&tuned(&stream), SOUND), [40 * S]);
}

#[test]
fn clocks_start_over() {
    assert_eq!(later(100, CLOCK - 100), 200);
    assert_eq!(later(CLOCK - 100, 100), -200);
    let stream = [programme(), key(PICTURE, 100), sound(SOUND, CLOCK - 9000), sound(SOUND, 200)].concat();
    assert_eq!(times(&tuned(&stream), SOUND), [200], "a tenth of a second before the picture, across the turn");
}

/// A break on other PIDs, under another service and on a clock of its own, comes on the programme's streams: from its
/// keyframe, with its clock going on a frame after the programme's last picture. Back to the programme, the same.
#[test]
fn a_break_on_other_streams_comes_on_the_programmes() {
    let own = map(1, MAP, &[(0x1b, PICTURE), (0x81, SOUND)]);
    let stream = [
        list(1, MAP),
        own.clone(),
        key(PICTURE, S),
        sound(SOUND, S),
        list(7, 0x400),
        map(7, 0x400, &[(0x1b, 0x300), (0x81, 0x301)]),
        sound(0x301, 4_990_000),
        inter(0x300, 4_997_000),
        key(0x300, 5_000_000),
        sound(0x301, 5_000_000),
        inter(0x300, 5_003_003),
        list(1, MAP),
        own,
        inter(PICTURE, 897_000),
        key(PICTURE, 900_000),
        sound(SOUND, 900_000),
    ]
    .concat();
    let tables = [(PAT, None), (MAP, None)];
    let mut want = tables.to_vec();
    want.extend([(PICTURE, Some(S)), (SOUND, Some(S))]);
    want.extend(tables);
    want.extend([(PICTURE, Some(93_003)), (SOUND, Some(93_003)), (PICTURE, Some(96_006))]);
    want.extend(tables);
    want.extend([(PICTURE, Some(99_009)), (SOUND, Some(99_009))]);
    let out = tuned(&stream);
    assert_eq!(listed(&out), want);
    // During the break the programme's own tables are sent, so nothing changes for FFmpeg.
    assert_eq!(out[4 * PACKET + 4..6 * PACKET], [&stream[4..PACKET], &stream[PACKET..2 * PACKET]].concat()[..]);
}

/// A break whose picture is of another kind can't take the picture's place and is left out; its sound still comes.
#[test]
fn a_break_with_another_kind_of_picture_leaves_the_picture_out() {
    let stream = [
        programme(),
        key(PICTURE, S),
        sound(SOUND, S),
        list(7, 0x400),
        map(7, 0x400, &[(0x02, 0x300), (0x0f, 0x301)]),
        key(0x300, 700_000),
        sound(0x301, 700_000),
    ]
    .concat();
    let out = listed(&tuned(&stream));
    assert_eq!(out.last(), Some(&(SOUND, Some(93_003))));
    assert!(out.iter().all(|(pid, _)| *pid != 0x300));
}

/// The programme comes back with a sound track added: its new table goes out as it is and the new track passes. A late
/// packet of the break is left out.
#[test]
fn a_programme_that_comes_back_changed_is_followed() {
    let changed = map(1, MAP, &[(0x1b, PICTURE), (0x0f, SOUND), (0x0f, 0x102)]);
    let stream = [
        programme(),
        key(PICTURE, S),
        sound(SOUND, S),
        list(7, 0x400),
        map(7, 0x400, &[(0x1b, 0x300), (0x0f, 0x301)]),
        key(0x300, 500_000),
        list(1, MAP),
        changed.clone(),
        key(PICTURE, 900_000),
        sound(SOUND, 900_000),
        sound(0x102, 900_000),
        inter(0x300, 503_003),
    ]
    .concat();
    let out = tuned(&stream);
    let pids: Vec<u16> = listed(&out).iter().map(|(pid, _)| *pid).collect();
    assert_eq!(pids[pids.len() - 5..], [PAT, MAP, PICTURE, SOUND, 0x102]);
    assert_eq!(out[out.len() - 4 * PACKET..out.len() - 3 * PACKET], changed);
}

#[test]
fn a_plain_stream_passes_byte_for_byte() {
    let mut stream = [programme(), key(PICTURE, S), sound(SOUND, S)].concat();
    for n in 1..5 {
        stream.extend([programme(), inter(PICTURE, S + n * 3003), sound(SOUND, S + n * 3003)].concat());
    }
    // The programme's own table changes: that is no break.
    stream.extend([map(1, MAP, &[(0x1b, PICTURE), (0x0f, 0x105)]), sound(0x105, S + 20_000)].concat());
    assert_eq!(tuned(&stream), stream);
}

/// A PID's counter goes on across a change of feed, so FFmpeg sees no lost packets.
#[test]
fn counters_go_on_across_a_break() {
    let counted = |mut p: Vec<u8>, n: u8| {
        p[3] |= n;
        p
    };
    let stream = [
        list(1, MAP),
        map(1, MAP, &[(0x1b, PICTURE)]),
        counted(key(PICTURE, S), 4),
        counted(inter(PICTURE, 93_003), 5),
        list(7, 0x400),
        map(7, 0x400, &[(0x1b, 0x300)]),
        counted(key(0x300, 500_000), 11),
        counted(inter(0x300, 503_003), 12),
        list(1, MAP),
        map(1, MAP, &[(0x1b, PICTURE)]),
        counted(key(PICTURE, 900_000), 9),
    ]
    .concat();
    let out = tuned(&stream);
    let counts: Vec<u8> = out.chunks(PACKET).filter(|p| pid_at(p, 1) == PICTURE).map(|p| p[3] & 0x0f).collect();
    assert_eq!(counts, [4, 5, 6, 7, 8]);
}

/// Whatever comes in, nothing panics: noise, and real packets with bytes changed all over.
#[test]
fn noise_is_survived() {
    let stream = [programme(), key(PICTURE, S), sound(SOUND, S), list(7, 0x400), map(7, 0x400, &[(0x1b, 0x300)])];
    let stream = [stream.concat(), key(0x300, 500_000), programme(), key(PICTURE, 900_000)].concat();
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..3000 {
        let mut bent = stream.clone();
        for _ in 0..random() % 12 {
            let at = random() as usize % bent.len();
            bent[at] = random() as u8;
        }
        bent.truncate(random() as usize % bent.len() + 1);
        let mut out = Vec::new();
        Tuned::default().push(&bent, &mut out);
        assert_eq!(out.len() % PACKET, 0);
    }
}
