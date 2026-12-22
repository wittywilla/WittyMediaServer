// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use super::*;
use std::fs;

fn write(p: &Path, bytes: usize) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, vec![b'x'; bytes]).unwrap();
}

const BIG: usize = 6 << 20;

fn found(kind: LibraryKind, root: &Path) -> Vec<String> {
    let mut v: Vec<String> = Walker::new(WalkOptions::new(kind, root))
        .collect_all()
        .into_iter()
        .map(|i| match i {
            WalkItem::File(f) => format!("file {}", f.path.strip_prefix(root).unwrap().display()).replace('\\', "/"),
            WalkItem::Disc(d) => {
                format!("{} {}", d.folder.as_str(), d.path.strip_prefix(root).unwrap().display()).replace('\\', "/")
            }
            other => format!("{other:?}"),
        })
        .collect();
    v.sort();
    v
}

#[test]
fn samples_hidden_extras_and_companions_are_left_out() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(&r.join("Film (2001)/Film (2001).mkv"), BIG);
    write(&r.join("Film (2001)/Sample-film.mkv"), BIG);
    write(&r.join("Film (2001)/sample/small.mkv"), 100);
    write(&r.join("Small.mkv"), 1000);
    write(&r.join("._Film.mkv"), BIG);
    write(&r.join("._Film.ISO"), 4096);
    write(&r.join("Film (2001)/Film (2001).wms-converted.mkv"), BIG);
    write(&r.join(".hidden/x.mkv"), BIG);
    write(&r.join("@eaDir/x.mkv"), BIG);
    write(&r.join("Extras/Trailer.mkv"), BIG);
    write(&r.join("Film (2001)/Film (2001).nfo"), 100);
    assert_eq!(
        found(LibraryKind::Movies, r),
        ["file Film (2001)/Film (2001).mkv", "file Film (2001)/sample/small.mkv"]
            .iter()
            .filter(|s| !s.contains("small"))
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    );
}

#[test]
fn clip_libraries_keep_small_files() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("Ad.mp4"), 100);
    write(&d.path().join("sample.mp4"), 100);
    write(&d.path().join("._Ad.mp4"), 100);
    assert_eq!(found(LibraryKind::Commercials, d.path()), ["file Ad.mp4", "file sample.mp4"]);
    assert_eq!(found(LibraryKind::Videos, d.path()), ["file Ad.mp4", "file sample.mp4"]);
}

#[test]
fn discs_in_any_case_are_one_disc() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(&r.join("Upper (2001)/VIDEO_TS/VIDEO_TS.IFO"), 12);
    write(&r.join("Lower/video_ts/video_ts.ifo"), 12);
    write(&r.join("Lower/Lower.mkv"), BIG);
    write(&r.join("Bluray/bdmv/INDEX.BDMV"), 8);
    write(&r.join("Bluray/bdmv/STREAM/00000.m2ts"), BIG);
    write(&r.join("Card/PRIVATE/AVCHD/BDMV/INDEX.BDM"), 8);
    write(&r.join("Recording/BDAV/CLIPINF/00001.clpi"), 8);
    write(&r.join("Recording/BDAV/STREAM/00001.m2ts"), BIG);
    write(&r.join("Not a disc/VIDEO_TS/notes.txt"), 6);
    write(&r.join("Not a recording/BDAV/film.mkv"), BIG);
    assert_eq!(
        found(LibraryKind::Movies, r),
        [
            "bluray-folder Bluray",
            "bluray-folder Card",
            "bluray-folder Recording",
            "dvd-folder Lower",
            "dvd-folder Upper (2001)",
            "file Not a recording/BDAV/film.mkv",
        ]
    );
}

#[test]
fn a_library_that_is_a_discs_structure() {
    let d = tempfile::tempdir().unwrap();
    let dvd = d.path().join("Film (1999)/VIDEO_TS");
    write(&dvd.join("VIDEO_TS.IFO"), 12);
    write(&dvd.join("VTS_01_1.VOB"), BIG);
    let items = Walker::new(WalkOptions::new(LibraryKind::Movies, &dvd)).collect_all();
    assert_eq!(items.len(), 1);
    assert!(matches!(&items[0], WalkItem::Disc(x) if x.path == dvd && x.folder == DiscFolder::Dvd));
}

