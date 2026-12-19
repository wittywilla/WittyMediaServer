// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Applying the metadata folder (LIB-062): a preview of what would change first, then apply, and undo. Nothing changes
//! until the owner applies it. The diff is pure; the library keeps the titles and the history, and is called through a
//! few closures: how a title is looked up, how a value is checked as a person typing it would be, and what to do with
//! each change.
//!
//! A record of what the server last wrote (see [`super::folder::State`]) decides which files someone has touched: a
//! file that still matches isn't an edit, so it can't undo a change made since it was written.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use sha1::{Digest, Sha1};

use super::doc::{self, Doc, Target};
use super::folder::{self, Entry, State};
use crate::sidecars::pictures;
use crate::sidecars::{Problem, clean, has_errors, sort_problems};

/// A title as the library holds it, for comparing with a file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TitleState {
    /// Film/episode or show.
    pub target: Option<Target>,
    /// Its number.
    pub id: i64,
    /// How it's called in messages.
    pub name: String,
    /// Its path or file name, to catch a file meant for another title.
    pub path: String,
    /// The fields this kind of title has, as stored: text, digits, a list joined with "|".
    pub fields: BTreeMap<String, String>,
    /// Fields locked.
    pub locks: BTreeSet<String>,
    /// The matched service.
    pub provider: String,
    /// Its id.
    pub provider_id: String,
}

impl TitleState {
    /// Whether this kind of title has the field.
    pub fn has_field(&self, f: &str) -> bool {
        self.fields.contains_key(f)
    }
    fn field(&self, f: &str) -> &str {
        self.fields.get(f).map_or("", String::as_str)
    }
    fn locked_fields(&self) -> BTreeSet<String> {
        self.locks.iter().filter(|f| self.has_field(f)).cloned().collect()
    }
}

/// Checks a value as the edit dialog would, and gives what would be stored. The error says what's wrong with it.
pub type SetField<'a> = &'a dyn Fn(&TitleState, &str, &str) -> Result<String, String>;

/// The check used when the library has none of its own: cleaned as a file's values are.
pub fn default_set_field(_: &TitleState, field: &str, v: &str) -> Result<String, String> {
    Ok(doc::clean_field(field, v))
}

/// One thing a file would change.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldChange {
    /// The field, or "locked" or "match".
    pub field: String,
    /// What a person reads.
    pub label: String,
    /// Before, shortened.
    pub old: String,
    /// After, shortened.
    pub new: String,
    /// Where in the file.
    pub line: usize,
}

/// What one file would change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileChange {
    /// The file.
    pub file: String,
    /// Which kind of title.
    pub target: Option<Target>,
    /// Which title.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// What would change.
    pub fields: Vec<FieldChange>,
}

/// What applying the folder would do.
#[derive(Debug, Clone, Default)]
pub struct Preview {
    /// Files of titles, and pictures.
    pub files: usize,
    /// Nothing to do.
    pub unchanged: usize,
    /// What would change, up to [`MAX_LISTED_CHANGES`].
    pub changes: Vec<FileChange>,
    /// False: more changes than were listed.
    pub listed: bool,
    /// Changed files, listed or not.
    pub total: usize,
    /// What's wrong, worst first.
    pub problems: Vec<Problem>,
}

/// Changes a preview lists.
pub const MAX_LISTED_CHANGES: usize = 1000;
/// Problems a preview lists.
pub const MAX_LISTED_PROBLEMS: usize = 1000;
const MAX_SHOWN_VALUE: usize = 300;

fn label(f: &str) -> String {
    match f {
        "locked" => "Locked fields",
        "match" => "Match",
        "title" => "Title",
        "sortTitle" => "Sort title",
        "year" => "Year",
        "overview" => "Overview",
        "tagline" => "Tagline",
        "genres" => "Genres",
        "tags" => "Tags",
        "contentRating" => "Content rating",
        "rating" => "Rating",
        "studios" => "Studios",
        "network" => "Network",
        "status" => "Status",
        "director" => "Director",
        "edition" => "Edition",
        "aired" => "Air date",
        "season" => "Season",
        "episode" => "Episode",
        "episodeEnd" => "Last episode",
        "introStart" => "Intro start",
        "introEnd" => "Intro end",
        "poster" => "Poster",
        "backdrop" => "Backdrop",
        "banner" => "Banner",
        "logo" => "Logo",
        other => other,
    }
    .into()
}

