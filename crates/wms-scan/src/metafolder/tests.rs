// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
//! The folder end to end, against a small in-memory library: export, edit, preview, apply, undo.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use super::doc::Target;
use super::export::{ExportResult, ExportTitle, export, rel_path};
use super::folder::{self, STATE_FILE};
use super::plan::{self, Commit, TitleState, Undo, default_set_field, undo};
use crate::sidecars::{Severity, has_errors};

const JPEG: &[u8] = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xff\xd9";

struct Lib {
    titles: RefCell<BTreeMap<i64, TitleState>>,
    history: RefCell<Vec<Commit>>,
    cache: RefCell<BTreeMap<String, Vec<u8>>>,
}

fn state(id: i64, target: Target, name: &str, path: &str, fields: &[(&str, &str)]) -> TitleState {
    TitleState {
        target: Some(target),
        id,
        name: name.into(),
        path: path.into(),
        fields: fields.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
        ..TitleState::default()
    }
}

fn lib() -> Lib {
    let film = state(
        1,
        Target::Item,
        "Harbour Lights",
        "/m/Harbour Lights (2001).mkv",
        &[
            ("title", "Harbour Lights"),
            ("sortTitle", "Harbour Lights"),
            ("year", "2001"),
            ("overview", "A plot,\nover two lines."),
            ("genres", "Drama|Comedy"),
            ("rating", "7.5"),
            ("poster", "https://example.test/one.jpg"),
            ("backdrop", ""),
        ],
    );
    let second = state(
        2,
        Target::Item,
        "Quiet Pier: Part 2?",
        "/m/Quiet Pier.mkv",
        &[("title", "Quiet Pier: Part 2?"), ("poster", "cache:up-abc.jpg"), ("backdrop", "")],
    );
    let show = state(
        3,
        Target::Show,
        "Lantern Bay",
        "/tv/Lantern Bay",
        &[("title", "Lantern Bay"), ("network", "Channel Nine"), ("poster", "")],
    );
    let ep = state(
        4,
        Target::Item,
        "The Second One",
        "/tv/Lantern Bay/S01E02.mkv",
        &[("title", "The Second One"), ("season", "1"), ("episode", "2")],
    );
    Lib {
        titles: RefCell::new([film, second, show, ep].into_iter().map(|t| (t.id, t)).collect()),
        history: RefCell::default(),
        cache: RefCell::default(),
    }
}

impl Lib {
    fn exports(&self) -> Vec<ExportTitle> {
        self.titles
            .borrow()
            .values()
            .map(|t| match (t.target, t.id) {
                (Some(Target::Show), _) => ExportTitle {
                    state: t.clone(),
                    library_name: "TV".into(),
                    show: Some((t.name.clone(), t.id)),
                    prefix: String::new(),
                },
                (_, 4) => ExportTitle {
                    state: t.clone(),
                    library_name: "TV".into(),
                    show: Some(("Lantern Bay".into(), 3)),
                    prefix: "S01E02 ".into(),
                },
                _ => ExportTitle { state: t.clone(), library_name: "Films".into(), show: None, prefix: String::new() },
            })
            .collect()
    }
    fn export(&self, dir: &Path) -> ExportResult {
        let r = export(dir, &self.exports(), &|| false).unwrap();
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        r
    }
    fn lookup(&self, t: Target, id: i64) -> Option<TitleState> {
        self.titles.borrow().get(&id).filter(|x| x.target == Some(t)).cloned()
    }
    fn preview(&self, dir: &Path) -> plan::Preview {
        plan::preview(dir, &|t, id| self.lookup(t, id), &default_set_field)
    }
    fn apply(&self, dir: &Path) -> plan::ApplyResult {
        let mut save = |b: &[u8], ext: &str| -> Result<String, String> {
            let r = plan::picture_ref(b, ext);
            self.cache.borrow_mut().insert(r.clone(), b.to_vec());
            Ok(r)
        };
        let mut commit = |c: &Commit| -> Result<(), String> {
            let mut all = self.titles.borrow_mut();
            let t = all.get_mut(&c.id).ok_or("gone")?;
            for (f, v) in &c.fields {
                t.fields.insert(f.clone(), v.clone());
                t.locks.insert(f.clone());
            }
            if let Some(l) = &c.locks {
                t.locks = l.clone();
            }
            if let Some((p, i)) = &c.provider {
                t.provider = p.clone();
                t.provider_id = i.clone();
            }
            self.history.borrow_mut().push(c.clone());
            Ok(())
        };
        plan::apply(dir, &|t, id| self.lookup(t, id), &default_set_field, &mut save, &mut commit, &|| false).unwrap()
    }
}