#[test]
fn mac_companions_beside_discs_are_no_videos() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("._Film.ISO"), 4096);
    write(&d.path().join("._Film.mkv"), BIG);
    write(&d.path().join("Other/VIDEO_TS/VIDEO_TS.IFO"), 12);
    assert_eq!(found(LibraryKind::Videos, d.path()), ["dvd-folder Other"]);
}

#[test]
fn disc_images_are_found_and_not_taken_for_samples() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("Film.iso"), 4096);
    let items = Walker::new(WalkOptions::new(LibraryKind::Discs, d.path())).collect_all();
    assert!(matches!(&items[0], WalkItem::File(f) if f.class == FileClass::DiscImage));
}

#[test]
fn show_libraries_find_episodes_and_episode_discs() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("Show/Season 1/Show.S01E01.mkv"), BIG);
    write(&d.path().join("Show/Season 2 Disc 1/VIDEO_TS/VIDEO_TS.IFO"), 12);
    assert_eq!(
        found(LibraryKind::Shows, d.path()),
        ["dvd-folder Show/Season 2 Disc 1", "file Show/Season 1/Show.S01E01.mkv"]
    );
}

#[test]
fn creators_walk_skips_dollar_and_recycle_folders_and_empty_files() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("Maker/Series/v.mp4"), 10);
    write(&d.path().join("Maker/empty.mp4"), 0);
    write(&d.path().join("$RECYCLE.BIN/v.mp4"), 10);
    write(&d.path().join("#recycle/v.mp4"), 10);
    write(&d.path().join(".v.mp4"), 10);
    write(&d.path().join("Maker/notes.txt"), 10);
    assert_eq!(found(LibraryKind::Channels, d.path()), ["file Maker/Series/v.mp4"]);
}

#[test]
fn unknown_names_are_offered_for_a_look_inside() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("clip.zzz9"), BIG);
    write(&d.path().join("tiny.zzz9"), 100);
    write(&d.path().join("a.part"), BIG);
    let v = found(LibraryKind::Movies, d.path());
    assert_eq!(v, ["file clip.zzz9"]);
}

#[test]
fn what_the_kind_does_not_want_can_be_asked_for() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("Film.mkv"), BIG);
    write(&d.path().join("Film.nfo"), 100);
    write(&d.path().join("Film.en.srt"), 100);
    let mut o = WalkOptions::new(LibraryKind::Movies, d.path());
    o.include_unwanted = true;
    assert_eq!(Walker::new(o).count(), 3);
}

#[test]
fn depth_is_bounded() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("a/b/c/d/x.mkv"), BIG);
    let mut o = WalkOptions::new(LibraryKind::Movies, d.path());
    o.max_depth = 2;
    let v: Vec<WalkItem> = Walker::new(o).collect();
    assert!(v.iter().any(|i| matches!(i, WalkItem::TooDeep(p) if p.ends_with("a/b/c"))));
    assert!(!v.iter().any(|i| matches!(i, WalkItem::File(_))));
}

#[test]
fn an_unreadable_start_is_reported_not_empty() {
    let d = tempfile::tempdir().unwrap();
    let v: Vec<WalkItem> = Walker::new(WalkOptions::new(LibraryKind::Movies, d.path().join("gone"))).collect();
    assert!(matches!(&v[0], WalkItem::Unreadable { missing: true, .. }));
}

#[test]
fn stamps_come_with_the_files() {
    let d = tempfile::tempdir().unwrap();
    write(&d.path().join("Film.mkv"), BIG);
    let WalkItem::File(f) = Walker::new(WalkOptions::new(LibraryKind::Movies, d.path())).next().unwrap() else {
        panic!()
    };
    assert_eq!(f.stamp.size, BIG as u64);
    assert!(f.stamp.mtime_ns > 0);
}

