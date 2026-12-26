// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The manifest: the examples of the documents, what is set aside, what is kept, and the fit.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;

use common::{NOW, info, package, png};
use serde_json::{Value, json};
use witty_format::fit::{Media, Medium, Outcome, Use, fit};
use witty_format::share::{Along, summary};
use witty_format::{Package, audio, info as views};

const DOCS: [&str; 4] = [
    include_str!("../../../docs/formats/container-2.md"),
    include_str!("../../../docs/formats/wittyinfo-2.md"),
    include_str!("../../../docs/formats/wittyaudio-2.md"),
    include_str!("../../../docs/formats/wittyplay-2.md"),
];

/// The whole files among the documents' examples.
fn examples() -> Vec<Value> {
    DOCS.iter()
        .flat_map(|d| d.split("```json\n").skip(1))
        .filter_map(|b| b.split("```").next())
        .filter_map(|b| serde_json::from_str::<Value>(b).ok())
        .filter(|v| v.get("format").is_some())
        .collect()
}

#[test]
fn the_examples_of_the_documents_have_nothing_wrong_in_them() {
    let examples = examples();
    assert_eq!(examples.len(), 4, "a small film, a disc, a song and a game");
    for example in examples {
        let mut members = Vec::new();
        for p in example["pictures"].as_array().into_iter().flatten() {
            members.push((p["file"].as_str().unwrap().to_owned(), png()));
        }
        let text = example.to_string();
        let parts: Vec<(&str, &[u8])> = members.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        // A JPEG's name with a PNG inside would be refused, so only the names are needed here.
        let jpg = members.iter().any(|(n, _)| n.ends_with(".jpg"));
        let data = common::zip_with(&text, &parts);
        let (doc, _) = witty_format::Document::open(std::io::Cursor::new(&data)).unwrap();
        assert!(doc.report.problems.is_empty(), "{:?} {jpg}", doc.report.problems);
        assert!(doc.report.hints.is_empty(), "{:?}", doc.report.hints);
    }
}

#[test]
fn the_examples_are_read() {
    let all = examples();
    let film = Package::load(all.iter().find(|e| e["scope"] == "item").unwrap().to_string().as_bytes()).unwrap();
    let segments = views::segments(&film.doc);
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[2].action, views::Action::Mark);
    assert_eq!(views::absent(&film.doc), ["recap"]);
    assert_eq!(views::chapters(&film.doc)[1].start, 720.0);
    let filters = views::filters(&film.doc);
    assert_eq!((filters[0].severity, filters[0].action), (Some(2), Some(views::FilterAction::Blur)));
    assert_eq!(views::playback(&film.doc).start_at, Some(8.0));

    let disc = Package::load(all.iter().find(|e| e.get("disc").is_some()).unwrap().to_string().as_bytes()).unwrap();
    let titles = views::disc_titles(&disc.doc);
    assert_eq!(titles.len(), 6);
    assert_eq!(titles[0].chapters[1], (2, "Rain".to_owned()));
    assert_eq!(titles[1].segments[0].kind, "studio");

    let song = Package::load(all.iter().find(|e| e["format"] == "wittyaudio").unwrap().to_string().as_bytes()).unwrap();
    let lyrics = audio::lyrics(&song.doc, |_| None);
    assert_eq!(lyrics.len(), 3);
    assert_eq!(lyrics[0].voices[1].name.as_deref(), Some("Ren Example"));
    assert!(lyrics[0].lines[1].background);
    // A second text takes the times of the line it stands beside.
    assert_eq!(lyrics[2].lines[0].start, Some(12.5));
    let (track, album) = audio::loudness(&song.doc);
    assert!(album.is_none());
    // 0.96 of full scale holds the gain under 0.4 dB; here the gain is down anyway.
    assert!((track.unwrap().gain_db().unwrap() + 8.6).abs() < 1e-9);
}

