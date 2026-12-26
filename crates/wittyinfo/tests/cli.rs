// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every command, run as the real program.

#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{png, run, wittyinfo, zip_of};
use serde_json::{Value, json};
use witty_format::Package;

fn read(path: &Path) -> Package {
    Package::load(&fs::read(path).unwrap()).unwrap()
}

/// The names of the people and programs a file says made it.
fn makers(x: &Package) -> Vec<String> {
    let list = x.doc.get("/record/makers").and_then(Value::as_array).cloned().unwrap_or_default();
    list.iter().filter_map(|m| m["name"].as_str().map(str::to_owned)).collect()
}

fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("The Paper Lantern (2001).mkv");
    fs::write(&video, b"not really a video").unwrap();
    (dir, video)
}

fn new_file(video: &Path) -> PathBuf {
    assert_eq!(run(wittyinfo().arg("new").arg(video).args(["--duration", "5400"])).0, 0);
    video.with_extension("wittyinfo")
}

#[test]
fn version_help_and_mistakes() {
    for arg in ["version", "--version", "-v"] {
        let (code, out, _) = run(wittyinfo().arg(arg));
        assert_eq!((code, out), (0, format!("wittyinfo {}\n", env!("CARGO_PKG_VERSION"))), "{arg}");
    }
    for arg in ["help", "--help", "-h"] {
        let (code, out, _) = run(wittyinfo().arg(arg));
        assert!(code == 0 && out.contains("wittyinfo match <file> <video>"), "{arg}: {out}");
    }
    let (code, _, err) = run(&mut wittyinfo());
    assert!(code == 2 && err.contains("wittyinfo new <video>"), "{err}");
    assert_eq!(run(wittyinfo().arg("dance")).0, 2);
    assert_eq!(run(wittyinfo().args(["new", "--season", "2", "x.mkv"])).0, 2);
    let (code, _, err) = run(wittyinfo().args(["show", "/nowhere/at/all.wittyinfo"]));
    assert!(code == 1 && err.starts_with("wittyinfo: /nowhere"), "{err}");
}

#[test]
fn new_beside_a_video() {
    let (_dir, video) = folder();
    let (code, out, err) = run(wittyinfo().arg("new").arg(&video).args(["--ffprobe", "/nowhere/ffprobe"]));
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("Made ") && err.contains("--ffprobe") && err.contains("--duration"), "{out}{err}");
    let file = video.with_extension("wittyinfo");
    assert!(!read(&file).doc.manifest.contains_key("cuts"), "no cut without a length");

    let (code, _, err) = run(wittyinfo().arg("new").arg(&video).args(["--duration", "5400"]));
    assert!(code == 1 && err.contains("--force"), "{err}");
    let (code, _, err) = run(wittyinfo()
        .arg("new")
        .arg(&video)
        .args(["--force", "--duration", "5400.5", "--author", "Robin", "--ffprobe", "/nowhere/ffprobe"])
        .env("WITTYINFO_AUTHOR", "Somebody Else"));
    assert_eq!(code, 0, "{err}");
    let x = read(&file);
    assert_eq!(makers(&x), ["Robin", "wittyinfo"]);
    let cut = &x.doc.manifest["cuts"][0];
    assert_eq!(cut["duration"], json!(5400.5));
    assert_eq!(cut["fingerprints"][0]["kind"], "sha256-headtail-v1");
}

#[test]
fn new_takes_the_author_from_the_variable() {
    let (_dir, video) = folder();
    let (code, _, err) =
        run(wittyinfo().arg("new").arg(&video).args(["--duration", "60"]).env("WITTYINFO_AUTHOR", "Sam"));
    assert_eq!(code, 0, "{err}");
    let file = video.with_extension("wittyinfo");
    assert_eq!(makers(&read(&file)), ["Sam", "wittyinfo"]);
    // A file that has an author keeps it.
    let picture = video.with_file_name("p.png");
    fs::write(&picture, png()).unwrap();
    let mut c = wittyinfo();
    c.args(["image"]).arg(&file).arg("poster").arg(&picture).env("WITTYINFO_AUTHOR", "Someone Else");
    assert_eq!(run(&mut c).0, 0);
    assert_eq!(makers(&read(&file)), ["Sam", "wittyinfo"]);
}

