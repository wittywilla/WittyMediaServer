// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The archive: what is written, what is refused, and that nothing a stranger sends makes the reader panic.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::Cursor;

use common::{NOW, info, png, zip_of, zip_with};
use serde_json::{Value, json};
use witty_format::file::TOO_OLD;
use witty_format::{Document, Package};

const PLAIN: &str = r#"{"format":"wittyinfo","version":2}"#;
const WITH_PICTURE: &str =
    r#"{"format":"wittyinfo","version":2,"pictures":[{"id":"p1","role":"poster","file":"images/a.png"}]}"#;

fn refused(data: &[u8]) -> String {
    Package::load(data).unwrap_err().to_string()
}

#[test]
fn what_is_written_is_the_same_each_time_and_others_read_it() {
    let mut p = info();
    p.add_file("images/poster.png", png()).unwrap();
    p.add(&["pictures"], json!({"role": "poster", "file": "images/poster.png"}).as_object().unwrap().clone()).unwrap();
    let a = p.to_bytes_at(NOW).unwrap();
    assert_eq!(a, p.to_bytes_at(NOW).unwrap());
    assert_eq!(&a[..4], b"PK\x03\x04");
    assert_eq!(&a[30..43], b"manifest.json");
    assert!(a[43..].starts_with(b"{"));
    assert!(a[43..200].windows(8).any(|w| w == b"\"format\""));

    let mut z = zip::ZipArchive::new(Cursor::new(&a)).unwrap();
    assert_eq!(z.len(), 2);
    let mut member = z.by_name("images/poster.png").unwrap();
    let mut got = Vec::new();
    std::io::Read::read_to_end(&mut member, &mut got).unwrap();
    assert_eq!(got, png());

    let read = Package::load(&a).unwrap();
    assert_eq!(read.files["images/poster.png"], png());
    assert!(read.doc.report.problems.is_empty());
    // Saving without a change gives the same file.
    assert_eq!(read.to_bytes_at("2030-01-01T00:00:00Z").unwrap(), a);
}

#[test]
fn a_bare_manifest_is_read_and_can_name_no_member() {
    let p = Package::load(WITH_PICTURE.as_bytes()).unwrap();
    assert!(p.doc.report.is_aside("/pictures/0"));
    assert!(witty_format::info::pictures(&p.doc).is_empty());
    let (_, archive) = Document::open(Cursor::new(PLAIN.as_bytes())).unwrap();
    assert!(archive.is_none());
}