#[test]
fn the_two_schemas_share_their_parts() {
    fn strip(v: &Value) -> Value {
        match v {
            Value::Object(o) => o
                .iter()
                .filter(|(k, _)| *k != "description" && *k != "x-status")
                .map(|(k, v)| (k.clone(), strip(v)))
                .collect::<serde_json::Map<_, _>>()
                .into(),
            Value::Array(a) => a.iter().map(strip).collect(),
            v => v.clone(),
        }
    }
    let parse = |s: &str| serde_json::from_str::<Value>(s).unwrap();
    let (a, b) = (parse(witty_format::WITTYINFO.schema), parse(witty_format::WITTYAUDIO.schema));
    // These differ on purpose: each format has its own words or fields.
    let own = BTreeSet::from(["work", "related", "details", "loudness", "playback", "disc"]);
    let play = parse(witty_format::WITTYPLAY.schema);
    for (name, def) in play["$defs"].as_object().unwrap() {
        if let Some(other) = a["$defs"].get(name)
            && !own.contains(name.as_str())
        {
            assert_eq!(strip(def), strip(other), "{name}");
        }
    }
    for (name, def) in a["$defs"].as_object().unwrap() {
        if let Some(other) = b["$defs"].get(name)
            && !own.contains(name.as_str())
        {
            assert_eq!(strip(def), strip(other), "{name}");
        }
    }
}

#[test]
fn a_wrong_entry_is_set_aside_alone_and_kept() {
    let manifest = json!({"format": "wittyinfo", "version": 2,
        "segments": [
            {"id": "a", "type": "intro", "start": 10, "end": 5},
            {"id": "b", "type": "recap", "start": "soon"},
            {"id": "c", "type": "credits", "start": 100},
            {"id": "c", "type": "commercial", "start": 1, "end": 2},
            {"id": "d", "start": 3}
        ],
        "filters": [{"id": "f", "category": "violence", "start": 1, "end": 2, "level": 9},
                    {"id": "g", "category": "violence", "start": 1, "end": 2, "areas": [{"x": 2, "y": 0, "width": 1, "height": 1}]}],
        "safety": [{"id": "w", "start": 1}],
        "disc": {"titles": [{"id": "t", "number": "one", "kind": "decoy"}]},
        "details": {"title": "Lantern Hill", "year": "2031", "genres": ["Drama", 4]}});
    let p = Package::load(manifest.to_string().as_bytes()).unwrap();
    let kinds: Vec<String> = views::segments(&p.doc).into_iter().map(|s| s.kind).collect();
    assert_eq!(kinds, ["credits"]);
    assert!(views::filters(&p.doc).is_empty());
    assert!(views::disc_titles(&p.doc).is_empty());
    let d = views::details(&p.doc);
    assert_eq!((d.title.as_deref(), d.year, d.genres), (Some("Lantern Hill"), None, vec!["Drama".to_owned()]));
    assert_eq!(
        p.doc.report.warnings,
        [
            "2 filters in this file can't be read.",
            "One safety mark in this file can't be read.",
            "One hidden title in this file can't be read.",
        ]
    );
    let again = Package::load(&p.to_bytes_at(NOW).unwrap()).unwrap();
    assert_eq!(again.doc.manifest["segments"], manifest["segments"]);
}

#[test]
fn limits_refuse_the_whole_file() {
    for (what, value) in [
        ("characters", json!({"details": {"title": "x".repeat(201)}})),
        ("7 days", json!({"segments": [{"type": "intro", "start": 700_000}]})),
        ("entries", json!({"details": {"genres": vec!["x"; 51]}})),
    ] {
        let mut m = json!({"format": "wittyinfo", "version": 2});
        m.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        let e = Package::load(m.to_string().as_bytes()).unwrap_err().to_string();
        assert!(e.contains(what), "{e}");
    }
}

