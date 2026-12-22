// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Separating with a separator, the cache, uploads and whole-library work, with real processes: the
//! separator is a small shell program, FFmpeg is the real one.

#![cfg(unix)]
#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::os::unix::fs::PermissionsExt;

use common::{Rig, fake_separator, ffmpeg, no_ffmpeg, rig, runs, script, seconds};
use wms_karaoke::service::Song;
use wms_karaoke::service::{LibraryStep, Mode};
use wms_karaoke::{Ask, Error, Found, Origin, Search, Source};

const ANYONE: Ask = Ask { account: 2, admin: false };

async fn with_separator() -> Rig {
    rig(|dir, c| c.command = Some(fake_separator(dir))).await
}

#[tokio::test]
async fn a_song_is_separated_after_the_quick_version() {
    if no_ffmpeg().await {
        return;
    }
    let rig = with_separator().await;
    let song = rig.song(7, "Lantern.flac", 30);
    let asked = rig.karaoke.state(&song, ANYONE, Some(true)).await.unwrap();
    assert!(matches!(asked.state, "preparing" | "ready"), "{asked:?}");
    rig.settle().await;
    let ready = rig.karaoke.state(&song, ANYONE, Some(true)).await.unwrap();
    assert_eq!((ready.state, ready.quality, ready.mix), ("ready", "stems", "parts"), "{ready:?}");
    let names: Vec<_> = ready.stems.iter().map(|p| (p.name, p.role)).collect();
    assert_eq!(names, [("vocals", "vocals"), ("instrumental", "music")]);
    assert_eq!((runs(rig.path()), rig.karaoke.making(), ready.can_improve), (1, false, false));
    let list = rig.karaoke.stems(&song).await.unwrap();
    assert!(list.iter().all(|s| s.source == Source::Separated), "{list:?}");
    // The big WAV became AAC of the same length; the small FLAC stayed; the text "drums" was not taken.
    let files: Vec<_> = list.iter().map(|s| s.path.file_name().unwrap().to_str().unwrap().to_owned()).collect();
    assert_eq!(files, ["vocals.m4a", "instrumental.flac"]);
    assert!((seconds(&list[0].path).await - 30.0).abs() < 0.2);
    let dir = list[0].path.parent().unwrap().parent().unwrap();
    assert!(!dir.join("approx").exists(), "real parts replace the quick pair");
    assert_eq!(std::fs::read_dir(rig.path().join("cache")).unwrap().count(), 0, "the working folder is gone");
    let status = rig.karaoke.status(false).await.unwrap();
    assert_eq!(
        (status.separator.source, status.separator.name.as_str(), status.songs),
        (Some(Origin::Config), "sh", 1)
    );
}

#[tokio::test]
async fn a_song_the_separator_cannot_do_says_why() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|dir, c| {
        let s = script(dir, "no.sh", "echo 'out of memory for this one' >&2; exit 3\n");
        c.command = Some(format!("/bin/sh '{}' {{input}} {{output}}", s.display()));
    })
    .await;
    let song = rig.song(1, "Reef.flac", 1);
    rig.karaoke.state(&song, ANYONE, Some(false)).await.unwrap();
    rig.settle().await;
    let admin = Ask { account: 1, admin: true };
    let got = rig.karaoke.state(&song, admin, None).await.unwrap();
    assert_eq!(got.reason, "failed");
    assert!(got.message.contains("out of memory for this one"), "{}", got.message);
    assert!(!rig.karaoke.state(&song, ANYONE, None).await.unwrap().message.contains("memory"));
}

