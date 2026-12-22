// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The metadata checks: library folders, titles whose files have gone, artwork, matches, duplicates, and the NFO and
//! metadata files beside the media.
//!
//! The library folders are read from the real schema. The tables of titles, artwork and matches belong to the
//! metadata area, which isn't built yet, so those checks go through [`MetadataSource`]: the metadata area implements
//! it over its tables, and until then [`NoMetadata`] says there is nothing to look at.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use regex_lite::Regex;
use wms_db::rusqlite::{Connection, Transaction};

use wms_words::counted;

use super::{
    Area, Check, DoctorEnv, FixContext, FixData, FixError, Issue, Safety, Severity, data::open_write, env::OpenError,
    not_checked, number, safety::older_than, size_words,
};

/// One title, as the checks need it.
#[derive(Debug, Clone)]
pub struct ItemRow {
    /// A key the source understands, to hand back for a fix.
    pub key: String,
    /// The library it's in.
    pub library: i64,
    /// What kind it is: "video", "radio" and so on.
    pub kind: String,
    /// Where its file is, or its web address.
    pub path: String,
    /// It's already hidden because its file went.
    pub missing: bool,
}

/// A picture a title points at in the artwork cache.
#[derive(Debug, Clone)]
pub struct ArtRef {
    /// A key the source understands.
    pub key: String,
    /// The picture's file name in the artwork folder.
    pub name: String,
}

/// A title matched to an online source.
#[derive(Debug, Clone)]
pub struct MatchRow {
    /// A key the source understands.
    pub key: String,
    /// The title.
    pub title: String,
    /// The source, such as "tmdb".
    pub provider: String,
    /// The id there.
    pub provider_id: String,
}

/// What listing twice looks like.
#[derive(Debug, Clone, Default)]
pub struct DuplicateSet {
    /// Entries that name the same place as an older one: the key to keep, the key to merge in, and a file name.
    pub same: Vec<(String, String, String)>,
    /// File names that are in two libraries.
    pub overlap: Vec<String>,
    /// Show names listed twice in one library.
    pub shows: Vec<String>,
}

/// Where the metadata area's data is read and fixed. Every method has a default that finds nothing, so a source
/// only implements what it has. A fix gets the transaction the doctor opened and the keys the source gave out.
pub trait MetadataSource: Send + Sync {
    /// The source has its tables in this database.
    fn available(&self, _db: &Connection) -> bool {
        false
    }
    /// Goes through every title, until `each` answers `false`.
    fn for_each_item(&self, _db: &Connection, _each: &mut dyn FnMut(ItemRow) -> bool) -> Result<(), String> {
        Ok(())
    }
    /// Hides titles whose files went, until they come back.
    fn set_missing(&self, _tx: &Transaction, _keys: &[String]) -> Result<(), String> {
        Ok(())
    }
    /// Every reference to a picture in the artwork cache.
    fn art_refs(&self, _db: &Connection) -> Result<Vec<ArtRef>, String> {
        Ok(vec![])
    }
    /// Clears references to pictures that have gone.
    fn clear_art_refs(&self, _tx: &Transaction, _keys: &[String]) -> Result<(), String> {
        Ok(())
    }
    /// The name of every cached picture anything refers to, anywhere. On any error the answer is an error: a list
    /// that may be short would make used pictures look unused.
    fn used_artwork(&self, _db: &Connection) -> Result<HashSet<String>, String> {
        Ok(HashSet::new())
    }
    /// Every title with a match.
    fn matches(&self, _db: &Connection) -> Result<Vec<MatchRow>, String> {
        Ok(vec![])
    }
    /// Forgets broken matches, so the next scan looks the titles up afresh.
    fn forget_matches(&self, _tx: &Transaction, _keys: &[String]) -> Result<(), String> {
        Ok(())
    }
    /// What is listed twice.
    fn duplicates(&self, _db: &Connection) -> Result<DuplicateSet, String> {
        Ok(DuplicateSet::default())
    }
    /// Merges entries: watch progress and episodes move to the first key, and the second goes.
    fn merge_duplicates(&self, _tx: &Transaction, _pairs: &[(String, String)]) -> Result<(), String> {
        Ok(())
    }
    /// What is wrong with the files in the metadata folder, one line each with its file and line.
    fn folder_problems(&self, _dir: &Path) -> Vec<String> {
        vec![]
    }
}

