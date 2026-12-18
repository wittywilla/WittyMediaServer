// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The header readers against ffprobe: files made with ffmpeg, read both ways.

use std::path::Path;

use super::read_headers_sync;
use crate::info::{MediaInfo, StreamKind};
use crate::tools::testing::{sample, tools};

const VIDEO: [&str; 4] = ["-f", "lavfi", "-i", "testsrc=s=160x96:r=25:d=2"];
const SOUND: [&str; 4] = ["-f", "lavfi", "-i", "sine=d=2:r=44100"];

fn args<'a>(parts: &[&'a [&'a str]]) -> Vec<&'a str> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// The reader and ffprobe must agree on everything the reader says.
fn agree(name: &str, reader: &MediaInfo, probe: &MediaInfo) {
    assert_eq!(reader.container, probe.container, "{name}: container");
    let (r, p) = (reader.duration_ms.unwrap(), probe.duration_ms.unwrap());
    assert!((r - p).abs() <= 50, "{name}: duration {r} vs {p}");
    assert_eq!(reader.streams.len(), probe.streams.len(), "{name}: stream count\n{reader:#?}\n{probe:#?}");
    for (a, b) in reader.streams.iter().zip(&probe.streams) {
        let at = format!("{name} stream {}", a.index);
        assert_eq!((a.index, a.kind, &a.codec), (b.index, b.kind, &b.codec), "{at}: kind and codec");
        assert_eq!(a.language, b.language, "{at}: language");
        assert_eq!(
            (a.default, a.forced, a.accessibility),
            (b.default, b.forced, b.accessibility),
            "{at}: dispositions"
        );
        // A cover's profile is the JPEG's kind (baseline or progressive), which is in the picture, not the header.
        if !a.video.as_ref().is_some_and(|v| v.still) {
            assert_eq!(a.profile, b.profile, "{at}: profile");
            assert_eq!(a.level, b.level, "{at}: level");
        }
        assert_eq!(a.title, b.title, "{at}: title");
        assert_eq!(a.codec_tag, b.codec_tag, "{at}: codec tag");
        if let (Some(x), Some(y)) = (&a.video, &b.video) {
            assert_eq!((x.width, x.height), (y.width, y.height), "{at}: size");
            assert_eq!(x.bit_depth, y.bit_depth, "{at}: bit depth");
            assert_eq!(x.interlaced, y.interlaced, "{at}: interlaced");
            assert_eq!(
                x.pixel_format,
                y.pixel_format.clone().filter(|_| x.pixel_format.is_some()),
                "{at}: pixel format"
            );
            assert_eq!(
                (x.still, x.hdr.clone(), x.stereo, x.rotation),
                (y.still, y.hdr.clone(), y.stereo, y.rotation),
                "{at}: kind of picture"
            );
            assert_eq!(x.sample_aspect, y.sample_aspect, "{at}: aspect");
            if x.frame_rate.is_some() {
                assert_eq!(x.frame_rate, y.frame_rate, "{at}: frame rate");
            }
        } else {
            assert_eq!(a.video.is_some(), b.video.is_some(), "{at}: picture facts");
        }
        if let (Some(x), Some(y)) = (&a.audio, &b.audio) {
            assert_eq!(
                (x.channels, x.sample_rate, x.bit_depth, x.objects),
                (y.channels, y.sample_rate, y.bit_depth, y.objects),
                "{at}: sound"
            );
            assert!(x.layout.is_none() || x.layout == y.layout, "{at}: layout {:?} vs {:?}", x.layout, y.layout);
        } else {
            assert_eq!(a.audio.is_some(), b.audio.is_some(), "{at}: sound facts");
        }
    }
    for (k, v) in &reader.tags {
        assert_eq!(probe.tags.get(k), Some(v), "{name}: tag {k}");
    }
    assert_eq!(reader.chapters, probe.chapters, "{name}: chapters");
    assert_eq!(reader.size, probe.size, "{name}: size");
}

async fn check(name: &str, path: &Path) {
    let tools = tools().await.unwrap();
    let reader = read_headers_sync(path).unwrap_or_else(|| panic!("{name}: the reader gave up"));
    let probe = tools.probe(path).await.unwrap();
    agree(name, &reader, &probe);
    // The async way is the same thing.
    assert_eq!(super::read_headers(path).await.as_ref(), Some(&reader));
}

#[tokio::test]
async fn matroska_matches_ffprobe() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let cases: Vec<(&str, Vec<&str>)> = vec![
        (
            "a.mkv",
            args(&[
                &VIDEO,
                &SOUND,
                &[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-c:a",
                    "aac",
                    "-metadata:s:a:0",
                    "language=fre",
                    "-metadata",
                    "title=Hi",
                ],
            ]),
        ),
        (
            "b.mkv",
            args(&[
                &VIDEO,
                &SOUND,
                &SOUND,
                &[
                    "-map",
                    "0:v",
                    "-map",
                    "1:a",
                    "-map",
                    "2:a",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-profile:v",
                    "main",
                    "-c:a",
                    "libopus",
                    "-b:a",
                    "64k",
                    "-ac",
                    "2",
                ],
                &[
                    "-metadata:s:a:0",
                    "language=ger",
                    "-metadata:s:a:1",
                    "language=jpn",
                    "-disposition:a:0",
                    "default",
                    "-disposition:a:1",
                    "hearing_impaired",
                ],
            ]),
        ),
        (
            "c.mkv",
            args(&[
                &VIDEO,
                &SOUND,
                &["-c:v", "libx264", "-pix_fmt", "yuv420p10le", "-preset", "ultrafast", "-c:a", "ac3", "-ac", "2"],
            ]),
        ),
        ("d.mkv", args(&[&SOUND, &["-c:a", "flac", "-metadata", "title=Only sound", "-metadata", "artist=Me"]])),
        (
            "e.mkv",
            args(&[
                &VIDEO,
                &SOUND,
                &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le", "-ac", "1", "-aspect", "16:9"],
            ]),
        ),
    ];
    let mut made = 0;
    for (name, a) in cases {
        let Some(p) = sample(&t, dir.path(), name, &a) else { continue };
        made += 1;
        check(name, &p).await;
    }
    // A file with chapters.
    let meta = dir.path().join("chapters.txt");
    std::fs::write(&meta, ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=2000\ntitle=Two\n").unwrap();
    let m = meta.to_str().unwrap();
    if let Some(p) = sample(
        &t,
        dir.path(),
        "ch.mkv",
        &args(&[
            &VIDEO,
            &["-i", m, "-map_metadata", "1", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"],
        ]),
    ) {
        made += 1;
        check("ch.mkv", &p).await;
        let r = read_headers_sync(&p).unwrap();
        assert_eq!(r.chapters.len(), 2);
        assert_eq!(r.chapters[1].title.as_deref(), Some("Two"));
    }
    assert!(made > 0, "this FFmpeg made none of the Matroska samples");
}

#[tokio::test]
async fn mp4_matches_ffprobe() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let cases: Vec<(&str, Vec<&str>)> = vec![
        (
            "a.mp4",
            args(&[
                &VIDEO,
                &SOUND,
                &[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-metadata:s:a:0",
                    "language=fre",
                    "-metadata",
                    "title=Hi",
                ],
            ]),
        ),
        (
            "b.mp4",
            args(&[
                &VIDEO,
                &SOUND,
                &[
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-profile:v",
                    "baseline",
                    "-c:a",
                    "aac",
                    "-ac",
                    "2",
                    "-movflags",
                    "+faststart",
                ],
            ]),
        ),
        (
            "c.m4a",
            args(&[
                &SOUND,
                &[
                    "-c:a",
                    "aac",
                    "-metadata",
                    "title=Song",
                    "-metadata",
                    "artist=Me",
                    "-metadata",
                    "album=Rec",
                    "-metadata",
                    "track=3/9",
                ],
            ]),
        ),
        ("d.mov", args(&[&VIDEO, &["-c:v", "libx264", "-pix_fmt", "yuv420p"]])),
        ("e.mp4", args(&[&VIDEO, &SOUND, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "ac3", "-ac", "2"]])),
        ("f.mp4", args(&[&VIDEO, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-metadata:s:v", "rotate=90"]])),
    ];
    let mut made = 0;
    for (name, a) in cases {
        let Some(p) = sample(&t, dir.path(), name, &a) else { continue };
        made += 1;
        check(name, &p).await;
    }
    assert!(made > 0);
}

#[tokio::test]
async fn flac_and_mp3_match_ffprobe() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    let tags = [
        "-metadata",
        "title=Song",
        "-metadata",
        "artist=Me",
        "-metadata",
        "album=Rec",
        "-metadata",
        "date=2020",
        "-metadata",
        "genre=Test",
    ];
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("a.flac", args(&[&SOUND, &tags])),
        ("b.flac", args(&[&["-f", "lavfi", "-i", "sine=d=2:r=48000", "-ac", "2", "-sample_fmt", "s32"], &tags])),
        ("a.mp3", args(&[&SOUND, &tags])),
        ("b.mp3", args(&[&["-f", "lavfi", "-i", "sine=d=2:r=48000", "-ac", "2", "-b:a", "192k"], &tags])),
        ("c.mp3", args(&[&SOUND, &["-id3v2_version", "3", "-write_xing", "0", "-b:a", "96k"], &tags])),
    ];
    let mut made = 0;
    for (name, a) in cases {
        let Some(p) = sample(&t, dir.path(), name, &a) else { continue };
        made += 1;
        check(name, &p).await;
    }
    // Covers: a still picture stream.
    let cover = sample(&t, dir.path(), "cover.jpg", &["-f", "lavfi", "-i", "testsrc=s=64x48", "-frames:v", "1"]);
    if let Some(c) = cover {
        let c = c.to_str().unwrap();
        for name in ["cov.mp3", "cov.flac"] {
            let extra = ["-i", c, "-map", "0:a", "-map", "1:v", "-c:v", "copy", "-disposition:v", "attached_pic"];
            let a = args(&[&SOUND, &extra, &tags]);
            if let Some(p) = sample(&t, dir.path(), name, &a) {
                made += 1;
                check(name, &p).await;
                let r = read_headers_sync(&p).unwrap();
                assert!(r.cover().is_some(), "{name}: no cover");
            }
        }
    }
    assert!(made > 0);
}

/// What the reader doesn't fully understand goes to ffprobe, and it never makes anything up.
#[tokio::test]
async fn what_it_doesnt_understand_is_none() {
    let Some(t) = tools().await else { return };
    let dir = tempfile::tempdir().unwrap();
    // VP9 and Atmos-capable codecs are left to ffprobe; so is a fragmented MP4.
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("vp9.webm", args(&[&VIDEO, &["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "40", "-deadline", "realtime"]])),
        ("eac3.mkv", args(&[&VIDEO, &SOUND, &["-c:v", "libx264", "-c:a", "eac3"]])),
        (
            "frag.mp4",
            args(&[&VIDEO, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "frag_keyframe+empty_moov"]]),
        ),
        ("inter.mkv", args(&[&VIDEO, &["-c:v", "libx264", "-flags", "+ilme+ildct", "-pix_fmt", "yuv420p"]])),
        ("tag.mkv", args(&[&VIDEO, &["-c:v", "libx264", "-pix_fmt", "yuv420p"]])),
    ];
    for (name, a) in cases {
        let Some(p) = sample(&t, dir.path(), name, &a) else { continue };
        if name == "inter.mkv" {
            // Interlaced or not, whatever the reader says must agree.
            if let Some(r) = read_headers_sync(&p) {
                agree(name, &r, &t.probe(&p).await.unwrap());
            }
            continue;
        }
        if name == "tag.mkv" {
            continue;
        }
        assert!(read_headers_sync(&p).is_none(), "{name} should be left to ffprobe");
    }
    // Not media, truncated and hostile bytes.
    let junk = dir.path().join("junk.mkv");
    std::fs::write(&junk, vec![0x1A, 0x45, 0xDF, 0xA3, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0]).unwrap();
    assert!(read_headers_sync(&junk).is_none());
    assert!(read_headers_sync(dir.path()).is_none());
    assert!(read_headers_sync(&dir.path().join("missing.mp4")).is_none());
    if let Some(p) = sample(&t, dir.path(), "whole.mp4", &args(&[&VIDEO, &["-c:v", "libx264", "-pix_fmt", "yuv420p"]]))
    {
        let bytes = std::fs::read(&p).unwrap();
        for cut in [10, 40, bytes.len() / 3, bytes.len() - 5] {
            let q = dir.path().join("cut.mp4");
            std::fs::write(&q, &bytes[..cut]).unwrap();
            if let Some(r) = read_headers_sync(&q) {
                // Whatever it says about a cut file is not a crash; a cut-off moov is never fully read.
                assert!(r.streams.iter().all(|s| s.kind != StreamKind::Data), "cut at {cut}");
            }
        }
    }
    if let Some(p) = sample(
        &t,
        dir.path(),
        "whole.mkv",
        &args(&[&VIDEO, &SOUND, &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"]]),
    ) {
        let bytes = std::fs::read(&p).unwrap();
        for cut in 0..bytes.len().min(400) {
            let q = dir.path().join("cut.mkv");
            std::fs::write(&q, &bytes[..cut]).unwrap();
            let _ = read_headers_sync(&q);
        }
    }
}
