// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The metadata folder on disk (LIB-061, LIB-063, LIB-064, LIB-065): walking it without following anything that leads
//! elsewhere, reading its files within limits, the record of what the server last wrote, atomic writes that can't be
//! led out of the folder, the encoding of a title's file, and the README.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::doc::{self, Doc, MAX_JSON, MAX_NFO};
use crate::sidecars::pictures::{self, PictureError};
use crate::sidecars::{Problem, Severity, clean, has_errors, size_words, sort_problems};

/// The folder inside the data folder.
pub const DIR_NAME: &str = "metadata";
/// A folder walk goes at most this many folders down.
pub const MAX_WALK: usize = 6;
/// A folder walk reads at most this many files.
pub const MAX_FILES: usize = 500_000;
/// The record of what this server last wrote or applied: file to hash. It starts with a dot, so it isn't part of the
/// folder's files.
pub const STATE_FILE: &str = ".exported.json";
const MAX_STATE: u64 = 128 << 20;

/// One thing found in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// From the folder, with forward slashes.
    pub rel: String,
    /// Where it is.
    pub abs: PathBuf,
    /// Its size.
    pub size: u64,
    /// json, nfo or picture.
    pub kind: &'static str,
}

/// A title's looping video ("My Film [item-12]-canvas.mp4"), which the server plays behind the title and this
/// folder's own check leaves alone.
pub fn is_canvas_name(name: &str) -> bool {
    let low = name.to_lowercase();
    low.ends_with("-canvas.mp4") || low.ends_with("-canvas.webm")
}

/// What editors and systems leave around, and says nothing.
fn ignored_name(name: &str) -> bool {
    let low = name.to_lowercase();
    matches!(low.as_str(), "readme.txt" | "thumbs.db" | "desktop.ini")
        || name.starts_with(['.', '~'])
        || name.ends_with('~')
        || low.ends_with(".bak")
        || low.ends_with(".tmp")
        || low.ends_with(".swp")
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| format!(".{}", e.to_lowercase())).unwrap_or_default()
}