/// The source for a build without the metadata area: nothing to look at.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoMetadata;

impl MetadataSource for NoMetadata {}

pub(super) fn checks() -> Vec<Check> {
    vec![
        Check {
            id: "library-folders",
            area: Area::Metadata,
            title: "Can every library folder be reached?",
            run: check_library_roots,
            fix: None,
        },
        Check {
            id: "missing-files",
            area: Area::Metadata,
            title: "Are there titles whose files have gone?",
            run: check_missing_files,
            fix: Some(fix_missing_files),
        },
        Check {
            id: "artwork-refs",
            area: Area::Metadata,
            title: "Does every title's artwork still exist?",
            run: check_art_refs,
            fix: Some(fix_art_refs),
        },
        Check {
            id: "artwork-orphans",
            area: Area::Metadata,
            title: "Is there artwork nothing uses?",
            run: check_art_orphans,
            fix: Some(fix_art_orphans),
        },
        Check {
            id: "matches",
            area: Area::Metadata,
            title: "Are the matches to online sources well formed?",
            run: check_matches,
            fix: Some(fix_matches),
        },
        Check {
            id: "duplicates",
            area: Area::Metadata,
            title: "Is anything listed twice?",
            run: check_duplicates,
            fix: Some(fix_duplicates),
        },
        Check {
            id: "nfo-files",
            area: Area::Metadata,
            title: "Can the NFO and metadata files beside your media be read?",
            run: check_sidecars,
            fix: None,
        },
        Check {
            id: "metadata-files",
            area: Area::Metadata,
            title: "Can the files in your metadata folder be used?",
            run: check_meta_files,
            fix: None,
        },
    ]
}

/// Runs a metadata check on the database, or says what to say instead. There being no database is no finding, and a
/// damaged one is the data check's to report: reading through it could say anything, so nothing is concluded.
fn with_meta(env: &DoctorEnv, what: &str, needs_source: bool, f: impl FnOnce(&Connection) -> Vec<Issue>) -> Vec<Issue> {
    let key = format!("meta:{}", what.trim_start_matches("Not checked: "));
    if let Some(why) = env.damaged() {
        // "no database yet" is a new install, which is nothing to wait for.
        if why == "there's no database yet" {
            return vec![];
        }
        return not_checked(&key, what, "The database is damaged, so this waits until that's fixed.");
    }
    match env.with_read(|c| if needs_source && !env.metadata.available(c) { vec![] } else { f(c) }) {
        Ok(issues) => issues,
        Err(OpenError::NoDatabase) => vec![],
        Err(OpenError::Failed(_)) => {
            not_checked(&key, what, "The database can't be opened, so this waits until that's fixed.")
        }
    }
}

// --------------------------------------------------------------- library folders

/// A folder of a library.
#[derive(Debug, Clone)]
pub(super) struct LibRoot {
    pub library: i64,
    pub name: String,
    pub path: String,
}

pub(super) fn library_roots(c: &Connection) -> Result<Vec<LibRoot>, wms_db::rusqlite::Error> {
    let mut stmt = c.prepare(
        "SELECT f.library_id, l.name, f.path FROM library_folders f JOIN libraries l ON l.id = f.library_id \
         ORDER BY f.library_id, f.position",
    )?;
    let rows = stmt.query_map([], |r| Ok(LibRoot { library: r.get(0)?, name: r.get(1)?, path: r.get(2)? }))?;
    rows.collect()
}

/// A folder that can't be reached, or is empty. An unmounted drive often looks like an empty folder, so scans treat
/// it the same way, and so does this.
fn root_away(p: &str) -> Option<&'static str> {
    match fs::read_dir(p) {
        Err(_) => Some("can't be reached"),
        Ok(mut entries) => entries.next().is_none().then_some("is empty"),
    }
}

