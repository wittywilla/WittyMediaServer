// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Special features: the trailers, making-of films, interviews and the rest that go with a title, and adding them by
//! hand.
//!
//! One is either a title of the library attached to another (`item_links`), a file the scan found in a title's own
//! folder (a title of kind `extra`), or a file an administrator added here. The last is a title held outside the scan
//! (`extra.heldEntry`), with `extra.special` saying how it came: `{"how": "leave" | "copy" | "move" | "upload" |
//! "download", "from": …, "outside": …}`, and for a download where it came from ([`Provenance`]).
//!
//! Safety: a file is only taken from a library's folders or a folder the server's configuration allows, as the disk has
//! them now (no `..`, no link leading out), and a read-only library is never written into.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tokio::io::AsyncWriteExt as _;
use wms_core::{LibraryKind, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use wms_media::MediaInfo;
use wms_scan::names::{FileClass, classify, extra_from_path};

use crate::items::{self, FROM, Item, limits};
use crate::links::{Link, attach};
use crate::{Error, Library, now};

/// The groups a title's page shows its special features in, with the kinds of each.
pub const SPECIAL_GROUPS: [(&str, &[&str]); 8] = [
    ("trailers", &["trailer"]),
    ("making-of", &["featurette", "behind-the-scenes"]),
    ("interviews", &["interview"]),
    ("deleted-scenes", &["deleted-scene"]),
    ("commentaries", &["commentary"]),
    ("shorts", &["short"]),
    ("galleries", &["gallery"]),
    ("other", &["other"]),
];

/// The most files one request guesses or adds.
pub const MOST_AT_ONCE: usize = 200;
/// How deep a chosen folder is looked into.
const DEEPEST: usize = 4;
/// The longest a title is kept.
const MAX_TITLE: usize = 200;
/// The room that stays free on a disk.
const FREE_FLOOR: u64 = 2 << 30;
/// The server's own folder for them, under its data folder.
const OWN: &str = "special-features";

/// How a file is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum How {
    /// It stays where it is.
    #[default]
    Leave,
    /// A copy is kept with the title.
    Copy,
    /// It is moved to the title.
    Move,
}

impl How {
    /// The word kept and sent.
    pub fn word(self) -> &'static str {
        match self {
            How::Leave => "leave",
            How::Copy => "copy",
            How::Move => "move",
        }
    }

    /// The way a word names.
    pub fn from_word(word: &str) -> Option<How> {
        [How::Leave, How::Copy, How::Move].into_iter().find(|h| h.word() == word)
    }
}

/// One special feature of a title, as its page shows it.
#[derive(Debug, Clone)]
pub struct Special {
    /// Its title, to play and to show.
    pub item: Item,
    /// Its kind of bonus feature.
    pub kind: String,
    /// What it belongs to.
    pub on: i64,
    /// How it came: `leave`, `copy`, `move`, `upload`, `download`, `linked` (a title of the library) or `folder`
    /// (found in the title's own folder, where it stays).
    pub how: String,
    /// Where a downloaded one came from, and its license.
    pub from: Option<Provenance>,
}

/// Where a downloaded file came from, kept with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    /// The source's word.
    pub source: String,
    /// `public-domain`, `cc-by`, `cc-by-sa` and the like.
    pub license: String,
    /// The license's own page.
    pub license_url: String,
    /// Who made it, as the source says. Empty when it doesn't.
    #[serde(default)]
    pub credit: String,
    /// Its page at the source.
    pub page: String,
}

/// What is thought of a chosen file, to be corrected before it is added.
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    /// The file.
    pub path: PathBuf,
    /// A title made from its name.
    pub title: String,
    /// Its kind of bonus feature.
    pub kind: String,
    /// What it belongs to: the title asked about, or an episode of it that its name names.
    pub on: i64,
    /// Its size in bytes.
    pub size: i64,
    /// The title of the library this file is already, when it is one.
    pub item: Option<i64>,
}

/// A file to add.
#[derive(Debug, Clone, Default)]
pub struct Addition {
    /// The file, or nothing for a title of the library.
    pub path: Option<PathBuf>,
    /// A title of the library to attach.
    pub item: Option<i64>,
    /// Its kind of bonus feature.
    pub kind: String,
    /// Its title. Empty: from the file's name.
    pub title: String,
    /// What is done with the file.
    pub how: How,
}

/// The kind kept for a word: one that isn't known is `other`.
pub fn special_kind(word: &str) -> &'static str {
    SPECIAL_GROUPS.iter().flat_map(|(_, kinds)| kinds.iter()).find(|k| **k == word).copied().unwrap_or("other")
}

/// Whether a file can be a special feature, by its name: a video, a sound or a picture (not a drawing that can hold a
/// program).
pub fn is_special_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.starts_with('.')
        && matches!(classify(name), FileClass::Video | FileClass::Audio | FileClass::Photo)
        && !lower.ends_with(".svg")
        && !lower.ends_with(".svgz")
}

/// A file as it is inside one of the allowed folders, spelled from that folder, when the disk has it there: a `..` or a
/// link that leads out is refused.
pub fn allowed_file(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let real = fs::canonicalize(path).ok()?;
    // The longest folder that holds it, so a library inside another is spelled as its own.
    roots
        .iter()
        .filter_map(|root| {
            let canonical = fs::canonicalize(root).ok()?;
            let rest = real.strip_prefix(&canonical).ok()?.to_owned();
            Some((canonical.components().count(), root.join(rest)))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, path)| path)
}