fn short_value(s: &str) -> String {
    clean::clip_chars(&s.replace('|', ", "), MAX_SHOWN_VALUE)
}

/// How a title's picture is kept once copied in: a name only the server makes, from the picture's bytes.
pub fn picture_ref(bytes: &[u8], ext: &str) -> String {
    let h = Sha1::digest(bytes);
    let hex: String = h[..10].iter().map(|b| format!("{b:02x}")).collect();
    format!("cache:up-{hex}{ext}")
}

fn is_remote(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

fn picture_words(v: &str) -> String {
    if v.is_empty() {
        "None".into()
    } else if is_remote(v) {
        v.into()
    } else {
        "The server's own picture".into()
    }
}

fn same_base(a: &str, b: &str) -> bool {
    fn last(p: &str) -> String {
        p.replace('\\', "/").trim_end_matches('/').rsplit('/').next().unwrap_or("").to_lowercase()
    }
    last(a) == last(b)
}

fn set_words(set: &BTreeSet<String>) -> String {
    if set.is_empty() {
        return "None".into();
    }
    let mut v: Vec<String> = set.iter().map(|f| label(f)).collect();
    v.sort();
    v.join(", ")
}

/// One file worked out against the title it's for.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// What it would change, for the preview.
    pub change: FileChange,
    /// Field to new value, to save.
    pub changes: BTreeMap<String, String>,
    /// Field to the picture's file name, to copy in.
    pub pictures: BTreeMap<String, String>,
    /// The locks it should end with, or None.
    pub locks: Option<BTreeSet<String>>,
    /// The match it should end with, or None.
    pub provider: Option<(String, String)>,
    /// What's wrong with it.
    pub problems: Vec<Problem>,
}