fn check_library_roots(env: &DoctorEnv) -> Vec<Issue> {
    with_meta(env, "Not checked: library folders", false, |c| {
        let roots = match library_roots(c) {
            Ok(r) => r,
            Err(e) => {
                return not_checked(
                    "library-folders:failed",
                    "Not checked: library folders",
                    format!("The list couldn't be read: {e}."),
                );
            }
        };
        let mut out = vec![];
        for r in roots {
            let Some(why) = root_away(&r.path) else { continue };
            let mut issue = Issue::new(
                format!("library-folders:{}", hash_of(&r.path)),
                Severity::Warn,
                Safety::Manual,
                format!("A folder of “{}” {why}", r.name),
            )
            .details(vec![r.path.clone()])
            .what(format!(
                "The folder {} {why}. Its titles stay listed and nothing about them was changed, in case the drive comes back.",
                r.path
            ))
            .fix("If a drive is unplugged, plug it back in. If the folder moved, tell this program where it went.")
            .steps([
                "If it's on a drive that's away, connect the drive. Nothing else is needed.".to_string(),
                remap_step(env, &r.path),
            ]);
            issue.input = "remap".into();
            out.push(issue);
        }
        out
    })
}

fn remap_step(env: &DoctorEnv, path: &str) -> String {
    if env.in_server {
        "If it moved, say where it went, with the button below.".into()
    } else {
        format!(
            "If it moved: wittymediaserver doctor remap --from \"{path}\" --to \"<the new folder>\" --fix, or use Moved a drive? in Settings, Repair."
        )
    }
}

/// A short stable word for a path, for keys.
fn hash_of(s: &str) -> String {
    // FNV-1a: the same path gets the same key on every run and every platform.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{:012x}", h & 0xffff_ffff_ffff)
}

// --------------------------------------------------------------- missing files

const MISSING_STAT_LIMIT: usize = 200_000;
const MISSING_TIME_LIMIT: Duration = Duration::from_secs(120);

/// The file an item's path names, if it names one: podcast episodes live at web addresses, stations and game PCs have
/// no file, and a CD's tracks share their image.
pub(super) fn item_file(path: &str, kind: &str) -> Option<PathBuf> {
    if kind == "radio" || path.contains("://") {
        return None;
    }
    let path = path.split("#track=").next().unwrap_or(path);
    Path::new(path).is_absolute().then(|| PathBuf::from(path))
}

fn under_root(p: &Path, roots: &[String]) -> bool {
    roots.iter().any(|r| p.starts_with(r))
}

fn roots_here(c: &Connection) -> Result<HashMap<i64, Vec<String>>, wms_db::rusqlite::Error> {
    let mut here: HashMap<i64, Vec<String>> = HashMap::new();
    for r in library_roots(c)? {
        if root_away(&r.path).is_none() {
            here.entry(r.library).or_default().push(r.path);
        }
    }
    Ok(here)
}

fn check_missing_files(env: &DoctorEnv) -> Vec<Issue> {
    with_meta(env, "Not checked: files of titles", true, |c| {
        let failed = |e: String| {
            not_checked(
                "missing-files:failed",
                "Not checked: files of titles",
                format!("The list couldn't be read: {e}."),
            )
        };
        let here = match roots_here(c) {
            Ok(h) => h,
            Err(e) => return failed(e.to_string()),
        };
        let deadline = Instant::now() + MISSING_TIME_LIMIT;
        let (mut keys, mut names, mut seen, mut stopped) = (vec![], vec![], 0usize, false);
        let walked = env.metadata.for_each_item(c, &mut |item| {
            if item.missing {
                return true;
            }
            let Some(file) = item_file(&item.path, &item.kind) else { return true };
            if !under_root(&file, here.get(&item.library).map_or(&[][..], Vec::as_slice)) {
                return true; // a folder that's away decides nothing about what's in it
            }
            seen += 1;
            if seen > MISSING_STAT_LIMIT || Instant::now() > deadline {
                stopped = true;
                return false;
            }
            if matches!(fs::metadata(&file), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                keys.push(item.key);
                names.push(file.file_name().unwrap_or_default().to_string_lossy().into_owned());
            }
            true
        });
        if let Err(e) = walked {
            return failed(e);
        }
        if keys.is_empty() {
            if stopped {
                return not_checked(
                    "missing-files:partial",
                    "Not checked: every title's file",
                    format!(
                        "It looked at {seen} files and stopped there, to keep from running for too long. Nothing it looked at has gone."
                    ),
                );
            }
            return vec![];
        }
        vec![
            Issue::new("missing-files", Severity::Warn, Safety::Safe, "Some titles' files have gone")
                .count(keys.len())
                .names(names)
                .what(counted("{count} title has a file that aren't in a folder that is there.", "{count} titles have files that aren't in a folder that is there.", number(keys.len())))
                .fix("Hides them, as a scan would. Nothing is deleted: they come back with everything known about them if the files return.")
                .data(FixData::Keys(keys)),
        ]
    })
}