/// The media files at a path: itself, or those in the folder and its folders. Links to folders aren't followed.
fn files_at(path: &Path, roots: &[PathBuf], depth: usize, out: &mut Vec<PathBuf>) {
    let Some(path) = allowed_file(path, roots) else { return };
    let Ok(about) = fs::metadata(&path) else { return };
    let named = |p: &Path| p.file_name().and_then(|n| n.to_str()).is_some_and(is_special_file);
    if about.is_file() {
        if named(&path) && out.len() < MOST_AT_ONCE {
            out.push(path);
        }
        return;
    }
    let Ok(read) = fs::read_dir(&path) else { return };
    let mut inside: Vec<_> = read.flatten().take(5000).collect();
    inside.sort_by_key(fs::DirEntry::file_name);
    for entry in inside {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        let Ok(kind) = entry.file_type() else { continue };
        if hidden || (kind.is_dir() && depth >= DEEPEST) || out.len() >= MOST_AT_ONCE {
            continue;
        }
        files_at(&entry.path(), roots, depth + 1, out);
    }
}

/// The season and episode a name says, as in `S01E02`.
fn numbered(name: &str) -> Option<(i64, i64)> {
    let lower = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let number = |from: usize| {
        let digits: String = lower[from..].chars().take_while(char::is_ascii_digit).take(4).collect();
        digits.parse::<i64>().ok().map(|n| (n, from + digits.len()))
    };
    (0..bytes.len()).filter(|i| bytes[*i] == b's' && (*i == 0 || !bytes[*i - 1].is_ascii_alphanumeric())).find_map(
        |i| {
            let (season, at) = number(i + 1)?;
            (bytes.get(at) == Some(&b'e')).then(|| number(at + 1)).flatten().map(|(episode, _)| (season, episode))
        },
    )
}

/// A title from a file's name.
fn title_of(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    clean_title(&stem.replace(['_', '.'], " "))
}

pub(crate) fn clean_title(title: &str) -> String {
    let words = title.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().filter(|c| !c.is_control()).take(MAX_TITLE).collect()
}

/// The kind a file's folders and name suggest.
fn kind_from(path: &Path, roots: &[PathBuf]) -> &'static str {
    let inside = roots.iter().find_map(|r| path.strip_prefix(r).ok()).unwrap_or(path);
    let mut parts: Vec<&str> = inside.iter().filter_map(|p| p.to_str()).collect();
    let file = parts.pop().unwrap_or_default();
    if let Some(found) = extra_from_path(&parts, file) {
        return special_kind(found.kind.as_str());
    }
    let words = parts.iter().chain([&file]).map(|w| w.to_ascii_lowercase()).collect::<Vec<_>>().join(" ");
    let words: String = words.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
    for (word, kind) in [
        ("trailer", "trailer"),
        ("teaser", "trailer"),
        ("commentary", "commentary"),
        ("interview", "interview"),
        ("deleted", "deleted-scene"),
        ("making of", "featurette"),
        ("featurette", "featurette"),
        ("behind the scenes", "behind-the-scenes"),
        ("gallery", "gallery"),
    ] {
        if words.contains(word) {
            return kind;
        }
    }
    if classify(file) == FileClass::Photo { "gallery" } else { "other" }
}

pub(crate) fn only_admins(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotFound) }
}

/// What a title is that specials are added to: its library and its kind. A song, a picture, an extra and a title that
/// is itself attached to another take none.
pub(crate) fn taking(c: &Connection, viewer: &Viewer, on: i64) -> Result<(i64, String), Error> {
    let item = items::get(c, viewer, on)?;
    let kind = item.kind.word().to_owned();
    let attached: bool =
        c.query_row("SELECT EXISTS (SELECT 1 FROM item_links WHERE item_id = ?1)", [on], |r| r.get(0))?;
    if attached || matches!(kind.as_str(), "track" | "photo" | "extra") {
        return Err(Error::invalid("on", "Special features can't be added to this title."));
    }
    Ok((item.library_id, kind))
}

fn library_roots(c: &Connection) -> Result<Vec<(i64, PathBuf)>, Error> {
    let mut q = c.prepare_cached("SELECT library_id, path FROM library_folders")?;
    let found = q.query_map([], |r| Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?))))?;
    Ok(found.collect::<Result<_, _>>()?)
}

/// The title a file already is, if it is one.
fn holder(c: &Connection, path: &Path) -> Result<Option<i64>, Error> {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let mut q = c.prepare_cached("SELECT item_id FROM media_files WHERE path IN (?1, ?2) LIMIT 1")?;
    Ok(q.query_row([path.to_string_lossy(), real.to_string_lossy()], |r| r.get(0)).optional()?)
}

