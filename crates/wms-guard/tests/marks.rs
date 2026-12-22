// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The marks a protected input carries, made by hand, because no tool here can make them; and clean files made with
//! FFmpeg, which must pass.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use wms_guard::{DISC_REFUSAL, Mark, REFUSAL, Range, check, check_disc, check_ranges, check_stream};
use wms_media::MediaInfo;

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&p, bytes).unwrap();
    p
}

fn refused(dir: &Path, name: &str, bytes: &[u8]) -> bool {
    check(&write(dir, name, bytes), None).is_err()
}

fn mark_of(dir: &Path, name: &str, bytes: &[u8]) -> Option<Mark> {
    check(&write(dir, name, bytes), None).err().map(|r| r.mark())
}

// ----- MP4 -----

fn mp4_box(kind: &str, body: &[u8]) -> Vec<u8> {
    let n = 8 + body.len();
    let mut v = (n as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind.as_bytes());
    v.extend_from_slice(body);
    v
}

fn movie_with_entry(entry_kind: &str) -> Vec<u8> {
    let entry = mp4_box(entry_kind, &[0; 28]);
    let mut stsd_body = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd_body.extend(entry);
    let stsd = mp4_box("stsd", &stsd_body);
    let moov = mp4_box("moov", &mp4_box("trak", &mp4_box("mdia", &mp4_box("minf", &mp4_box("stbl", &stsd)))));
    let mut f = mp4_box("ftyp", b"isom\0\0\0\0");
    f.extend(moov);
    f
}

#[test]
fn mp4_encrypted_sample_entries() {
    let dir = tempfile::tempdir().unwrap();
    for kind in ["encv", "enca", "enct", "encs", "drms", "drmi"] {
        assert_eq!(mark_of(dir.path(), &format!("{kind}.mp4"), &movie_with_entry(kind)), Some(Mark::Mp4), "{kind}");
    }
    // The old store's tracks, as the Go test had them.
    let mut f = mp4_box("ftyp", b"M4P \0\0\0\0");
    f.extend_from_slice(&movie_with_entry("drms")[16..]);
    assert!(refused(dir.path(), "old.m4p", &f));
    for kind in ["avc1", "hvc1", "mp4a"] {
        assert!(!refused(dir.path(), &format!("{kind}.mp4"), &movie_with_entry(kind)), "{kind}");
    }
}

#[test]
fn mp4_key_boxes() {
    let dir = tempfile::tempdir().unwrap();
    let with = |name: &str, moov_body: Vec<u8>| {
        let mut f = mp4_box("ftyp", b"isom\0\0\0\0");
        f.extend(mp4_box("moov", &moov_body));
        refused(dir.path(), name, &f)
    };
    assert!(with("pssh.mp4", mp4_box("pssh", &[0; 24])));
    assert!(with("senc.mp4", mp4_box("trak", &mp4_box("senc", &[0; 8]))));
    assert!(with("sinf.mp4", mp4_box("trak", &mp4_box("mdia", &mp4_box("sinf", &[0; 8])))));
    assert!(!with("clear.mp4", mp4_box("trak", &mp4_box("mdia", &mp4_box("mdhd", &[0; 24])))));
    // The words in a title or a free-form box mean nothing: only structure counts.
    assert!(!with("title.mp4", mp4_box("udta", b"A title with encv enca pssh senc drms sinf inside")));
}

#[test]
fn mp4_fragments_and_wide_boxes() {
    let dir = tempfile::tempdir().unwrap();
    let mut f = mp4_box("ftyp", b"iso5\0\0\0\0");
    f.extend(mp4_box("moof", &mp4_box("traf", &mp4_box("senc", &[0; 8]))));
    assert!(refused(dir.path(), "frag.mp4", &f));
    let mut clear = mp4_box("ftyp", b"iso5\0\0\0\0");
    clear.extend(mp4_box("moof", &mp4_box("traf", &mp4_box("tfhd", &[0; 8]))));
    assert!(!refused(dir.path(), "fragclear.mp4", &clear));
    // A box with a 64-bit size holds the movie.
    let inner = mp4_box("trak", &mp4_box("senc", &[0; 8]));
    let mut big = mp4_box("ftyp", b"isom\0\0\0\0");
    big.extend(1u32.to_be_bytes());
    big.extend(b"moov");
    big.extend((16 + inner.len() as u64).to_be_bytes());
    big.extend(inner);
    assert!(refused(dir.path(), "wide.mp4", &big));
}

