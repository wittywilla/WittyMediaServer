// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Start a stream at its first picture that can be decoded on its own.
//!
//! A tuner joins a broadcast wherever it is: part way through a group of pictures,
//! and with the picture sent ahead of its sound (a broadcaster's multiplex carries
//! each picture half a second to a second and a half before the sound that goes with
//! it). So the first sound in a tuned stream comes one to three seconds before the
//! first picture anything can decode. A converter working at a constant frame rate
//! fills that gap by showing the first picture over and over from where the sound
//! starts: the viewer sees a picture standing still while the sound plays, and then
//! the picture sets off.
//!
//! [`KeyframeStart`] starts the stream where a set-top box starts it: at the first
//! picture that can be decoded on its own. The picture before it is left out, and
//! every other stream of the programme (the sound, subtitles) is held back until its
//! own timestamps reach that picture's, so all of them start together. The tables
//! (PAT, PMT, the guide) always pass, and after the start everything passes as it is.
//! A stream it can't make out (no picture in the programme, a picture it can't find
//! a start in, sound that never reaches the picture's time) passes as it came, after
//! a short wait at most.

use std::io::Read;

use crate::demux::Demux;
use crate::packet::{
    Header, PACKET_SIZE, PID_NULL, PID_PAT, PID_PSIP, decodable_start, parse_packet, pes_payload, pes_pts, pts_diff,
    random_access, video_type,
};
use crate::reader::{PacketProcessor, ProcessReader};
use crate::sync::{Carry, resync};

/// Pictures (PES packets of the video stream) that may go by without a start that can
/// be decoded before the stream passes as it is. Broadcasters send one every half
/// second to two seconds; 300 is five seconds even at 60 a second.
pub const KEYFRAME_GIVE_UP: usize = 300;
/// Pictures after the start before a stream whose timestamps never reach the
/// picture's passes anyway (about four seconds).
pub const JOIN_GIVE_UP: usize = 240;
/// Timestamps further apart than this aren't one programme's clock (10 seconds, 90 kHz).
pub const PTS_FAR: i64 = 10 * 90000;
/// A sound frame that starts this little before the picture is part of it (about a
/// frame of sound, 90 kHz).
pub const JOIN_SLACK: i64 = 90000 / 50;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EsState {
    /// Held back.
    Waiting,
    Passing,
}

/// A transport stream reader that starts at its first keyframe (see the module docs).
pub type KeyframeReader<R> = ProcessReader<R, KeyframeStart>;

/// Starts a stream at its first keyframe: feed it the stream with
/// [`push`](PacketProcessor::push).
pub struct KeyframeStart {
    carry: Carry,
    /// Everything passes from now on.
    done: bool,
    pmt_pids: Vec<u16>,
    /// The programme's other streams, by PID.
    es: Vec<(u16, EsState)>,
    /// The picture's PID, until a PMT names one.
    video: Option<u16>,
    /// The picture's stream type.
    vtype: u8,
    /// The picture has started.
    started: bool,
    /// The picture's first timestamp.
    key_pts: Option<i64>,
    /// Video PES starts seen while looking, or since the start.
    pics: usize,
    pat: Option<Demux>,
}