#[test]
fn unknown_things_are_kept_in_their_order_and_hinted_at() {
    let text = br#"{"zz":1,"format":"wittyinfo","version":2,"segments":[{"type":"intor","start":1,"later":{"b":1,"a":2}}],"x-mine":true}"#;
    let mut p = Package::load(text).unwrap();
    assert!(p.doc.report.problems.is_empty());
    let hints: Vec<String> = p.doc.report.hints.iter().map(ToString::to_string).collect();
    assert!(hints.iter().any(|h| h.contains("did you mean \"intro\"")), "{hints:?}");
    assert!(hints.iter().any(|h| h.contains("\"zz\"")) && !hints.iter().any(|h| h.contains("x-mine")), "{hints:?}");
    assert_eq!(views::segments(&p.doc)[0].action, views::Action::Mark);
    p.change(|m| drop(m.insert("notes".into(), "hello".into()))).unwrap();
    let out = p.to_bytes_at(NOW).unwrap();
    let again = Package::load(&out).unwrap();
    let keys: Vec<&String> = again.doc.manifest.keys().collect();
    assert_eq!(keys, ["format", "version", "zz", "segments", "x-mine", "notes", "record"]);
    assert_eq!(again.doc.manifest["segments"][0]["later"].to_string(), r#"{"b":1,"a":2}"#);
}

#[test]
fn saving_a_change_drops_the_signature_and_what_nothing_names() {
    let manifest = r#"{"format":"wittyinfo","version":2}"#;
    let data = common::zip_with(manifest, &[("images/old.png", &png()), ("tool/own", b"x"), ("signature.json", b"{}")]);
    let mut p = Package::load(&data).unwrap();
    assert!(!p.changed());
    let same = Package::load(&p.to_bytes_at(NOW).unwrap()).unwrap();
    assert_eq!(same.files.len(), 3);
    p.change(|m| drop(m.insert("notes".into(), "x".into()))).unwrap();
    let changed = Package::load(&p.to_bytes_at(NOW).unwrap()).unwrap();
    assert_eq!(changed.files.keys().collect::<Vec<_>>(), ["tool/own"]);
    assert_eq!(changed.doc.manifest["record"]["updated"], NOW);
    assert_eq!(changed.doc.manifest["record"]["basedOn"].as_str().unwrap().len(), 64);
}

#[test]
fn another_picture_under_the_same_name_is_a_change() {
    let mut p = info();
    let name = p.put_picture("poster", png(), false).unwrap();
    p.add_file("signature.json", b"{}".to_vec()).unwrap();
    let signed = p.to_bytes_at(NOW).unwrap();
    // New files lose a signature too: it was made for something else.
    assert!(!Package::load(&signed).unwrap().files.contains_key("signature.json"));

    let text = r#"{"format": "wittyinfo", "version": 2,
        "pictures": [{"id": "p1", "role": "poster", "file": "images/poster.png"}]}"#;
    let signed = common::zip_with(text, &[("images/poster.png", &png()), ("signature.json", b"{}")]);
    let mut p = Package::load(&signed).unwrap();
    p.add_file(&name, png()).unwrap();
    assert!(!p.changed(), "the same picture again is none");
    let mut other = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(3, 3).write_to(&mut other, image::ImageFormat::Png).unwrap();
    p.put_picture("poster", other.into_inner(), false).unwrap();
    assert!(p.changed());
    let saved = Package::load(&p.to_bytes_at(NOW).unwrap()).unwrap();
    assert!(!saved.files.contains_key("signature.json"));
    assert!(saved.doc.get("/record/basedOn").is_some());
}

#[test]
fn a_writer_refuses_a_wrong_entry_and_gives_ids() {
    let mut p = info();
    let entry = |v: Value| v.as_object().unwrap().clone();
    assert!(p.add(&["segments"], entry(json!({"type": "intro", "start": 9, "end": 1}))).is_err());
    assert!(p.doc.manifest.get("segments").is_none());
    let a = p.add(&["segments"], entry(json!({"type": "intro", "start": 1, "end": 9}))).unwrap();
    let b = p.add(&["segments"], entry(json!({"type": "custom", "start": 1, "end": 9}))).unwrap();
    assert_ne!(a, b);
    assert!(p.add(&["segments"], entry(json!({"id": a, "type": "custom", "start": 20}))).is_err());
}