#[test]
fn mp4_hostile_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let mut f = mp4_box("ftyp", b"isom\0\0\0\0");
    f.extend(u32::MAX.to_be_bytes());
    f.extend(b"moov");
    f.extend([0; 64]);
    assert!(!refused(dir.path(), "a.mp4", &f));
    let mut g = mp4_box("ftyp", b"isom\0\0\0\0");
    g.extend(4u32.to_be_bytes());
    g.extend(b"moov");
    assert!(!refused(dir.path(), "b.mp4", &g));
    let mut h = mp4_box("ftyp", b"isom\0\0\0\0");
    h.extend(1u32.to_be_bytes());
    h.extend(b"moov");
    h.extend(u64::MAX.to_be_bytes());
    assert!(!refused(dir.path(), "c.mp4", &h));
    let mut many = mp4_box("ftyp", b"isom\0\0\0\0");
    for _ in 0..20_000 {
        many.extend(mp4_box("free", &[]));
    }
    assert!(!refused(dir.path(), "many.mp4", &many));
    let mut deep = mp4_box("senc", &[0; 4]);
    for _ in 0..200 {
        deep = mp4_box("trak", &deep);
    }
    let mut d = mp4_box("ftyp", b"isom\0\0\0\0");
    d.extend(mp4_box("moov", &deep));
    assert!(!refused(dir.path(), "deep.mp4", &d), "past the depth limit nothing is followed");
}

// ----- Matroska -----

fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    if body.len() < 0x7F {
        out.push(0x80 | body.len() as u8);
    } else {
        out.push(0x40 | (body.len() >> 8) as u8);
        out.push(body.len() as u8);
    }
    out.extend_from_slice(body);
    out
}