/// Works out what a file would change. Nothing is saved. `dir_abs` is the folder the file is in, for the pictures beside
/// it. `art_only`: only the file's pictures count (a picture beside it changed and the file itself didn't).
pub fn plan_file(
    rel: &str,
    dir_abs: &Path,
    d: &Doc,
    title: Option<&TitleState>,
    art_only: bool,
    set_field: SetField<'_>,
) -> Plan {
    let mut p = Plan::default();
    let line = |f: &str| d.lines.get(f).copied().unwrap_or(0);
    let Some(t) = title else {
        p.problems.push(Problem::error(rel, line("id"), "id", format!("There's no title with the number {} on this server. It may have been removed, or this file may be from another server. Export the folder again to get a fresh file", d.id)));
        return p;
    };
    if !d.path.is_empty() && !same_base(&d.path, &t.path) {
        let base = |s: &str| short_value(s.replace('\\', "/").rsplit('/').next().unwrap_or(""));
        p.problems.push(Problem::error(rel, line("path"), "path", format!("This file was written for {}, but this number is now {}. Export the folder again, or if you're sure, delete the \"path\" line", base(&d.path), base(&t.path))));
        return p;
    }
    p.change = FileChange { file: rel.into(), target: d.target, id: d.id, name: t.name.clone(), fields: Vec::new() };
    let mut work = t.clone();
    if !art_only {
        // In the order they are in the file, which is the order someone reads it.
        let mut names: Vec<&String> = d.fields.keys().collect();
        names.sort_by(|a, b| (line(a), a).cmp(&(line(b), b)));
        for f in names {
            let v = &d.fields[f];
            if !t.has_field(f) {
                if !v.is_empty() {
                    p.problems.push(Problem::warning(
                        rel,
                        line(f),
                        f,
                        format!("This kind of title has no {}, so that was left out", label(f).to_lowercase()),
                    ));
                }
                continue;
            }
            let old = t.field(f).to_owned();
            let now = match set_field(&work, f, v) {
                Ok(n) => n,
                Err(e) => {
                    p.problems.push(Problem::error(rel, line(f), f, format!("\"{f}\": {e}")));
                    return p;
                }
            };
            work.fields.insert(f.clone(), now.clone());
            if now == old || now == doc::clean_field(f, &old) {
                continue;
            }
            p.changes.insert(f.clone(), v.clone());
            p.change.fields.push(FieldChange {
                field: f.clone(),
                label: label(f),
                old: short_value(&old),
                new: short_value(&now),
                line: line(f),
            });
        }
    }
    let base = rel.rsplit('/').next().unwrap_or(rel);
    for f in ["poster", "backdrop", "banner", "logo"] {
        let mut art = d.art.get(f).cloned();
        // A picture put beside the file is the most deliberate thing there is, so it comes before a web address the file
        // may have had since it was exported.
        if art.as_ref().is_none_or(|a| a.file.is_empty()) {
            let dropped = folder::dropped_picture(dir_abs, base, f);
            if !dropped.is_empty() {
                art = Some(doc::Art { url: String::new(), file: dropped });
            }
        }
        let Some(art) = art else { continue };
        if art_only && art.file.is_empty() {
            continue;
        }
        if !t.has_field(f) {
            p.problems.push(Problem::warning(
                rel,
                line(f),
                f,
                format!("This kind of title has no {}, so that was left out", label(f).to_lowercase()),
            ));
            continue;
        }
        let old = t.field(f).to_owned();
        if !art.file.is_empty() {
            match pictures::read_picture(&dir_abs.join(&art.file)) {
                Err(e) => {
                    p.problems.push(Problem::error(
                        rel,
                        line(f),
                        f,
                        format!("\"{f}\" names {}, which can't be used: {e}", art.file),
                    ));
                    return p;
                }
                Ok((b, ext)) => {
                    if picture_ref(&b, ext) != old {
                        p.pictures.insert(f.into(), art.file.clone());
                        p.change.fields.push(FieldChange {
                            field: f.into(),
                            label: label(f),
                            old: short_value(&picture_words(&old)),
                            new: short_value(&format!("The picture {}", art.file)),
                            line: line(f),
                        });
                    }
                }
            }
        } else if art.url != old {
            p.changes.insert(f.into(), art.url.clone());
            p.change.fields.push(FieldChange {
                field: f.into(),
                label: label(f),
                old: short_value(&picture_words(&old)),
                new: short_value(&art.url),
                line: line(f),
            });
        }
    }
    if art_only {
        return p;
    }
    if d.has_locked {
        let mut want: BTreeSet<String> = d.locked.iter().filter(|f| t.has_field(f)).cloned().collect();
        want.extend(p.changes.keys().cloned());
        want.extend(p.pictures.keys().cloned());
        let now = t.locked_fields();
        if want != now {
            // Fields the file changes lock themselves, so those aren't worth a line.
            let without = |s: &BTreeSet<String>| -> BTreeSet<String> {
                s.iter().filter(|k| !p.changes.contains_key(*k) && !p.pictures.contains_key(*k)).cloned().collect()
            };
            if without(&want) != without(&now) {
                let (w, n) = (set_words(&want), set_words(&now));
                p.change.fields.push(FieldChange {
                    field: "locked".into(),
                    label: label("locked"),
                    old: short_value(&n),
                    new: short_value(&w),
                    line: line("locked"),
                });
            }
            p.locks = Some(want);
        }
    }
    let (has_p, has_i) = (d.lines.contains_key("provider"), d.lines.contains_key("providerId"));
    if has_p || has_i {
        let (cur, cur_id) = (t.provider.clone(), t.provider_id.clone());
        let next = if has_p { d.provider.clone() } else { cur.clone() };
        let next_id = if has_i { d.provider_id.clone() } else { cur_id.clone() };
        if next != cur || next_id != cur_id {
            if next.is_empty() != next_id.is_empty() {
                p.problems.push(Problem::error(
                    rel,
                    line("provider"),
                    "provider",
                    "\"provider\" and \"providerId\" go together: give both, or empty both to remove the match",
                ));
                return p;
            }
            let (c, n) = (format!("{cur} {cur_id}").trim().to_owned(), format!("{next} {next_id}").trim().to_owned());
            p.change.fields.push(FieldChange {
                field: "match".into(),
                label: label("match"),
                old: short_value(&c),
                new: short_value(&n),
                line: line("provider"),
            });
            p.provider = Some((next, next_id));
        }
    }
    p
}

// ---------------------------------------------------------------- scanning the folder