/// The youngest age and the rating of a title, or of the season or show it is in.
fn rating_of(c: &Connection, on: i64) -> Result<(Option<String>, Option<i64>), Error> {
    let sql = format!(
        "SELECT coalesce(nullif(i.content_rating, ''), nullif(p.content_rating, ''), g.content_rating),
           nullif(max(coalesce(i.min_age, -1), coalesce(p.min_age, -1), coalesce(g.min_age, -1)), -1)
         FROM {FROM} WHERE i.id = ?1"
    );
    Ok(c.query_row(&sql, [on], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

/// What is kept of a file added here.
struct Kept {
    path: PathBuf,
    how: &'static str,
    /// Where a moved file was.
    from: Option<PathBuf>,
    /// Outside the folders of the title's library, so what deletes the title's files leaves it.
    outside: bool,
    size: i64,
    modified: i64,
    probe: Option<MediaInfo>,
    provenance: Option<Provenance>,
}

/// Makes the title of an added file and attaches it.
fn record(c: &Connection, on: i64, library: i64, kind: &str, title: &str, kept: &Kept) -> Result<i64, Error> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::Conflict("The server has no random numbers.".into()))?;
    let key = format!("special:{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let kind = special_kind(kind);
    let title = match clean_title(title) {
        t if t.is_empty() => title_of(&kept.path),
        t => t,
    };
    let picture = kept.path.file_name().and_then(|n| n.to_str()).is_some_and(|n| classify(n) == FileClass::Photo);
    let video = kept.probe.as_ref().and_then(|p| p.video()).and_then(|s| s.video.as_ref());
    let mut extra = serde_json::json!({
        "heldEntry": 1,
        "special": { "how": kept.how, "from": kept.from, "outside": kept.outside, "size": kept.size },
        "width": video.map(|v| v.width),
        "height": video.map(|v| v.height),
    });
    if let Some(from) = &kept.provenance {
        for (key, value) in serde_json::to_value(from).unwrap_or_default().as_object().into_iter().flatten() {
            extra["special"][key] = value.clone();
        }
    }
    let (content_rating, min_age) = rating_of(c, on)?;
    let runtime = kept.probe.as_ref().and_then(|p| p.duration_ms).filter(|_| !picture);
    let at = now();
    c.execute(
        "INSERT INTO items (library_id, kind, key, title, sort_title, extra, match_state, content_rating, min_age,
           runtime_ms, added_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'manual', ?7, ?8, ?9, ?10, ?10)",
        params![
            library,
            if picture { "photo" } else { "video" },
            key,
            title,
            wms_scan::names::sort_title(&title).to_lowercase(),
            extra.to_string(),
            content_rating,
            min_age,
            runtime,
            at
        ],
    )?;
    let id = c.last_insert_rowid();
    let probe = kept.probe.as_ref().and_then(|p| serde_json::to_string(p).ok());
    c.execute(
        "INSERT INTO media_files (item_id, part, path, size, modified, probe, read_at) VALUES (?1, 0, ?2, ?3, ?4, ?5, ?6)",
        params![id, kept.path.to_string_lossy(), kept.size, kept.modified, probe, at],
    )?;
    link(c, id, on, kind)?;
    Ok(id)
}

/// Links a title to what it is a special of. A photo is only ever one added here, which the item editor's rules don't
/// know of.
fn link(c: &Connection, id: i64, on: i64, kind: &str) -> Result<(), Error> {
    let held: bool =
        c.query_row("SELECT json_extract(extra, '$.special') IS NOT NULL FROM items WHERE id = ?1", [id], |r| {
            r.get(0)
        })?;
    if !held {
        return attach(c, id, on, Link::Extra, kind, "");
    }
    c.execute(
        "INSERT INTO item_links (item_id, link, main_id, extra_type, label, created_at) VALUES (?1, 'extra', ?2, ?3, '', ?4)
         ON CONFLICT (item_id) DO UPDATE SET main_id = excluded.main_id, extra_type = excluded.extra_type",
        params![id, on, kind, now()],
    )?;
    Ok(())
}

/// A file named as a picture has to begin as one: a name proves nothing.
fn check_picture(path: &Path, name: &str) -> Result<(), Error> {
    use std::io::Read as _;
    if classify(name) != FileClass::Photo {
        return Ok(());
    }
    let mut head = Vec::new();
    let read = fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut head));
    if read.is_err() || !crate::upload::is_picture(&head) {
        return Err(Error::invalid("path", "What is in the file isn't a picture."));
    }
    Ok(())
}

fn stamp(path: &Path) -> std::io::Result<(i64, i64)> {
    let about = fs::metadata(path)?;
    let modified = about.modified()?.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    Ok((i64::try_from(about.len()).unwrap_or(i64::MAX), i64::try_from(modified.as_nanos()).unwrap_or(i64::MAX)))
}

/// The folder of a group inside a title's folder, named as the scan knows it.
fn group_folder(kind: &str) -> &'static str {
    match kind {
        "trailer" => "Trailers",
        "featurette" => "Featurettes",
        "behind-the-scenes" => "Behind The Scenes",
        "interview" => "Interviews",
        "deleted-scene" => "Deleted Scenes",
        "commentary" => "Commentaries",
        "short" => "Shorts",
        "gallery" => "Galleries",
        _ => "Other",
    }
}

/// Where a file taken for a title goes: beside it in its library, else in the server's own folder.
#[derive(Debug, Clone)]
pub struct Destination {
    folder: PathBuf,
    /// The library folder it has to stay inside, when it is beside the title.
    inside: Option<PathBuf>,
    own: PathBuf,
}