fn made_for(extra: Value) -> Package {
    let mut m = json!({"format": "wittyinfo",
        "work": {"ids": {"imdb": "tt0000000"}},
        "cuts": [{"id": "c", "duration": 6000, "fingerprints": [{"kind": "sha256-headtail-v1", "value": "9f2c"}]},
                 {"id": "d", "duration": 7000}],
        "segments": [{"type": "intro", "start": 100, "end": 200}, {"type": "recap", "start": 1, "end": 2, "cut": "d"},
                     {"type": "credits", "start": 5900, "cut": "c"}]});
    m.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    package(m)
}

#[test]
fn how_sure_a_file_fits() {
    let p = made_for(json!({}));
    let media = |duration: f64| Media { duration, ..Media::default() };
    let is = |m: Media| {
        let f = fit(&p.doc, &m);
        (f.outcome, f.usable)
    };
    let print = Media { fingerprint: Some("9f2c".into()), ..media(1.0) };
    assert_eq!(is(print), (Outcome::Exact, Use::Yes));
    // 0.12 % of 6000 s is 7.2 s.
    assert_eq!(is(media(6007.0)), (Outcome::LengthOnly, Use::Ask));
    assert_eq!(is(media(6030.0)), (Outcome::NotThis, Use::No));
    assert_eq!(is(Media { beside: true, ..media(6000.0) }), (Outcome::SameLength, Use::Yes));
    let id = |v: &str| Media { ids: vec![("imdb".into(), v.into())], ..media(6000.0) };
    assert_eq!(is(id("tt0000000")), (Outcome::SameLength, Use::Yes));
    assert_eq!(is(id("tt9999999")), (Outcome::NotThis, Use::No));
    assert_eq!(is(media(0.0)), (Outcome::Unchecked, Use::Ask));
    assert_eq!(is(Media { beside: true, ..media(0.0) }), (Outcome::Unchecked, Use::Yes));
    let faster = fit(&p.doc, &media(6000.0 * 24.0 / 25.0));
    assert_eq!((faster.outcome, faster.usable), (Outcome::OtherRate, Use::Ask));
    assert!((faster.time(100.0) - 96.0).abs() < 1e-9);
    let sound = Media { medium: Medium::Sound, ..media(6002.0) };
    assert_eq!(is(sound).0, Outcome::NotThis);
    let season = made_for(json!({"scope": "season", "cuts": null}));
    assert_eq!(fit(&season.doc, &media(50.0)).outcome, Outcome::Defaults);
    // Marks for another cut are left out.
    let kinds: Vec<String> = views::segments(&p.doc).into_iter().map(|s| s.kind).collect();
    assert_eq!(kinds, ["intro", "credits"]);
}