fn film_file() -> &'static str {
    "Films/Harbour Lights [item-1].json"
}

fn edit(dir: &Path, rel: &str, old: &str, new: &str) {
    let p = dir.join(rel);
    let b = fs::read_to_string(&p).unwrap();
    assert!(b.contains(old), "{rel} has no {old:?} in:\n{b}");
    fs::write(p, b.replacen(old, new, 1)).unwrap();
}

#[test]
fn export_layout() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    let r = l.export(d.path());
    assert_eq!((r.total, r.written), (4, 4));
    for rel in [
        "README.txt",
        film_file(),
        "Films/Quiet Pier Part 2 [item-2].json",
        "TV/Lantern Bay [show-3]/show.json",
        "TV/Lantern Bay [show-3]/S01E02 The Second One [item-4].json",
    ] {
        assert!(d.path().join(rel).exists(), "no {rel}");
    }
    let body = fs::read_to_string(d.path().join(film_file())).unwrap();
    assert!(body.contains("\"year\": 2001"));
    assert!(body.contains("\"poster\": \"https://example.test/one.jpg\""));
    assert!(!body.contains("cache:"), "a server-only picture leaked into a file");
    assert!(!fs::read_to_string(d.path().join("Films/Quiet Pier Part 2 [item-2].json")).unwrap().contains("poster"));
    assert!(body.contains("\"path\": \"Harbour Lights (2001).mkv\""));
    // A second export changes nothing.
    let r = l.export(d.path());
    assert_eq!((r.written, r.unchanged), (0, 4));
    assert_eq!(rel_path(&l.exports()[0]), film_file());
}

#[test]
fn export_reads_back_as_no_change() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    let p = l.preview(d.path());
    assert_eq!((p.total, p.problems.len(), p.unchanged), (0, 0, 4), "{:?}", p.problems);
    // LIB-065: the folder explains itself, and a later export leaves that file as the owner has it.
    assert_eq!(fs::read_to_string(d.path().join("README.txt")).unwrap(), super::folder::README);
    fs::write(d.path().join("README.txt"), "my notes").unwrap();
    l.export(d.path());
    assert_eq!(fs::read_to_string(d.path().join("README.txt")).unwrap(), "my notes");
    // With no record of having written it, a file is compared by what it says.
    fs::remove_file(d.path().join(STATE_FILE)).unwrap();
    let p = l.preview(d.path());
    assert_eq!((p.total, p.problems.len()), (0, 0), "{:?}", p.problems);
}

#[test]
fn apply_is_previewed_locked_and_undone() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    edit(
        d.path(),
        film_file(),
        "\"title\": \"Harbour Lights\"",
        "\"title\": \"<script>alert(1)</script>Harbour Lights Revisited\"",
    );
    edit(d.path(), film_file(), "\"year\": 2001", "\"year\": 2003");
    edit(d.path(), film_file(), "https://example.test/one.jpg", "https://example.test/two.jpg");
    let p = l.preview(d.path());
    assert_eq!((p.total, p.changes.len()), (1, 1));
    let by: BTreeMap<_, _> = p.changes[0].fields.iter().map(|f| (f.field.as_str(), f)).collect();
    assert_eq!((by["title"].new.as_str(), by["title"].old.as_str()), ("Harbour Lights Revisited", "Harbour Lights"));
    assert_eq!((by["year"].new.as_str(), by["poster"].new.as_str()), ("2003", "https://example.test/two.jpg"));
    assert!(by["year"].line > 0, "a change doesn't say its line");
    assert!(
        p.problems.iter().any(|x| x.severity == Severity::Warning && x.msg.contains("taken out") && x.line > 0),
        "{:?}",
        p.problems
    );
    // A preview changes nothing.
    assert_eq!(l.lookup(Target::Item, 1).unwrap().fields["title"], "Harbour Lights");

    let r = l.apply(d.path());
    assert_eq!((r.applied, r.skipped), (1, 0));
    let t = l.lookup(Target::Item, 1).unwrap();
    assert_eq!(
        (t.fields["title"].as_str(), t.fields["year"].as_str(), t.fields["poster"].as_str()),
        ("Harbour Lights Revisited", "2003", "https://example.test/two.jpg")
    );
    assert!(t.locks.contains("title") && t.locks.contains("year"));
    assert_eq!(l.history.borrow().len(), 1);
    // Applied is done with: nothing more to do, and a second apply does nothing.
    assert_eq!(l.preview(d.path()).total, 0);
    assert_eq!(l.apply(d.path()).applied, 0);

    // Undo puts back what the commit remembered, field by field.
    let c = l.history.borrow()[0].clone();
    let u: Undo = undo(&c.before, &t);
    assert_eq!(u.fields["title"], "Harbour Lights");
    assert_eq!(u.fields["year"], "2001");
    assert_eq!(u.locks, Some(BTreeSet::new()));
    assert!(u.provider.is_none());
    // With nothing unapplied, an export brings the file back into line.
    {
        let mut all = l.titles.borrow_mut();
        let t = all.get_mut(&1).unwrap();
        t.fields.extend(u.fields);
        t.locks = u.locks.unwrap();
    }
    let r = l.export(d.path());
    assert_eq!(r.written, 1);
    assert!(fs::read_to_string(d.path().join(film_file())).unwrap().contains("\"title\": \"Harbour Lights\""));
}

