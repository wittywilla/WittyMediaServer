// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The quick version, with the real FFmpeg.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use common::{ffmpeg, no_ffmpeg, rig, seconds};
use wms_karaoke::service::Mode;
use wms_karaoke::{Ask, Pick, Song, Source};

const ANYONE: Ask = Ask { account: 2, admin: false };
const ADMIN: Ask = Ask { account: 1, admin: true };

/// The loudness of one tone in a file, as FFmpeg measures what is left after filtering to it.
fn level(path: &std::path::Path, hz: u32) -> f64 {
    let filter = format!("bandpass=f={hz}:width_type=h:w=10,bandpass=f={hz}:width_type=h:w=10,volumedetect");
    let out = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(path)
        .args(["-af", &filter, "-f", "null", "-"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let line = said.lines().find(|l| l.contains("mean_volume:")).unwrap();
    line.split("mean_volume:").nth(1).unwrap().trim().trim_end_matches(" dB").parse().unwrap()
}

#[tokio::test]
async fn the_centre_goes_the_side_stays_and_the_length_is_the_songs() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|_, _| {}).await;
    let song = rig.song(1, "Harbour Lights.flac", 4);
    let before = rig.karaoke.state(&song, ANYONE, None).await.unwrap();
    assert_eq!((before.state, before.reason, before.can_improve), ("unavailable", "not-made", true));
    let asked = rig.karaoke.state(&song, ANYONE, Some(true)).await.unwrap();
    assert_eq!((asked.state, asked.poll_seconds), ("preparing", 2), "{asked:?}");
    rig.settle().await;
    let ready = rig.karaoke.state(&song, ANYONE, None).await.unwrap();
    assert_eq!((ready.state, ready.quality, ready.mix), ("ready", "approximate", "blend"), "{ready:?}");
    let names: Vec<_> = ready.stems.iter().map(|p| (p.name, p.role)).collect();
    assert_eq!(names, [("full", "full"), ("instrumental", "music")]);
    assert!(!ready.version.is_empty() && ready.stems.iter().all(|p| p.mime == "audio/mp4" && !p.version.is_empty()));

    let music = rig.karaoke.stem_file(&song, "instrumental").await.unwrap().unwrap();
    let full = rig.karaoke.stem_file(&song, "full").await.unwrap().unwrap();
    assert_eq!((music.source, full.source), (Source::Approximate, Source::Approximate));
    let (long, a, b) = (seconds(&song.path).await, seconds(&music.path).await, seconds(&full.path).await);
    assert!((a - long).abs() < 0.1 && (a - b).abs() < 0.001, "{long} {a} {b}");
    // 440 Hz was in the middle and goes; 660 Hz was on one side and stays.
    let (centre, side) = (level(&music.path, 440), level(&music.path, 660));
    assert!(side - centre > 15.0, "centre {centre} dB, side {side} dB");
    assert!(level(&full.path, 440) - centre > 15.0);
    let status = rig.karaoke.status().await.unwrap();
    assert!(status.approximate && status.songs == 1 && status.used_bytes > 0);
    assert_eq!(
        status.ways.iter().map(|w| (w.id, w.available)).collect::<Vec<_>>(),
        [("quick", true), ("quick-strong", true), ("own", true), ("ai", false)]
    );
}

#[tokio::test]
async fn the_stronger_way_is_made_and_served_apart() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|_, _| {}).await;
    let song = rig.song(1, "Harbour Lights.flac", 2);
    let strong = Some(Pick::Strong);
    rig.karaoke.state_of(&song, ANYONE, Some(true), strong).await.unwrap();
    rig.settle().await;
    let ready = rig.karaoke.state_of(&song, ANYONE, None, strong).await.unwrap();
    assert_eq!((ready.state, ready.quality, ready.way), ("ready", "approximate", "quick-strong"), "{ready:?}");
    assert!(ready.ways.iter().any(|w| w.id == "own" && !w.available && !w.reason.is_empty()));
    // The normal way wasn't made by asking for the stronger one.
    assert_eq!(rig.karaoke.state(&song, ANYONE, None).await.unwrap().reason, "not-made");
    let music = rig.karaoke.stem_file_of(&song, "instrumental", strong).await.unwrap().unwrap();
    assert!(music.path.parent().unwrap().ends_with("approx-strong"));
    let own = rig.karaoke.state_of(&song, ANYONE, Some(true), Some(Pick::Own)).await.unwrap();
    assert_eq!((own.state, own.reason), ("unavailable", "no-parts"), "{own:?}");
}

#[tokio::test]
async fn a_mono_song_and_a_broken_one_say_why() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|_, _| {}).await;
    let mono = rig.path().join("One Channel.flac");
    ffmpeg(&["-f", "lavfi", "-i", "sine=duration=1", "-ac", "1"], &mono);
    let broken = rig.path().join("Broken.mp3");
    std::fs::write(&broken, b"not a song at all").unwrap();
    for (id, path, reason) in [(1, mono, "mono"), (2, broken, "failed")] {
        let song = Song { id, path };
        rig.karaoke.state(&song, ANYONE, Some(true)).await.unwrap();
        rig.settle().await;
        let got = rig.karaoke.state(&song, ANYONE, Some(true)).await.unwrap();
        assert_eq!((got.state, got.reason), ("unavailable", reason), "{got:?}");
        assert!(!got.message.is_empty() && !rig.karaoke.making(), "a failed song isn't tried again");
    }
    // An administrator is told what went wrong.
    let song = Song { id: 2, path: rig.path().join("Broken.mp3") };
    let got = rig.karaoke.state(&song, ADMIN, None).await.unwrap();
    assert!(got.message.len() > "The karaoke version couldn't be made.".len(), "{}", got.message);
    let gone = Song { id: 3, path: rig.path().join("Gone.flac") };
    assert_eq!(rig.karaoke.state(&gone, ADMIN, Some(true)).await.unwrap().reason, "not-a-file");
}

#[tokio::test]
async fn who_may_start_it() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|_, _| {}).await;
    let song = rig.song(1, "Tide Song.flac", 1);
    rig.set(|s| s.auto = Mode::Never);
    assert_eq!(rig.karaoke.state(&song, ADMIN, Some(true)).await.unwrap().reason, "off");
    rig.set(|s| s.auto = Mode::Admin);
    assert_eq!(rig.karaoke.state(&song, ANYONE, Some(true)).await.unwrap().reason, "admin-only");
    assert!(!rig.karaoke.making());
    // An app that makes its own quick version asks only for the real one; with no separator there is none.
    assert_eq!(rig.karaoke.state(&song, ADMIN, Some(false)).await.unwrap().reason, "not-made");
    assert_eq!(rig.karaoke.state(&song, ADMIN, Some(true)).await.unwrap().state, "preparing");
    rig.settle().await;
    // What was made plays for everyone.
    assert_eq!(rig.karaoke.state(&song, ANYONE, None).await.unwrap().state, "ready");
}

#[tokio::test]
async fn without_ffmpeg_or_a_separator_nothing_can_be_made() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|_, c| c.tools = None).await;
    let song = rig.song(1, "Quiet.flac", 1);
    let got = rig.karaoke.state(&song, ANYONE, Some(true)).await.unwrap();
    assert_eq!((got.reason, got.can_improve), ("no-ffmpeg", false), "{got:?}");
}
