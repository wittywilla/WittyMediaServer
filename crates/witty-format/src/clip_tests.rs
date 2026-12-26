// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Clips drawn by hand: the smallest videos the reader follows, with a secret in every place a camera could write one.

use super::*;

const SECRET: &[u8] = b"SOMEWHERE";

fn has(data: &[u8], what: &[u8]) -> bool {
    data.windows(what.len()).any(|w| w == what)
}

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// Writes bits, for the headers inside a video stream.
#[derive(Default)]
struct W {
    bytes: Vec<u8>,
    n: usize,
}

impl W {
    fn u(mut self, bits: u32, v: u64) -> W {
        for i in (0..bits).rev() {
            if self.n.is_multiple_of(8) {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= (((v >> i) & 1) as u8) << (7 - self.n % 8);
            self.n += 1;
        }
        self
    }

    fn ue(self, v: u64) -> W {
        let bits = 64 - (v + 1).leading_zeros();
        self.u(bits - 1, 0).u(bits, v + 1)
    }
}

fn sps(mbs_wide: u64, mbs_high: u64) -> Vec<u8> {
    let w = W::default().u(8, 66).u(16, 30).ue(0).ue(0).ue(2).ue(1).u(1, 0).ue(mbs_wide - 1).ue(mbs_high - 1);
    join(&[&[0x67], &w.u(1, 1).u(1, 1).bytes])
}

// MP4.

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    join(&[&(body.len() as u32 + 8).to_be_bytes(), kind, body])
}

fn be(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// What one drawn MP4 is like.
#[derive(Clone)]
struct Mp4 {
    /// Thousandths of a second each of the two frames lasts.
    delta: u32,
    width: u16,
    mbs: u64,
    codec: [u8; 4],
    handler: [u8; 4],
    reference: u32,
}

impl Default for Mp4 {
    fn default() -> Self {
        Mp4 { delta: 500, width: 64, mbs: 4, codec: *b"avc1", handler: *b"vide", reference: 1 }
    }
}

impl Mp4 {
    fn frame() -> Vec<u8> {
        let sei = join(&[&[0x06, 5, SECRET.len() as u8], SECRET, &[0x80]]);
        let slice = [0x65, 1, 2, 3];
        join(&[&be(&[sei.len() as u32]), &sei, &be(&[4]), &slice])
    }

    fn draw(&self) -> Vec<u8> {
        let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomavc1");
        let frame = Mp4::frame();
        // Two frames, with a left-over secret between them.
        let mdat = bx(b"mdat", &join(&[&frame, SECRET, &frame]));
        let data_at = (ftyp.len() + 8) as u32;
        let second = data_at + (frame.len() + SECRET.len()) as u32;
        let duration = self.delta.saturating_mul(2);
        let mut mvhd = vec![0; 100];
        mvhd[4..12].copy_from_slice(b"WHENWHEN");
        mvhd[12..20].copy_from_slice(&be(&[1000, duration]));
        let mut tkhd = vec![0; 84];
        tkhd[4..12].copy_from_slice(b"WHENWHEN");
        tkhd[76..84].copy_from_slice(&be(&[u32::from(self.width) << 16, 64 << 16]));
        let mut mdhd = vec![0; 24];
        mdhd[4..12].copy_from_slice(b"WHENWHEN");
        mdhd[12..20].copy_from_slice(&be(&[1000, duration]));
        let hdlr = join(&[&be(&[0, 0]), &self.handler, &[0; 12], SECRET]);
        let mut entry = vec![0; 78];
        entry[24..26].copy_from_slice(&self.width.to_be_bytes());
        entry[26..28].copy_from_slice(&64u16.to_be_bytes());
        entry[43..52].copy_from_slice(SECRET);
        let set = sps(self.mbs, 4);
        let avcc = join(&[&[1, 66, 0, 30, 0xFF, 0xE1], &(set.len() as u16).to_be_bytes(), &set, &[0]]);
        entry.extend(bx(b"avcC", &avcc));
        entry.extend(bx(b"uuid", SECRET));
        let size = frame.len() as u32;
        let url = bx(b"url ", &be(&[self.reference]));
        let stbl = [
            bx(b"stsd", &join(&[&be(&[0, 1]), &bx(&self.codec, &entry)])),
            bx(b"stts", &be(&[0, 1, 2, self.delta])),
            bx(b"stsc", &be(&[0, 1, 1, 1, 1])),
            bx(b"stsz", &be(&[0, size, 2])),
            bx(b"stco", &be(&[0, 2, data_at, second])),
            bx(b"sgpd", SECRET),
        ]
        .concat();
        let minf = [bx(b"vmhd", &[0; 12]), bx(b"dinf", &bx(b"dref", &join(&[&be(&[0, 1]), &url]))), bx(b"stbl", &stbl)]
            .concat();
        let mdia = [bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr), bx(b"minf", &minf)].concat();
        let trak = bx(b"trak", &join(&[&bx(b"tkhd", &tkhd), &bx(b"mdia", &mdia), &bx(b"udta", SECRET)]));
        let gps = bx(b"trak", &bx(b"mdia", &bx(b"hdlr", &join(&[&be(&[0, 0]), b"meta", SECRET]))));
        let moov = bx(b"moov", &join(&[&bx(b"mvhd", &mvhd), &trak, &gps, &bx(b"udta", SECRET)]));
        join(&[&ftyp, &mdat, &moov, &bx(b"meta", SECRET)])
    }
}