/// The cap holds: the song sung least recently goes first, the one just made stays, uploads are not
/// counted or removed.
#[tokio::test]
async fn the_cache_keeps_to_its_cap() {
    if no_ffmpeg().await {
        return;
    }
    let rig = with_separator().await;
    let songs: Vec<_> = (1..=3).map(|i| rig.song(i, &format!("Song {i}.flac"), 2)).collect();
    for song in &songs {
        rig.karaoke.state(song, ANYONE, Some(false)).await.unwrap();
        rig.settle().await;
    }
    let mut up = rig.karaoke.upload(&songs[0], "bass").await.unwrap();
    up.write(&std::fs::read(&songs[0].path).unwrap()).await.unwrap();
    up.finish().await.unwrap();
    let extras = rig.path().join("data/media-extras");
    let (used, count) = wms_karaoke::cache::usage(&extras);
    assert_eq!(count, 3);
    // The first song is sung again, later than the others.
    let item = |i: usize| extras.join(wms_karaoke::stems::item_key(songs[i].id, &songs[i].path));
    let ago = |secs| std::time::SystemTime::now() - std::time::Duration::from_secs(secs);
    for (i, age) in [(0, 10), (1, 9000), (2, 8000)] {
        let mark = item(i).join(".karaoke-used");
        let file = std::fs::File::create(&mark).unwrap();
        file.set_modified(ago(age)).unwrap();
        for f in std::fs::read_dir(item(i).join("separated")).unwrap() {
            std::fs::File::options().write(true).open(f.unwrap().path()).unwrap().set_modified(ago(10_000)).unwrap();
        }
    }
    let keep = item(1).file_name().unwrap().to_str().unwrap().to_owned();
    let (cleared, freed) = wms_karaoke::cache::evict(&extras, used / 2, &keep);
    assert_eq!(cleared, 2, "freed {freed} of {used}");
    assert!(item(1).join("separated").exists(), "the one kept stays whatever its age");
    assert!(!item(2).exists(), "the oldest of the others goes, folder and all");
    assert!(!item(0).join("separated").exists() && item(0).join("stems").join("bass.flac").is_file());
    assert_eq!(wms_karaoke::cache::evict(&extras, 0, "").0, 1);
    assert_eq!(wms_karaoke::cache::usage(&extras), (0, 0));
    assert!(item(0).join("stems").join("bass.flac").is_file(), "uploads are never removed");
    // Use is noted at most once an hour.
    let mark = item(0).join(".karaoke-used");
    let file = std::fs::File::create(&mark).unwrap();
    file.set_modified(ago(60)).unwrap();
    let then = file.metadata().unwrap().modified().unwrap();
    wms_karaoke::cache::touch(&item(0));
    assert_eq!(std::fs::metadata(&mark).unwrap().modified().unwrap(), then);
    file.set_modified(ago(7200)).unwrap();
    wms_karaoke::cache::touch(&item(0));
    assert!(std::fs::metadata(&mark).unwrap().modified().unwrap() > then);
}

#[tokio::test]
async fn the_owners_stems_and_uploads_are_used() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|_, _| {}).await;
    let song = rig.song(3, "Compass.flac", 2);
    ffmpeg(&["-f", "lavfi", "-i", "sine=duration=2"], &rig.path().join("Compass.no_vocals.flac"));
    std::fs::create_dir_all(rig.path().join("Compass.stems")).unwrap();
    ffmpeg(&["-f", "lavfi", "-i", "sine=duration=2"], &rig.path().join("Compass.stems/vocals.ogg"));
    let got = rig.karaoke.state(&song, ANYONE, None).await.unwrap();
    assert_eq!((got.state, got.quality, got.mix), ("ready", "stems", "parts"), "{got:?}");
    // A multitrack file holds every part as its own track.
    let stem = rig.path().join("Compass.stem.mp4");
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=1",
            "-map",
            "0",
            "-map",
            "1",
            "-c:a",
            "aac",
        ],
        &stem,
    );
    let list = rig.karaoke.stems(&song).await.unwrap();
    let got: Vec<_> = list.iter().map(|s| (s.name, s.source, s.mime)).collect();
    let beside = Source::Beside;
    assert_eq!(
        got,
        [("vocals", beside, "audio/ogg"), ("instrumental", beside, "audio/flac"), ("multitrack", beside, "audio/mp4")]
    );
    // The song against a real instrumental is the song's own file.
    assert_eq!(rig.karaoke.stem_file(&song, "full").await.unwrap().unwrap().path, song.path);

    // An upload wins over the file beside, and removing it brings that one back.
    let bytes = std::fs::read(&song.path).unwrap();
    let mut up = rig.karaoke.upload(&song, "vocals").await.unwrap();
    for piece in bytes.chunks(7) {
        up.write(piece).await.unwrap();
    }
    let kept = up.finish().await.unwrap();
    assert!(kept.path.starts_with(rig.path().join("data/media-extras")) && kept.path.ends_with("stems/vocals.flac"));
    assert_eq!(rig.karaoke.stem_file(&song, "vocals").await.unwrap().unwrap().source, Source::Upload);
    assert!(rig.karaoke.delete_upload(&song, "vocals").await.unwrap());
    assert!(!rig.karaoke.delete_upload(&song, "vocals").await.unwrap());
    assert_eq!(rig.karaoke.stem_file(&song, "vocals").await.unwrap().unwrap().source, Source::Beside);

    // Refused: not a part, not audio, a multitrack that isn't an MP4, too big. Nothing is left behind.
    assert!(matches!(rig.karaoke.upload(&song, "../x").await, Err(Error::BadName)));
    assert!(matches!(rig.karaoke.delete_upload(&song, "full").await, Err(Error::BadName)));
    let mut up = rig.karaoke.upload(&song, "drums").await.unwrap();
    assert!(matches!(up.write(&[b'x'; 100]).await, Err(Error::BadType)));
    drop(up);
    let mut up = rig.karaoke.upload(&song, "drums").await.unwrap();
    up.write(b"xy").await.unwrap();
    assert!(matches!(up.finish().await, Err(Error::BadType)));
    let mut up = rig.karaoke.upload(&song, "multitrack").await.unwrap();
    assert!(matches!(up.write(&bytes).await, Err(Error::BadType)));
    drop(up);
    let mut up = rig.karaoke.upload(&song, "other").await.unwrap();
    let mut piece = vec![0u8; 1 << 20];
    piece[..4].copy_from_slice(b"fLaC");
    for _ in 0..200 {
        up.write(&piece).await.unwrap();
    }
    assert!(matches!(up.write(b"x").await, Err(Error::TooBig)));
    drop(up);
    let folder = kept.path.parent().unwrap();
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0, "no partial files stay");
}

