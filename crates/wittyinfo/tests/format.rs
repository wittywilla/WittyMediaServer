// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The format: reading, writing, every limit, unsafe names.

#![allow(clippy::unwrap_used)]

mod common;

use common::{picture, png, zip_of};
use serde_json::{Value, json};
use wittyinfo::identity::{FINGERPRINT_KIND, Video, fingerprint, match_video};
use wittyinfo::{ImageChange, Info};

const HAND_WRITTEN: &str = r#"{
  "format": "wittyinfo", "version": 1, "language": "eng",
  "identity": {"durationSec": "1:30:00", "fingerprint": {"kind": "sha256-headtail-v1", "value": "ab"}},
  "segments": [
    {"type": "credits", "start": "1:25:00"},
    {"id": "a", "type": "intro", "start": 45, "end": "1:30", "action": "auto", "label": "Opening"},
    {"type": "postcredits", "start": 5390, "end": 5400}
  ],
  "absent": ["recap"],
  "scenes": [{"title": "The long walk", "start": "12:00", "thumbnailAt": 725.5}],
  "filters": [{"category": "language", "severity": 2, "start": 600, "end": 601.2, "action": "mute"}],
  "metadata": {"title": "The Paper Lantern", "year": 2023, "genres": ["Drama"], "someday": true, "languages": ["jpn", "en_us"]},
  "playback": {"startAt": 3, "subtitleMode": "forced", "volumeDb": -3, "audioLanguage": "ger"},
  "translations": {"ger": {"segments": {"a": {"label": "Anfang"}}, "metadata": {"title": "Die Laterne"}}},
  "notes": "Times checked by hand.",
  "fromTheFuture": {"anything": [1, 2, 3]}
}"#;