/// What's in the folder, and which of it someone has changed.
#[derive(Debug, Default)]
pub struct FolderScan {
    /// Files of titles.
    pub docs: Vec<Entry>,
    /// Files that aren't as last written or applied.
    pub touched: BTreeSet<String>,
    /// Files beside a changed picture: only their pictures count.
    pub art_only: BTreeSet<String>,
    /// Pictures and their hashes.
    pub pictures: BTreeMap<String, String>,
    /// The record.
    pub state: State,
    /// What's wrong with the folder itself.
    pub problems: Vec<Problem>,
    /// Files seen.
    pub files: usize,
}

fn parent(rel: &str) -> String {
    rel.rsplit_once('/').map_or(String::new(), |(a, _)| a.to_owned())
}

/// Reads the folder and says which files someone has changed since this server last wrote or applied them.
pub fn scan_folder(dir: &Path) -> FolderScan {
    let mut fs = FolderScan { state: folder::load_state(dir), ..FolderScan::default() };
    let mut pics = Vec::new();
    let mut docs = Vec::new();
    let mut files = 0usize;
    fs.problems = folder::walk(dir, |e| {
        files += 1;
        if e.kind == "picture" { pics.push(e) } else { docs.push(e) }
    });
    fs.files = files;
    fs.docs = docs;
    let mut changed_dirs = BTreeSet::new();
    for e in &pics {
        match folder::read_plain(&e.abs, crate::sidecars::MAX_PICTURE) {
            Err(err) => fs.problems.push(Problem::warning(&e.rel, 0, "", format!("This picture can't be used: {err}"))),
            Ok(b) => {
                let h = folder::hash_of(&b);
                if fs.state.get(&e.rel) != Some(&h) {
                    changed_dirs.insert(parent(&e.rel));
                }
                fs.pictures.insert(e.rel.clone(), h);
            }
        }
    }
    for e in &fs.docs {
        let touched = match folder::read_entry(e) {
            Ok(b) => fs.state.get(&e.rel) != Some(&folder::hash_of(&b)),
            Err(_) => true,
        };
        if touched {
            fs.touched.insert(e.rel.clone());
        } else if changed_dirs.contains(&parent(&e.rel)) {
            fs.art_only.insert(e.rel.clone());
        }
    }
    fs
}

/// The title a file's name says it is for.
pub fn title_key_of_name(rel: &str) -> Option<(Target, i64)> {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    doc::id_from_name(base).or_else(|| {
        if base == "show.json" { doc::id_from_name(parent(rel).rsplit('/').next().unwrap_or("")) } else { None }
    })
}

/// Reads the files someone changed, and works out which can't be used because two of them claim one title.
pub fn read_targets(fs: &FolderScan) -> (BTreeMap<String, Doc>, Vec<Problem>) {
    let mut docs: BTreeMap<String, Doc> = BTreeMap::new();
    let mut ps = Vec::new();
    // What the file names say, for all of them: one nobody touched can still be the other half of two files for one title.
    let mut by_name: HashMap<(Target, i64), Vec<&str>> = HashMap::new();
    for e in &fs.docs {
        if let Some(k) = title_key_of_name(&e.rel) {
            by_name.entry(k).or_default().push(&e.rel);
        }
    }
    let mut by_title: HashMap<(Target, i64), String> = HashMap::new();
    for e in &fs.docs {
        if !fs.touched.contains(&e.rel) && !fs.art_only.contains(&e.rel) {
            continue;
        }
        let (d, problems) = folder::read_doc(e);
        let bad = has_errors(&problems);
        ps.extend(problems);
        if bad {
            continue;
        }
        let Some(target) = d.target else { continue };
        let key = (target, d.id);
        let mut other = by_title.get(&key).cloned();
        if other.is_none() {
            other = by_name.get(&key).and_then(|l| l.iter().find(|r| **r != e.rel)).map(|r| (*r).to_owned());
        }
        if let Some(other) = other {
            ps.push(Problem::error(
                &e.rel,
                d.lines.get("id").copied().unwrap_or(0),
                "id",
                format!("This file and {other} describe the same title. Delete one of them. Neither was used"),
            ));
            docs.remove(&other);
            continue;
        }
        by_title.insert(key, e.rel.clone());
        docs.insert(e.rel.clone(), d);
    }
    (docs, ps)
}