fn write_with(env: &DoctorEnv, work: impl FnOnce(&Transaction) -> Result<(), String>) -> Result<(), FixError> {
    let mut c = open_write(env)?;
    let tx = c.transaction()?;
    work(&tx).map_err(FixError::Said)?;
    tx.commit()?;
    Ok(())
}

fn fix_missing_files(env: &DoctorEnv, issue: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let FixData::Keys(keys) = &issue.data else { return Err(FixError::said("run the check again first")) };
    write_with(env, |tx| env.metadata.set_missing(tx, keys))?;
    Ok(counted(
        "{count} title was hidden until the files come back.",
        "{count} titles were hidden until the files come back.",
        number(keys.len()),
    ))
}

// --------------------------------------------------------------- artwork that has gone

fn check_art_refs(env: &DoctorEnv) -> Vec<Issue> {
    with_meta(env, "Not checked: artwork of titles", true, |c| {
        let refs = match env.metadata.art_refs(c) {
            Ok(r) => r,
            Err(e) => {
                return not_checked(
                    "artwork-refs:failed",
                    "Not checked: artwork of titles",
                    format!("The list couldn't be read: {e}."),
                );
            }
        };
        let mut gone = vec![];
        let mut names = vec![];
        for r in &refs {
            if r.name.is_empty() || Path::new(&r.name).file_name().is_none_or(|n| n != r.name.as_str()) {
                continue;
            }
            if matches!(fs::metadata(env.images.join(&r.name)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                gone.push(r.key.clone());
                names.push(r.name.clone());
            }
        }
        if gone.is_empty() {
            return vec![];
        }
        // Everything gone at once is a folder that's away, or the wrong one, not lost pictures.
        if refs.len() >= 20 && gone.len() == refs.len() {
            return vec![
                Issue::new("artwork-refs:folder", Severity::Problem, Safety::Manual, "None of your artwork can be found")
                    .count(gone.len())
                    .what(format!(
                        "All {} pictures the database knows are missing from {}, so the folder is probably away or the setting is wrong. Nothing was changed.",
                        refs.len(),
                        env.images.display()
                    ))
                    .fix("Check the artwork folder.")
                    .steps([
                        format!("Check that the drive holding {} is there.", env.images.display()),
                        "Run wittymediaserver config path to see which folder is in use.".to_string(),
                        "Run this check again. If the pictures really are gone, a refresh of each library fetches them again.".to_string(),
                    ]),
            ];
        }
        vec![
            Issue::new("artwork-refs", Severity::Warn, Safety::Safe, "Some titles point at artwork that has gone")
                .count(gone.len())
                .names(names)
                .what(counted("{count} picture is missing from the artwork folder, so those titles show a blank.", "{count} pictures are missing from the artwork folder, so those titles show a blank.", number(gone.len())))
                .fix("Clears the broken reference, so the next refresh or scan fetches a new picture. Nothing that exists is touched.")
                .data(FixData::Keys(gone)),
        ]
    })
}

fn fix_art_refs(env: &DoctorEnv, issue: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let FixData::Keys(keys) = &issue.data else { return Err(FixError::said("run the check again first")) };
    write_with(env, |tx| env.metadata.clear_art_refs(tx, keys))?;
    Ok(counted(
        "{count} broken reference was cleared. A refresh fetches new pictures.",
        "{count} broken references were cleared. A refresh fetches new pictures.",
        number(keys.len()),
    ))
}

// --------------------------------------------------------------- artwork nothing uses

const ORPHAN_AGE: Duration = Duration::from_secs(24 * 3600);

/// Only pictures named for what they are, that nothing but a reference can reach: an upload, a title's cover, and a
/// frame from its video. The rest are left alone: `r-` files are kept by web address, and the thumbnails are small
/// copies named by what they're copied from, made again as needed. Other folders aren't looked in.
fn check_art_orphans(env: &DoctorEnv) -> Vec<Issue> {
    with_meta(env, "Not checked: unused artwork", true, |c| {
        let Ok(entries) = fs::read_dir(&env.images) else { return vec![] };
        let used = match env.metadata.used_artwork(c) {
            Ok(u) => u,
            Err(e) => {
                return not_checked(
                    "artwork-orphans:failed",
                    "Not checked: unused artwork",
                    format!("The list couldn't be read: {e}."),
                );
            }
        };
        let Ok(orphanable) = Regex::new(r"^(up|agent|a|b|cd|thumb|game)-[0-9a-zA-Z_-]+\.(jpg|jpeg|png|webp|gif)$")
        else {
            return vec![];
        };
        let (mut files, mut names, mut size) = (vec![], vec![], 0u64);
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(meta) = e.metadata() else { continue };
            // A new one may be in use, with its row on the way.
            if !meta.is_file()
                || !orphanable.is_match(&name)
                || used.contains(&name)
                || !older_than(&e.path(), ORPHAN_AGE)
            {
                continue;
            }
            size += meta.len();
            files.push(e.path());
            names.push(name);
        }
        if files.is_empty() {
            return vec![];
        }
        vec![
            Issue::new("artwork-orphans", Severity::Info, Safety::Safe, "Artwork nothing uses")
                .count(files.len())
                .names(names)
                .what(format!(
                    "{} · {}",
                    counted(
                        "{count} picture belonging to no title is in the artwork folder.",
                        "{count} pictures belonging to no title are in the artwork folder.",
                        number(files.len()),
                    ),
                    size_words(size)
                ))
                .fix("Moves them to the safety copy, which is removed in time. You can't tell they've gone.")
                .data(FixData::Paths(files)),
        ]
    })
}