#[test]
fn a_bad_file_skips_only_itself() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    let second = "Films/Quiet Pier Part 2 [item-2].json";
    edit(d.path(), film_file(), "\"title\": \"Harbour Lights\",", "\"title\": \"Harbour Lights\"");
    edit(d.path(), second, "\"title\": \"Quiet Pier: Part 2?\"", "\"title\": \"Quiet Pier, Again\"");
    let r = l.apply(d.path());
    assert_eq!((r.applied, r.skipped), (1, 1));
    assert!(
        r.problems
            .iter()
            .any(|p| p.file == film_file() && p.severity == Severity::Error && p.line == 7 && p.msg.contains("comma")),
        "{:?}",
        r.problems
    );
    assert_eq!(l.lookup(Target::Item, 2).unwrap().fields["title"], "Quiet Pier, Again");
    assert_eq!(l.lookup(Target::Item, 1).unwrap().fields["title"], "Harbour Lights");
    // The bad one is still to be dealt with.
    assert!(has_errors(&l.preview(d.path()).problems));
}

#[test]
fn an_untouched_file_changes_nothing_and_an_export_brings_it_up_to_date() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    l.titles.borrow_mut().get_mut(&1).unwrap().fields.insert("title".into(), "Changed In The App".into());
    assert_eq!(l.preview(d.path()).total, 0);
    l.apply(d.path());
    assert_eq!(l.lookup(Target::Item, 1).unwrap().fields["title"], "Changed In The App");
    let r = l.export(d.path());
    assert_eq!(r.written, 1);
    assert!(fs::read_to_string(d.path().join(film_file())).unwrap().contains("Changed In The App"));
}

#[test]
fn an_export_keeps_edits_not_applied() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    edit(d.path(), film_file(), "\"year\": 2001", "\"year\": 2003");
    let r = l.export(d.path());
    assert_eq!((r.kept, r.written), (1, 0));
    assert!(fs::read_to_string(d.path().join(film_file())).unwrap().contains("\"year\": 2003"));
}

#[test]
fn a_file_for_another_title_or_a_number_nobody_has() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    edit(d.path(), film_file(), "Harbour Lights (2001).mkv", "Something Else.mkv");
    let r = l.apply(d.path());
    assert_eq!((r.applied, r.skipped), (0, 1));
    assert!(r.problems[0].msg.contains("Something Else.mkv") && r.problems[0].line == 5, "{:?}", r.problems[0]);
    fs::write(d.path().join("Films/Gone [item-99999].json"), "{\"title\":\"Gone\"}").unwrap();
    let p = l.preview(d.path());
    assert!(p.problems.iter().any(|x| x.file.contains("Gone") && x.msg.contains("99999")));
}

#[test]
fn two_files_for_one_title_are_both_refused() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    let b = fs::read_to_string(d.path().join(film_file())).unwrap();
    fs::write(d.path().join("Films/Renamed [item-1].json"), b.replacen("Harbour Lights\"", "Other Name\"", 1)).unwrap();
    let r = l.apply(d.path());
    assert_eq!(r.applied, 0);
    assert!(has_errors(&r.problems));
    assert_eq!(l.lookup(Target::Item, 1).unwrap().fields["title"], "Harbour Lights");
}