fn refused(ext: &str, data: &[u8]) -> String {
    check(ext, data).unwrap_err()
}

#[test]
fn an_mp4_keeps_its_picture_and_loses_the_rest() {
    let before = Mp4::default().draw();
    check("mp4", &before).unwrap();
    let after = clean("mp4", before.clone()).unwrap();
    assert_eq!(after.len(), before.len());
    assert!(!has(&after, SECRET) && !has(&after, b"WHEN"));
    assert!(has(&after, &[0x65, 1, 2, 3]));
    check("mp4", &after).unwrap();
    assert_eq!(clean("mp4", after.clone()).unwrap(), after);
}

#[test]
fn an_mp4_is_held_to_its_limits() {
    let say = |m: Mp4| refused("mp4", &m.draw());
    check("mp4", &Mp4 { delta: 10_000, ..Mp4::default() }.draw()).unwrap();
    assert!(say(Mp4 { delta: 10_001, ..Mp4::default() }).contains("20 seconds"));
    assert!(say(Mp4 { delta: u32::MAX, ..Mp4::default() }).contains("20 seconds"));
    check("mp4", &Mp4 { width: 1920, mbs: 120, ..Mp4::default() }.draw()).unwrap();
    assert!(say(Mp4 { width: 1921, ..Mp4::default() }).contains("1920 pixels"));
    // Small in the box, large in the stream.
    assert!(say(Mp4 { mbs: 121, ..Mp4::default() }).contains("1920 pixels"));
    assert!(say(Mp4 { handler: *b"soun", ..Mp4::default() }).contains("sound"));
    assert!(say(Mp4 { handler: *b"text", ..Mp4::default() }).contains("one video track"));
    assert!(say(Mp4 { codec: *b"hvc1", ..Mp4::default() }).contains("H.264"));
    assert!(say(Mp4 { reference: 0, ..Mp4::default() }).contains("another file"));
    let fragments = join(&[&Mp4::default().draw(), &bx(b"moof", b"")]);
    assert!(refused("mp4", &fragments).contains("fragments"));
}

#[test]
fn filler_is_the_length_asked_for() {
    for len in 1..1200 {
        let f = filler(len);
        assert_eq!(f.len(), len);
        if f[0] == 0x06 {
            assert!(!sei_has_user_data(&f[1..]), "{len}");
        }
    }
}

// WebM.

fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let id: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|&b| b == 0).collect();
    join(&[&id, &((1u64 << 56) | body.len() as u64).to_be_bytes(), body])
}

fn n(id: u32, v: u64) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}

#[derive(Clone)]
struct Webm {
    /// Milliseconds.
    duration: f64,
    block_at: i16,
    width: u64,
    frame_width: u64,
    kind: u64,
    codec: &'static [u8],
}

impl Default for Webm {
    fn default() -> Self {
        Webm { duration: 1000.0, block_at: 500, width: 64, frame_width: 64, kind: 1, codec: b"V_VP9" }
    }
}