fn manifest(extra: &str) -> Vec<u8> {
    format!(r#"{{"format":"wittyinfo","version":1{extra}}}"#).into_bytes()
}

fn refused(data: &[u8]) -> String {
    match Info::parse(data) {
        Ok(_) => panic!("read without complaint: {}", String::from_utf8_lossy(&data[..data.len().min(300)])),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_round_trip_keeps_everything() {
    let mut bom = b"\xef\xbb\xbf".to_vec();
    bom.extend_from_slice(HAND_WRITTEN.as_bytes());
    let mut x = Info::parse(&bom).unwrap();
    x.change_images("poster", ImageChange::Put { data: png(), add: false }).unwrap();
    x.put_subtitle("en.forced.srt", b"1\n00:00:01,000 --> 00:00:02,000\nHello\n".to_vec(), "en", true, false).unwrap();
    x.files.insert("tool-data/state.bin".into(), vec![1, 2, 3]);
    x.files.insert("images/nobody-names-me.png".into(), png());
    x.stamp(Some("Robin"), "1");
    let bytes = x.encode().unwrap();
    assert!(bytes.starts_with(b"PK\x03\x04"));
    // The manifest is first and stored, so it can be read without unpacking.
    assert_eq!(&bytes[30..43], b"manifest.json");
    assert_eq!(bytes[8..10], [0, 0]);

    let mut y = Info::parse(&bytes).unwrap();
    assert_eq!(y.pictures("poster"), ["images/poster.png"]);
    assert_eq!(y.files["tool-data/state.bin"], [1, 2, 3]);
    assert!(!y.files.contains_key("images/nobody-names-me.png"));
    let m = &y.manifest;
    assert_eq!(m["fromTheFuture"], json!({"anything": [1, 2, 3]}));
    assert_eq!(m["metadata"]["someday"], json!(true));
    // In time order, with ids, times as seconds and languages in their usual form.
    assert_eq!(m["segments"][0]["type"], "intro");
    assert_eq!(m["segments"][0]["end"], json!(90));
    assert!(m["segments"][1]["id"].as_str().unwrap().starts_with("seg-"));
    assert_eq!(m["identity"]["durationSec"], json!(5400));
    assert_eq!(m["language"], "en");
    assert_eq!(m["playback"]["audioLanguage"], "de");
    assert_eq!(m["metadata"]["languages"], json!(["ja", "en-US"]));
    assert_eq!(m["translations"]["de"]["segments"]["a"]["label"], "Anfang");
    assert_eq!(m["authorship"]["author"], "Robin");
    assert_eq!(y.encode().unwrap(), bytes, "the same content writes the same bytes");

    // Dropping the poster from the artwork drops the picture.
    y.change_images("poster", ImageChange::Remove(None)).unwrap();
    assert!(!y.files.contains_key("images/poster.png") && !y.manifest.contains_key("artwork"));
}

#[test]
fn a_newer_version_is_read_and_kept() {
    let mut x = Info::parse(br#"{"format":"wittyinfo","version":7,"shiny":{"new":1}}"#).unwrap();
    let y = Info::parse(&x.encode().unwrap()).unwrap();
    assert_eq!((y.version(), &y.manifest["shiny"]), (7, &json!({"new": 1})));
    assert!(wittyinfo::describe::describe(&y).contains("newer than this program's 1"));
}

#[test]
fn every_field_of_the_schema_is_checked() {
    // A field the schema describes and the program passed over would take any value: a number fits none of these.
    let schema: Value = serde_json::from_str(include_str!("../../../docs/formats/wittyinfo.schema.json")).unwrap();
    for (key, _) in schema["properties"].as_object().unwrap() {
        let mut m = json!({"format": "wittyinfo", "version": 1});
        m[key.as_str()] = json!(-1.5);
        refused(m.to_string().as_bytes());
    }
}

#[test]
fn bad_manifests_are_refused() {
    refused(b"hello");
    refused(br#"{"format":"other","version":1}"#);
    refused(br#"{"format":"wittyinfo"}"#);
    refused(br#"{"format":"wittyinfo","version":0}"#);
    refused(br#"{"format":"wittyinfo","version":1} {}"#);
    for extra in [
        r#","segments":[{"type":"intro","start":90,"end":45}]"#,
        r#","segments":[{"type":"intro","start":-1,"end":45}]"#,
        r#","segments":[{"type":"intro"}]"#,
        r#","segments":[{"type":"explode","start":1,"end":45}]"#,
        r#","segments":[{"type":"intro","start":1,"end":45,"action":"run"}]"#,
        r#","segments":[{"type":"intro","start":"1:99","end":45}]"#,
        r#","segments":[{"type":"intro","start":1,"end":700000}]"#,
        r#","segments":[{"id":"a b","type":"intro","start":1,"end":2}]"#,
        r#","segments":[{"id":"a","type":"intro","start":1,"end":2},{"id":"a","type":"recap","start":3,"end":4}]"#,
        r#","segments":{}"#,
        r#","artwork":{"poster":"https://example.com/p.jpg"}"#,
        r#","artwork":{"poster":"../../etc/passwd"}"#,
        r#","artwork":{"poster":"images/poster.jpg"}"#,
        r#","artwork":{"statue":"images/a.png"}"#,
        r#","scope":"show","scenes":[{"title":"x","start":1}]"#,
        r#","scope":"show","identity":{"durationSec":10}"#,
        r#","scope":"season""#,
        r#","scope":"album""#,
        r#","identity":{}"#,
        r#","identity":{"durationSec":10,"toleranceSec":601}"#,
        r#","filters":[{"category":"language","start":1}]"#,
        r#","filters":[{"category":"noise","start":1,"end":2}]"#,
        r#","filters":[{"category":"sex","start":1,"end":2,"severity":4}]"#,
        r#","scenes":[{"start":1}]"#,
        r#","metadata":{"year":1500}"#,
        r#","metadata":{"releaseDate":"next week"}"#,
        r#","metadata":{"externalIds":{"a b":"1"}}"#,
        r#","playback":{"volumeDb":31}"#,
        r#","playback":{"aspectRatio":"wide"}"#,
        r#","playback":{"audioLanguage":"german language"}"#,
        r#","authorship":{"updated":"yesterday"}"#,
        r#","notes":"a\u0007b""#,
        r#","language":"English""#,
        r#","translations":{"!!":{}}"#,
        r#","translations":{"de":{"notes":"a"},"ger":{"notes":"b"}}"#,
        r#","translations":{"de":{"segments":{"zzz":{"label":"x"}}}}"#,
        r#","audio":{"album":"x"}"#,
    ] {
        refused(&manifest(extra));
    }
}

#[test]
fn bad_music_is_refused() {
    for audio in [
        r#""isrc":"nope""#,
        r#""key":"Q major""#,
        r#""lyrics":{"lines":[{"start":20,"text":"b"},{"start":10,"text":"a"}]}"#,
        r#""lyrics":{"lines":[{"start":20,"end":10,"text":"b"}]}"#,
        r#""lyrics":{"language":"Spanish please"}"#,
        r#""loudness":{"trackGain":99}"#,
        r#""trimStart":30,"trimEnd":10"#,
        r#""bpm":0"#,
        r#""track":10000"#,
    ] {
        refused(format!(r#"{{"format":"wittyaudio","version":1,"audio":{{{audio}}}}}"#).as_bytes());
    }
    refused(br#"{"format":"wittyaudio","version":1,"scope":"show"}"#);
    let words = vec![r#"{"start":1,"text":"w"}"#; 201].join(",");
    refused(format!(r#"{{"format":"wittyaudio","version":1,"audio":{{"lyrics":{{"lines":[{{"start":1,"text":"x","words":[{words}]}}]}}}}}}"#).as_bytes());
    let good = br#"{"format":"wittyaudio","version":1,"identity":{"durationSec":"3:30"},
        "audio":{"artists":["The Tin Orchard"],"track":3,"isrc":"GB-AAA-26-00001","key":"F#m",
        "lyrics":{"lines":[{"start":12.5,"text":"First line","words":[{"start":12.5,"text":"First"}]},{"start":"0:16","text":"Second"}]}}}"#;
    let mut x = Info::parse(good).unwrap();
    let y = Info::parse(&x.encode().unwrap()).unwrap();
    assert_eq!((y.scope(), y.single()), ("song", true));
    assert_eq!(y.manifest["audio"]["lyrics"]["lines"][1]["start"], json!(16));
}

#[test]
fn each_limit_on_the_manifest() {
    let text = |key: &str, n: usize| {
        manifest(&format!(r#","segments":[{{"type":"intro","start":1,"end":2,"{key}":"{}"}}]"#, "x".repeat(n)))
    };
    Info::parse(&text("label", 200)).unwrap();
    refused(&text("label", 201));
    refused(&text("note", 2001));
    refused(&manifest(&format!(r#","notes":"{}""#, "x".repeat(20_001))));
    let many = |key: &str, one: &str, n: usize| manifest(&format!(r#","{key}":[{}]"#, vec![one; n].join(",")));
    let segment = r#"{"type":"custom","start":1,"end":2}"#;
    Info::parse(&many("segments", segment, 1000)).unwrap();
    refused(&many("segments", segment, 1001));
    refused(&many("scenes", r#"{"title":"a","start":1}"#, 1001));
    refused(&many("filters", r#"{"category":"sex","start":1,"end":2}"#, 5001));
    refused(&manifest(&format!(r#","metadata":{{"genres":[{}]}}"#, vec![r#""a""#; 51].join(","))));
    let deep = |n: usize| manifest(&format!(r#","extensions":{{"a.b":{}{}}}"#, "[".repeat(n), "]".repeat(n)));
    Info::parse(&deep(14)).unwrap();
    assert!(refused(&deep(15)).contains("16 deep"));
    assert!(refused(&vec![b' '; (1 << 20) + 1]).contains("manifest is larger"));
    assert!(refused(&vec![b' '; (64 << 20) + 1]).contains("larger than 64 MB"));
}

#[test]
fn each_limit_on_the_archive() {
    let ok = manifest("");
    let with = |name: &str, data: &[u8]| zip_of(&[("manifest.json", &ok), (name, data)]);
    Info::parse(&with("images/a.png", &png())).unwrap();
    refused(&zip_of(&[("images/a.png", &png())]));
    refused(&zip_of(&[("manifest.json", &ok), ("Manifest.json", &ok)]));
    // Names that climb out, are absolute, or aren't plain.
    for name in [
        "../evil.png",
        "a/../../evil",
        "/abs.png",
        "images\\a.png",
        "C:/a.png",
        "a/b/c/d/e",
        ".hidden",
        "images/a?.png",
    ] {
        refused(&with(name, b"x"));
    }
    // Pictures are what their names say, and not too wide.
    refused(&with("images/a.png", b"MZ this is a program"));
    refused(&with("images/a.jpg", &png()));
    refused(&with("images/a.svg", b"<svg/>"));
    refused(&with("images/wide.png", &picture(image::ImageFormat::Png, 8193, 1)));
    refused(&with("subtitles/a.srt", &[0xff, 0xfe, 0x00]));
    refused(&with("subtitles/a.exe", b"x"));
    // Sizes by kind.
    let noise: Vec<u8> = {
        let mut seed = 1u64;
        (0..(4 << 20) + 1)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 24) as u8
            })
            .collect()
    };
    assert!(refused(&with("tool/big.bin", &noise)).contains("larger than"));
    assert!(refused(&with("subtitles/big.srt", "a b c d ".repeat(300_000).as_bytes())).contains("larger than"));
    // A bomb: unpacks far beyond what it takes up.
    assert!(refused(&with("tool/zeros.bin", &vec![0; (4 << 20) - 1])).contains("packed too tightly"));
    // Too many members.
    let names: Vec<String> = (0..512).map(|i| format!("tool/{i}")).collect();
    let mut members: Vec<(&str, &[u8])> = vec![("manifest.json", &ok)];
    members.extend(names.iter().map(|n| (n.as_str(), &b"x"[..])));
    assert!(refused(&zip_of(&members)).contains("more than 512"));
    Info::parse(&zip_of(&members[..512])).unwrap();
    // Unpacked in all: 33 members of just under 4 MB each, none packed tightly enough to be refused by itself.
    let chunk: Vec<u8> = noise[..1 << 20].repeat(4);
    let big: Vec<(String, &[u8])> = (0..33).map(|i| (format!("tool/{i}"), &chunk[..(4 << 20) - 1])).collect();
    let mut members: Vec<(&str, &[u8])> = vec![("manifest.json", &ok)];
    members.extend(big.iter().map(|(n, d)| (n.as_str(), *d)));
    let why = refused(&zip_of(&members));
    assert!(why.contains("128 MB") || why.contains("larger than 64 MB"), "{why}");
}

#[test]
fn links_and_encryption_are_refused() {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let plain = zip::write::SimpleFileOptions::default();
    z.start_file("manifest.json", plain).unwrap();
    z.write_all(&manifest("")).unwrap();
    z.add_symlink("images/link.png", "/etc/passwd", plain).unwrap();
    assert!(refused(&z.finish().unwrap().into_inner()).contains("no links"));
    // Set the "encrypted" bit on the second member, in both its headers.
    let mut data = zip_of(&[("manifest.json", &manifest("")), ("tool/a", b"x")]);
    let at = |d: &[u8], sig: &[u8]| (0..d.len() - 4).filter(|&i| d[i..].starts_with(sig)).nth(1).unwrap();
    let (local, central) = (at(&data, b"PK\x03\x04"), at(&data, b"PK\x01\x02"));
    data[local + 6] |= 1;
    data[central + 8] |= 1;
    assert!(refused(&data).contains("encrypted"));
}

#[test]
fn pictures_for_a_role() {
    let mut x = Info::new("item");
    let put = |x: &mut Info, add| x.change_images("poster", ImageChange::Put { data: png(), add });
    put(&mut x, false).unwrap();
    put(&mut x, true).unwrap();
    assert_eq!(x.pictures("poster"), ["images/poster.png", "images/poster-2.png"]);
    x.change_images("poster", ImageChange::First("images/poster-2.png".into())).unwrap();
    assert_eq!(x.pictures("poster")[0], "images/poster-2.png");
    // Replacing puts the new one first and takes the old first one out.
    let jpg = picture(image::ImageFormat::Jpeg, 8, 8);
    x.change_images("poster", ImageChange::Put { data: jpg, add: false }).unwrap();
    assert_eq!(x.pictures("poster"), ["images/poster.jpg", "images/poster.png"]);
    x.change_images("poster", ImageChange::Remove(Some("images/poster.png".into()))).unwrap();
    assert_eq!(x.manifest["artwork"]["poster"], "images/poster.jpg");
    assert!(x.change_images("poster", ImageChange::Remove(Some("images/nope.png".into()))).is_err());
    assert!(x.change_images("statue", ImageChange::Remove(None)).is_err());
    assert!(x.change_images("logo", ImageChange::Put { data: b"GIF89a".to_vec(), add: false }).is_err());
    for _ in 1..32 {
        put(&mut x, true).unwrap();
    }
    assert!(put(&mut x, true).unwrap_err().to_string().contains("32 pictures"));
    Info::parse(&x.encode().unwrap()).unwrap();
}

#[test]
fn matching_a_video() {
    let x = Info::parse(&manifest(
        r#","identity":{"durationSec":5400,"fingerprint":{"kind":"sha256-headtail-v1","value":"abc"}}"#,
    ))
    .unwrap();
    let video = |duration, fp: Option<&str>| Video { duration, fingerprint: fp.map(str::to_owned), ..Video::default() };
    for (duration, fp, result, usable) in [
        (5400.0, Some("abc"), "exact", true),
        (1.0, Some("abc"), "exact", true),
        (5401.5, None, "same-cut", true),
        (5420.0, Some("zzz"), "same-cut", true),
        (6100.0, None, "other-cut", false),
        (5100.0, None, "other-cut", false),
        (0.0, None, "unchecked", true),
    ] {
        let m = match_video(&x, &video(duration, fp));
        assert_eq!((m.result, m.usable), (result, usable), "{duration}");
    }
    let mut tight = x.clone();
    tight.manifest["identity"]["toleranceSec"] = json!(0.5);
    assert!(!match_video(&tight, &video(5401.0, None)).usable);
    assert_eq!(match_video(&Info::new("show"), &video(10.0, None)).result, "defaults");
    assert_eq!(match_video(&Info::new("item"), &video(10.0, None)).result, "unchecked");
}

#[test]
fn fingerprints_read_the_head_and_the_tail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v");
    let of = |data: &[u8]| {
        std::fs::write(&path, data).unwrap();
        fingerprint(&path).unwrap()
    };
    assert_eq!(FINGERPRINT_KIND, "sha256-headtail-v1");
    // SHA-256 of "3\nabcabc" would be wrong: a small file is read once, not twice.
    use sha2::{Digest, Sha256};
    let want: String = Sha256::digest(b"3\nabc").iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(of(b"abc"), (want, 3));
    let mut big = vec![b'b'; 3 << 20];
    let first = of(&big).0;
    big[3 << 19] = b'c';
    assert_eq!(of(&big).0, first, "the middle isn't read");
    *big.last_mut().unwrap() = b'c';
    assert_ne!(of(&big).0, first);
}