#[test]
fn version_1_and_files_that_do_not_say_what_they_are() {
    let v1 = r#"{"format":"wittyinfo","version":1,"scope":"item"}"#;
    assert_eq!(refused(v1.as_bytes()), format!("version: {TOO_OLD}"));
    assert!(refused(zip_with(v1, &[]).as_slice()).contains(TOO_OLD));
    for bad in [r#"{"version":2}"#, r#"{"wittyplay":"x"}"#, "{}"] {
        assert!(refused(bad.as_bytes()).contains("doesn't say what it is"), "{bad}");
    }
    assert!(refused(br#"{"format":"wittyrelay","version":2}"#).contains("not a kind"));
    assert!(refused(br#"{"format":"wittyinfo"}"#).contains("version"));
    assert!(refused(br#"{"format":"wittyinfo","version":"2"}"#).contains("version"));
    assert!(refused(b"[1]").contains("one JSON object"));
    assert!(refused(b"not JSON").contains("manifest.json"));
}

#[test]
fn a_newer_version_is_read_and_not_lowered() {
    let mut p = Package::load(br#"{"format":"wittyinfo","version":3,"new":true}"#).unwrap();
    assert!(p.doc.newer());
    p.change(|m| drop(m.insert("notes".into(), "x".into()))).unwrap();
    let again = Package::load(&p.to_bytes_at(NOW).unwrap()).unwrap();
    assert_eq!(again.doc.manifest["version"], 3);
    assert_eq!(again.doc.manifest["new"], true);
}

#[test]
fn archives_that_are_refused() {
    let m = PLAIN.as_bytes();
    for name in ["../up", "/abs", "a/../b", ".hidden", "a\\b", "images/.x", "a/b/c/d/e"] {
        assert!(refused(&zip_with(PLAIN, &[(name, b"x")])).contains("plain relative name"), "{name}");
    }
    assert!(refused(&zip_with(PLAIN, &[("t/a", b"x"), ("T/a", b"y")])).contains("twice"));
    assert!(refused(&zip_of(&[("t/a", b"x")])).contains("no manifest.json"));
    assert!(refused(&zip_of(&[("t/a", b"x"), ("manifest.json", m)])).contains("come first"));
    let many: Vec<String> = (0..512).map(|i| format!("t/{i}")).collect();
    let many: Vec<(&str, &[u8])> = many.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert!(refused(&zip_with(PLAIN, &many)).contains("more than 512"));
    let zeros = vec![0u8; 3 << 20];
    assert!(refused(&zip_with(PLAIN, &[("t/zeros", &zeros)])).contains("too tightly"));
    let big = vec![0u8; (4 << 20) + 1];
    assert!(refused(&zip_with(PLAIN, &[("t/big", &big)])).contains("larger than"));
    assert!(refused(&zip_with(PLAIN, &[("images/a.png", b"not a picture")])).contains("picture"));
    assert!(refused(&zip_with(PLAIN, &[("images/a.jpg", &png())])).contains("something else"));
    assert!(refused(&zip_with(PLAIN, &[("subtitles/a.srt", b"\xff")])).contains("UTF-8"));
    assert!(refused(&zip_with(PLAIN, &[("clips/a.mp4", b"MZ")])).contains("clips"));
    assert!(refused(&zip_with(PLAIN, &[("data/a.json", b"[")])).contains("data/a.json"));
    let huge = format!(r#"{{"format":"wittyinfo","version":2,"x":"{}"}}"#, "a".repeat(2 << 20));
    assert!(refused(huge.as_bytes()).contains("larger than"));
    assert!(refused(b"PK\x03\x04").contains("can't be read"));
    assert!(refused(b"PK").contains("can't be read"));
}

/// Where each record of a kind starts.
fn records(data: &[u8], sig: &[u8]) -> Vec<usize> {
    (0..data.len() - 3).filter(|&i| &data[i..i + 4] == sig).collect()
}

#[test]
fn a_list_and_headers_that_disagree() {
    let good = zip_with(PLAIN, &[("t/a", b"some words")]);
    assert!(Package::load(&good).is_ok());
    let list = records(&good, b"PK\x01\x02");
    let local = records(&good, b"PK\x03\x04");
    let patch = |at: usize, bytes: &[u8]| {
        let mut bad = good.clone();
        bad[at..at + bytes.len()].copy_from_slice(bytes);
        refused(&bad)
    };
    // The size, the method and the name of the second member, in its own header only.
    assert!(patch(local[1] + 22, &99u32.to_le_bytes()).contains("don't agree"));
    assert!(patch(local[1] + 8, &0u16.to_le_bytes()).contains("don't agree"));
    assert!(patch(local[1] + 30, b"u").contains("don't agree"));
    // Encrypted, a link, and ZIP64 sizes.
    assert!(patch(list[1] + 8, &1u16.to_le_bytes()).contains("encrypted"));
    let mut link = good.clone();
    link[list[1] + 5] = 3; // written on a Unix system, where there are links
    link[list[1] + 38..list[1] + 42].copy_from_slice(&(0o120_777u32 << 16).to_le_bytes());
    assert!(refused(&link).contains("links"));
    assert!(patch(list[1] + 24, &u32::MAX.to_le_bytes()).contains("ZIP64"));
    // Two entries for the same bytes.
    assert!(!patch(list[1] + 42, &0u32.to_le_bytes()).is_empty());
    // A size that lies in both places: what really comes out counts.
    let mut lie = good.clone();
    lie[list[1] + 24..list[1] + 28].copy_from_slice(&3u32.to_le_bytes());
    lie[local[1] + 22..local[1] + 26].copy_from_slice(&3u32.to_le_bytes());
    assert!(refused(&lie).contains("damaged"));
}

#[test]
fn members_that_overlap() {
    // The stored manifest is made to claim the bytes of the member after it.
    let good = zip_with(PLAIN, &[("t/a", b"some words")]);
    let list = records(&good, b"PK\x01\x02")[0];
    let mut bad = good.clone();
    let longer = (PLAIN.len() as u32 + 20).to_le_bytes();
    for at in [list + 20, list + 24, 18, 22] {
        bad[at..at + 4].copy_from_slice(&longer);
    }
    assert!(refused(&bad).contains("overlap"));
}

#[test]
fn a_member_is_only_unpacked_when_asked_for() {
    let data = zip_with(WITH_PICTURE, &[("images/a.png", b"broken")]);
    let (doc, archive) = Document::open(Cursor::new(&data)).unwrap();
    assert!(doc.report.problems.is_empty());
    assert!(archive.unwrap().read("images/a.png").is_err());
}

/// A small generator, so that every run tries the same damage.
struct Random(u64);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below.max(1) as u64) as usize
    }

    fn damage(&mut self, of: &[u8]) -> Vec<u8> {
        let mut out = of.to_vec();
        for _ in 0..=self.next(6) {
            if out.is_empty() {
                break;
            }
            let at = self.next(out.len());
            match self.next(6) {
                0 => out[at] = self.next(256) as u8,
                1 => out[at] ^= 1 << self.next(8),
                2 => out.truncate(at),
                3 => {
                    let end = (at + 4).min(out.len());
                    out[at..end].fill(if self.next(2) == 0 { 0xFF } else { 0 });
                }
                4 => out.insert(at, b"[{\"9:e.-<"[self.next(9)]),
                _ => {
                    let len = self.next(40).min(out.len() - at);
                    let piece = out[at..at + len].to_vec();
                    let to = self.next(out.len());
                    out.splice(to..to, piece);
                }
            }
        }
        out
    }
}

#[test]
fn damaged_files_never_panic() {
    let manifest = json!({"format": "wittyinfo", "version": 2,
        "cuts": [{"id": "c", "duration": 100}],
        "segments": [{"id": "s", "type": "intro", "start": "0:01", "end": 9}],
        "pictures": [{"id": "p", "role": "poster", "file": "images/a.png"}],
        "disc": {"titles": [{"id": "t", "number": 1, "kind": "decoy"}]}})
    .to_string();
    let picture = png();
    let zip = zip_with(&manifest, &[("images/a.png", &picture), ("t/a", &[7u8; 500])]);
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for round in 0..6000 {
        let of = if round % 2 == 0 { zip.as_slice() } else { manifest.as_bytes() };
        let bad = random.damage(of);
        if let Ok(p) = Package::load(&bad) {
            let _ = witty_format::info::segments(&p.doc);
            let _ = witty_format::info::disc_titles(&p.doc);
            let _ = witty_format::fit::fit(&p.doc, &witty_format::fit::Media::default());
            let _ = p.to_bytes_at(NOW);
        }
    }
    for _ in 0..2000 {
        let value: Result<Value, _> = witty_format::json::parse(&random.damage(manifest.as_bytes()));
        drop(value);
    }
}