impl Destination {
    /// Makes the folder, and falls back to the server's own when the library's can't be written or leads out of it.
    fn open(&self) -> std::io::Result<(PathBuf, bool)> {
        if let Some(root) = &self.inside {
            let good = fs::create_dir_all(&self.folder).is_ok()
                && fs::canonicalize(&self.folder).is_ok_and(|f| fs::canonicalize(root).is_ok_and(|r| f.starts_with(r)))
                && tempfile::tempfile_in(&self.folder).is_ok();
            if good {
                return Ok((self.folder.clone(), false));
            }
        }
        fs::create_dir_all(&self.own)?;
        Ok((self.own.clone(), true))
    }
}

/// Gives a finished temporary file a name that takes no other's place.
fn keep_as(part: tempfile::TempPath, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let (stem, kind) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut part = part;
    for n in 1..=999 {
        let name = if n == 1 { name.to_owned() } else { format!("{stem} ({n}).{kind}") };
        let to = folder.join(name);
        match part.persist_noclobber(&to) {
            Ok(()) => return Ok(to),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => part = e.path,
            Err(e) => return Err(e.error),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "too many files of this name"))
}

fn part_in(folder: &Path) -> std::io::Result<(fs::File, tempfile::TempPath)> {
    let part = tempfile::Builder::new().prefix(".upload-").suffix(".part").tempfile_in(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        part.as_file().set_permissions(fs::Permissions::from_mode(0o644))?;
    }
    Ok(part.into_parts())
}

/// Copies or moves a file into a destination. Answers where it is and whether that is the server's own folder.
fn bring(from: &Path, to: &Destination, how: How, free: fn(&Path) -> Option<u64>) -> Result<(PathBuf, bool), Error> {
    let cant = |_: std::io::Error| {
        Error::Conflict("The file couldn't be copied. Is there room, and may the server write there?".into())
    };
    let (folder, own) = to.open().map_err(cant)?;
    let name = from.file_name().and_then(|n| n.to_str()).map(wms_scan::sidecars::clean::safe_name).unwrap_or_default();
    let (file, part) = part_in(&folder).map_err(cant)?;
    // A move on the same disk takes no room and no time.
    if how == How::Move {
        drop(file);
        if fs::rename(from, &part).is_ok() {
            return match keep_as(part, &folder, &name) {
                Ok(path) => Ok((path, own)),
                Err(e) => Err(cant(e)),
            };
        }
    } else {
        drop(file);
    }
    let size = fs::metadata(from).map_err(cant)?.len();
    if free(&folder).is_some_and(|free| free <= FREE_FLOOR.saturating_add(size)) {
        return Err(Error::Conflict("The disk is nearly full.".into()));
    }
    fs::copy(from, &part).map_err(cant)?;
    let path = keep_as(part, &folder, &name).map_err(cant)?;
    if how == How::Move && fs::remove_file(from).is_err() {
        // What can't be taken away stays, and so does no second one.
        let _ = fs::remove_file(&path);
        return Err(Error::Conflict("The server may not move that file.".into()));
    }
    Ok((path, own))
}

/// A file on its way in from someone's device. Dropped before [`Library::keep_upload`], nothing of it stays.
#[derive(Debug)]
pub struct SpecialUpload {
    file: tokio::fs::File,
    part: tempfile::TempPath,
    folder: PathBuf,
    own: bool,
    /// The name the server chose for it.
    name: String,
    on: i64,
    written: u64,
    looked: u64,
    free: fn(&Path) -> Option<u64>,
}

impl SpecialUpload {
    /// Writes the next piece.
    pub async fn write(&mut self, piece: &[u8]) -> Result<(), Error> {
        let full = || Error::Conflict("The disk is nearly full.".into());
        self.written += piece.len() as u64;
        if self.written - self.looked >= 64 << 20 {
            self.looked = self.written;
            if (self.free)(&self.folder).is_some_and(|free| free <= FREE_FLOOR) {
                return Err(full());
            }
        }
        self.file.write_all(piece).await.map_err(|_| full())
    }

    /// The file as written so far, with all of it on the disk, to be checked before it is kept.
    pub async fn written_to(&mut self) -> Result<&Path, Error> {
        self.file.flush().await.map_err(|_| Error::Conflict("The disk is nearly full.".into()))?;
        Ok(&self.part)
    }

    /// Whether its name says it is a picture.
    pub fn is_picture(&self) -> bool {
        classify(&self.name) == FileClass::Photo
    }
}

impl Library {
    /// The server's own folder where a download is written until it is whole. Never a library's.
    pub fn special_downloads_dir(&self) -> Option<PathBuf> {
        self.specials.get().map(|own| own.join(".downloads"))
    }

    /// Where the server keeps special features that can't go beside their title.
    pub fn keep_specials_in(&self, data_dir: &Path) {
        let _ = self.specials.set(data_dir.join(OWN));
    }