impl Default for KeyframeStart {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyframeStart {
    /// A processor that has seen nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            carry: Carry::new(),
            done: false,
            pmt_pids: Vec::new(),
            es: Vec::new(),
            video: None,
            vtype: 0,
            started: false,
            key_pts: None,
            pics: 0,
            pat: None,
        }
    }

    /// Wraps `r` so it reads from its first keyframe on.
    pub fn wrap<R: Read>(r: R) -> KeyframeReader<R> {
        ProcessReader::new(r, Self::new())
    }

    /// The PMT stream type of the programme's picture, once a PMT has named one (0x1b is H.264).
    #[must_use]
    pub const fn picture_type(&self) -> Option<u8> {
        if self.video.is_some() { Some(self.vtype) } else { None }
    }

    /// Everything passes as it is from now on: the stream has started, or waiting was given up.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.done
    }

    fn packet(&mut self, p: &[u8], out: &mut Vec<u8>) {
        let Some(h) = parse_packet(p) else {
            return; // damaged: a converter would drop it too
        };
        if h.pid == PID_PAT || self.pmt_pids.contains(&h.pid) {
            self.table(&h);
            out.extend_from_slice(p);
            return;
        }
        if h.pid < 0x20 || h.pid == PID_PSIP || h.pid == PID_NULL {
            out.extend_from_slice(p); // the network's own tables, the guide, stuffing
            return;
        }
        let st = self.es.iter().find(|e| e.0 == h.pid).map(|e| e.1);
        let known = st.is_some() || Some(h.pid) == self.video;
        if !known && self.video.is_none() {
            return; // a stream no PMT has named yet: its start may be anywhere
        }
        if !known {
            out.extend_from_slice(p); // not this programme's
        } else if Some(h.pid) == self.video {
            self.picture(p, &h, out);
        } else if st == Some(EsState::Passing) {
            out.extend_from_slice(p);
        } else {
            self.other(p, &h, out);
        }
        self.check();
    }

    /// Follows the PAT to the PMTs, and a PMT to the programme's streams.
    fn table(&mut self, h: &Header<'_>) {
        let dem = self.pat.get_or_insert_with(|| Demux::new(&[PID_PAT]));
        if self.pmt_pids.contains(&h.pid) {
            dem.add(h.pid);
        }
        let (pmt_pids, es, video, vtype, done) =
            (&mut self.pmt_pids, &mut self.es, &mut self.video, &mut self.vtype, &mut self.done);
        dem.feed(h, |_, s| section(s, pmt_pids, es, video, vtype, done));
    }

    fn picture(&mut self, p: &[u8], h: &Header<'_>, out: &mut Vec<u8>) {
        if self.started {
            out.extend_from_slice(p);
            if h.start {
                self.pics += 1;
            }
            return;
        }
        if !h.start || !h.has_payload {
            return;
        }
        self.pics += 1;
        if random_access(p) || pes_payload(h.payload).is_some_and(|d| decodable_start(self.vtype, d)) {
            self.started = true;
            self.key_pts = pes_pts(h.payload);
            self.pics = 0;
            out.extend_from_slice(p);
        }
    }

    fn other(&mut self, p: &[u8], h: &Header<'_>, out: &mut Vec<u8>) {
        if !self.started || !h.start || !h.has_payload {
            return;
        }
        let join = match (pes_pts(h.payload), self.key_pts) {
            (Some(pts), Some(key)) => {
                let d = pts_diff(pts, key);
                d >= -JOIN_SLACK || !(-PTS_FAR..=PTS_FAR).contains(&d)
            }
            _ => true,
        };
        if join {
            if let Some(e) = self.es.iter_mut().find(|e| e.0 == h.pid) {
                e.1 = EsState::Passing;
            }
            out.extend_from_slice(p);
        }
    }

    /// Gives up waiting where waiting no longer makes sense.
    fn check(&mut self) {
        if !self.started {
            if self.pics > KEYFRAME_GIVE_UP {
                self.done = true;
            }
            return;
        }
        if self.pics > JOIN_GIVE_UP || self.es.iter().all(|e| e.1 != EsState::Waiting) {
            self.done = true;
        }
    }
}

/// The most programme tables and streams remembered while looking: far more than a programme has.
const MOST_NAMED: usize = 128;

fn section(
    s: &[u8],
    pmt_pids: &mut Vec<u16>,
    es: &mut Vec<(u16, EsState)>,
    video: &mut Option<u16>,
    vtype: &mut u8,
    done: &mut bool,
) {
    if s.len() < 12 {
        return;
    }
    let end = (3 + (usize::from(s[1] & 0x0f) << 8 | usize::from(s[2]))).saturating_sub(4);
    match s[0] {
        0x00 => {
            // PAT
            let mut i = 8;
            while i + 4 <= end && i + 4 <= s.len() {
                let prog = u16::from(s[i]) << 8 | u16::from(s[i + 1]);
                if prog != 0 {
                    let pid = u16::from(s[i + 2] & 0x1f) << 8 | u16::from(s[i + 3]);
                    if !pmt_pids.contains(&pid) && pmt_pids.len() < MOST_NAMED {
                        pmt_pids.push(pid);
                    }
                }
                i += 4;
            }
        }
        0x02 => {
            // PMT
            let mut i = 12 + (usize::from(s[10] & 0x0f) << 8 | usize::from(s[11]));
            while i + 5 <= end && i + 5 <= s.len() {
                let typ = s[i];
                let pid = u16::from(s[i + 1] & 0x1f) << 8 | u16::from(s[i + 2]);
                let info = usize::from(s[i + 3] & 0x0f) << 8 | usize::from(s[i + 4]);
                if !es.iter().any(|e| e.0 == pid) && Some(pid) != *video {
                    if video.is_none() && video_type(typ) {
                        *video = Some(pid);
                        *vtype = typ;
                    } else if es.len() < MOST_NAMED {
                        es.push((pid, EsState::Waiting));
                    }
                }
                i += 5 + info;
            }
            if video.is_none() && !es.is_empty() {
                *done = true; // sound alone (radio): nothing to wait for
            }
        }
        _ => {}
    }
}