#[test]
fn new_for_a_show_a_season_a_disc_and_a_song() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(run(wittyinfo().args(["new", "--show"]).arg(dir.path())).0, 0);
    assert_eq!(read(&dir.path().join("show.wittyinfo")).doc.scope(), "show");
    assert_eq!(run(wittyinfo().args(["new", "--season", "3", "--show"]).arg(dir.path())).0, 0);
    let season = read(&dir.path().join("season03.wittyinfo"));
    assert_eq!((season.doc.scope(), &season.doc.manifest["season"]), ("season", &json!(3)));
    assert_eq!(run(wittyinfo().args(["new", "--show"]).arg(dir.path().join("nope"))).0, 1);

    let disc = dir.path().join("Harbour Lights");
    fs::create_dir(&disc).unwrap();
    assert_eq!(run(wittyinfo().arg("new").arg(&disc).args(["--duration", "100"])).0, 0);
    let x = read(&dir.path().join("Harbour Lights.wittyinfo"));
    assert_eq!(x.doc.manifest["cuts"][0]["duration"], json!(100));

    let song = dir.path().join("Slow Tide.flac");
    fs::write(&song, b"x").unwrap();
    assert_eq!(run(wittyinfo().arg("new").arg(&song).args(["--duration", "3:30"])).0, 0);
    assert_eq!(read(&dir.path().join("Slow Tide.wittyaudio")).doc.scope(), "song");
}

#[test]
fn show_and_check() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good.wittyinfo");
    fs::write(
        &good,
        br#"{"format":"wittyinfo","version":2,"segments":[{"type":"intro","start":"0:45","end":90,"label":"Theme"}],
        "absent":["recap"],"chapters":[{"title":"Arrival","start":0}],"filters":[{"category":"language","start":1,"end":2}],
        "details":{"title":"The Paper Lantern"},"notes":"by hand\u000a"}"#,
    )
    .unwrap();
    let (code, out, err) = run(wittyinfo().arg("show").arg(&good));
    assert_eq!(code, 0, "{err}");
    for want in [
        "Format: .wittyinfo, version 2",
        "For one video",
        "intro            0:45 – 1:30",
        "button Theme",
        "Has no: recap",
        "0:00  Arrival",
        "language: 1",
        "Title: The Paper Lantern",
        "Notes: by hand",
    ] {
        assert!(out.contains(want), "{want}: {out}");
    }
    let bad = dir.path().join("bad.wittyinfo");
    fs::write(
        &bad,
        br#"{"format":"wittyinfo","version":2,"segments":[{"type":"intro","start":9,"end":1}],"playback":{"volumeDb":99}}"#,
    )
    .unwrap();
    let old = dir.path().join("old.wittyinfo");
    fs::write(&old, br#"{"format":"wittyinfo","version":1}"#).unwrap();
    let (code, out, _) = run(wittyinfo().arg("check").arg(&old));
    assert!(code == 1 && out.contains("older test version"), "{out}");
    let (code, out, _) = run(wittyinfo().arg("check").arg(&good));
    assert_eq!((code, out.contains("fine")), (0, true));
    let (code, out, err) = run(wittyinfo().arg("check").args([&good, &bad, &dir.path().join("gone.wittyinfo")]));
    assert_eq!(code, 1);
    assert!(out.contains("2 problem(s)") && out.contains("/segments/0") && out.contains("/playback/volumeDb"), "{out}");
    assert!(err.contains("2 of 3 can't be used"), "{err}");
    // What is right in it is still shown.
    assert_eq!(run(wittyinfo().arg("show").arg(&bad)).0, 0);
}