#[cfg(windows)]
fn is_reparse(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    md.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn is_reparse(_: &std::fs::Metadata) -> bool {
    false
}

fn plain_io_error(e: &std::io::Error) -> String {
    let s = e.to_string();
    s.split(" (os error").next().unwrap_or(&s).to_lowercase()
}

fn rel_or_dot(rel: &str) -> &str {
    if rel.is_empty() { "." } else { rel }
}

/// Goes through a folder without following anything that leads elsewhere: links, junctions and other reparse points are
/// reported, and never entered. The folder itself may be reached through a link, since that's the owner's own setup.
pub fn walk(root: &Path, each: impl FnMut(Entry)) -> Vec<Problem> {
    walk_at_most(root, MAX_FILES, each)
}

fn walk_at_most(root: &Path, most: usize, mut each: impl FnMut(Entry)) -> Vec<Problem> {
    let mut ps = Vec::new();
    match std::fs::metadata(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ps,
        Err(e) => {
            return vec![Problem::error(".", 0, "", format!("This folder can't be read: {}", plain_io_error(&e)))];
        }
        Ok(_) => {}
    }
    let mut count = 0usize;
    walk_dir(root, "", 0, (&mut count, most), &mut ps, &mut each);
    ps
}

fn walk_dir(
    abs: &Path,
    rel: &str,
    depth: usize,
    files: (&mut usize, usize),
    ps: &mut Vec<Problem>,
    each: &mut dyn FnMut(Entry),
) -> bool {
    let entries = match std::fs::read_dir(abs) {
        Ok(e) => e,
        Err(e) => {
            ps.push(Problem::error(
                rel_or_dot(rel),
                0,
                "",
                format!("This folder can't be read: {}", plain_io_error(&e)),
            ));
            return true;
        }
    };
    let mut list: Vec<_> = entries.flatten().collect();
    list.sort_by_key(std::fs::DirEntry::file_name);
    for e in list {
        let name = e.file_name().to_string_lossy().into_owned();
        let child_rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if ignored_name(&name) {
            continue;
        }
        let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue }; // gone since it was listed
        let ft = md.file_type();
        if ft.is_symlink() || is_reparse(&md) {
            ps.push(Problem::warning(
                &child_rel,
                0,
                "",
                "This is a link to somewhere else, which isn't followed. Put a real file here instead",
            ));
        } else if ft.is_dir() {
            if depth >= MAX_WALK {
                ps.push(Problem::warning(&child_rel, 0, "", "This folder is nested too deeply, so it was left out"));
                continue;
            }
            if !walk_dir(&e.path(), &child_rel, depth + 1, (&mut *files.0, files.1), ps, each) {
                return false;
            }
        } else if !ft.is_file() {
            ps.push(Problem::warning(&child_rel, 0, "", "This isn't an ordinary file, so it was left out"));
        } else {
            let ext = ext_of(&name);
            let kind = match ext.as_str() {
                ".json" => "json",
                ".nfo" => "nfo",
                ".jpg" | ".jpeg" | ".png" | ".webp" | ".gif" => "picture",
                _ if is_canvas_name(&name) => continue, // a looping video for the title, read by the server's media extras
                ".svg" => {
                    ps.push(Problem::warning(
                        &child_rel,
                        0,
                        "",
                        "SVG pictures aren't accepted, because they can hold scripts. Use a JPEG, PNG, WebP or GIF",
                    ));
                    continue;
                }
                _ => {
                    ps.push(Problem::warning(
                        &child_rel,
                        0,
                        "",
                        "This folder only uses .json and .nfo files and pictures, so this one is ignored",
                    ));
                    continue;
                }
            };
            *files.0 += 1;
            if *files.0 > files.1 {
                ps.push(Problem::error(
                    rel_or_dot(rel),
                    0,
                    "",
                    format!("This folder has more than {} files, and the rest weren't looked at", files.1),
                ));
                return false;
            }
            each(Entry { rel: child_rel, abs: e.path(), size: md.len(), kind });
        }
    }
    true
}

fn read_error_words(e: &PictureError) -> String {
    e.to_string()
}

/// Reads an ordinary file of at most `max` bytes. Links aren't followed.
pub fn read_plain(p: &Path, max: u64) -> Result<Vec<u8>, String> {
    pictures::read_plain(p, max).map_err(|e| read_error_words(&e))
}

/// Reads an entry's bytes, within the limit for its kind.
pub fn read_entry(e: &Entry) -> Result<Vec<u8>, String> {
    read_plain(&e.abs, if e.kind == "nfo" { MAX_NFO } else { MAX_JSON })
}

/// Reads and checks one entry of the folder.
pub fn read_doc(e: &Entry) -> (Doc, Vec<Problem>) {
    match read_entry(e) {
        Ok(b) => doc::parse_bytes(&e.rel, e.kind, &b),
        Err(msg) => (
            Doc { file: e.rel.clone(), kind: e.kind.into(), ..Doc::default() },
            vec![Problem::error(&e.rel, 0, "", format!("This file can't be read: {msg}"))],
        ),
    }
}

/// Reads everything in a folder and says what's wrong with it, and doesn't need a database: it works on a copy, or when
/// the server can't start. The pictures a file names, and any that lie around, are checked to be real pictures.
pub fn check_dir(root: &Path) -> Vec<Problem> {
    check_dir_count(root).0
}