#[tokio::test]
async fn the_library_is_done_only_while_idle() {
    if no_ffmpeg().await {
        return;
    }
    let rig = with_separator().await;
    let songs: Vec<_> = (1..=2).map(|i| rig.song(i, &format!("Night {i}.flac"), 1)).collect();
    let step = async || rig.karaoke.library_step(songs.clone()).await.unwrap();
    assert_eq!(step().await, LibraryStep::Off);
    rig.set(|s| s.library_when_idle = true);
    *rig.busy.lock().unwrap() = true;
    assert_eq!(step().await, LibraryStep::Waiting("someone is being served"));
    assert!(!rig.karaoke.making());
    *rig.busy.lock().unwrap() = false;
    for id in [1, 2] {
        assert_eq!(step().await, LibraryStep::Queued(id));
        rig.settle().await;
    }
    assert_eq!(step().await, LibraryStep::Waiting("every song is done"));
    assert_eq!(runs(rig.path()), 2);
    rig.set(|s| s.auto = Mode::Never);
    assert_eq!(step().await, LibraryStep::Off);
}

fn program(dir: &std::path::Path, name: &str, body: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    // Written by a shell, so this process holds no writer on a file it is about to run.
    let status = std::process::Command::new("/bin/sh")
        .args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", body])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test]
async fn a_separator_on_the_machine_is_found_best_first() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    let search = Search::in_dirs(vec![a.clone(), "relative".into(), b.clone()]);
    let found = async || wms_karaoke::find::discover(&search).await;
    let brief = |f: Option<Found>| f.map(|f| (f.name, f.version, f.command.program().to_path_buf()));
    assert!(found().await.is_none());
    program(&b, "audio-separator", "echo 'audio-separator 0.30.1'");
    assert_eq!(
        brief(found().await),
        Some(("audio-separator".into(), Some("0.30.1".into()), b.join("audio-separator")))
    );
    program(&b, "spleeter", "echo 'spleeter 2.4.0'");
    assert_eq!(brief(found().await).unwrap().0, "Spleeter");
    // Demucs as a Python module, with no launcher anywhere.
    program(&b, "python3", "[ \"$1\" = -c ] && echo 4.0.1");
    let module = found().await.unwrap();
    assert_eq!((module.name.as_str(), module.version.as_deref()), ("Demucs", Some("4.0.1")));
    let args = module.command.args("i.flac".as_ref(), "out".as_ref());
    assert_eq!(args[..3], ["-m", "demucs", "-n"].map(std::ffi::OsString::from));
    // A demucs program that isn't executable is not one.
    std::fs::create_dir_all(&a).unwrap();
    std::fs::write(a.join("demucs"), "x").unwrap();
    std::fs::set_permissions(a.join("demucs"), std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(found().await.unwrap().command.program(), b.join("python3"));
    std::fs::remove_file(a.join("demucs")).unwrap();
    program(&a, "demucs", "exit 2");
    assert_eq!(brief(found().await), Some(("Demucs".into(), None, a.join("demucs"))));
}

/// The configured command wins over anything found.
#[tokio::test]
async fn the_configured_command_wins() {
    let rig = rig(|dir, c| {
        program(&dir.join("bin"), "demucs", "exit 0");
        c.command = Some("'/opt/my sep/sep' {input} {output}".into());
    })
    .await;
    let got = rig.karaoke.separator(false).await.unwrap();
    assert_eq!((got.origin, got.name.as_str()), (Origin::Config, "sep"));
}

/// A song gets a new number when its library is added again, and another path when it moves: the
/// uploads follow a file of the same name and size that no song owns, and no other.
#[tokio::test]
async fn uploads_follow_their_song_and_two_of_a_name_never_swap() {
    if no_ffmpeg().await {
        return;
    }
    let rig = rig(|_, _| {}).await;
    let at = |folder: &str, seconds| {
        let dir = rig.path().join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        common::song(&dir, "Harbour.flac", seconds)
    };
    let (short, long) = (at("one", 1), at("two", 2));
    for (id, path, name) in [(1, &short, "bass"), (2, &long, "drums")] {
        let song = Song { id, path: path.clone() };
        let mut up = rig.karaoke.upload(&song, name).await.unwrap();
        up.write(&std::fs::read(path).unwrap()).await.unwrap();
        up.finish().await.unwrap();
    }
    let names = |stems: Vec<wms_karaoke::Stem>| stems.iter().map(|s| s.name).collect::<Vec<_>>();
    let take = async |song: &Song, songs: &[(i64, std::path::PathBuf)]| {
        rig.karaoke.adopt(song, songs.to_vec()).await.unwrap();
        names(rig.karaoke.stems(song).await.unwrap())
    };

    // A copy of a song that is still in the library takes nothing from it.
    let copy = Song { id: 3, path: at("copy", 1) };
    std::fs::copy(&short, &copy.path).unwrap();
    assert_eq!(rig.karaoke.like(&copy).await.unwrap(), [1].into());
    assert!(take(&copy, &[(1, short.clone())]).await.is_empty());

    // Added again, with each other's numbers.
    let now = [(2, short.clone()), (1, long.clone())];
    assert_eq!(take(&Song { id: 2, path: short.clone() }, &now).await, ["bass"]);
    assert_eq!(take(&Song { id: 1, path: long.clone() }, &now).await, ["drums"]);
}

/// Sweeping never costs an upload; forgetting that one title does.
#[tokio::test]
async fn uploads_go_only_when_their_title_is_forgotten() {
    let rig = rig(|_, _| {}).await;
    let extras = rig.path().join("data/media-extras");
    let song = |id: i64| (id, rig.path().join(format!("{id}.flac")));
    let folder = |id: i64| extras.join(wms_karaoke::stems::item_key(id, &song(id).1));
    for (id, name) in
        [(1, "stems/bass.flac"), (1, "approx/full.m4a"), (2, "stems/bass.flac"), (3, "separated/vocals.m4a")]
    {
        let path = folder(id).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"sound").unwrap();
    }
    assert_eq!(rig.karaoke.folder_songs().await.unwrap(), [1, 2, 3].into());
    rig.karaoke.sweep([1, 2, 3].into(), vec![song(2)]).await.unwrap();
    assert!(folder(1).join("stems/bass.flac").is_file() && !folder(1).join("approx").exists());
    assert!(!folder(3).exists() && folder(2).join("stems/bass.flac").is_file());
    rig.karaoke.forget(vec![song(1)]).await.unwrap();
    assert!(!folder(1).exists() && folder(2).exists());
}