fn fix_art_orphans(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    let FixData::Paths(files) = &issue.data else { return Err(FixError::said("run the check again first")) };
    for p in files {
        ctx.remove(env, p)?;
    }
    Ok(counted(
        "{count} unused picture was moved to the safety copy.",
        "{count} unused pictures were moved to the safety copy.",
        number(files.len()),
    ))
}

// --------------------------------------------------------------- broken matches

fn match_shape(provider: &str) -> Option<Regex> {
    let pattern = match provider {
        "tmdb" | "tmdb-tv" | "tvmaze" | "anilist" => r"^\d+$",
        "tvdb" => r"^(?:series-|movie-)?\d+$",
        "imdb" => r"^tt\d+$",
        "wikidata" => r"^Q\d+$",
        _ => return None,
    };
    Regex::new(pattern).ok()
}

fn check_matches(env: &DoctorEnv) -> Vec<Issue> {
    with_meta(env, "Not checked: matches", true, |c| {
        let rows = match env.metadata.matches(c) {
            Ok(r) => r,
            Err(e) => {
                return not_checked(
                    "matches:failed",
                    "Not checked: matches",
                    format!("The list couldn't be read: {e}."),
                );
            }
        };
        let (mut bad, mut lines) = (vec![], vec![]);
        for m in rows {
            if m.provider.is_empty() && m.provider_id.is_empty() {
                continue;
            }
            let shape = match_shape(&m.provider);
            let why = if m.provider.is_empty() {
                "an id with no source".to_string()
            } else if shape.is_some() && m.provider_id.is_empty() {
                format!("{} with no id", m.provider)
            } else if shape.is_some_and(|re| !re.is_match(&m.provider_id)) {
                format!("{} id “{}” isn't one", m.provider, m.provider_id)
            } else {
                continue;
            };
            bad.push(m.key);
            lines.push(format!("{}: {why}", m.title));
        }
        if bad.is_empty() {
            return vec![];
        }
        vec![
            Issue::new("matches", Severity::Warn, Safety::Careful, "Some matches are broken")
                .count(bad.len())
                .details(lines)
                .what(counted("{count} title is matched to something that can't exist, so looking them up fails.", "{count} titles are matched to something that can't exist, so looking them up fails.", number(bad.len())))
                .fix("Forgets the broken match, so the next scan or refresh looks the title up afresh. What you typed and locked stays.")
                .data(FixData::Keys(bad)),
        ]
    })
}

fn fix_matches(env: &DoctorEnv, issue: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let FixData::Keys(keys) = &issue.data else { return Err(FixError::said("run the check again first")) };
    write_with(env, |tx| env.metadata.forget_matches(tx, keys))?;
    Ok(counted("{count} broken match was forgotten.", "{count} broken matches were forgotten.", number(keys.len())))
}