    /// The special features of these titles that the viewer may see; of a season those of its episodes too. Only what
    /// belongs to a title the viewer may see is listed, and each keeps its own limits as well.
    pub async fn specials(&self, viewer: &Viewer, on: &[i64]) -> Result<Vec<Special>, Error> {
        let (viewer, on) = (viewer.clone(), on.to_vec());
        self.db
            .read(move |c| {
                let mut mains = Vec::new();
                for id in on {
                    let item = match items::get(c, &viewer, id) {
                        Ok(item) => item,
                        Err(Error::NotFound) => continue,
                        Err(e) => return Err(e),
                    };
                    mains.push(id);
                    if item.kind == crate::ItemKind::Season {
                        let mut q = c.prepare_cached(
                            "SELECT id FROM items WHERE parent_id = ?1 AND kind = 'episode' AND missing = 0
                             ORDER BY number, id",
                        )?;
                        mains.extend(q.query_map([id], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?);
                    }
                }
                let mut out = Vec::new();
                let (limits_sql, args) = limits(&viewer);
                let sql = format!(
                    "SELECT i.id, l.extra_type, coalesce(json_extract(i.extra, '$.special.how'), 'linked'),
                       json_extract(i.extra, '$.special')
                     FROM item_links l JOIN items i ON i.id = l.item_id
                       LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
                     WHERE ({limits_sql}) AND l.main_id = ? AND l.link = 'extra' AND i.missing = 0 AND i.hidden = 0
                       AND EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = i.id AND m.missing = 0)
                     ORDER BY l.created_at, i.id"
                );
                let folder_sql = format!(
                    "SELECT i.id, json_extract(i.extra, '$.extraType'), 'folder', NULL FROM {FROM}
                     WHERE ({limits_sql}) AND i.parent_id = ? AND i.kind = 'extra' AND i.missing = 0 AND i.hidden = 0
                     ORDER BY i.number, i.id"
                );
                for main in mains {
                    // Seen as the title itself is: nothing of one that can't be opened.
                    if items::get(c, &viewer, main).is_err() {
                        continue;
                    }
                    for sql in [&sql, &folder_sql] {
                        let mut all = args.clone();
                        all.push(Value::Integer(main));
                        let mut q = c.prepare_cached(sql)?;
                        let rows = q.query_map(params_from_iter(&all), |r| {
                            let special: Option<String> = r.get(3)?;
                            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, special))
                        })?;
                        for row in rows.collect::<Result<Vec<_>, _>>()? {
                            let (id, kind, how, special) = row;
                            let Ok(item) = items::get(c, &viewer, id) else { continue };
                            let kind = special_kind(&kind.unwrap_or_default()).to_owned();
                            // Only a download has a source.
                            let from = special.and_then(|s| serde_json::from_str::<Provenance>(&s).ok());
                            out.push(Special { item, kind, on: main, how, from });
                        }
                    }
                }
                Ok(out)
            })
            .await
    }

    /// The folders a file may be taken from: those of the libraries, and those the configuration allows.
    pub async fn special_roots(&self, viewer: &Viewer, also: &[PathBuf]) -> Result<Vec<PathBuf>, Error> {
        only_admins(viewer)?;
        let mut roots: Vec<PathBuf> = self.db.read(library_roots).await?.into_iter().map(|(_, p)| p).collect();
        roots.extend(also.iter().filter(|p| p.is_absolute()).cloned());
        roots.sort();
        roots.dedup();
        Ok(roots)
    }

    /// What is thought of these files and folders for a title, to be corrected before they are added.
    pub async fn guess_specials(
        &self,
        viewer: &Viewer,
        on: i64,
        paths: &[PathBuf],
        also: &[PathBuf],
    ) -> Result<Vec<Guess>, Error> {
        let roots = self.special_roots(viewer, also).await?;
        for path in paths {
            if allowed_file(path, &roots).is_none() {
                return Err(Error::invalid("paths", "Choose files in a library's folders or in an allowed folder."));
            }
        }
        let (viewer, paths) = (viewer.clone(), paths.to_vec());
        self.db
            .read(move |c| {
                let (_, kind) = taking(c, &viewer, on)?;
                let mut files = Vec::new();
                for path in &paths {
                    files_at(path, &roots, 0, &mut files);
                }
                let mut out = Vec::new();
                for path in files {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    let mut target = on;
                    if let Some((season, episode)) = numbered(name).filter(|_| matches!(kind.as_str(), "show" | "season")) {
                        let sql = "SELECT e.id FROM items e JOIN items s ON s.id = e.parent_id
                            WHERE (s.id = ?1 OR s.parent_id = ?1) AND s.number = ?2 AND e.number = ?3 AND e.missing = 0";
                        let found = c.query_row(sql, params![on, season, episode], |r| r.get(0)).optional()?;
                        target = found.unwrap_or(on);
                    }
                    out.push(Guess {
                        title: title_of(&path),
                        kind: kind_from(&path, &roots).to_owned(),
                        on: target,
                        size: stamp(&path).map_or(0, |s| s.0),
                        item: holder(c, &path)?,
                        path,
                    });
                }
                Ok(out)
            })
            .await
    }

    /// Where a file taken for a title goes.
    async fn destination(&self, viewer: &Viewer, on: i64, kind: &str) -> Result<(i64, Destination), Error> {
        let viewer = viewer.clone();
        let own = self
            .specials
            .get()
            .cloned()
            .ok_or_else(|| Error::Conflict("This server has no folder of its own for them.".into()))?;
        let (library, item_kind, file, roots) = self
            .db
            .read(move |c| {
                let (library, item_kind) = taking(c, &viewer, on)?;
                // Its own file, else the first of what it holds.
                let file: Option<String> = c
                    .query_row(
                        "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id
                         LEFT JOIN items p ON p.id = i.parent_id
                         WHERE m.missing = 0 AND (i.id = ?1 OR ((i.parent_id = ?1 OR p.parent_id = ?1) AND i.kind != 'extra'))
                         ORDER BY i.id != ?1, p.number, i.number, i.id, m.part LIMIT 1",
                        [on],
                        |r| r.get(0),
                    )
                    .optional()?;
                let roots: Vec<PathBuf> =
                    library_roots(c)?.into_iter().filter(|(l, _)| *l == library).map(|(_, p)| p).collect();
                Ok::<_, Error>((library, item_kind, file.map(PathBuf::from), roots))
            })
            .await?;
        let kind_of_library = self.core.library_for_server(library).await.map_err(|_| Error::NotFound)?.kind;
        let writes = matches!(
            kind_of_library,
            LibraryKind::Movies
                | LibraryKind::Discs
                | LibraryKind::Shows
                | LibraryKind::Anime
                | LibraryKind::Videos
                | LibraryKind::Music
        ) && !self.switches(library).await?.read_only;
        let beside = file.filter(|_| writes).and_then(|file| {
            let mut folder = file.parent()?.to_owned();
            // A series keeps its own beside its seasons, not in the first of them.
            let season = |f: &Path| {
                let name = f.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
                name.starts_with("season") || name.starts_with("special")
            };
            if item_kind == "show" && season(&folder) {
                folder = folder.parent()?.to_owned();
            }
            let root = roots.iter().find(|r| folder.starts_with(r))?.clone();
            Some((folder.join(group_folder(kind)), root))
        });
        let destination = match beside {
            Some((folder, root)) => Destination { folder, inside: Some(root), own },
            None => Destination { folder: own.clone(), inside: None, own },
        };
        Ok((library, destination))
    }

    /// Adds a file, or a title of the library, to a title as a special feature. `probe` is what the media check found in
    /// the file. Answers the special feature's title.
    pub async fn add_special(
        &self,
        viewer: &Viewer,
        on: i64,
        add: Addition,
        also: &[PathBuf],
        probe: Option<MediaInfo>,
        free: fn(&Path) -> Option<u64>,
    ) -> Result<i64, Error> {
        only_admins(viewer)?;
        let roots = self.special_roots(viewer, also).await?;
        let chosen = match (&add.path, add.item) {
            (None, Some(item)) => Err(item),
            (Some(path), None) => {
                let path = allowed_file(path, &roots)
                    .filter(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).is_some_and(is_special_file))
                    .ok_or_else(|| {
                        Error::invalid(
                            "path",
                            "Choose a video, sound or picture file in a library's folders or in an allowed folder.",
                        )
                    })?;
                Ok(path)
            }
            _ => return Err(Error::invalid("path", "Choose one file or one title.")),
        };
        // A file that is a title of the library already is that title, and stays where it is.
        let chosen = match chosen {
            Ok(path) => {
                let looked = path.clone();
                match self.db.read(move |c| holder(c, &looked)).await? {
                    Some(item) => Err(item),
                    None => Ok(path),
                }
            }
            item => item,
        };
        let path = match chosen {
            Err(item) => return self.link_special(viewer, item, on, &add.kind, false).await,
            Ok(path) => path,
        };
        check_picture(&path, path.file_name().and_then(|n| n.to_str()).unwrap_or_default())?;
        let kind = special_kind(&add.kind);
        let (library, destination) = self.destination(viewer, on, kind).await?;
        if add.how == How::Move {
            let mut read_only = Vec::new();
            for (id, root) in self.db.read(library_roots).await? {
                if self.switches(id).await?.read_only {
                    read_only.push(root);
                }
            }
            if allowed_file(&path, &read_only).is_some() {
                return Err(Error::Conflict(
                    "That file is in a read-only library. Copy it, or leave it where it is.".into(),
                ));
            }
        }
        let (how, source, to) = (add.how, path.clone(), destination.clone());
        let (path, own) = match how {
            How::Leave => (path, false),
            _ => crate::music_files::blocking(move || bring(&source, &to, how, free)).await?,
        };
        let from = (how == How::Move).then(|| add.path.clone()).flatten();
        let mine: Vec<PathBuf> =
            self.db.read(library_roots).await?.into_iter().filter(|(l, _)| *l == library).map(|(_, p)| p).collect();
        let (size, modified) = stamp(&path).map_err(|_| Error::NotFound)?;
        let outside = own || allowed_file(&path, &mine).is_none();
        let kept = Kept { path, how: how.word(), from, outside, size, modified, probe, provenance: None };
        let (viewer, title) = (viewer.clone(), add.title.clone());
        let saved = self
            .db
            .write(move |tx| {
                taking(tx, &viewer, on)?;
                record(tx, on, library, kind, &title, &kept).map(|id| (id, kept))
            })
            .await;
        match saved {
            Ok((id, _)) => {
                self.core.tell(wms_core::Change::Items { library });
                Ok(id)
            }
            Err(e) => Err(e),
        }
    }

    /// Attaches a title of the library, or moves a special feature to another title or kind.
    async fn link_special(&self, viewer: &Viewer, item: i64, on: i64, kind: &str, again: bool) -> Result<i64, Error> {
        let (viewer, kind) = (viewer.clone(), special_kind(kind));
        let library = self
            .db
            .write(move |tx| {
                let library = taking(tx, &viewer, on)?.0;
                let held: Option<String> =
                    tx.query_row("SELECT link FROM item_links WHERE item_id = ?1", [item], |r| r.get(0)).optional()?;
                if held.is_some() && !again {
                    return Err(Error::Conflict("That title is attached to another already.".into()));
                }
                // A moved special is seen as what it now belongs to, wherever that is.
                tx.execute(
                    "UPDATE items SET library_id = ?2,
                       content_rating = (SELECT content_rating FROM items WHERE id = ?3),
                       min_age = (SELECT min_age FROM items WHERE id = ?3)
                     WHERE id = ?1 AND json_extract(extra, '$.special') IS NOT NULL",
                    params![item, library, on],
                )?;
                let (content_rating, min_age) = rating_of(tx, on)?;
                tx.execute(
                    "UPDATE items SET content_rating = ?2, min_age = ?3
                     WHERE id = ?1 AND json_extract(extra, '$.special') IS NOT NULL",
                    params![item, content_rating, min_age],
                )?;
                link(tx, item, on, kind)?;
                Ok::<_, Error>(library)
            })
            .await?;
        self.core.tell(wms_core::Change::Items { library });
        Ok(item)
    }

    /// Corrects what a special feature is and what it belongs to. The file stays where it is.
    pub async fn change_special(
        &self,
        viewer: &Viewer,
        id: i64,
        on: i64,
        kind: &str,
        title: &str,
    ) -> Result<(), Error> {
        only_admins(viewer)?;
        if id == on {
            return Err(Error::invalid("on", "A title can't belong to itself."));
        }
        let linked: bool = self
            .db
            .read(move |c| {
                let sql = "SELECT EXISTS (SELECT 1 FROM item_links WHERE item_id = ?1 AND link = 'extra')";
                Ok::<_, Error>(c.query_row(sql, [id], |r| r.get(0))?)
            })
            .await?;
        if !linked {
            return Err(Error::Conflict("This one was found in the title's own folder, so it stays as it was found. Rename or move the file to change it.".into()));
        }
        self.link_special(viewer, id, on, kind, true).await?;
        let title = clean_title(title);
        if !title.is_empty() {
            self.db
                .write(move |tx| {
                    tx.execute(
                        "UPDATE items SET title = ?2, sort_title = ?3 WHERE id = ?1 AND json_extract(extra, '$.special') IS NOT NULL",
                        params![id, title, wms_scan::names::sort_title(&title).to_lowercase()],
                    )?;
                    Ok::<_, Error>(())
                })
                .await?;
        }
        Ok(())
    }

    /// Takes a special feature off its title, undoing how it came: a title of the library is its own again, a file left
    /// where it is stays, a moved one goes back, and a copy or an upload made here is deleted.
    pub async fn remove_special(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        only_admins(viewer)?;
        let (extra, path, library): (String, Option<String>, i64) = self
            .db
            .read(move |c| {
                let sql = "SELECT i.extra, (SELECT path FROM media_files m WHERE m.item_id = i.id ORDER BY part LIMIT 1),
                             i.library_id
                           FROM item_links l JOIN items i ON i.id = l.item_id WHERE l.item_id = ?1 AND l.link = 'extra'";
                c.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?.ok_or(Error::NotFound)
            })
            .await?;
        let extra: serde_json::Value = serde_json::from_str(&extra).unwrap_or_default();
        let special = &extra["special"];
        if special.is_null() {
            self.detach(id).await?;
            return Ok(());
        }
        let how = special["how"].as_str().unwrap_or_default().to_owned();
        if let Some(path) = path.map(PathBuf::from).filter(|_| how != "leave") {
            // Only the file that was made, not one that has since taken its place.
            let same = fs::symlink_metadata(&path)
                .is_ok_and(|m| m.is_file() && i64::try_from(m.len()).ok() == special["size"].as_i64());
            let writable = !self.switches(library).await?.read_only
                || self.specials.get().is_some_and(|own| path.starts_with(own));
            match how.as_str() {
                "move" if same => {
                    let back = special["from"].as_str().map(PathBuf::from).ok_or(Error::NotFound)?;
                    let cant = || {
                        Error::Conflict(
                            "The file can't go back where it was: something is there, or the folder is gone.".into(),
                        )
                    };
                    if !writable || back.symlink_metadata().is_ok() || !back.parent().is_some_and(Path::is_dir) {
                        return Err(cant());
                    }
                    crate::music_files::blocking(move || {
                        if fs::rename(&path, &back).is_err() {
                            fs::copy(&path, &back).and_then(|_| fs::remove_file(&path)).map_err(|_| cant())?;
                        }
                        Ok(())
                    })
                    .await?;
                }
                "copy" | "upload" | "download" if same && writable => {
                    fs::remove_file(&path).map_err(|_| Error::Conflict("The copy couldn't be deleted.".into()))?;
                }
                _ => {}
            }
        }
        // The record goes with the link.
        self.detach(id).await?;
        Ok(())
    }

    /// Moves a checked file from the server's own folder to where a special feature of its title is kept, and records
    /// it, unless its place in the queue was given up meanwhile.
    pub(crate) async fn keep_file(
        &self,
        viewer: &Viewer,
        download: &crate::SpecialDownload,
        file: &Path,
        from: Provenance,
        probe: MediaInfo,
        free: fn(&Path) -> Option<u64>,
    ) -> Result<i64, Error> {
        let kind = special_kind(&download.kind);
        let (on, queued) = (download.on, download.id);
        let (library, destination) = self.destination(viewer, on, kind).await?;
        let (source, to) = (file.to_owned(), destination.clone());
        let (path, own) = crate::music_files::blocking(move || bring(&source, &to, How::Move, free)).await?;
        let stamped = stamp(&path).map_err(|_| Error::NotFound);
        let made = path.clone();
        let saved = match stamped {
            Ok((size, modified)) => {
                let kept = Kept {
                    path,
                    how: "download",
                    from: None,
                    outside: own,
                    size,
                    modified,
                    probe: Some(probe),
                    provenance: Some(from),
                };
                let (viewer, title) = (viewer.clone(), download.title.clone());
                self.db
                    .write(move |tx| {
                        taking(tx, &viewer, on)?;
                        let id = record(tx, on, library, kind, &title, &kept)?;
                        let done = "UPDATE special_downloads SET state = 'done', special_id = ?2, got = ?3, size = ?3
                            WHERE id = ?1 AND state = 'running'";
                        // Paused or taken out meanwhile: nothing is kept.
                        if tx.execute(done, params![queued, id, kept.size])? == 0 {
                            return Err(Error::Conflict("The download was stopped.".into()));
                        }
                        Ok(id)
                    })
                    .await
            }
            Err(e) => Err(e),
        };
        match saved {
            Ok(id) => {
                self.core.tell(wms_core::Change::Items { library });
                Ok(id)
            }
            Err(e) => {
                // Back where it came from.
                if fs::rename(&made, file).is_err() {
                    let _ = fs::copy(&made, file);
                    let _ = fs::remove_file(&made);
                }
                Err(e)
            }
        }
    }

    /// Starts taking a file from a device. The server chooses its name; only the ending is the sender's, and only one
    /// of a video, a sound or a picture.
    pub async fn begin_special_upload(
        &self,
        viewer: &Viewer,
        on: i64,
        kind: &str,
        sent_name: &str,
        free: fn(&Path) -> Option<u64>,
    ) -> Result<SpecialUpload, Error> {
        only_admins(viewer)?;
        let ending = sent_name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        let plain = (1..=8).contains(&ending.len()) && ending.bytes().all(|b| b.is_ascii_alphanumeric());
        if !plain || !is_special_file(&format!("a.{ending}")) {
            return Err(Error::invalid("name", "Send a video, sound or picture file."));
        }
        let kind = special_kind(kind);
        let (_, destination) = self.destination(viewer, on, kind).await?;
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).map_err(|_| Error::Conflict("The server has no random numbers.".into()))?;
        let random: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{kind}-{random}.{ending}");
        crate::music_files::blocking(move || {
            let cant = |_: std::io::Error| Error::Conflict("The server can't write the file.".into());
            let (folder, own) = destination.open().map_err(cant)?;
            if free(&folder).is_some_and(|free| free <= FREE_FLOOR) {
                return Err(Error::Conflict("The disk is nearly full.".into()));
            }
            let (file, part) = part_in(&folder).map_err(cant)?;
            let file = tokio::fs::File::from_std(file);
            Ok(SpecialUpload { file, part, folder, own, name, on, written: 0, looked: 0, free })
        })
        .await
    }

    /// Keeps a whole upload that passed the media check, under the title typed for it (else the name it came with).
    pub async fn keep_upload(
        &self,
        viewer: &Viewer,
        upload: SpecialUpload,
        kind: &str,
        title: &str,
        probe: Option<MediaInfo>,
    ) -> Result<i64, Error> {
        only_admins(viewer)?;
        let SpecialUpload { file, part, folder, own, name, on, .. } = upload;
        let cant = |_: std::io::Error| Error::Conflict("The server can't write the file.".into());
        file.sync_all().await.map_err(cant)?;
        drop(file.into_std().await); // Windows moves no file that is open
        check_picture(&part, &name)?;
        let path = keep_as(part, &folder, &name).map_err(cant)?;
        let (size, modified) = stamp(&path).map_err(cant)?;
        let (viewer, kind, title) = (viewer.clone(), special_kind(kind), title.to_owned());
        let made = path.clone();
        let kept = Kept { path, how: "upload", from: None, outside: own, size, modified, probe, provenance: None };
        let saved = self
            .db
            .write(move |tx| {
                let library = taking(tx, &viewer, on)?.0;
                record(tx, on, library, kind, &title, &kept).map(|id| (id, library))
            })
            .await;
        match saved {
            Ok((id, library)) => {
                self.core.tell(wms_core::Change::Items { library });
                Ok(id)
            }
            Err(e) => {
                let _ = fs::remove_file(made);
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_give_episodes_and_kinds() {
        assert_eq!(numbered("Show S01E02 interview.mkv"), Some((1, 2)));
        assert_eq!(numbered("s3e11.mkv"), Some((3, 11)));
        assert_eq!(numbered("Glasses 2.mkv"), None);
        let roots = [PathBuf::from("/m")];
        assert_eq!(kind_from(Path::new("/m/Trailers/a.mkv"), &roots), "trailer");
        assert_eq!(kind_from(Path::new("/m/The making of it.mkv"), &roots), "featurette");
        assert_eq!(kind_from(Path::new("/m/cast commentary.flac"), &roots), "commentary");
        assert_eq!(kind_from(Path::new("/m/still.jpg"), &roots), "gallery");
        assert_eq!(kind_from(Path::new("/m/a.mkv"), &roots), "other");
        assert_eq!(special_kind("nonsense"), "other");
        assert!(!is_special_file("a.svg") && !is_special_file("a.exe") && !is_special_file(".a.mkv"));
    }
}