impl PacketProcessor for KeyframeStart {
    fn push(&mut self, mut b: &[u8], out: &mut Vec<u8>) {
        if self.done && self.carry.is_empty() {
            out.extend_from_slice(b);
            return;
        }
        if let Some(p) = self.carry.complete(&mut b) {
            self.packet(&p, out);
        }
        while b.len() >= PACKET_SIZE {
            if b[0] != 0x47 {
                b = resync(b);
                continue;
            }
            if self.done {
                // Started: the rest of this read as it is, in whole packets, then the remainder.
                let whole = b.len() / PACKET_SIZE * PACKET_SIZE;
                out.extend_from_slice(&b[..whole]);
                b = &b[whole..];
                break;
            }
            self.packet(&b[..PACKET_SIZE], out);
            b = &b[PACKET_SIZE..];
        }
        self.carry.store(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{
        H264_INTER, H264_KEY, Rng, Stream, T_AUDIO, T_PMT, T_VIDEO, packet, pat, pes, pmt, pts_of, section as sec,
        with_pointer,
    };
    use std::io::Read;

    fn read_all(input: Vec<u8>, pieces: &[usize]) -> Vec<u8> {
        let mut r = KeyframeStart::wrap(Stream::new(input, pieces));
        let mut out = Vec::new();
        r.read_to_end(&mut out).expect("read");
        out
    }

    /// A broadcast joined part way: sound from 1.0 s, the picture sent a second ahead of it, its
    /// first keyframe at 2.5 s. What a converter gets starts with the keyframe, and the sound from 2.5 s.
    #[test]
    fn keyframe_start_starts_at_the_keyframe_with_its_sound() {
        let mut input = pat();
        input.extend(pmt(&[(0x0f, T_AUDIO)]));
        const S: i64 = 90000;
        // Picture at 2.0, 2.2 (no keyframe), 2.5 (keyframe), 2.7, ... interleaved with sound a second behind.
        let vpts = [2 * S, 2 * S + S / 5, 5 * S / 2, 5 * S / 2 + S / 5, 3 * S, 3 * S + S / 5, 7 * S / 2, 4 * S];
        for (i, &v) in vpts.iter().enumerate() {
            let data = if v == 5 * S / 2 { &H264_KEY } else { &H264_INTER };
            input.extend(pes(T_VIDEO, 0xe0, v, false, data));
            input.extend(packet(T_VIDEO, false, false, None, &[1, 2, 3])); // the rest of the picture
            input.extend(pes(T_AUDIO, 0xc0, S + i as i64 * S / 2, false, &[0xff, 0xf1]));
        }
        let out = read_all(input, &[100, 1000, 7, 188 * 3]);
        assert_eq!(out.len() % PACKET_SIZE, 0, "output isn't whole packets: {} bytes", out.len());
        let first = parse_packet(&out[..PACKET_SIZE]).expect("first packet");
        assert_eq!(first.pid, PID_PAT, "the PAT should come first");
        let v = pts_of(&out, T_VIDEO);
        assert!(!v.is_empty() && v[0] == 5 * S / 2, "picture starts at {v:?}, want the keyframe at {}", 5 * S / 2);
        let a = pts_of(&out, T_AUDIO);
        assert!(!a.is_empty() && a[0] >= 5 * S / 2 - JOIN_SLACK, "sound starts at {a:?}, before the picture's");
        // Everything from the start on passes: the sound PES at 2.5, 3.0, 3.5, 4.0, 4.5.
        assert!(
            a.len() == 5 && v.len() == 6,
            "after the start: {} sound and {} pictures, want 5 and 6",
            a.len(),
            v.len()
        );
    }

    /// The adaptation field's random access flag is a start too, whatever the codec.
    #[test]
    fn keyframe_start_by_random_access_flag() {
        let mut input = pat();
        input.extend(pmt(&[(0x81, T_AUDIO)]));
        input.extend(pes(T_VIDEO, 0xe0, 9000, false, &[0, 0, 1, 0]));
        input.extend(pes(T_VIDEO, 0xe0, 12000, true, &[0, 0, 1, 0]));
        input.extend(pes(T_AUDIO, 0xbd, 12000, false, &[0x0b, 0x77]));
        let out = read_all(input, &[]);
        assert_eq!(pts_of(&out, T_VIDEO), vec![12000], "picture, want it from 12000");
        assert_eq!(pts_of(&out, T_AUDIO).len(), 1, "sound, want it from 12000");
    }

    /// Sound alone (a radio channel) passes from the PMT on.
    #[test]
    fn keyframe_start_radio() {
        let body = [
            0,
            1,
            0xc1,
            0,
            0,
            0xe0 | (T_AUDIO >> 8) as u8,
            T_AUDIO as u8,
            0xf0,
            0,
            0x0f,
            0xe0 | (T_AUDIO >> 8) as u8,
            T_AUDIO as u8,
            0xf0,
            0,
        ];
        let mut input = pat();
        input.extend(packet(T_PMT, true, false, None, &with_pointer(&sec(0x02, &body))));
        for i in 0..5 {
            input.extend(pes(T_AUDIO, 0xc0, i * 1800, false, &[0xff, 0xf1]));
        }
        assert_eq!(pts_of(&read_all(input, &[]), T_AUDIO).len(), 5, "radio: sound PES passed");
    }

    /// A picture with no start it can find passes anyway, after a few seconds of looking.
    #[test]
    fn keyframe_start_gives_up() {
        let mut input = pat();
        input.extend(pmt(&[(0x0f, T_AUDIO)]));
        let n = KEYFRAME_GIVE_UP + 20;
        for i in 0..n as i64 {
            input.extend(pes(T_VIDEO, 0xe0, 90000 + i * 1500, false, &H264_INTER));
            input.extend(pes(T_AUDIO, 0xc0, 90000 + i * 1500, false, &[0xff, 0xf1]));
        }
        let out = read_all(input, &[]);
        let (v, a) = (pts_of(&out, T_VIDEO), pts_of(&out, T_AUDIO));
        assert!(
            !v.is_empty() && v.len() <= n - KEYFRAME_GIVE_UP + 1 && !a.is_empty(),
            "after giving up: {} pictures and {} sound PES passed of {n}",
            v.len(),
            a.len()
        );
    }

    /// Sound whose clock is nowhere near the picture's (a broken multiplex) isn't held back for ever.
    #[test]
    fn keyframe_start_sound_on_another_clock() {
        let mut input = pat();
        input.extend(pmt(&[(0x0f, T_AUDIO)]));
        input.extend(pes(T_VIDEO, 0xe0, 900_000, false, &H264_KEY));
        input.extend(pes(T_AUDIO, 0xc0, 90000, false, &[0xff, 0xf1])); // 9 s before: not this picture's
        input.extend(pes(T_AUDIO, 0xc0, 90000 * 40, false, &[0xff, 0xf1]));
        assert_eq!(pts_of(&read_all(input, &[]), T_AUDIO), vec![90000 * 40], "sound, want the far one passed");
    }

    #[test]
    fn fuzz_keyframe_start() {
        let mut seed = pat();
        seed.extend(pmt(&[(0x0f, T_AUDIO)]));
        seed.extend(pes(T_VIDEO, 0xe0, 90000, false, &H264_KEY));
        seed.extend(pes(T_AUDIO, 0xc0, 90000, false, &[0xff, 0xf1]));
        let mut rng = Rng::new(0xabcd);
        for _ in 0..1500 {
            let b = rng.mutate(&seed, 2000);
            let out = read_all(b.clone(), &[]);
            assert!(out.len() <= b.len(), "more out ({}) than in ({})", out.len(), b.len());
        }
    }
}