fn tally(mut ps: Vec<Problem>, n: usize) -> Vec<Problem> {
    sort_problems(&mut ps);
    if ps.len() > n {
        let more = ps.len() - n;
        ps.truncate(n);
        ps.push(Problem::warning(".", 0, "", format!("...and {more} more. Fix these and check again")));
    }
    ps
}

/// Looks a title up by what a file says it is for.
pub type Lookup<'a> = &'a dyn Fn(Target, i64) -> Option<TitleState>;

/// Says what applying the folder would change, field by field, and what's wrong with any file. Nothing is written.
pub fn preview(dir: &Path, lookup: Lookup<'_>, set_field: SetField<'_>) -> Preview {
    let fs = scan_folder(dir);
    let (docs, ps) = read_targets(&fs);
    let mut out = Preview { files: fs.files, listed: true, ..Preview::default() };
    let mut problems: Vec<Problem> = fs.problems.iter().cloned().chain(ps).collect();
    for e in &fs.docs {
        let Some(d) = docs.get(&e.rel) else {
            if !fs.touched.contains(&e.rel) && !fs.art_only.contains(&e.rel) {
                out.unchanged += 1;
            }
            continue;
        };
        let t = d.target.and_then(|tg| lookup(tg, d.id));
        let dir_abs = e.abs.parent().unwrap_or(dir);
        let p = plan_file(&e.rel, dir_abs, d, t.as_ref(), fs.art_only.contains(&e.rel), set_field);
        let bad = has_errors(&p.problems);
        problems.extend(p.problems);
        if bad {
            continue;
        }
        if p.change.fields.is_empty() {
            out.unchanged += 1;
        } else {
            out.total += 1;
            if out.changes.len() < MAX_LISTED_CHANGES {
                out.changes.push(p.change);
            } else {
                out.listed = false;
            }
        }
    }
    out.problems = tally(problems, MAX_LISTED_PROBLEMS);
    out
}

// ---------------------------------------------------------------- applying it

/// What the library is asked to save for one title.
#[derive(Debug, Clone)]
pub struct Commit {
    /// Which kind of title.
    pub target: Target,
    /// Which title.
    pub id: i64,
    /// The title as it was, for undoing.
    pub before: TitleState,
    /// Field to new value, pictures already copied in and named by their cache reference. Edited fields lock themselves.
    pub fields: BTreeMap<String, String>,
    /// The locks it should end with, if the file says.
    pub locks: Option<BTreeSet<String>>,
    /// The match it should end with: service and id. An empty id removes the match; otherwise the match is a manual one.
    pub provider: Option<(String, String)>,
    /// What the preview showed for it.
    pub change: FileChange,
}

/// How applying it went.
#[derive(Debug, Clone, Default)]
pub struct ApplyResult {
    /// Titles saved.
    pub applied: usize,
    /// Fields changed in all.
    pub fields: usize,
    /// Files left out: a bad file, or one that couldn't be saved.
    pub skipped: usize,
    /// What was changed, up to [`MAX_LISTED_CHANGES`].
    pub changes: Vec<FileChange>,
    /// What's wrong, worst first.
    pub problems: Vec<Problem>,
}

/// Copies a picture's bytes (and its extension) into the picture cache, and gives the reference the title keeps.
pub type SavePicture<'a> = dyn FnMut(&[u8], &str) -> Result<String, String> + 'a;