#[test]
fn the_fingerprint_of_a_file() {
    let small = witty_format::fit::fingerprint(std::io::Cursor::new(b"abc")).unwrap();
    assert_eq!(small.1, 3);
    let expected = {
        use sha2::{Digest, Sha256};
        Sha256::digest(b"3\nabc").iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    assert_eq!(small.0, expected);
}

#[test]
fn a_game_file_fits_by_its_fingerprint_or_id_and_takes_only_saves() {
    let text = json!({
        "format": "wittyplay", "version": 2,
        "work": { "ids": { "igdb": "7" } },
        "versions": [ { "id": "v1", "fingerprints": [ { "kind": "sha256-headtail-v1", "value": "abc", "of": "file" } ] } ],
        "cheats": [ { "code": "AAAA", "version": "v1" } ]
    })
    .to_string();
    let game = Package::load(text.as_bytes()).unwrap();
    assert!(game.doc.report.problems.is_empty() && game.doc.report.hints.is_empty(), "{:?}", game.doc.report);
    let of = |fingerprint: Option<&str>, ids: &[(&str, &str)]| {
        let media = Media {
            medium: Medium::Video,
            duration: 0.0,
            fingerprint: fingerprint.map(str::to_owned),
            ids: ids.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect(),
            beside: false,
        };
        fit(&game.doc, &media).outcome
    };
    assert_eq!(of(Some("abc"), &[]), Outcome::Exact);
    assert_eq!(of(None, &[("igdb", "7")]), Outcome::SameId);
    assert_eq!(of(None, &[("igdb", "8")]), Outcome::NotThis);
    assert_eq!(of(None, &[]), Outcome::Unchecked);
    assert!(Package::load(common::zip_with(&text, &[("saves/v1.srm", b"save")]).as_slice()).is_ok());
    assert!(Package::load(common::zip_with(&text, &[("mytool/thing.bin", b"x")]).as_slice()).is_err());
}

#[test]
fn a_persons_copy_holds_large_save_states() {
    let mut p = Package::new(&witty_format::WITTYPLAY);
    let state = vec![0u8; 70 << 20];
    p.add_file("saves/state-1.state", state.clone()).unwrap();
    p.change(|m| {
        m.insert("versions".into(), json!([{ "id": "v1" }]));
        m.insert(
            "saves".into(),
            json!([{ "id": "s1", "kind": "state", "file": "saves/state-1.state", "version": "v1", "slot": 1,
                     "core": "c", "at": "2030-01-02T03:04:05Z" }]),
        );
    })
    .unwrap();
    let back = Package::load(&p.to_bytes().unwrap()).unwrap();
    assert!(back.doc.report.problems.is_empty() && back.doc.report.hints.is_empty(), "{:?}", back.doc.report);
    assert_eq!(back.files["saves/state-1.state"], state);
}

#[test]
fn a_copy_to_share_leaves_out_what_is_private_or_someone_elses() {
    let text = json!({"format": "wittyinfo", "version": 2,
        "record": {"basedOn": "ab", "makers": [{"id": "m", "kind": "person", "name": "Wren"},
                                               {"id": "n", "kind": "program", "name": "wittyinfo"}]},
        "segments": [{"type": "intro", "start": 1, "end": 2}, {"type": "intro", "start": 9, "end": 2}],
        "pictures": [{"id": "a", "role": "poster", "file": "images/a.png", "license": "CC-BY-SA-4.0"},
                     {"id": "b", "role": "logo", "file": "images/b.png"}],
        "extras": [{"id": "t", "kind": "trailer", "beside": "trailer.mkv"}],
        "access": {"scripts": [{"id": "s", "kind": "description-script", "lines": [{"text": "Rain."}]}]},
        "translations": {"de": {"entries": {"b": {"alt": "Schrift"}}}},
        "notes": "for me", "extensions": {"tool.key": "mine"}});
    let picture = png();
    let members: [(&str, &[u8]); 4] =
        [("images/a.png", &picture), ("images/b.png", &picture), ("tool/x.bin", b"mine"), ("signature.json", b"{}")];
    let p = Package::load(&common::zip_with(&text.to_string(), &members)).unwrap();

    let shared = p.to_share(Along::default()).unwrap();
    assert_eq!(summary(&shared.doc), "2 marks, 1 picture, words in 1 more language. It names 1 file beside it.");
    let saved = Package::load(&shared.to_bytes_at(NOW).unwrap()).unwrap();
    assert_eq!(saved.files.keys().collect::<Vec<_>>(), ["images/a.png"]);
    let text = Value::Object(saved.doc.manifest.clone()).to_string();
    for gone in ["Wren", "basedOn", "for me", "mine", "Rain.", "logo", "Schrift"] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
    assert_eq!(saved.doc.report.problems.len(), 1, "what is wrong stays, and stays aside");

    let all = p.to_share(Along { unlicensed: true, notes: true, names: true }).unwrap();
    assert_eq!(
        summary(&all.doc),
        "2 marks, 2 pictures, 1 description script, words in 1 more language, made by \"Wren\". It has notes. It names 1 file beside it."
    );
    assert_eq!(all.files.len(), 2);
    assert!(!all.doc.manifest.contains_key("extensions"));
}