#[cfg(unix)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod links {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn links_out_of_the_library_are_not_followed_in_any_kind() {
        let outside = tempfile::tempdir().unwrap();
        for n in ["secret.jpg", "secret.mp4", "secret.pdf", "secret.flac"] {
            write(&outside.path().join(n), BIG);
        }
        write(&outside.path().join("dir/inner.mp4"), BIG);
        for kind in [
            LibraryKind::Movies,
            LibraryKind::Videos,
            LibraryKind::Channels,
            LibraryKind::Photos,
            LibraryKind::Books,
            LibraryKind::Music,
        ] {
            let lib = tempfile::tempdir().unwrap();
            for n in ["secret.jpg", "secret.mp4", "secret.pdf", "secret.flac"] {
                symlink(outside.path().join(n), lib.path().join(format!("steal-{n}"))).unwrap();
            }
            symlink(outside.path().join("dir"), lib.path().join("stolen-dir")).unwrap();
            let mut o = WalkOptions::new(kind, lib.path());
            o.include_unwanted = true;
            let names: Vec<_> = Walker::new(o).collect();
            assert!(names.is_empty(), "{kind:?} followed a link out: {names:?}");
        }
    }

    #[test]
    fn links_inside_the_library_work_for_files_but_not_folders() {
        let lib = tempfile::tempdir().unwrap();
        write(&lib.path().join("real.mkv"), BIG);
        write(&lib.path().join("sub/other.mkv"), BIG);
        symlink(lib.path().join("real.mkv"), lib.path().join("alias.mkv")).unwrap();
        symlink(lib.path().join("sub"), lib.path().join("sublink")).unwrap();
        assert_eq!(found(LibraryKind::Movies, lib.path()), ["file alias.mkv", "file real.mkv", "file sub/other.mkv"]);
        assert!(resolves_inside(&lib.path().join("alias.mkv"), &[lib.path().to_path_buf()]));
    }

    #[test]
    fn a_link_into_another_library_folder_is_fine_with_both_given() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        write(&b.path().join("x.mkv"), BIG);
        symlink(b.path().join("x.mkv"), a.path().join("x.mkv")).unwrap();
        let mut o = WalkOptions::new(LibraryKind::Movies, a.path());
        assert_eq!(Walker::new(o.clone()).count(), 0);
        o.roots = vec![a.path().to_path_buf(), b.path().to_path_buf()];
        assert_eq!(Walker::new(o).count(), 1);
        assert!(!resolves_inside(&a.path().join("x.mkv"), &[a.path().to_path_buf()]));
    }

    #[test]
    fn pipes_are_never_opened_or_listed() {
        let lib = tempfile::tempdir().unwrap();
        let fifo = lib.path().join("film.mkv");
        let ok = std::process::Command::new("mkfifo").arg(&fifo).status().map(|s| s.success()).unwrap_or(false);
        if ok {
            assert_eq!(Walker::new(WalkOptions::new(LibraryKind::Videos, lib.path())).count(), 0);
        }
    }
}

#[test]
fn a_walk_for_endings_reports_those_files_whatever_the_library_wants() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    write(&r.join("Film.mkv"), BIG);
    write(&r.join("Film.ISO"), 10);
    write(&r.join("deep/er/Other.disc"), 10);
    write(&r.join("sample.iso"), 10);
    write(&r.join("._Film.iso"), 10);
    write(&r.join(".iso"), 10);
    write(&r.join("noiso"), 10);
    write(&r.join("Extras/x.iso"), 10);
    write(&r.join("Disc/VIDEO_TS/VIDEO_TS.IFO"), 12);
    write(&r.join("Disc/inside.iso"), 10);
    let endings = vec!["iso".to_owned(), "disc".to_owned()];
    let mut walker = Walker::new(WalkOptions { endings, ..WalkOptions::new(LibraryKind::Movies, r) });
    let (mut folders, mut names) = (0, Vec::new());
    while let Some(found) = walker.next_folder() {
        folders += 1;
        names.extend(found.into_iter().filter_map(|i| match i {
            WalkItem::File(f) => Some(f.path.strip_prefix(r).unwrap().to_string_lossy().replace('\\', "/")),
            _ => None,
        }));
    }
    names.sort();
    assert_eq!(names, ["Film.ISO", "deep/er/Other.disc"]);
    assert_eq!(folders, 4, "each folder read is told, with something in it or not");
}