// --------------------------------------------------------------- listed twice

fn check_duplicates(env: &DoctorEnv) -> Vec<Issue> {
    with_meta(env, "Not checked: duplicates", true, |c| {
        let set = match env.metadata.duplicates(c) {
            Ok(s) => s,
            Err(e) => {
                return not_checked(
                    "duplicates:failed",
                    "Not checked: duplicates",
                    format!("The list couldn't be read: {e}."),
                );
            }
        };
        let mut out = vec![];
        if !set.same.is_empty() {
            let n = set.same.len();
            let names = set.same.iter().map(|s| s.2.clone()).collect();
            let pairs: Vec<String> = set.same.iter().flat_map(|s| [s.0.clone(), s.1.clone()]).collect();
            out.push(
                Issue::new("duplicates:same", Severity::Warn, Safety::Careful, "The same file or show is listed twice")
                    .count(n)
                    .names(names)
                    .what(counted(
                        "{count} entry names the same place as another one in the same library.",
                        "{count} entries name the same place as another one in the same library.",
                        number(n),
                    ))
                    .fix("Merges them: watch progress and episodes move to the older entry, and the second one goes.")
                    .data(FixData::Keys(pairs)),
            );
        }
        // A file in two libraries: often overlapping folders, and sometimes on purpose.
        if !set.overlap.is_empty() {
            out.push(
                Issue::new("duplicates:libraries", Severity::Info, Safety::Manual, "Some files are in two libraries")
                    .count(set.overlap.len())
                    .names(set.overlap.clone())
                    .what("Two libraries include the same files, which usually means their folders overlap. It can be on purpose.")
                    .fix("If it isn't on purpose, take the overlapping folder out of one library.")
                    .steps([
                        "Open Settings, Libraries, and compare the folders of each library.",
                        "Remove the folder that's inside another, then scan.",
                    ]),
            );
        }
        // The same show in two folders: they could be parts of one show, or two different shows with a name in
        // common. Only a person can say.
        if !set.shows.is_empty() {
            out.push(
                Issue::new("duplicates:shows", Severity::Warn, Safety::Manual, "A show is listed twice under one name")
                    .count(set.shows.len())
                    .details(set.shows.clone())
                    .what("Two folders in one library have the same name and year. They could be parts of one show or two different shows, so nothing is merged by itself.")
                    .fix("Put the episodes in one folder and scan, or tell them apart in their folder names.")
                    .steps([
                        "Move the episodes into one show folder, or add the year or an id to the folder name, such as My Show (2004) [tvdb-12345].",
                        "Scan the library.",
                    ]),
            );
        }
        out
    })
}

fn fix_duplicates(env: &DoctorEnv, issue: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let FixData::Keys(flat) = &issue.data else { return Err(FixError::said("run the check again first")) };
    let pairs: Vec<(String, String)> =
        flat.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].clone(), c[1].clone())).collect();
    write_with(env, |tx| env.metadata.merge_duplicates(tx, &pairs))?;
    Ok(counted("{count} duplicate was merged.", "{count} duplicates were merged.", number(pairs.len())))
}

// --------------------------------------------------------------- NFO and sidecar files

const SIDECAR_SIZE_LIMIT: u64 = 4 << 20;
const SIDECAR_TIME_LIMIT: Duration = Duration::from_secs(90);
const SIDECAR_FILE_LIMIT: usize = 50_000;

/// Says what's wrong with an NFO, and on which line. It reads a file the way the scanner does: anything after the
/// last closing tag is ignored, because NFOs often end with a web address. A file that isn't XML at all and holds only
/// an address is legal too.
fn xml_problem(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "it's empty".into();
    }
    if !trimmed.starts_with('<') {
        if trimmed.contains("://") && !trimmed.contains('\n') {
            return String::new(); // a bare link, a format of its own
        }
        return "line 1: it doesn't start with an XML tag".into();
    }
    let mut body: &str = &text;
    if let Some(i) = body.rfind("</")
        && let Some(j) = body[i..].find('>')
    {
        body = &body[..i + j + 1];
    }
    xml_walk(body).err().unwrap_or_default()
}

