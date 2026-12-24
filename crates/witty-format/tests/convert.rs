// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Import and export.

#![allow(clippy::unwrap_used)]

mod common;

use common::{NOW, audio, info};
use serde_json::json;
use witty_format::convert::{chapters, edl, lrc, nfo, replaygain, skip};
use witty_format::{Package, audio as sound, info as views};

#[test]
fn nfo_in_and_out() {
    let mut p = info();
    let text = br#"<?xml version="1.0"?>
<movie><title>Lantern Hill</title><year>2031</year><plot>A hill &amp; a lantern.</plot><genre>Drama</genre>
<genre>Family</genre><mpaa>PG</mpaa><uniqueid type="imdb">tt0000000</uniqueid><set><name>Hills</name></set>
<rating>7.5</rating><actor><name>Aki Example</name><role>The keeper</role></actor><director>Aki Example</director></movie>
https://example.org/trailing"#;
    let lost = nfo::import(&mut p, text).unwrap();
    assert_eq!(lost, ["rating"]);
    let d = views::details(&p.doc);
    assert_eq!(d.title.as_deref(), Some("Lantern Hill"));
    assert_eq!(d.overview.as_deref(), Some("A hill & a lantern."));
    assert_eq!((d.year, d.genres.len(), d.collection.as_deref()), (Some(2031), 2, Some("Hills")));
    assert_eq!(p.doc.manifest["people"].as_array().unwrap().len(), 1);
    assert!(p.doc.report.problems.is_empty() && p.doc.report.hints.is_empty());

    // What the file says stays.
    nfo::import(&mut p, b"<movie><title>Other</title><tagline>One line.</tagline></movie>").unwrap();
    let d = views::details(&p.doc);
    assert_eq!((d.title.as_deref(), d.tagline.as_deref()), (Some("Lantern Hill"), Some("One line.")));

    let (out, _) = nfo::export(&p);
    let mut back = info();
    assert!(nfo::import(&mut back, out.as_bytes()).unwrap().is_empty(), "{out}");
    assert_eq!(views::details(&back.doc), views::details(&p.doc));
    assert_eq!(back.doc.manifest["credits"], p.doc.manifest["credits"]);

    let bomb = b"<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY a \"aaaa\">]><movie><title>&a;</title></movie>";
    assert!(nfo::import(&mut info(), bomb).unwrap_err().to_string().contains("DOCTYPE"));
    assert!(nfo::import(&mut info(), b"<album/>").is_err());
    assert!(nfo::import(&mut audio(), b"<album><title>River</title><artist>The Paper Foxes</artist></album>").is_ok());
    let deep = format!("<movie>{}{}</movie>", "<a>".repeat(100), "</a>".repeat(100));
    assert!(nfo::import(&mut info(), deep.as_bytes()).is_err());
}

#[test]
fn skip_file_in_and_out() {
    let mut p = info();
    let text = br#"{"intro": {"start": 62, "end": 151.5, "label": "Titles"}, "recap": {"startSec": 0, "endSec": 60},
        "credits": {"start": 1290}, "commercials": [{"start": 600, "end": 780}, {"start": 9, "end": 1}]}"#;
    let lost = skip::import(&mut p, text).unwrap();
    assert_eq!(lost, ["a commercial with times that make no sense"]);
    let (out, lost) = skip::export(&p);
    assert!(lost.is_empty(), "{lost:?}");
    let mut back = info();
    skip::import(&mut back, out.as_bytes()).unwrap();
    assert_eq!(back.doc.manifest["segments"], {
        let mut s = p.doc.manifest["segments"].clone();
        s.as_array_mut().unwrap().sort_by_key(|e| match e["type"].as_str().unwrap() {
            "recap" => 0,
            "intro" => 1,
            "credits" => 2,
            _ => 3,
        });
        s
    });
    // A second import adds nothing.
    skip::import(&mut back, out.as_bytes()).unwrap();
    assert_eq!(back.doc.manifest["segments"].as_array().unwrap().len(), 4);
}

#[test]
fn edl_in() {
    let mut p = info();
    let text =
        b"0 85.5 3 intro\n100 130 0\n200 210 1\n0 300 2 The gate\n500 600 credits\n#12 #20 3\n700 800 3\nnonsense\n";
    let lost = edl::import(&mut p, text).unwrap();
    assert_eq!(lost.len(), 2, "{lost:?}");
    let s = views::segments(&p.doc);
    assert_eq!(s.iter().map(|s| s.kind.as_str()).collect::<Vec<_>>(), ["intro", "commercial", "credits", "commercial"]);
    assert_eq!(p.doc.manifest["segments"][1]["note"], "EDL type 0: a cut");
    assert_eq!(views::filters(&p.doc)[0].action, Some(views::FilterAction::Mute));
    assert_eq!(views::chapters(&p.doc)[0].start, 300.0);
}