/// [`check_dir`], and how many files there were.
pub fn check_dir_count(root: &Path) -> (Vec<Problem>, usize) {
    let mut out = Vec::new();
    let mut files = 0usize;
    let mut targets: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let walk_problems = walk(root, |e| {
        files += 1;
        if e.kind == "picture" {
            if let Err(err) = pictures::read_picture(&e.abs) {
                out.push(Problem::error(&e.rel, 0, "", format!("This picture can't be used: {err}")));
            }
            return;
        }
        let (d, ps) = read_doc(&e);
        let bad = has_errors(&ps);
        out.extend(ps);
        if bad {
            return;
        }
        let key = format!("{}-{}", d.target.map_or("", doc::Target::as_str), d.id);
        match targets.get(&key) {
            Some(other) => out.push(Problem::error(
                &e.rel,
                d.lines.get("id").copied().unwrap_or(0),
                "id",
                format!("This file and {other} describe the same title. Delete one of them"),
            )),
            None => {
                targets.insert(key, e.rel.clone());
            }
        }
        let dir = e.rel.rsplit_once('/').map_or("", |(a, _)| a);
        for (f, a) in &d.art {
            if a.file.is_empty() {
                continue;
            }
            let rel = if dir.is_empty() { a.file.clone() } else { format!("{dir}/{}", a.file) };
            if let Err(err) = pictures::read_picture(&root.join(rel)) {
                out.push(Problem::error(
                    &e.rel,
                    d.lines.get(f).copied().unwrap_or(0),
                    f,
                    format!("\"{f}\" names {}, which can't be used: {err}", a.file),
                ));
            }
        }
    });
    out.extend(walk_problems);
    sort_problems(&mut out);
    (out, files)
}

// ---------------------------------------------------------------- the record of what was written

/// What the state file remembers of a file: a hash of its bytes.
pub fn hash_of(b: &[u8]) -> String {
    let h = Sha256::digest(b);
    h[..16].iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

/// The record of what this server last wrote or applied: file to hash. A file that still matches isn't an edit, so it
/// can't undo a change made since it was written; and one that doesn't is someone's work, which an export never writes
/// over.
pub type State = BTreeMap<String, String>;

/// Reads the record. A missing or damaged one is an empty one, which only means every file counts as edited.
pub fn load_state(root: &Path) -> State {
    read_plain(&root.join(STATE_FILE), MAX_STATE).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Writes the record.
pub fn save_state(root: &Path, s: &State) -> std::io::Result<()> {
    let mut b = serde_json::to_vec(s).map_err(std::io::Error::other)?;
    b.push(b'\n');
    write_atomic(root, STATE_FILE, &b)
}

/// Makes a folder under root, and refuses if any step on the way is a link or isn't a folder, so nothing can be
/// written outside by planting one.
pub fn safe_dir(root: &Path, rel: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(root)?;
    let mut abs = root.to_path_buf();
    if rel.is_empty() || rel == "." {
        return Ok(abs);
    }
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "that isn't a folder inside this one"));
        }
        abs.push(part);
        match std::fs::symlink_metadata(&abs) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(&abs)?,
            Err(e) => return Err(e),
            Ok(md) if md.file_type().is_symlink() || is_reparse(&md) || !md.is_dir() => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("{part} is a link or a file, not a folder, so nothing is written there"),
                ));
            }
            Ok(_) => {}
        }
    }
    Ok(abs)
}

