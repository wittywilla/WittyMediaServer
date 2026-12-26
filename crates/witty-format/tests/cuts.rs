// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One file for several cuts: which one the media is, and where the marks are in it.

#![allow(clippy::unwrap_used)]

mod common;

use common::package;
use serde_json::{Value, json};
use witty_format::cut::on_cut;
use witty_format::fit::{Media, Outcome, Use, fit};
use witty_format::{Package, info};

/// The cuts of docs/formats/container-2.md: the director's has ten more minutes at 50:00, television runs faster.
fn film() -> Package {
    package(json!({"format": "wittyinfo",
        "cuts": [
            {"id": "cinema", "duration": 6312.48},
            {"id": "directors", "duration": 6912.48,
             "fingerprints": [{"kind": "sha256-headtail-v1", "value": "9f2c"}],
             "pieces": [{"start": 0, "end": 3000, "baseStart": 0}, {"start": 3600, "end": 6912.48, "baseStart": 3000}]},
            {"id": "tv", "duration": 6059.981,
             "pieces": [{"start": 0, "end": 6059.981, "baseStart": 0, "rate": 1.0416667}]},
            {"id": "short", "duration": 1000}],
        "segments": [
            {"type": "intro", "start": 45, "end": 90},
            {"type": "credits", "start": 6130},
            {"type": "custom", "start": 3200, "end": 3300, "cut": "directors", "label": "Only here"}],
        "chapters": [{"title": "One", "start": 0, "thumbnailAt": 10}, {"title": "Two", "start": 2990},
                     {"title": "Three", "start": 3010}],
        "filters": [{"category": "blood", "start": 2990, "end": 3010}],
        "subtitles": [{"id": "s", "beside": "a.srt"}, {"id": "d", "beside": "b.srt", "cut": "directors"}],
        "playback": {"startAt": 8}}))
}

#[test]
fn the_cut_is_found_by_its_length_or_fingerprint() {
    let p = film();
    let of = |duration: f64, print: Option<&str>| {
        let media = Media { duration, fingerprint: print.map(str::to_owned), beside: true, ..Media::default() };
        let f = fit(&p.doc, &media);
        (f.outcome, f.usable, f.cut)
    };
    assert_eq!(of(6312.0, None), (Outcome::SameLength, Use::Yes, Some("cinema".into())));
    assert_eq!(of(6913.0, None), (Outcome::SameLength, Use::Yes, Some("directors".into())));
    assert_eq!(of(6060.0, None).2.as_deref(), Some("tv"));
    assert_eq!(of(1.0, Some("9f2c")), (Outcome::Exact, Use::Yes, Some("directors".into())));
    assert_eq!(of(5000.0, None), (Outcome::NotThis, Use::No, None));
}

#[test]
fn marks_are_moved_to_the_cut_that_plays() {
    let p = film();
    let marks = |cut: &str| {
        let doc = on_cut(&p.doc, cut);
        info::segments(&doc).into_iter().map(|s| (s.kind, s.start, s.end)).collect::<Vec<_>>()
    };
    let (intro, credits, custom) = ("intro".to_owned(), "credits".to_owned(), "custom".to_owned());
    // The base cut, and one the file doesn't have, are the file as it is.
    for same in ["cinema", "nowhere"] {
        assert_eq!(marks(same), [(intro.clone(), 45.0, Some(90.0)), (credits.clone(), 6130.0, None)]);
    }
    assert_eq!(
        marks("directors"),
        [(intro.clone(), 45.0, Some(90.0)), (credits.clone(), 6730.0, None), (custom, 3200.0, Some(3300.0))]
    );
    assert_eq!(marks("tv")[0], (intro, 43.2, Some(86.4)));
    assert_eq!(marks("short"), [], "it shares nothing");

    let doc = on_cut(&p.doc, "directors");
    let chapters = info::chapters(&doc);
    assert_eq!(chapters.iter().map(|c| c.start).collect::<Vec<_>>(), [0.0, 2990.0, 3610.0]);
    assert_eq!(chapters[0].thumbnail_at, 10.0);
    // A filter over the seam covers what is new between its two halves: more, never less.
    assert_eq!((info::filters(&doc)[0].start, info::filters(&doc)[0].end), (2990.0, 3610.0));
    assert_eq!(info::subtitles(&doc).iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["d"]);
    assert_eq!(info::playback(&doc).start_at, Some(8.0));
    assert_eq!(p.doc.manifest, film().doc.manifest, "the file itself is as it was");
}

#[test]
fn what_a_cut_has_not_is_left_out() {
    let p = package(json!({"format": "wittyinfo",
        "cuts": [{"id": "a", "duration": 100},
                 {"id": "b", "duration": 60, "pieces": [{"start": 0, "end": 60, "baseStart": 40}]}],
        "segments": [{"type": "intro", "start": 5, "end": 20}, {"type": "recap", "start": 30, "end": 50}],
        "chapters": [{"title": "Gone", "start": 0}, {"title": "Half", "start": 30}, {"title": "Last", "start": 70}],
        "playback": {"startAt": 3}}));
    let doc = on_cut(&p.doc, "b");
    let segments = info::segments(&doc);
    assert_eq!(segments.len(), 1);
    assert_eq!((segments[0].start, segments[0].end), (0.0, Some(10.0)));
    let chapters: Vec<_> = info::chapters(&doc).into_iter().map(|c| (c.title, c.start)).collect();
    assert_eq!(chapters, [("Half".to_owned(), 0.0), ("Last".to_owned(), 30.0)]);
    assert_eq!(info::playback(&doc).start_at, None);
}

#[test]
fn entries_set_aside_stay_aside_and_pieces_keep_their_order() {
    let text = json!({"format": "wittyinfo", "version": 2,
        "cuts": [{"id": "a", "duration": 100},
                 {"id": "bad", "duration": 50, "pieces": [{"start": 10, "end": 20, "baseStart": 0}, {"start": 15, "end": 30, "baseStart": 40}]},
                 {"id": "b", "duration": 90, "pieces": [{"start": 0, "end": 90, "baseStart": 10}]}],
        "segments": [{"type": "intro", "start": 9, "end": 1}, {"type": "recap", "start": 20, "end": 30}]});
    let doc = Package::load(Value::to_string(&text).as_bytes()).unwrap().doc;
    assert!(doc.report.is_aside("/cuts/1") && !doc.report.is_aside("/cuts/2"), "{:?}", doc.report);
    let moved = on_cut(&doc, "b");
    let segments = info::segments(&moved);
    assert_eq!((segments.len(), segments[0].start), (1, 10.0));
}