#[test]
fn unpack_change_and_pack() {
    let (dir, video) = folder();
    let file = new_file(&video);
    let picture = dir.path().join("p.png");
    fs::write(&picture, png()).unwrap();
    assert_eq!(run(wittyinfo().arg("image").arg(&file).arg("poster").arg(&picture)).0, 0);

    let out = dir.path().join("unpacked");
    let (code, said, err) = run(wittyinfo().arg("unpack").arg(&file).arg(&out));
    assert!(code == 0 && said.contains("Unpacked 2 file(s)"), "{said}{err}");
    assert_eq!(fs::read(out.join("images/poster.png")).unwrap(), png());
    let (code, _, err) = run(wittyinfo().arg("unpack").arg(&file).arg(&out));
    assert!(code == 1 && err.contains("isn't empty"), "{err}");

    let manifest = out.join("manifest.json");
    let mut m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["notes"] = json!("changed by hand");
    fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    fs::write(out.join(".DS_Store"), b"junk").unwrap();
    let (code, _, err) = run(wittyinfo().arg("pack").arg(&out).arg(&file));
    assert_eq!(code, 0, "{err}");
    let x = read(&file);
    assert_eq!((x.doc.manifest["notes"].as_str(), x.files.len()), (Some("changed by hand"), 1));

    // A mistake leaves the old file as it was.
    let before = fs::read(&file).unwrap();
    fs::write(
        &manifest,
        br#"{"format":"wittyinfo","version":2,"pictures":[{"id":"a","role":"poster","file":"images/none.png"}]}"#,
    )
    .unwrap();
    let (code, _, err) = run(wittyinfo().arg("pack").arg(&out).arg(&file));
    assert!(code == 1 && err.contains("/pictures/0"), "{err}");
    fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    fs::write(out.join("images/fake.png"), b"MZ").unwrap();
    assert_eq!(run(wittyinfo().arg("pack").arg(&out).arg(&file)).0, 1);
    fs::remove_file(out.join("images/fake.png")).unwrap();
    // Windows has no such name to begin with.
    if cfg!(not(windows)) {
        fs::write(out.join("bad?name"), b"x").unwrap();
        assert_eq!(run(wittyinfo().arg("pack").arg(&out).arg(&file)).0, 1);
    }
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
}

#[cfg(unix)]
#[test]
fn pack_takes_no_links() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("manifest.json"), br#"{"format":"wittyinfo","version":2}"#).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", src.join("secret")).unwrap();
    let (code, _, err) = run(wittyinfo().arg("pack").arg(&src).arg(dir.path().join("o.wittyinfo")));
    assert!(code == 1 && err.contains("ordinary file"), "{err}");
}

#[test]
fn unpack_never_leaves_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let ok = br#"{"format":"wittyinfo","version":2}"#;
    let file = dir.path().join("x.wittyinfo");
    let target = dir.path().join("in/here");
    for name in ["../escaped", "/tmp/escaped", "a/../../escaped", "C:\\escaped", "tool/CON.txt", "tool/trailing."] {
        fs::write(&file, zip_of(&[("manifest.json", ok), (name, b"x")])).unwrap();
        let (code, _, err) = run(wittyinfo().arg("unpack").arg(&file).arg(&target));
        assert_eq!(code, 1, "{name}: {err}");
        assert!(!target.join("manifest.json").exists(), "{name}: nothing is written");
    }
    assert!(!dir.path().join("escaped").exists() && !dir.path().join("in/escaped").exists());
}

#[test]
fn image_adds_orders_and_removes() {
    let (dir, video) = folder();
    let file = new_file(&video);
    let picture = dir.path().join("p.png");
    fs::write(&picture, png()).unwrap();
    let image = |args: &[&str]| {
        let mut c = wittyinfo();
        c.arg("image");
        if args[0] == "--add" {
            c.arg("--add");
        }
        c.arg(&file).args(&args[usize::from(args[0] == "--add")..]).current_dir(dir.path());
        run(&mut c)
    };
    assert_eq!(image(&["poster", "p.png"]).0, 0);
    assert_eq!(image(&["--add", "poster", "p.png"]).0, 0);
    assert_eq!(image(&["--add", "poster", "p.png"]).0, 0);
    assert_eq!(image(&["poster", "images/poster-3.png"]).0, 0);
    assert_eq!(read(&file).pictures_of("poster"), ["images/poster-3.png", "images/poster.png", "images/poster-2.png"]);
    assert_eq!(image(&["poster", "-images/poster.png"]).0, 0);
    assert_eq!(read(&file).pictures_of("poster"), ["images/poster-3.png", "images/poster-2.png"]);
    assert_eq!(image(&["poster", "-"]).0, 0);
    assert!(read(&file).pictures_of("poster").is_empty() && read(&file).files.is_empty());
    fs::write(dir.path().join("no.png"), b"GIF89a").unwrap();
    let (code, _, err) = image(&["logo", "no.png"]);
    assert!(code == 1 && err.contains("JPEG, PNG or WebP"), "{err}");
    let (code, _, err) = image(&["statue", "p.png"]);
    assert!(code == 1 && err.contains("not a picture role"), "{err}");
    assert_eq!(image(&["poster", "images/none.png"]).0, 1);
}