/// Writes a file under root at a path with forward slashes: a temporary file that's renamed over it, so a file is never
/// half written, and a link planted where it goes is replaced rather than written through. A failed write leaves the old
/// file in place.
pub fn write_atomic(root: &Path, rel: &str, data: &[u8]) -> std::io::Result<()> {
    let (dir_rel, base) = rel.rsplit_once('/').unwrap_or((".", rel));
    let dir = safe_dir(root, dir_rel)?;
    let tmp = dir.join(format!(".wms-{}-{:x}.tmp", std::process::id(), data.len() ^ base.len().rotate_left(7)));
    std::fs::write(&tmp, data)?;
    if let Err(e) = std::fs::rename(&tmp, dir.join(base)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

// ---------------------------------------------------------------- a title's file

/// Writes a title's file: fields in a fixed order, one a line, as plain as JSON gets, so it's easy to read and a small
/// edit is a small difference.
pub fn encode(fields: &[(String, Value)]) -> String {
    let mut out = String::from("{\n");
    for (i, (name, value)) in fields.iter().enumerate() {
        let pretty = serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into());
        let indented = pretty.replace('\n', "\n  ");
        let _ = write!(out, "  {}: {}", serde_json::to_string(name).unwrap_or_default(), indented);
        if i + 1 < fields.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

/// A title's file, from its name and id.
pub fn file_name_for(name: &str, target: doc::Target, id: i64) -> String {
    format!("{} [{}-{id}].json", clean::safe_name(name), target.as_str())
}

/// A show's folder, from its name and id.
pub fn folder_name_for(name: &str, id: i64) -> String {
    format!("{} [show-{id}]", clean::safe_name(name))
}

/// Looks for a picture someone put beside a file for one field, without naming it in the file: "My Film
/// [item-1]-poster.jpg", or "poster.jpg" beside show.json. Gives the file's name, or "".
pub fn dropped_picture(dir: &Path, doc_base: &str, field: &str) -> String {
    let stem = doc_base.rsplit_once('.').map_or(doc_base, |(s, _)| s);
    let prefix = if doc_base == "show.json" { field.to_owned() } else { format!("{stem}-{field}") };
    for ext in [".jpg", ".jpeg", ".png", ".webp", ".gif"] {
        let name = format!("{prefix}{ext}");
        if pictures::plain_file(&dir.join(&name)) {
            return name;
        }
    }
    String::new()
}

/// Written at the top of the folder, for whoever opens it.
pub const README: &str = "WittyMediaServer metadata folder
================================

This folder holds one plain text file for each movie, show and episode, so you can
fix what the server knows about them with any text editor. Nothing here changes
anything until you apply it.

HOW TO FIX SOMETHING

  1. Open the file for the title, in Notepad, TextEdit or any text editor.
  2. Change what's wrong, and save it. Keep the \"quotes\" and the commas.
  3. In Settings > Repair, press \"Check what would change\". On the command
     line: wittymediaserver metadata apply
  4. Read what it says it will change, and press Apply. On the command line:
     wittymediaserver metadata apply --apply

Anything you change this way is locked, so no scan or lookup changes it back. Every
change can be undone under Fix matches > History.

WHAT'S WHERE

  Movies/My Movie (2001) [item-123].json        one movie
  Movies/My Movie (2001) [item-123]-poster.jpg  a picture for it, if you put one here
  Shows/A Show [show-22]/show.json             one show
  Shows/A Show [show-22]/poster.jpg            a picture for the show
  Shows/A Show [show-22]/S01E01 Pilot [item-311].json  one episode

The number in [square brackets] is how the server knows which title a file is for. Leave
it alone, along with \"target\", \"id\" and \"path\". You can rename the rest of the file.

WHAT YOU CAN CHANGE

  title, sortTitle, year, overview, tagline, genres, tags, contentRating, rating,
  studios, network, status, director, edition, aired, season, episode, episodeEnd,
  poster, backdrop, banner, logo, locked, provider, providerId

Text goes in \"quotes\". A number has none. A list goes in [square brackets]. Delete a
line to leave that thing as it is. Empty \"quotes\" clear it, except for a title.

A picture is a web address (http or https), or the plain name of a JPEG, PNG, WebP or GIF
in the same folder as the file.

WHEN IT SAYS SOMETHING IS WRONG

Messages name the file and the line, such as

  Movies/My Movie (2001) [item-123].json:7: A comma is missing at the end of the line
  before this one

Look at that line, and the one before it. A file that's wrong is left out, and the others
still apply. Delete a file and export again to start that one over.

SAFE BY DESIGN

HTML, scripts, hidden characters and links are taken out of anything read from here, and
pictures are checked to be real pictures. There's nothing you can break here that a
new export won't put right.

More help: Settings > Repair, or Help in the app: The metadata folder.
";

/// How a size looks in a message.
pub fn limit_words(n: u64) -> String {
    size_words(n)
}

/// Whether a problem list holds only warnings.
pub fn only_warnings(ps: &[Problem]) -> bool {
    ps.iter().all(|p| p.severity == Severity::Warning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        write(out.path(), "secret [item-9].json", "{\"title\":\"leaked\"}");
        write(d.path(), "Movies/A [item-1].json", "{\"title\":\"A\"}");
        std::os::unix::fs::symlink(out.path(), d.path().join("Movies/linked")).unwrap();
        std::os::unix::fs::symlink(out.path().join("secret [item-9].json"), d.path().join("Movies/B [item-2].json"))
            .unwrap();
        let mut seen = Vec::new();
        let ps = walk(d.path(), |e| seen.push(e.rel));
        assert_eq!(seen, vec!["Movies/A [item-1].json"]);
        assert_eq!(ps.iter().filter(|p| p.msg.contains("link")).count(), 2);
        let (ps, files) = check_dir_count(d.path());
        assert_eq!(files, 1);
        assert!(ps.iter().all(|p| p.severity == Severity::Warning));
        // The folder itself may be reached through a link.
        let via = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(d.path(), via.path().join("meta")).unwrap();
        let mut n = 0;
        walk(&via.path().join("meta"), |_| n += 1);
        assert_eq!(n, 1);
    }

    #[test]
    fn the_walk_has_limits() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a/b/c/d/e/f/ok [item-1].json", "{}");
        write(d.path(), "a/b/c/d/e/f/g/too deep [item-2].json", "{}");
        write(d.path(), ".hidden.json", "{}");
        write(d.path(), "README.txt", "x");
        write(d.path(), "notes.txt", "x");
        write(d.path(), "pic.svg", "<svg/>");
        write(d.path(), "Film [item-3]-canvas.mp4", "x");
        let mut seen = Vec::new();
        let ps = walk(d.path(), |e| seen.push(e.rel));
        assert_eq!(seen, vec!["a/b/c/d/e/f/ok [item-1].json"]);
        let msgs: Vec<_> = ps.iter().map(|p| (p.file.as_str(), p.msg.as_str())).collect();
        assert!(msgs.iter().any(|(f, m)| f.ends_with("/g") && m.contains("nested too deeply")), "{msgs:?}");
        assert!(msgs.iter().any(|(f, m)| *f == "notes.txt" && m.contains("only uses")));
        assert!(msgs.iter().any(|(f, m)| *f == "pic.svg" && m.contains("SVG")));
        assert!(!msgs.iter().any(|(f, _)| f.contains("canvas") || f.contains("README")));
        assert!(walk(&d.path().join("missing"), |_| {}).is_empty());
    }

    #[test]
    fn check_dir_finds_duplicates_bad_pictures_and_bad_files() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "A [item-1].json", "{\"title\":\"A\",\"poster\":\"p.jpg\"}");
        write(d.path(), "sub/Copy [item-1].json", "{\"title\":\"A\"}");
        write(d.path(), "p.jpg", "not a picture");
        write(d.path(), "Bad [item-2].json", "{\"title\": }");
        let ps = check_dir(d.path());
        assert!(ps.iter().any(|p| p.msg.contains("describe the same title")));
        assert!(ps.iter().any(|p| p.file == "p.jpg" && p.msg.contains("isn't a picture")));
        assert!(ps.iter().any(|p| p.file == "A [item-1].json" && p.field == "poster"));
        assert!(ps.iter().any(|p| p.file == "Bad [item-2].json" && p.line >= 1));
        assert_eq!(ps[0].severity, Severity::Error);
    }

    #[test]
    fn the_record_and_atomic_writes() {
        let d = tempfile::tempdir().unwrap();
        write_atomic(d.path(), "Movies/A [item-1].json", b"{}").unwrap();
        assert_eq!(fs::read(d.path().join("Movies/A [item-1].json")).unwrap(), b"{}");
        write_atomic(d.path(), "Movies/A [item-1].json", b"{\"a\":1}").unwrap();
        let mut s = State::new();
        s.insert("Movies/A [item-1].json".into(), hash_of(b"{}"));
        save_state(d.path(), &s).unwrap();
        assert_eq!(load_state(d.path()), s);
        assert_eq!(hash_of(b"x").len(), 32);
        fs::write(d.path().join(STATE_FILE), "garbage").unwrap();
        assert!(load_state(d.path()).is_empty());
        // nothing is left behind
        assert!(
            fs::read_dir(d.path().join("Movies")).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp"))
        );
        // the record is not a file of the folder
        let mut seen = 0;
        walk(d.path(), |_| seen += 1);
        assert_eq!(seen, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_planted_link_cannot_lead_a_write_out() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(out.path(), d.path().join("Movies")).unwrap();
        assert!(write_atomic(d.path(), "Movies/A [item-1].json", b"{}").is_err());
        assert!(fs::read_dir(out.path()).unwrap().next().is_none());
        assert!(safe_dir(d.path(), "../x").is_err());
        // a link planted where the file goes is replaced, not written through
        let target = out.path().join("victim.json");
        fs::write(&target, "mine").unwrap();
        std::os::unix::fs::symlink(&target, d.path().join("B [item-2].json")).unwrap();
        write_atomic(d.path(), "B [item-2].json", b"{}").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
        assert_eq!(fs::read_to_string(d.path().join("B [item-2].json")).unwrap(), "{}");
    }

    #[test]
    fn a_file_is_one_field_a_line() {
        let e = encode(&[
            ("wittyMetadata".into(), Value::from(1)),
            ("title".into(), Value::from("A \"film\" <b>")),
            ("genres".into(), serde_json::json!(["A", "B"])),
            ("locked".into(), serde_json::json!([])),
        ]);
        assert_eq!(
            e,
            "{\n  \"wittyMetadata\": 1,\n  \"title\": \"A \\\"film\\\" <b>\",\n  \"genres\": [\n    \"A\",\n    \"B\"\n  ],\n  \"locked\": []\n}\n"
        );
        serde_json::from_str::<Value>(&e).unwrap();
        assert_eq!(file_name_for("A: Film?", doc::Target::Item, 12), "A Film [item-12].json");
        assert_eq!(folder_name_for("A Show", 3), "A Show [show-3]");
    }

    #[test]
    fn dropped_pictures_are_found_beside_the_file() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "poster.jpg", "x");
        assert_eq!(dropped_picture(d.path(), "My Film [item-1].json", "poster"), "");
        write(d.path(), "My Film [item-1]-poster.png", "x");
        assert_eq!(dropped_picture(d.path(), "My Film [item-1].json", "poster"), "My Film [item-1]-poster.png");
        assert_eq!(dropped_picture(d.path(), "show.json", "poster"), "poster.jpg");
        assert_eq!(dropped_picture(d.path(), "show.json", "backdrop"), "");
    }

    #[test]
    fn the_walk_stops_at_its_number_of_files() {
        assert_eq!(MAX_FILES, 500_000);
        let d = tempfile::tempdir().unwrap();
        for n in 1..=3 {
            write(d.path(), &format!("a/f [item-{n}].json"), "{}");
        }
        let mut seen = 0;
        let ps = walk_at_most(d.path(), 2, |_| seen += 1);
        assert_eq!(seen, 2);
        assert!(ps.iter().any(|p| p.msg.contains("more than 2 files")), "{ps:?}");
    }

    #[test]
    fn the_readme_says_how() {
        assert!(README.contains("Nothing here changes\nanything until you apply it"));
        assert!(README.contains("[item-123]"));
        assert!(only_warnings(&[]) && !only_warnings(&[Problem::error("a", 0, "", "x")]));
        assert_eq!(limit_words(1 << 20), "1 MB");
    }
}