/// Does what the preview said: each changed file through `commit` (the library's own edit code, which locks, saves and
/// remembers the old values in one batch that can be undone as a whole), after its pictures are copied into the picture
/// cache by `save_picture`. A bad file is listed and left out, and the rest go ahead. The record is brought up to date
/// for every file done with.
pub fn apply(
    dir: &Path,
    lookup: Lookup<'_>,
    set_field: SetField<'_>,
    save_picture: &mut SavePicture<'_>,
    commit: &mut dyn FnMut(&Commit) -> Result<(), String>,
    should_stop: &dyn Fn() -> bool,
) -> Result<ApplyResult, std::io::Error> {
    let fs = scan_folder(dir);
    let (docs, ps) = read_targets(&fs);
    let mut res = ApplyResult::default();
    let mut problems: Vec<Problem> = fs.problems.iter().cloned().chain(ps).collect();
    let mut state = fs.state.clone();
    for e in &fs.docs {
        if should_stop() {
            break;
        }
        let Some(d) = docs.get(&e.rel) else {
            if fs.touched.contains(&e.rel) || fs.art_only.contains(&e.rel) {
                res.skipped += 1;
            }
            continue;
        };
        let art_only = fs.art_only.contains(&e.rel);
        let title = d.target.and_then(|tg| lookup(tg, d.id));
        let dir_abs = e.abs.parent().unwrap_or(dir);
        let mut p = plan_file(&e.rel, dir_abs, d, title.as_ref(), art_only, set_field);
        let bad = has_errors(&p.problems);
        problems.append(&mut p.problems);
        if bad {
            res.skipped += 1;
            continue;
        }
        if !p.changes.is_empty() || !p.pictures.is_empty() || p.locks.is_some() || p.provider.is_some() {
            let (Some(target), Some(before)) = (d.target, title) else { continue };
            let mut fields = p.changes.clone();
            let mut failed = false;
            for (f, name) in &p.pictures {
                let saved = pictures::read_picture(&dir_abs.join(name))
                    .map_err(|e| e.to_string())
                    .and_then(|(b, ext)| save_picture(&b, ext));
                match saved {
                    Ok(r) => {
                        fields.insert(f.clone(), r);
                    }
                    Err(msg) => {
                        problems.push(Problem::error(
                            &e.rel,
                            d.lines.get(f).copied().unwrap_or(0),
                            f,
                            format!("\"{f}\" names {name}, which can't be used: {msg}"),
                        ));
                        failed = true;
                    }
                }
            }
            if failed {
                res.skipped += 1;
                continue;
            }
            let c = Commit {
                target,
                id: d.id,
                before,
                fields,
                locks: p.locks.clone(),
                provider: p.provider.clone(),
                change: p.change.clone(),
            };
            if let Err(msg) = commit(&c) {
                problems.push(Problem::error(&e.rel, 0, "", msg));
                res.skipped += 1;
                continue;
            }
            res.applied += 1;
            res.fields += p.change.fields.len();
            if res.changes.len() < MAX_LISTED_CHANGES {
                res.changes.push(p.change.clone());
            }
        }
        // Done with: it isn't an edit any more, and a later export may bring it up to date.
        if let Ok(b) = folder::read_entry(e) {
            state.insert(e.rel.clone(), folder::hash_of(&b));
        }
        for (rel, h) in &fs.pictures {
            if pictures_of(&e.rel, d, rel) {
                state.insert(rel.clone(), h.clone());
            }
        }
    }
    res.problems = tally(problems, MAX_LISTED_PROBLEMS);
    folder::save_state(dir, &state)?;
    Ok(res)
}

/// Whether a picture in the folder belongs to this file: named in it, or beside it under the name that goes with it.
pub fn pictures_of(file: &str, d: &Doc, pic: &str) -> bool {
    if parent(file) != parent(pic) {
        return false;
    }
    let name = pic.rsplit('/').next().unwrap_or(pic);
    if d.art.values().any(|a| a.file == name) {
        return true;
    }
    let base = file.rsplit('/').next().unwrap_or(file);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    if base == "show.json" {
        return matches!(stem, "poster" | "backdrop" | "banner" | "logo");
    }
    let prefix = format!("{}-", base.rsplit_once('.').map_or(base, |(s, _)| s));
    stem.starts_with(&prefix)
}

// ---------------------------------------------------------------- undo

/// What putting a title back as it was means.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Undo {
    /// Fields to put back, with their old values.
    pub fields: BTreeMap<String, String>,
    /// The locks as they were, when they changed.
    pub locks: Option<BTreeSet<String>>,
    /// The match as it was, when it changed.
    pub provider: Option<(String, String)>,
}

/// Puts the previous values back: what differs between the title as it was (`before`, from [`Commit::before`]) and as it
/// is now. Undoing a whole batch is each of its commits, newest first.
pub fn undo(before: &TitleState, now: &TitleState) -> Undo {
    let mut u = Undo::default();
    for (f, old) in &before.fields {
        if now.fields.get(f) != Some(old) {
            u.fields.insert(f.clone(), old.clone());
        }
    }
    if before.locks != now.locks {
        u.locks = Some(before.locks.clone());
    }
    if (&before.provider, &before.provider_id) != (&now.provider, &now.provider_id) {
        u.provider = Some((before.provider.clone(), before.provider_id.clone()));
    }
    u
}