fn unknown(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend([0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    out.extend_from_slice(body);
    out
}

const ID_TRACKS: [u8; 4] = [0x16, 0x54, 0xAE, 0x6B];
const ID_CLUSTER: [u8; 4] = [0x1F, 0x43, 0xB6, 0x75];

fn ebml() -> Vec<u8> {
    el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska"))
}

fn segment(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut f = ebml();
    f.extend(unknown(&[0x18, 0x53, 0x80, 0x67], &parts.concat()));
    f
}

fn tracks(parts: &[Vec<u8>]) -> Vec<u8> {
    el(&ID_TRACKS, &parts.concat())
}

fn entry(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut body = el(&[0xD7], &[1]);
    body.extend(parts.concat());
    el(&[0xAE], &body)
}

fn encodings(parts: &[Vec<u8>]) -> Vec<u8> {
    el(&[0x6D, 0x80], &el(&[0x62, 0x40], &parts.concat()))
}

fn enc_type(v: u8) -> Vec<u8> {
    el(&[0x50, 0x33], &[v])
}

fn encryption() -> Vec<u8> {
    el(&[0x50, 0x35], &el(&[0x47, 0xE1], &[5]))
}

/// Every mark a byte search would look for, as bytes inside a codec's private data.
fn lookalike() -> Vec<u8> {
    el(&[0x63, 0xA2], &[0x16, 0x54, 0xAE, 0x6B, 0x6D, 0x80, 0x88, 0x50, 0x35, 0x80, 0x50, 0x33, 0x81, 0x01])
}

fn seek_head(pos: &[u8]) -> Vec<u8> {
    el(&[0x11, 0x4D, 0x9B, 0x74], &el(&[0x4D, 0xBB], &[el(&[0x53, 0xAB], &ID_TRACKS), el(&[0x53, 0xAC], pos)].concat()))
}

#[test]
fn matroska_by_structure() {
    let dir = tempfile::tempdir().unwrap();
    let cluster = unknown(&ID_CLUSTER, &[0xE7, 0x81, 0x00]);
    let cases: Vec<(&str, Vec<u8>, bool)> = vec![
        ("encryption", segment(&[tracks(&[entry(&[encodings(&[enc_type(1), encryption()])])])]), true),
        ("encryption alone", segment(&[tracks(&[entry(&[encodings(&[encryption()])])])]), true),
        ("encryption by type alone", segment(&[tracks(&[entry(&[encodings(&[enc_type(1)])])])]), true),
        (
            "a second track encrypted",
            segment(&[tracks(&[entry(&[lookalike()]), entry(&[encodings(&[encryption()])])])]),
            true,
        ),
        ("compression", segment(&[tracks(&[entry(&[encodings(&[enc_type(0)])])])]), false),
        ("marks in codec data", segment(&[seek_head(&[0x18]), tracks(&[entry(&[lookalike()])])]), false),
        ("marks in pictures", segment(&[tracks(&[entry(&[])]), unknown(&ID_CLUSTER, &lookalike())]), false),
        ("no tracks", segment(&[]), false),
        (
            "encryption found by the seek index",
            {
                let pos = seek_head(&[0]).len() + cluster.len();
                segment(&[seek_head(&[pos as u8]), cluster.clone(), tracks(&[entry(&[encodings(&[encryption()])])])])
            },
            true,
        ),
        (
            "clear behind a seek index",
            {
                let pos = seek_head(&[0]).len() + cluster.len();
                segment(&[seek_head(&[pos as u8]), cluster.clone(), tracks(&[entry(&[])])])
            },
            false,
        ),
        (
            "encryption past the first read",
            {
                let mut pad = vec![0xEC, 0x10, 0x22, 0x00, 0x00];
                pad.extend(vec![0; 0x22_0000]);
                let index = |pos: usize| seek_head(&[(pos >> 16) as u8, (pos >> 8) as u8, pos as u8]);
                let pos = index(0).len() + pad.len();
                segment(&[index(pos), pad, tracks(&[entry(&[encodings(&[encryption()])])])])
            },
            true,
        ),
    ];
    for (name, file, want) in cases {
        let got = refused(dir.path(), &format!("{}.mkv", name.replace(' ', "-")), &file);
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn matroska_flat_forms() {
    let dir = tempfile::tempdir().unwrap();
    let head = [0x1A, 0x45, 0xDF, 0xA3, 0x80, 0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
    let mk = |body: &[u8]| [head.to_vec(), el(&ID_TRACKS, body)].concat();
    assert!(refused(dir.path(), "enc.mkv", &mk(&[0x6D, 0x80, 0x88, 0x50, 0x33, 0x81, 0x01, 0x50, 0x35, 0x80])));
    assert!(!refused(dir.path(), "comp.mkv", &mk(&[0x6D, 0x80, 0x84, 0x50, 0x33, 0x81, 0x00])));
    let mut data = mk(&[0x83, 0x81, 0x01]);
    data.extend([0x6D, 0x80, 0x50, 0x35, 0x50, 0x33, 0x81, 0x01]);
    assert!(!refused(dir.path(), "data.mkv", &data));
}

#[test]
fn matroska_hostile() {
    let dir = tempfile::tempdir().unwrap();
    // Track entries nested without end: the walk stops at its depth limit, with no stack overflow.
    let mut nested = Vec::new();
    for _ in 0..200_000 {
        nested.extend([0xAE, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    }
    assert!(!refused(dir.path(), "nested.mkv", &segment(&[unknown(&ID_TRACKS, &nested)])));
    for pos in [&[0xFF, 0xFF, 0xFF][..], &[0][..]] {
        assert!(!refused(dir.path(), "seek.mkv", &segment(&[seek_head(pos), tracks(&[entry(&[])])])));
    }
    assert!(!refused(dir.path(), "cut.mkv", &[0x1A, 0x45, 0xDF, 0xA3]));
    assert!(!refused(dir.path(), "zero.mkv", &[0x1A, 0x45, 0xDF, 0xA3, 0x00, 0x00, 0x00]));
}

// ----- ASF, TiVo -----

const ASF_HEADER: [u8; 16] =
    [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C];
const ASF_ENCRYPTION: [u8; 16] =
    [0xFB, 0xB3, 0x11, 0x22, 0x23, 0xBD, 0xD2, 0x11, 0xB4, 0xB7, 0x00, 0xA0, 0xC9, 0x55, 0xFC, 0x6E];
const ASF_EXT: [u8; 16] =
    [0x14, 0xE6, 0x8A, 0x29, 0x22, 0x26, 0x17, 0x4C, 0xB9, 0x35, 0xDA, 0xE0, 0x7E, 0xE9, 0x28, 0x9C];

#[test]
fn asf_encryption_objects() {
    let dir = tempfile::tempdir().unwrap();
    for (name, guid) in [("enc.wmv", ASF_ENCRYPTION), ("ext.wmv", ASF_EXT)] {
        let mut f = ASF_HEADER.to_vec();
        f.extend([0; 30]);
        f.extend(guid);
        assert_eq!(mark_of(dir.path(), name, &f), Some(Mark::Asf));
    }
    let mut plain = ASF_HEADER.to_vec();
    plain.extend([0; 64]);
    assert!(!refused(dir.path(), "plain.wmv", &plain));
}

#[test]
fn tivo_recordings() {
    let dir = tempfile::tempdir().unwrap();
    let mut f = b"TiVo".to_vec();
    f.extend([0; 64]);
    assert_eq!(mark_of(dir.path(), "rec.tivo", &f), Some(Mark::TiVo));
}

// ----- MPEG-TS -----

fn ts_packets(count: usize, scrambled: impl Fn(usize) -> bool, unit: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..count {
        out.extend(vec![0u8; unit - 188]);
        let flags = if scrambled(i) { 0xC0 } else { 0x00 };
        out.extend([0x47, 0x01, 0x00, 0x10 | flags]);
        out.extend(vec![0u8; 184]);
    }
    out
}

#[test]
fn transport_stream_scrambling() {
    let dir = tempfile::tempdir().unwrap();
    for unit in [188, 192] {
        let name = |s: &str| format!("{s}{unit}.ts");
        assert!(!refused(dir.path(), &name("clear"), &ts_packets(2000, |_| false, unit)));
        assert!(refused(dir.path(), &name("all"), &ts_packets(2000, |_| true, unit)));
        // 3% scrambled is below the line; 10% is above it.
        assert!(!refused(dir.path(), &name("few"), &ts_packets(2000, |i| i % 33 == 0, unit)));
        assert_eq!(
            mark_of(dir.path(), &name("some"), &ts_packets(2000, |i| i % 10 == 0, unit)),
            Some(Mark::TransportScrambling)
        );
        // Only the middle of a long recording scrambled (past the first 2 MiB read).
        let n = 40_000;
        assert!(refused(
            dir.path(),
            &name("middle"),
            &ts_packets(n, |i| (n / 2 - 1500..n / 2 + 1500).contains(&i), unit)
        ));
        assert!(!refused(dir.path(), &name("longclear"), &ts_packets(n, |_| false, unit)));
    }
    assert!(!refused(dir.path(), "short.ts", &ts_packets(3, |_| true, 188)));
}

// ----- DVD packs -----

fn pack(scrambled: bool, nav_first: bool) -> Vec<u8> {
    let mut p = vec![0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 0x89, 0xC3, 0xF8, 0xF8]; // stuffing length 0
    if nav_first {
        p.extend([0, 0, 1, 0xBF, 0, 4, 0, 0, 0, 0]);
    }
    p.extend([0, 0, 1, 0xE0, 0x07, 0xEC]);
    p.extend([if scrambled { 0x90 } else { 0x80 }, 0x00, 0x00]);
    p.resize(2048, 0);
    p
}

fn vob(sectors: usize, scrambled_at: &[usize]) -> Vec<u8> {
    (0..sectors).flat_map(|i| pack(scrambled_at.contains(&i), i % 2 == 0)).collect()
}

#[test]
fn program_stream_scrambling() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!refused(dir.path(), "clear.vob", &vob(1000, &[])));
    assert_eq!(mark_of(dir.path(), "first.vob", &vob(1000, &[0])), Some(Mark::ProgramScrambling));
    assert!(refused(dir.path(), "mid.vob", &vob(1000, &[520])));
    // Past what is sampled isn't looked at.
    assert!(!refused(dir.path(), "late.vob", &vob(2000, &[1900])));
    // Every scrambling bit pattern counts.
    for flags in [0x90u8, 0xA0, 0xB0] {
        let mut v = vob(10, &[]);
        let at = pack(false, true).iter().position(|&b| b == 0x80).unwrap();
        v[at] = flags;
        assert!(refused(dir.path(), "bits.vob", &v), "{flags:x}");
    }
}

/// The stretches a disc module names are checked, not only the start of their files: a clear menu can front a
/// scrambled title in the same file.
#[test]
fn stretches_of_files_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let mut packs = vob(100, &[]);
    packs.extend(vob(100, &(0..100).collect::<Vec<_>>()));
    let file = write(dir.path(), "VIDEO_TS/VTS_01_1.VOB", &packs);
    let list = dir.path().join("list.ffconcat");
    let range = |offset: u64, length: u64| Range { file: file.clone(), offset, length };
    let clear = check_ranges(&list, &[range(0, 100 * 2048)]).unwrap();
    assert_eq!(clear.as_path(), list, "what FFmpeg is given is the list");
    let err = check_ranges(&list, &[range(0, 2048), range(100 * 2048, 100 * 2048)]).unwrap_err();
    assert_eq!((err.mark(), err.message()), (Mark::ProgramScrambling, DISC_REFUSAL));
    assert!(check_ranges(&list, &[range(0, 2048), range(1 << 40, 2048)]).is_ok(), "past the end reads nothing");
}

// ----- What the probe says -----

fn stream(tag: &str) -> wms_media::StreamInfo {
    serde_json::from_value(serde_json::json!({"index": 0, "kind": "video", "codec": "h264", "codecTag": tag})).unwrap()
}

#[test]
fn probe_marks() {
    let dir = tempfile::tempdir().unwrap();
    let clear = write(dir.path(), "a.mkv", &segment(&[tracks(&[entry(&[])])]));
    let mut info = MediaInfo { container: "matroska,webm".into(), ..MediaInfo::default() };
    assert!(check(&clear, Some(&info)).is_ok());
    info.encrypted = true;
    assert_eq!(check(&clear, Some(&info)).unwrap_err().mark(), Mark::ProbeEncrypted);
    info.encrypted = false;
    for tag in ["encv", "enca", "enct", "encs", "drms", "drmi", "sinf", "cenc", "cbcs", "ENCV", "Cenc"] {
        info.streams = vec![stream("avc1"), stream(tag)];
        assert_eq!(check(&clear, Some(&info)).unwrap_err().mark(), Mark::ProbeCodecTag, "{tag}");
    }
    for tag in ["", "avc1", "hvc1", "mp4a"] {
        info.streams = vec![stream(tag)];
        assert!(check(&clear, Some(&info)).is_ok(), "{tag}");
    }
    info.streams.clear();
    info.encrypted = true;
    assert!(check_stream("http://127.0.0.1/x", b"", Some(&info)).is_err());
}

// ----- Streams -----

#[test]
fn stream_heads() {
    let r = check_stream("http://127.0.0.1:1/a.mp4", &movie_with_entry("encv"), None).unwrap_err();
    assert_eq!(r.to_string(), REFUSAL);
    assert!(check_stream("http://127.0.0.1:1/a.mp4", &movie_with_entry("avc1"), None).is_ok());
    assert!(check_stream("pipe:0", &ts_packets(500, |_| true, 188), None).is_err());
    assert!(check_stream("pipe:0", &ts_packets(500, |_| false, 188), None).is_ok());
    assert!(check_stream("pipe:0", &segment(&[tracks(&[entry(&[encodings(&[encryption()])])])]), None).is_err());
    assert!(check_stream("pipe:0", b"TiVo\0\0\0\0", None).is_err());
    assert!(check_stream("pipe:0", &vob(10, &[3]), None).is_err());
    assert!(check_stream("pipe:0", b"", None).is_ok());
    let ok = check_stream("rtsp://x/y", &[1, 2, 3], None).unwrap();
    assert_eq!(ok.as_os_str(), "rtsp://x/y");
}

// ----- Discs -----

fn clear_unit() -> Vec<u8> {
    let mut u = vec![0u8; 6144];
    for i in 0..32 {
        u[i * 192 + 4] = 0x47;
    }
    u
}

fn encrypted_unit() -> Vec<u8> {
    let mut u = vec![0xAAu8; 6144];
    u[..4].copy_from_slice(&[0xC0, 0, 0, 0]);
    u[4] = 0x47;
    u
}

fn m2ts(unit: &[u8], units: usize) -> Vec<u8> {
    unit.repeat(units)
}

#[test]
fn dvd_folders() {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, vob: &[u8]| {
        let root = dir.path().join(name);
        write(&root, "VIDEO_TS/VTS_01_1.VOB", vob);
        write(&root, "VIDEO_TS/VIDEO_TS.IFO", b"DVDVIDEO-VMG");
        root
    };
    assert!(check_disc(&make("clear", &vob(500, &[]))).is_ok());
    let bad = make("bad", &vob(500, &[0]));
    let r = check_disc(&bad).unwrap_err();
    assert_eq!(r.mark(), Mark::Css);
    assert!(r.to_string().starts_with("This disc is encrypted"));
    assert!(check_disc(&bad.join("VIDEO_TS")).is_err());
    assert!(check(&bad, None).is_err());
    assert!(check(&make("mid", &vob(2000, &[1000, 1001, 1002])), None).is_err());
    assert!(check(&make("end", &vob(2000, &(1930..2000).collect::<Vec<_>>())), None).is_err());
    let low = dir.path().join("low");
    write(&low, "video_ts/vts_01_1.vob", &vob(300, &[0]));
    assert!(check(&low, None).is_err());
}

#[test]
fn bluray_folders() {
    let dir = tempfile::tempdir().unwrap();
    let clear = dir.path().join("clear");
    write(&clear, "BDMV/STREAM/00000.m2ts", &m2ts(&clear_unit(), 64));
    write(&clear, "BDMV/index.bdmv", b"INDX");
    assert!(check_disc(&clear).is_ok());
    assert!(check_disc(&clear.join("BDMV")).is_ok());

    let bad = dir.path().join("bad");
    write(&bad, "BDMV/STREAM/00000.m2ts", &m2ts(&encrypted_unit(), 64));
    let r = check_disc(&bad).unwrap_err();
    assert_eq!((r.mark(), r.message()), (Mark::Aacs, wms_guard::DISC_REFUSAL));
    assert!(check_disc(&bad.join("BDMV")).is_err());
    let lower = dir.path().join("lower");
    write(&lower, "bdmv/stream/00000.M2TS", &m2ts(&encrypted_unit(), 64));
    assert!(check(&lower, None).is_err());
    // A clear intro in front of an encrypted film: only the middle shows it.
    let mixed = dir.path().join("mixed");
    let mut film = m2ts(&clear_unit(), 40);
    film.extend(m2ts(&encrypted_unit(), 120));
    write(&mixed, "BDMV/STREAM/00001.m2ts", &film);
    assert!(check_disc(&mixed).is_err());

    // An AACS folder and nothing to read: nothing could be checked, so it counts.
    let nothing = dir.path().join("nothing");
    write(&nothing, "AACS/Unit_Key_RO.inf", b"keys");
    assert_eq!(check_disc(&nothing).unwrap_err().mark(), Mark::AacsFolder);
    // An AACS folder left behind by a rip whose streams are clear.
    write(&clear, "AACS/MKB_RO.inf", b"x");
    assert!(check_disc(&clear).is_ok());
    assert!(check(&dir.path().join("missing"), None).is_ok());
    let empty = dir.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    assert!(check(&empty, None).is_ok());
}

#[test]
fn bluray_stream_files() {
    let dir = tempfile::tempdir().unwrap();
    assert!(refused(dir.path(), "enc.m2ts", &m2ts(&encrypted_unit(), 64)));
    assert!(!refused(dir.path(), "clear.m2ts", &m2ts(&clear_unit(), 64)));
    // Noise that isn't a disc stream is not called encrypted by being noisy.
    assert!(!refused(dir.path(), "noise.bin", &m2ts(&encrypted_unit(), 64)));
}

#[test]
fn disc_images() {
    let dir = tempfile::tempdir().unwrap();
    let mut dvd = vec![0u8; 2048 * 40];
    dvd.extend(vob(2000, &[]));
    assert!(check(&write(dir.path(), "clear.iso", &dvd), None).is_ok());
    let mut bad = vec![0u8; 2048 * 40];
    bad.extend(vob(2000, &[1200]));
    assert_eq!(check(&write(dir.path(), "bad.iso", &bad), None).unwrap_err().mark(), Mark::Css);

    let names = || {
        let mut v = b"AACS\0\0\0\0BDMV\0\0\0\0".to_vec();
        v.resize(2048 * 16, 0);
        v
    };
    let mut enc = names();
    enc.extend(m2ts(&encrypted_unit(), 2000));
    assert_eq!(check(&write(dir.path(), "enc.iso", &enc), None).unwrap_err().mark(), Mark::AacsFolder);
    let mut clear = names();
    clear.extend(m2ts(&clear_unit(), 2000));
    assert!(check(&write(dir.path(), "clearbd.iso", &clear), None).is_ok());
    // Joliet and UDF write names as UTF-16.
    let mut enc16: Vec<u8> = "AACS BDMV".bytes().flat_map(|c| [0, c]).collect();
    enc16.resize(2048 * 16, 0);
    enc16.extend(m2ts(&encrypted_unit(), 2000));
    assert!(check(&write(dir.path(), "enc16.img", &enc16), None).is_err());
    // A data disc of noise, with no names, passes.
    assert!(check(&write(dir.path(), "data.iso", &m2ts(&encrypted_unit(), 2000)), None).is_ok());
    assert!(check_disc(&dir.path().join("missing.iso")).is_ok());
}

// ----- Hostile bytes -----

#[test]
fn random_bodies_after_every_magic_never_hang() {
    let dir = tempfile::tempdir().unwrap();
    let magics: Vec<Vec<u8>> = vec![
        mp4_box("ftyp", b"isom\0\0\0\0"),
        vec![0x1A, 0x45, 0xDF, 0xA3],
        ASF_HEADER.to_vec(),
        vec![0, 0, 1, 0xBA, 0x44],
        b"TiVo".to_vec(),
        vec![0x47],
    ];
    let mut seed = 0x1234_5678_9ABC_DEF0u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for magic in &magics {
        for round in 0..30 {
            let mut f = magic.clone();
            let len = (next() % 5000) as usize;
            f.extend((0..len).map(|_| (next() >> 24) as u8));
            let p = write(dir.path(), &format!("r{round}.bin"), &f);
            let _ = check(&p, None);
            let _ = check_stream("x", &f, None);
        }
    }
}

// ----- Clean files from FFmpeg -----

fn ffmpeg_make(out: &Path, args: &[&str]) -> bool {
    Command::new("/opt/homebrew/bin/ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=64x48:rate=10:duration=1"])
        .args(["-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", "1", "-shortest"])
        .args(args)
        .arg(out)
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn clean_files_from_ffmpeg_pass() {
    if !Path::new("/opt/homebrew/bin/ffmpeg").exists() {
        eprintln!("no ffmpeg here; skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut made = 0;
    for (name, args) in [
        ("a.mp4", &["-c:v", "mpeg4", "-c:a", "aac"][..]),
        ("frag.mp4", &["-c:v", "mpeg4", "-c:a", "aac", "-movflags", "frag_keyframe+empty_moov"][..]),
        ("a.mkv", &["-c:v", "mpeg4", "-c:a", "aac"][..]),
        ("a.webm", &["-c:v", "libvpx", "-c:a", "libopus"][..]),
        ("a.ts", &["-c:v", "mpeg2video", "-c:a", "mp2"][..]),
        ("a.m2ts", &["-c:v", "mpeg2video", "-c:a", "mp2", "-f", "mpegts", "-mpegts_m2ts_mode", "1"][..]),
        ("a.vob", &["-c:v", "mpeg2video", "-c:a", "mp2", "-f", "vob"][..]),
        ("a.wmv", &["-c:v", "wmv2", "-c:a", "wmav2"][..]),
    ] {
        let out = dir.path().join(name);
        if ffmpeg_make(&out, args) {
            made += 1;
            assert!(check(&out, None).is_ok(), "{name} is clean");
            let bytes = fs::read(&out).unwrap();
            assert!(check_stream("pipe:0", &bytes, None).is_ok(), "{name} head is clean");
        } else {
            eprintln!("ffmpeg could not make {name}; skipped");
        }
    }
    assert!(made >= 3, "ffmpeg made too few files to mean anything: {made}");
}