#[test]
fn chapters_in() {
    let meta = b";FFMETADATA1\ntitle=x\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=60500\ntitle=The \\= gate\n[CHAPTER]\nSTART=61000000000\nEND=62000000000\n";
    let (list, _) = chapters::ffmetadata(meta).unwrap();
    assert_eq!(list[0].title, "The = gate");
    let mut p = info();
    chapters::import(&mut p, &list).unwrap();
    let read = views::chapters(&p.doc);
    assert_eq!((read[0].end, read[1].start, read[1].title.as_str()), (Some(60.5), 61.0, "Chapter 2"));
    assert!(!chapters::import(&mut p, &list).unwrap().is_empty());

    let xml = br#"<?xml version="1.0"?>
<!DOCTYPE Chapters SYSTEM "matroskachapters.dtd">
<Chapters><EditionEntry><ChapterAtom><ChapterTimeStart>00:00:00.000000000</ChapterTimeStart>
<ChapterDisplay><ChapterString>Rain</ChapterString></ChapterDisplay>
<ChapterAtom><ChapterTimeStart>00:01:00.5</ChapterTimeStart></ChapterAtom></ChapterAtom></EditionEntry></Chapters>"#;
    let (list, lost) = chapters::matroska(xml).unwrap();
    assert_eq!((list.len(), list[1].start, lost.len()), (2, 60.5, 1));
}

#[test]
fn lrc_in_and_out() {
    let mut p = audio();
    let text = "[ti:River]\n[ar:The Paper Foxes]\n[by:Wren]\n[offset:500]\n[00:10.50]v1: <00:10.50>a <00:11.00>lam<00:11.20>p<00:11.40>\n[00:14.00]v2: <00:14.00>so <00:14.50>it\n[00:18.00]\n[00:20.00][00:30.00]again\nno time\n";
    let lost = lrc::import(&mut p, text.as_bytes()).unwrap();
    assert_eq!(lost, ["lines without a time"]);
    assert!(p.doc.report.problems.is_empty() && p.doc.report.hints.is_empty(), "{:?}", p.doc.report);
    let words = &sound::lyrics(&p.doc, |_| None)[0];
    assert_eq!(words.lines.len(), 4);
    let first = &words.lines[0];
    assert_eq!((first.start, first.text.as_str()), (Some(10.0), "a lamp"));
    assert_eq!(first.syllables.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["a ", "lam", "p"]);
    assert_eq!(first.syllables[2].end, Some(10.9));
    assert_eq!(words.lines[1].end, Some(17.5));
    assert_eq!(words.voices.iter().map(|v| v.side.as_deref()).collect::<Vec<_>>(), [Some("left"), Some("right")]);
    assert_eq!(sound::details(&p.doc).artists, ["The Paper Foxes"]);

    let (out, lost) = lrc::export(&p, lrc::Options { voices: true, ends: true });
    assert!(out.starts_with("[00:10.00]v1: <00:10.00>a <00:10.50>lam<00:10.70>p<00:10.90>\n"), "{out}");
    assert_eq!(lost, ["the ends of lines", "the sides of the voices"]);
    let mut back = audio();
    lrc::import(&mut back, out.as_bytes()).unwrap();
    assert_eq!(sound::lyrics(&back.doc, |_| None)[0].lines[0].syllables, first.syllables);

    // Plain words.
    let mut plain = audio();
    lrc::import(&mut plain, b"one\ntwo\n").unwrap();
    assert_eq!(lrc::export(&plain, lrc::Options::default()).0, "one\ntwo");
    for s in ["[", "[00:", "<00:01>", "[00:01]<", "[999:99.999]x", "[1:2]\u{1f600}<1:2>", "v1:", "[00:01]F:", ""] {
        let _ = lrc::import(&mut audio(), s.as_bytes());
    }
}

#[test]
fn long_lyrics_go_into_data() {
    let mut p = audio();
    let text: String = (0..300).map(|i| format!("[{:02}:{:02}.00]line {i}\n", i / 60, i % 60)).collect();
    lrc::import(&mut p, text.as_bytes()).unwrap();
    assert_eq!(p.doc.manifest["lyrics"][0]["file"], "data/lyrics.json");
    let again = Package::load(&p.to_bytes_at(NOW).unwrap()).unwrap();
    assert_eq!(sound::lyrics(&again.doc, |n| again.files.get(n).cloned())[0].lines.len(), 300);
}

#[test]
fn replay_gain_in() {
    let mut p = audio();
    let tags = [("REPLAYGAIN_TRACK_GAIN", "-7.50 dB"), ("replaygain_track_peak", "0.98"), ("R128_ALBUM_GAIN", "-512")];
    assert!(replaygain::import(&mut p, tags).unwrap().is_empty());
    let (track, album) = sound::loudness(&p.doc);
    assert_eq!(track.unwrap().integrated_lufs, Some(-10.5));
    assert_eq!(album.unwrap().integrated_lufs, Some(-21.0));
    assert_eq!(p.doc.manifest["origins"]["/loudness/track"], json!({"how": "program"}));
    assert!(p.doc.report.hints.is_empty());
}