#[cfg(unix)]
#[test]
fn match_with_a_stand_in_ffprobe() {
    let (dir, video) = folder();
    let ninety = common::stand_in_ffprobe(dir.path(), "ninety", "5400.000000");
    let longer = common::stand_in_ffprobe(dir.path(), "longer", "6100.000000");
    // `new` reads the length itself, from the program the variable names.
    let (code, _, err) = run(wittyinfo().arg("new").arg(&video).env("WITTYINFO_FFPROBE", &ninety));
    assert_eq!(code, 0, "{err}");
    let file = video.with_extension("wittyinfo");
    assert_eq!(read(&file).doc.manifest["cuts"][0]["duration"], json!(5400));

    let matched = |probe: &Path, v: &Path| run(wittyinfo().arg("match").arg(&file).arg(v).arg("--ffprobe").arg(probe));
    assert_eq!(matched(&ninety, &video).1, "exact\n");
    let other = dir.path().join("remux.mkv");
    fs::write(&other, b"other bytes").unwrap();
    assert_eq!(matched(&ninety, &other).1, "same-cut\n");
    let (code, out, _) = matched(&longer, &other);
    assert_eq!((code, out.as_str()), (3, "other-cut: Made for a 1:30:00 cut; this video is 1:41:40 long.\n"));
    // --ffprobe outranks the variable.
    let out = run(wittyinfo()
        .arg("match")
        .arg(&file)
        .arg(&other)
        .arg("--ffprobe")
        .arg(&ninety)
        .env("WITTYINFO_FFPROBE", &longer))
    .1;
    assert_eq!(out, "same-cut\n");
    let (code, out, err) = matched(Path::new("/nowhere/ffprobe"), &other);
    assert!(code == 0 && out.starts_with("unchecked:") && err.contains("--ffprobe"), "{out}{err}");
    // "ffprobe" is taken from the PATH.
    let path = dir.path().join("bin");
    fs::create_dir(&path).unwrap();
    common::stand_in_ffprobe(&path, "ffprobe", "5400");
    let out =
        run(wittyinfo().arg("match").arg(&file).arg(&other).env("PATH", format!("{}:/usr/bin:/bin", path.display()))).1;
    assert_eq!(out, "same-cut\n");
}

/// With the real ffprobe, on a tiny silent video made here. Skipped where FFmpeg isn't installed.
#[test]
fn match_with_a_real_video() {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, seconds: &str| {
        let path = dir.path().join(name);
        std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", &format!("color=c=black:s=16x16:r=5:d={seconds}"), "-an"])
            .arg(&path)
            .status()
            .is_ok_and(|s| s.success())
            .then_some(path)
    };
    let (Some(short), Some(long)) = (make("short.mkv", "4"), make("long.mkv", "20")) else {
        eprintln!("skipped: no ffmpeg");
        return;
    };
    let (code, _, err) = run(wittyinfo().arg("new").arg(&short));
    assert_eq!(code, 0, "{err}");
    let file = short.with_extension("wittyinfo");
    let (code, out, err) = run(wittyinfo().arg("match").arg(&file).arg(&long));
    assert_eq!(code, 3, "{out}{err}");
    assert_eq!(out, "other-cut: Made for a 0:04 cut; this video is 0:20 long.\n");
}

#[test]
fn share_makes_a_copy_without_names_and_says_what_is_in_it() {
    let (_dir, video) = folder();
    let mut c = wittyinfo();
    c.arg("new").arg(&video).args(["--duration", "60", "--author", "Robin"]);
    assert_eq!(run(&mut c).0, 0);
    let file = video.with_extension("wittyinfo");
    let copy = video.with_file_name("copy.wittyinfo");
    let (code, out, err) = run(wittyinfo().arg("share").arg(&file).arg(&copy));
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Nothing but what it is for."), "{out}");
    assert!(!makers(&read(&copy)).contains(&"Robin".to_owned()));
    assert_eq!(makers(&read(&file)), ["Robin", "wittyinfo"], "the file itself keeps it");
    assert_eq!(run(wittyinfo().arg("share").arg(&file).arg(&copy)).0, 1, "nothing is written over");
    let named = video.with_file_name("named.wittyinfo");
    let (_, out, _) = run(wittyinfo().arg("share").arg(&file).arg(&named).arg("--with-names"));
    assert!(out.contains("Made by \"Robin\"."), "{out}");
}