fn xml_walk(text: &str) -> Result<(), String> {
    let b = text.as_bytes();
    let mut stack: Vec<String> = vec![];
    let (mut i, mut line) = (0usize, 1usize);
    let fail = |line: usize, msg: String| Err(format!("line {line}: {msg}"));
    while i < b.len() {
        match b[i] {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'&' => {
                let rest = &text[i + 1..];
                let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).unwrap_or(rest.len());
                let name = &rest[..end];
                let ok = rest[end..].starts_with(';')
                    && (matches!(name, "amp" | "lt" | "gt" | "quot" | "apos")
                        || name
                            .strip_prefix("#x")
                            .is_some_and(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit()))
                        || name
                            .strip_prefix('#')
                            .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())));
                if !ok {
                    return fail(
                        line,
                        format!(
                            "invalid character entity &{name}{}",
                            if rest[end..].starts_with(';') { ";" } else { " (no semicolon)" }
                        ),
                    );
                }
                i += 1 + end + 1;
            }
            b'<' => {
                let rest = &text[i..];
                if rest.starts_with("<!--") {
                    let Some(e) = rest.find("-->") else { return fail(line, "unexpected EOF".into()) };
                    line += rest[..e].matches('\n').count();
                    i += e + 3;
                } else if rest.starts_with("<![CDATA[") {
                    let Some(e) = rest.find("]]>") else { return fail(line, "unexpected EOF".into()) };
                    line += rest[..e].matches('\n').count();
                    i += e + 3;
                } else if rest.starts_with("<?") || rest.starts_with("<!") {
                    let Some(e) = rest.find('>') else { return fail(line, "unexpected EOF".into()) };
                    line += rest[..e].matches('\n').count();
                    i += e + 1;
                } else if let Some(close) = rest.strip_prefix("</") {
                    let Some(e) = close.find('>') else { return fail(line, "unexpected EOF".into()) };
                    let name = close[..e].trim();
                    match stack.pop() {
                        None => return fail(line, format!("unexpected end element </{name}>")),
                        Some(open) if open != name => {
                            return fail(line, format!("element <{open}> closed by </{name}>"));
                        }
                        Some(_) => {}
                    }
                    line += close[..e].matches('\n').count();
                    i += e + 3;
                } else {
                    // A start tag: its name, then attributes with quoted values, to the closing >.
                    let (mut j, mut quote) = (1usize, None::<u8>);
                    let rb = rest.as_bytes();
                    while j < rb.len() {
                        match (quote, rb[j]) {
                            (Some(q), c) if c == q => quote = None,
                            (None, b'"' | b'\'') => quote = Some(rb[j]),
                            (None, b'<') => return fail(line, "unescaped < inside element".into()),
                            (None, b'>') => break,
                            _ => {}
                        }
                        j += 1;
                    }
                    if j >= rb.len() {
                        return fail(line, "unexpected EOF".into());
                    }
                    let inner = &rest[1..j];
                    let name: String = inner.chars().take_while(|c| !c.is_whitespace() && *c != '/').collect();
                    if name.is_empty() {
                        return fail(line, "expected element name after <".into());
                    }
                    if !inner.ends_with('/') {
                        stack.push(name);
                    }
                    line += inner.matches('\n').count();
                    i += j + 1;
                }
            }
            _ => i += 1,
        }
    }
    match stack.pop() {
        Some(open) => fail(line, format!("unexpected EOF: element <{open}> was never closed")),
        None => Ok(()),
    }
}

/// Says what's wrong with a metadata file, and on which line.
fn json_problem(bytes: &[u8]) -> String {
    match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(serde_json::Value::Object(_)) => String::new(),
        Ok(_) => "line 1: the file has to be one { } object".into(),
        Err(e) => format!("line {}: {e}", e.line()),
    }
}

/// Says what's wrong with an NFO or metadata file's contents, or an empty word when a scan can use it. Library health
/// reads files with it too.
pub fn sidecar_problem(path: &str, bytes: &[u8]) -> String {
    if path.to_lowercase().ends_with(".json") { json_problem(bytes) } else { xml_problem(bytes) }
}