impl Webm {
    fn draw(&self) -> Vec<u8> {
        let header = el(0x1A45_DFA3, &join(&[&el(0x4282, b"webm"), &el(0x42EE, SECRET)]));
        let info = [
            n(0x2AD7B1, 1_000_000),
            el(0x4489, &self.duration.to_be_bytes()),
            el(0x7BA9, SECRET),
            el(0x4D80, SECRET),
            el(0x5741, SECRET),
            el(0x4461, SECRET),
        ]
        .concat();
        let video = [n(0xB0, self.width), n(0xBA, 64), el(0x42EE, SECRET)].concat();
        let track =
            [n(0xD7, 1), n(0x83, self.kind), el(0x86, self.codec), el(0x536E, SECRET), el(0xE0, &video)].concat();
        let frame = if self.codec == b"V_AV1" {
            // A sequence header and a metadata unit.
            let seq = W::default().u(3, 0).u(1, 0).u(1, 1).u(5, 8).u(4, 15).u(4, 15);
            let seq = seq.u(16, self.frame_width - 1).u(16, 63).bytes;
            join(&[&[0x0A, seq.len() as u8], &seq, &[0x2A, SECRET.len() as u8], SECRET])
        } else {
            let w = W::default().u(2, 2).u(2, 0).u(1, 0).u(1, 0).u(1, 1).u(1, 0).u(24, 0x49_83_42).u(3, 1).u(1, 0);
            w.u(16, self.frame_width - 1).u(16, 63).bytes
        };
        let block = join(&[&[0x81], &self.block_at.to_be_bytes(), &[0x80], &frame]);
        let cluster = [n(0xE7, 0), el(0xA3, &block), el(0xBF, SECRET)].concat();
        let body = [
            el(0x1549_A966, &info),
            el(0x1654_AE6B, &el(0xAE, &track)),
            el(0x1F43_B675, &cluster),
            el(0x1254_C367, SECRET),
            el(0x1941_A469, SECRET),
            el(0xEC, SECRET),
        ]
        .concat();
        join(&[&header, &el(0x1853_8067, &body), SECRET])
    }
}

#[test]
fn a_webm_keeps_its_picture_and_loses_the_rest() {
    for codec in [b"V_VP9", b"V_AV1"] {
        let before = Webm { codec, ..Webm::default() }.draw();
        check("webm", &before).unwrap();
        let after = clean("webm", before.clone()).unwrap();
        // Only what lay after the video is cut off.
        assert_eq!(after.len(), before.len() - SECRET.len());
        assert!(!has(&after, SECRET));
        check("webm", &after).unwrap();
        assert_eq!(clean("webm", after.clone()).unwrap(), after);
    }
}

#[test]
fn a_webm_is_held_to_its_limits() {
    let say = |w: Webm| refused("webm", &w.draw());
    check("webm", &Webm { duration: 20_000.0, block_at: 20_000, ..Webm::default() }.draw()).unwrap();
    assert!(say(Webm { duration: 20_001.0, ..Webm::default() }).contains("20 seconds"));
    assert!(say(Webm { duration: f64::NAN, ..Webm::default() }).contains("20 seconds"));
    // A header that says less than the frames take.
    assert!(say(Webm { block_at: 20_001, ..Webm::default() }).contains("20 seconds"));
    check("webm", &Webm { width: 1920, frame_width: 1920, ..Webm::default() }.draw()).unwrap();
    assert!(say(Webm { width: 1921, ..Webm::default() }).contains("1920 pixels"));
    for codec in [b"V_VP9", b"V_AV1"] {
        assert!(say(Webm { codec, frame_width: 1921, ..Webm::default() }).contains("1920 pixels"));
    }
    assert!(say(Webm { kind: 2, ..Webm::default() }).contains("sound"));
    assert!(say(Webm { codec: b"V_VP8", ..Webm::default() }).contains("VP9 or AV1"));
}

#[test]
fn damaged_clips_are_refused_or_cleaned_never_worse() {
    let av1 = Webm { codec: b"V_AV1", ..Webm::default() }.draw();
    for (ext, whole) in [("mp4", Mp4::default().draw()), ("webm", Webm::default().draw()), ("webm", av1)] {
        for i in 0..whole.len() {
            let _ = clean(ext, whole[..i].to_vec());
            for bits in [0xFF, 0x80, 0x01] {
                let mut bent = whole.clone();
                bent[i] ^= bits;
                let _ = clean(ext, bent);
            }
            // Huge numbers where counts and sizes are.
            let mut bent = whole.clone();
            bent.iter_mut().skip(i).take(4).for_each(|b| *b = 0xFF);
            let _ = clean(ext, bent);
        }
    }
}

/// For clips made by a real encoder: `CLIPS=dir cargo test -p witty-format real_clips -- --ignored` cleans every one
/// into a `.clean` file beside it, to be played.
#[test]
#[ignore = "needs clips made by hand"]
fn real_clips() {
    let dir = std::env::var("CLIPS").unwrap();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_owned();
        if ext != "mp4" && ext != "webm" {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        match clean(&ext, std::fs::read(&path).unwrap()) {
            Ok(out) => {
                println!("{name}: ok");
                std::fs::write(path.with_file_name(format!("clean-{name}")), out).unwrap();
            }
            Err(e) => println!("{name}: {e}"),
        }
    }
}