#[test]
fn pictures_from_the_folder() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    // A picture put beside the file, with nothing else changed.
    fs::write(d.path().join("Films/Harbour Lights [item-1]-poster.jpg"), JPEG).unwrap();
    let p = l.preview(d.path());
    assert_eq!(p.total, 1, "{p:?}");
    assert_eq!(p.changes[0].fields[0].field, "poster");
    assert!(p.changes[0].fields[0].new.contains("-poster.jpg"));
    assert!(l.cache.borrow().is_empty(), "a preview copied a picture");
    let r = l.apply(d.path());
    assert_eq!(r.applied, 1, "{:?}", r.problems);
    let poster = l.lookup(Target::Item, 1).unwrap().fields["poster"].clone();
    assert!(poster.starts_with("cache:up-"), "{poster}");
    assert_eq!(l.cache.borrow()[&poster], JPEG);
    assert_eq!(l.preview(d.path()).total, 0, "again");

    // Named in the file: a fake, traversal, a script. None gets through.
    edit(d.path(), film_file(), "\"year\": 2001", "\"year\": 2001,\n  \"backdrop\": \"wide.jpg\"");
    fs::write(d.path().join("Films/wide.jpg"), "<svg onload=alert(1)>").unwrap();
    let r = l.apply(d.path());
    assert!(r.applied == 0 && r.problems[0].msg.contains("isn't a picture"), "{:?}", r.problems);
    #[cfg(unix)]
    {
        fs::remove_file(d.path().join("Films/wide.jpg")).unwrap();
        std::os::unix::fs::symlink(d.path().join(film_file()), d.path().join("Films/wide.jpg")).unwrap();
        let r = l.apply(d.path());
        assert!(r.applied == 0 && r.problems.iter().any(|p| p.msg.contains("link")), "{:?}", r.problems);
        fs::remove_file(d.path().join("Films/wide.jpg")).unwrap();
    }
    edit(d.path(), film_file(), "\"backdrop\": \"wide.jpg\"", "\"backdrop\": \"../../secret.jpg\"");
    let r = l.apply(d.path());
    assert!(r.applied == 0 && has_errors(&r.problems) && r.problems[0].field == "backdrop", "{:?}", r.problems);
    edit(d.path(), film_file(), "\"backdrop\": \"../../secret.jpg\"", "\"backdrop\": \"javascript:alert(1)\"");
    let r = l.apply(d.path());
    assert!(r.applied == 0 && has_errors(&r.problems));
    assert_eq!(l.lookup(Target::Item, 1).unwrap().fields["backdrop"], "");
}

#[test]
fn locks_and_the_match_in_a_file() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    edit(d.path(), film_file(), "\"locked\": []", "\"locked\": [\"overview\"]");
    edit(d.path(), film_file(), "\"provider\": \"\"", "\"provider\": \"tmdb\"");
    edit(d.path(), film_file(), "\"providerId\": \"\"", "\"providerId\": \"42\"");
    let p = l.preview(d.path());
    let names: Vec<_> = p.changes[0].fields.iter().map(|f| f.field.as_str()).collect();
    assert_eq!(names, ["locked", "match"]);
    assert_eq!(l.apply(d.path()).applied, 1);
    let t = l.lookup(Target::Item, 1).unwrap();
    assert!(t.locks.contains("overview"));
    assert_eq!((t.provider.as_str(), t.provider_id.as_str()), ("tmdb", "42"));
    // Taking the lock off in the file takes it off the title.
    edit(d.path(), film_file(), "\"locked\": [\"overview\"]", "\"locked\": []");
    assert_eq!(l.apply(d.path()).applied, 1);
    assert!(!l.lookup(Target::Item, 1).unwrap().locks.contains("overview"));
}

#[test]
fn a_field_the_title_lacks_is_a_note_and_a_half_match_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let l = lib();
    l.export(d.path());
    let ep = "TV/Lantern Bay [show-3]/S01E02 The Second One [item-4].json";
    edit(d.path(), ep, "\"title\": \"The Second One\"", "\"title\": \"Fixed\", \"network\": \"Elsewhere\"");
    let r = l.apply(d.path());
    assert_eq!(r.applied, 1);
    assert!(
        r.problems.len() == 1 && r.problems[0].severity == Severity::Warning && r.problems[0].field == "network",
        "{:?}",
        r.problems
    );
    edit(d.path(), film_file(), "\"provider\": \"\"", "\"provider\": \"tmdb\"");
    let r = l.apply(d.path());
    assert!(r.skipped == 1 && r.problems.iter().any(|p| p.msg.contains("go together")));
}

#[cfg(unix)]
#[test]
fn a_planted_link_stops_writing() {
    let d = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(out.path(), d.path().join("Films")).unwrap();
    let l = lib();
    let res = export(d.path(), &l.exports(), &|| false).unwrap();
    assert!(res.problems.iter().any(|p| p.file.starts_with("Films/")), "{res:?}");
    assert!(fs::read_dir(out.path()).unwrap().next().is_none(), "something was written through a link");
    assert_eq!(res.written, 2); // the TV files
}

#[test]
fn a_stop_request_ends_the_export() {
    let d = tempfile::tempdir().unwrap();
    let r = export(d.path(), &lib().exports(), &|| true).unwrap();
    assert_eq!(r.written, 0);
    assert!(folder::check_dir(d.path()).is_empty());
}