fn check_sidecars(env: &DoctorEnv) -> Vec<Issue> {
    with_meta(env, "Not checked: NFO files", true, |c| {
        let here = match roots_here(c) {
            Ok(h) => h,
            Err(e) => {
                return not_checked(
                    "nfo-files:failed",
                    "Not checked: NFO files",
                    format!("The list couldn't be read: {e}."),
                );
            }
        };
        let deadline = Instant::now() + SIDECAR_TIME_LIMIT;
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let seen_count = std::cell::Cell::new(0usize);
        let mut bad: Vec<String> = vec![];
        let mut look = |p: PathBuf| {
            if !seen.insert(p.clone()) {
                return;
            }
            seen_count.set(seen_count.get() + 1);
            let Ok(meta) = fs::metadata(&p) else { return };
            if meta.is_dir() {
                return;
            }
            if meta.len() > SIDECAR_SIZE_LIMIT {
                bad.push(format!("{}: it's too big to be a metadata file, and would be ignored", p.display()));
                return;
            }
            let Ok(bytes) = fs::read(&p) else { return };
            let why = sidecar_problem(&p.to_string_lossy(), &bytes);
            if !why.is_empty() {
                bad.push(format!("{}: {why}", p.display()));
            }
        };
        let walked = env.metadata.for_each_item(c, &mut |item| {
            if item.missing {
                return true;
            }
            let Some(file) = item_file(&item.path, &item.kind) else { return true };
            if !under_root(&file, here.get(&item.library).map_or(&[][..], Vec::as_slice)) {
                return true;
            }
            if seen_count.get() > SIDECAR_FILE_LIMIT || Instant::now() > deadline {
                return false;
            }
            let dir = file.parent().unwrap_or(Path::new("")).to_path_buf();
            let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let mut with_ext = file.clone().into_os_string();
            with_ext.push(".metadata.json");
            look(dir.join(format!("{stem}.nfo")));
            look(dir.join(format!("{stem}.metadata.json")));
            look(PathBuf::from(with_ext));
            look(dir.join("movie.nfo"));
            look(dir.join("tvshow.nfo"));
            if let Some(up) = dir.parent() {
                look(up.join("tvshow.nfo"));
            }
            true
        });
        if let Err(e) = walked {
            return not_checked(
                "nfo-files:failed",
                "Not checked: NFO files",
                format!("The list couldn't be read: {e}."),
            );
        }
        if bad.is_empty() {
            return vec![];
        }
        vec![
            Issue::new("nfo-files", Severity::Warn, Safety::Manual, "Some NFO or metadata files can't be read")
                .count(bad.len())
                .details(bad.clone())
                .what(counted("{count} file beside your media has a mistake, so it's ignored. These are your own files, and nothing here changes them.", "{count} files beside your media have mistakes, so they're ignored. These are your own files, and nothing here changes them.", number(bad.len())))
                .fix("Open the file and fix the line named.")
                .steps([
                    "Open the file in a text editor and go to the line named. Most often it's a stray & (write &amp;) or a tag that was never closed.",
                    "Or delete the file, and with saving beside media on, the server writes a new one at the next scan.",
                    "Then scan the library. The guide in Help, Where details come from, has examples.",
                ]),
        ]
    })
}

// --------------------------------------------------------------- the metadata folder

/// Reads the folder of text files for fixing titles by hand, if someone has made it. A person has to fix these: the
/// doctor only says which file and which line.
fn check_meta_files(env: &DoctorEnv) -> Vec<Issue> {
    let root = env.data.join("metadata");
    if !root.is_dir() {
        return vec![];
    }
    let problems = env.metadata.folder_problems(&root);
    if problems.is_empty() {
        return vec![];
    }
    let n = problems.len();
    let mut details = problems;
    let more = n.saturating_sub(50);
    details.truncate(50);
    let mut issue = Issue::new("metadata-files:problems", Severity::Warn, Safety::Manual, "Some of your metadata files can't be used")
        .count(n)
        .details(details)
        .what("These files in the metadata folder have mistakes, so they're left out when you apply the folder. Everything else carries on as usual.")
        .fix("Open each file in a text editor and put right the line it names. Settings, Repair, Metadata files shows them too, and has examples.")
        .steps([
            "Open the file named below in any text editor.",
            "Go to the line it says. A missing comma or quotation mark is the usual cause.",
            "Save it, and check again.",
        ]);
    issue.more = more;
    vec![issue]
}
