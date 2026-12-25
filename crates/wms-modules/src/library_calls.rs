// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules read and change in the library through the Host API: titles and their files and pictures, what people
//! watched, and the libraries a module holds. A module holds the libraries it makes: only it fills, renames or
//! removes them. The rules are here; the server does the work, through [`Catalogue`].

use std::{
    collections::{BTreeMap, BTreeSet},
    io::SeekFrom,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError},
};
use wms_media::places::{Found as Place, Patches};

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use witty_api::{
    Problem,
    host::{
        HistoryPut, Item, ItemFacet, ItemFacetValue, ItemFacets, ItemPage, ItemPatch, ItemPatchKind, ItemWatched,
        Library, LibraryEntry, LibraryItemId, LibraryNew, ListFacetsParams, ListItemsParams, PictureMade, RatingValue,
    },
};

use crate::{
    Inner, Modules,
    data::Failed,
    host::Call,
    server_calls::{Answer, account},
    transcode::{Found, relative},
};

/// The most libraries a module holds.
const MOST_LIBRARIES: i64 = 100;

/// The most items a held library has.
const MOST_ITEMS: usize = 20_000;

/// The most fields modules keep in one item.
const MOST_FIELDS: usize = 256;

/// The largest picture a module gives, in bytes.
const MOST_PICTURE: usize = 2 << 20;

/// The most ids or people named in one call.
const MOST_IDS: usize = 500;
const MOST_PEOPLE: usize = 50;

/// The pictures an item has, as modules name them.
const PICTURES: [&str; 4] = ["poster", "backdrop", "logo", "thumbnail"];

/// The most a `Range` of `readItemFile` gives, in bytes. The answer says which part it is, and a module asks on from there.
const MOST_RANGE: u64 = 4 << 20;

/// How much of a file is held in memory while it's sent.
const CHUNK: usize = 64 << 10;

/// What a module may have items put in order by. The same ones go by title, and one without the value comes last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    /// From A.
    Title,
    /// From the oldest.
    Added,
    /// From the oldest.
    Year,
    /// From the lowest.
    Score,
}

impl SortBy {
    fn from_word(word: &str) -> Option<SortBy> {
        Some(match word {
            "title" => SortBy::Title,
            "added" => SortBy::Added,
            "year" => SortBy::Year,
            "score" => SortBy::Score,
            _ => return None,
        })
    }
}

/// Which items a module asks for.
#[derive(Debug, Clone, Default)]
pub struct ItemsAsked {
    /// Only what this person may see. None: what the module itself may, which is everything.
    pub person: Option<i64>,
    /// Only this library.
    pub library: Option<String>,
    /// Only this kind, as modules know it: the word of the module that claimed the item, or else the server's.
    pub kind: Option<String>,
    /// Only what is in libraries of this kind.
    pub library_kind: Option<String>,
    /// Only what has at least this score, out of 10.
    pub min_score: Option<f64>,
    /// What to put them in order by. None: the server's own order.
    pub sort: Option<SortBy>,
    /// The other way round.
    pub desc: bool,
    /// Starts after this many.
    pub skip: usize,
    /// Words to search for.
    pub words: Option<String>,
    /// Only these.
    pub ids: Option<Vec<String>>,
    /// Only those after this item.
    pub after: Option<String>,
    /// At most this many.
    pub limit: usize,
    /// With their detail.
    pub detail: bool,
    /// Only what `person` liked (1) or disliked (-1). With no person nothing fits.
    pub reaction: Option<i64>,
    /// Only what has, for each of these facets, one of its values. The names have been checked.
    pub wanted: Vec<(String, Vec<String>)>,
    /// Only the items of this module.
    pub module: Option<String>,
    /// The libraries `module` holds: what is in them is its too.
    pub held: Vec<String>,
    /// Only the items with this word of their module.
    pub module_kind: Option<String>,
    /// The modules `person` may be told of: nothing is found or counted by another one. None: every module.
    pub told_of: Option<Vec<String>>,
}

/// How many items fit, and for each facet asked for, in that order, its values with how many items have each.
pub type FacetCounts = (i64, Vec<Vec<(String, i64)>>);

/// The most facets one call may name.
const MOST_FACETS: usize = 16;

/// Whether this is a facet: a shared name, or a module's own field as `<module>.<name>`.
fn facet_name(name: &str) -> Result<(), Problem> {
    let shared = ["genre", "studio", "network", "certificate", "year", "decade", "kind", "library", "tag", "disc"];
    let field = name.split_once('.').is_some_and(|(m, f)| !m.is_empty() && !f.is_empty());
    if shared.contains(&name) || field && !name.contains(['"', '\\']) {
        return Ok(());
    }
    Err(Problem::new(400, "WM4052", "No such facet", format!("{name:?} isn't a facet"))
        .fix("Use one listFacets names (genre, year, tag, disc …), or a module's own field as <module>.<name>."))
}

/// A `where` of `listItems` and `listFacets`: a JSON object of facet names, each with a value or a list of values.
fn wanted(asked: Option<&str>) -> Result<Vec<(String, Vec<String>)>, Problem> {
    let wrong = || Problem::mismatch("where is a JSON object of facet names, each with a text or a list of texts");
    let text = |v: &Value| match v {
        Value::String(s) if !s.is_empty() => Ok(s.clone()),
        Value::Number(_) | Value::Bool(_) => Ok(v.to_string()),
        _ => Err(wrong()),
    };
    let all: BTreeMap<String, Value> = asked.map_or(Ok(BTreeMap::new()), serde_json::from_str).map_err(|_| wrong())?;
    if all.len() > MOST_FACETS {
        return Err(Problem::mismatch(format!("where names more than {MOST_FACETS} facets")));
    }
    all.into_iter()
        .map(|(name, v): (String, Value)| -> Result<(String, Vec<String>), Problem> {
            facet_name(&name)?;
            let values = match &v {
                Value::Array(all) => all.iter().map(text).collect::<Result<_, _>>()?,
                v => vec![text(v)?],
            };
            Ok((name, values))
        })
        .collect()
}

/// The reaction `listItems` filters by: it needs reactions.read and a person.
fn reaction_filter(c: &Call, value: i64) -> Result<i64, Problem> {
    if !c.capabilities.iter().any(|x| x == "reactions.read") {
        let why = "reaction needs the capability reactions.read";
        return Err(Problem::new(403, "WM2003", "The module may not do this", why)
            .fix("Ask for reactions.read in witty.json's permissions."));
    }
    if c.person.is_none() {
        return Err(no_reaction_person("the reaction filter"));
    }
    if value != 1 && value != -1 {
        return Err(bad_reaction());
    }
    Ok(value)
}

/// A reaction is for the person a call acts for.
fn no_reaction_person(what: &str) -> Problem {
    let why = format!("{what} is for the person the call acts for, and this call acts for nobody");
    Problem::new(400, "WM4050", "A reaction needs a person", why)
}

fn bad_reaction() -> Problem {
    let why = "1 likes an item, -1 dislikes it and 0 takes the reaction away";
    Problem::new(400, "WM4051", "A reaction is -1, 0 or 1", why)
        .fix("Send -1, 0 or 1 (and ask for 1 or -1 in the reaction filter).")
}

/// Where a library's files are, and whether anything may be written there.
#[derive(Debug, Clone, Default)]
pub struct LibraryPlace {
    /// Its folders.
    pub folders: Vec<String>,
    /// Nothing is ever written into them.
    pub read_only: bool,
}

/// The library as modules list and change it: the server gives one with [`Modules::set_catalogue`]. Who may do what
/// is asked here first.
pub trait Catalogue: Send + Sync + 'static {
    /// Items, in an order that stays the same from one page to the next.
    fn items(&self, asked: ItemsAsked) -> Answer<'_, Vec<Item>>;

    /// Counts these facets over the items asked for. The order and the page of `asked` mean nothing here.
    fn facets(&self, asked: ItemsAsked, by: Vec<String>) -> Answer<'_, FacetCounts>;

    /// What this person reacted to each of these items: 1, -1 or 0.
    fn reactions(&self, person: i64, items: Vec<String>) -> Answer<'_, Vec<i64>>;

    /// Keeps a person's like (1), dislike (-1) or neither (0) of an item they may see.
    fn set_reaction(&self, person: i64, item: String, value: i64) -> Answer<'_, ()>;

    /// What each of these people watched of each of these items, in the order asked.
    fn watched(&self, items: Vec<String>, people: Vec<i64>) -> Answer<'_, Vec<Vec<ItemWatched>>>;

    /// Sets where a person got to in an item, in seconds, and whether they watched it to the end.
    fn set_watched(&self, person: i64, item: String, position: Option<f64>, done: Option<bool>) -> Answer<'_, ()>;

    /// Changes an item's title, year, module fields and kind. A kind someone fixed is 409 with WM4065, and then nothing
    /// changes.
    fn change_item(&self, id: String, change: ItemPatch) -> Answer<'_, ()>;

    /// Sets or clears the route an item plays with, for `module`. One that doesn't own the item may only when its
    /// `scanDescribe` was asked about it and the item has no route or one it set. Says whether it did.
    fn set_play_route(&self, id: String, route: Option<String>, module: String, owns: bool) -> Answer<'_, bool>;

    /// Takes an item out of its library.
    fn delete_item(&self, id: String) -> Answer<'_, ()>;

    /// Where the picture of an item is, by its kind.
    fn picture(&self, item: String, kind: String) -> Answer<'_, Option<PathBuf>>;

    /// Keeps a picture for an item (`extension` is its type's), or takes the kept one away. Says whether there was
    /// one before.
    fn set_picture(&self, item: String, kind: String, picture: Option<(&'static str, Bytes)>) -> Answer<'_, bool>;

    /// Makes a library, with a folder when one is given.
    fn create_library(&self, name: String, kind: String, folder: Option<String>) -> Answer<'_, Library>;

    /// A library of this name and kind that holds nothing, has no folders and isn't one of `held`, given this folder
    /// when there is one. None when there is no such library.
    fn empty_library(
        &self,
        name: String,
        kind: String,
        folder: Option<String>,
        held: Vec<i64>,
    ) -> Answer<'_, Option<Library>>;

    /// A library's folders, if it is there.
    fn place(&self, library: i64) -> Answer<'_, Option<LibraryPlace>>;

    /// The item made of the file at this path, if a scan has made one.
    fn item_at(&self, file: PathBuf) -> Answer<'_, Option<String>>;

    /// Keeps the rating of a file that is about to be written, which the item a scan makes of it has from its first
    /// moment. None: it has none.
    fn rate_file(&self, file: PathBuf, rating: Option<RatingValue>) -> Answer<'_, ()>;

    /// Takes out the item that was made of a file which is gone.
    fn take_out_at(&self, file: PathBuf) -> Answer<'_, ()>;

    /// The file of an item, or the folder of one that is a disc; none for what is no file.
    fn location(&self, item: String) -> Answer<'_, Option<PathBuf>>;

    /// Writes a file beside an item, under a name one of `patterns` allows.
    fn beside_put(
        &self,
        module: String,
        patterns: Vec<String>,
        item: String,
        name: String,
        data: Vec<u8>,
    ) -> Answer<'_, ()>;

    /// A file this module wrote beside an item.
    fn beside_get(&self, module: String, patterns: Vec<String>, item: String, name: String) -> Answer<'_, Vec<u8>>;

    /// Takes away a file this module wrote beside an item.
    fn beside_delete(&self, module: String, patterns: Vec<String>, item: String, name: String) -> Answer<'_, ()>;

    /// Renames a library.
    fn rename_library(&self, id: String, name: String) -> Answer<'_, Library>;

    /// Removes a library with its items and the pictures modules gave them.
    fn delete_library(&self, id: String) -> Answer<'_, ()>;

    /// Makes these entries all that a library holds: each stays the item it was, by its path. Gives their ids, in the
    /// same order. An entry's `file` is the whole path of a file the module wrote, which it becomes the item of.
    fn put_items(&self, module: String, library: String, entries: Vec<LibraryEntry>) -> Answer<'_, Vec<String>>;
}

fn missing(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

fn not_held(what: &str, id: &str) -> Problem {
    let why = format!("the {what} {id:?} isn't in a library this module holds");
    Problem::new(403, "WM4009", "The module doesn't hold it", why)
        .fix("A module changes only the libraries it made with createLibrary.")
}

/// A rating as it is kept: its system and its value, 1 to 32 characters each. Whether the server knows it isn't asked:
/// one it doesn't know keeps the item from everyone with an age limit.
pub(crate) fn check_rating(r: &mut RatingValue) -> Result<(), String> {
    for (name, word) in [("system", &mut r.system), ("value", &mut r.value)] {
        *word = word.trim().to_owned();
        if word.is_empty() || word.chars().count() > 32 {
            return Err(format!("rating.{name} is 1 to 32 characters"));
        }
    }
    Ok(())
}

/// A kind of library or item: a lowercase word.
fn is_kind(k: &str) -> bool {
    k.len() <= 32
        && k.starts_with(|c: char| c.is_ascii_lowercase())
        && k.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The scheme of a module's own address, `scheme://rest`.
fn scheme(path: &str) -> Option<&str> {
    let (s, rest) = path.split_once("://")?;
    let fine = s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c));
    (fine && !rest.is_empty()).then_some(s)
}

/// A library's name, trimmed.
fn library_name(name: &str) -> Result<String, Problem> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(Problem::mismatch("a library's name has 1 to 100 characters"));
    }
    Ok(name.to_owned())
}

/// Whether the fields are named as this module's own: `<module>.<name>`.
fn check_fields(module: &str, fields: &BTreeMap<String, Value>) -> Result<(), String> {
    let own = |k: &str| k.strip_prefix(module).and_then(|k| k.strip_prefix('.')).is_some_and(|n| !n.is_empty());
    match fields.keys().find(|k| !own(k) || k.len() > 128) {
        Some(k) => Err(format!("the field {k} isn't named {module}.<name>")),
        None if fields.len() > MOST_FIELDS => Err(format!("an item has at most {MOST_FIELDS} fields")),
        None => Ok(()),
    }
}

fn check_entries(module: &str, entries: &mut [LibraryEntry]) -> Result<(), Problem> {
    if entries.len() > MOST_ITEMS {
        return Err(Problem::mismatch(format!("a library has at most {MOST_ITEMS} items")));
    }
    let mut seen = BTreeSet::new();
    let mut files = BTreeSet::new();
    for (n, e) in entries.iter_mut().enumerate() {
        let bad = |why: &str| Problem::mismatch(format!("entry {n}: {why}"));
        let web = ["file", "http", "https", "data", "ftp"];
        if e.path.len() > 2048 || scheme(&e.path).is_none_or(|s| web.contains(&s)) {
            return Err(bad(
                "path is the module's own address, such as myscheme://something, not a file or web address",
            ));
        }
        if !seen.insert(e.path.as_str()) {
            return Err(bad("path is in the list twice"));
        }
        let title = e.title.trim();
        if !is_kind(&e.kind) || title.is_empty() || title.chars().count() > 500 {
            return Err(bad("kind is lowercase letters, digits and dashes, and title is 1 to 500 characters"));
        }
        e.title = title.to_owned();
        if e.tags.len() > 64 || e.tags.iter().any(|t| t.chars().count() > 64) {
            return Err(bad("tags are at most 64, of at most 64 characters"));
        }
        if e.module_kind.as_ref().is_some_and(|k| !is_kind(k)) {
            return Err(bad("moduleKind is 1 to 32 lowercase letters, digits and dashes"));
        }
        if e.file.as_ref().is_some_and(|f| !files.insert(f.clone())) {
            return Err(bad("file is another entry's too"));
        }
        check_fields(module, &e.fields).map_err(|why| bad(&why))?;
        e.rating.as_mut().map_or(Ok(()), check_rating).map_err(|why| bad(&why))?;
    }
    Ok(())
}

/// A kind as the library writes it.
pub fn kind_word(kind: ItemPatchKind) -> &'static str {
    match kind {
        ItemPatchKind::Movie => "movie",
        ItemPatchKind::Show => "show",
        ItemPatchKind::Season => "season",
        ItemPatchKind::Episode => "episode",
        ItemPatchKind::Video => "video",
        ItemPatchKind::Extra => "extra",
        ItemPatchKind::Artist => "artist",
        ItemPatchKind::Album => "album",
        ItemPatchKind::Track => "track",
    }
}

/// Whether a module may say an item is `kind`: only its own items, and a kind its manifest lists for what it scans.
/// `None` is for an item that isn't the module's.
fn check_kind(held: bool, declared: &[&str], kind: &str) -> Result<(), Option<Problem>> {
    if !held {
        return Err(None);
    }
    if !declared.contains(&kind) {
        let why = format!("extends.scan.itemKinds has no {kind}");
        return Err(Some(
            Problem::new(400, "WM4064", "The module didn't declare that kind", why)
                .fix("List the kinds the module gives items in extends.scan.itemKinds."),
        ));
    }
    Ok(())
}

/// The module whose player a play route is: `/play/<kind>/<module>/…`. None: it names none.
pub fn route_module(route: &str) -> Option<&str> {
    route.strip_prefix("/play/")?.split('/').nth(1).filter(|m| !m.is_empty())
}

/// A play route: `/play/<kind>/<module>/…`, inside the app.
fn check_route(module: &str, route: &str) -> Result<(), Problem> {
    let mut parts = route.split('/');
    let starts = parts.next() == Some("")
        && parts.next() == Some("play")
        && parts.next().is_some_and(is_kind)
        && parts.next() == Some(module)
        && parts.next().is_some();
    let lower = route.to_ascii_lowercase();
    let leaves = lower.contains("..")
        || lower.contains("%2e")
        || lower.contains("//")
        || lower.contains("://")
        || crate::routes::climbs(route);
    let odd = route.chars().any(|c| c == '#' || c == '\\' || c.is_whitespace() || c.is_control());
    if !starts || leaves || odd || route.len() > 512 {
        let why = format!("a play route starts /play/<kind>/{module}/, has at most 512 characters, and no .. or #");
        return Err(Problem::mismatch(why));
    }
    Ok(())
}

/// What type a picture is, from its first bytes: its media type and its extension.
pub(crate) fn picture_type(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(("image/png", "png"))
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("image/jpeg", "jpg"))
    } else if b.len() >= 12 && b.starts_with(b"RIFF") && b[8..12] == *b"WEBP" {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

/// The types of picture the library may hold itself, which a module can't give.
fn other_picture(b: &[u8]) -> Option<&'static str> {
    match b {
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f' | b's', ..] => Some("image/avif"),
        _ => None,
    }
}

fn check_picture_kind(kind: &str) -> Result<(), Problem> {
    if PICTURES.contains(&kind) {
        Ok(())
    } else {
        Err(Problem::mismatch("kind is poster, backdrop, logo or thumbnail"))
    }
}

/// The part of `length` bytes a `Range` header asks for, as the first and the last byte. `Ok(None)`: all of it, as for
/// a header that can't be read or asks for several parts. `Err`: it's past the end.
fn asked_range(headers: &HeaderMap, length: u64) -> Result<Option<(u64, u64)>, ()> {
    let said = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes="));
    let Some((from, to)) = said.and_then(|r| r.split_once('-')) else { return Ok(None) };
    let last = length.saturating_sub(1);
    let (from, to) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(f), Ok(t)) if t >= f => (f, t.min(last)),
        (Ok(f), Err(_)) if to.is_empty() => (f, last),
        (Err(_), Ok(n)) if from.is_empty() && n > 0 => (length.saturating_sub(n), last),
        _ => return Ok(None),
    };
    if from >= length { Err(()) } else { Ok(Some((from, to))) }
}

/// Answers with `length` bytes of a file from `start` in it, or with the part of those a `Range` asks for. What is
/// sent is read a little at a time. A range gives at most `most_range` bytes; the whole isn't held to it.
async fn send_file(
    path: &Path,
    start: u64,
    length: Option<u64>,
    most_range: u64,
    written: Option<Arc<Patches>>,
    headers: &HeaderMap,
) -> Result<Response, Problem> {
    let gone = |e: std::io::Error| {
        tracing::debug!(path = %path.display(), error = %e, "a module asked for a file that can't be read");
        Problem::new(404, "WM4001", "It isn't there", "the file can't be read now")
    };
    let file = tokio::fs::File::open(path).await.map_err(gone)?;
    send_written(file, start, length, most_range, written, headers).await.map_err(gone)
}

/// The same for a file that is open already.
pub(crate) async fn send_open(
    file: tokio::fs::File,
    start: u64,
    length: Option<u64>,
    most_range: u64,
    headers: &HeaderMap,
) -> Result<Response, std::io::Error> {
    send_written(file, start, length, most_range, None, headers).await
}

/// [`send_open`], with `written` standing in for some of the file's bytes.
async fn send_written(
    mut file: tokio::fs::File,
    start: u64,
    length: Option<u64>,
    most_range: u64,
    written: Option<Arc<Patches>>,
    headers: &HeaderMap,
) -> Result<Response, std::io::Error> {
    let whole = file.metadata().await?.len().saturating_sub(start);
    let length = length.map_or(whole, |l| l.min(whole));
    let kind = (header::CONTENT_TYPE, "application/octet-stream".to_owned());
    let takes = (header::ACCEPT_RANGES, "bytes".to_owned());
    let (status, from, to) = match asked_range(headers, length) {
        Err(()) => {
            let range = [(header::CONTENT_RANGE, format!("bytes */{length}"))];
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, range).into_response());
        }
        Ok(Some((from, to))) => (StatusCode::PARTIAL_CONTENT, from, (to + 1).min(from.saturating_add(most_range))),
        Ok(None) => (StatusCode::OK, 0, length),
    };
    file.seek(SeekFrom::Start(start + from)).await?;
    let left = file.take(to - from);
    let body = futures_util::stream::try_unfold((left, from, written), |(mut left, at, written)| async move {
        let mut part = Vec::with_capacity(CHUNK.min(usize::try_from(left.limit()).unwrap_or(CHUNK)));
        let read = (&mut left).take(CHUNK as u64).read_to_end(&mut part).await?;
        if let Some(written) = &written {
            written.apply(at, &mut part);
        }
        Ok::<_, std::io::Error>((read > 0).then(|| (Bytes::from(part), (left, at + read as u64, written))))
    });
    let size = (header::CONTENT_LENGTH, (to - from).to_string());
    let mut answer = (status, [kind, takes, size], Body::from_stream(body)).into_response();
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = format!("bytes {from}-{}/{length}", to - 1).parse()
    {
        answer.headers_mut().insert(header::CONTENT_RANGE, v);
    }
    Ok(answer)
}

impl Inner {
    pub(crate) fn catalogue(&self) -> Result<Arc<dyn Catalogue>, Problem> {
        self.catalogue.get().cloned().ok_or_else(|| Problem::not_answered("the library, on this server"))
    }

    /// The module that holds a library, if one does.
    pub(crate) async fn holder(&self, library: &str) -> Result<Option<String>, Problem> {
        let Ok(id) = library.parse::<i64>() else { return Ok(None) };
        let read = self.db.read(move |c| {
            let sql = "SELECT module FROM module_libraries WHERE library = ?1";
            Ok::<_, Failed>(c.prepare_cached(sql)?.query_row([id], |r| r.get(0)).optional()?)
        });
        Ok(read.await?)
    }

    /// The libraries a module holds, by their numbers in text.
    async fn held_by(&self, module: Option<&str>) -> Result<Vec<String>, Problem> {
        let Some(module) = module.map(str::to_owned) else { return Ok(vec![]) };
        let read = self.db.read(move |c| {
            let mut q = c.prepare_cached("SELECT library FROM module_libraries WHERE module = ?1")?;
            let all = q.query_map([module], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
            Ok::<_, Failed>(all)
        });
        Ok(read.await?.into_iter().map(|l| l.to_string()).collect())
    }

    /// The modules the person a call acts for may be told of by name ([`Inner::told`]). None: every module, as when the
    /// module asks for itself. When it can't be worked out, none is.
    pub(crate) async fn told_of(&self, c: &Call) -> Option<Vec<String>> {
        match self.person_now(c).await {
            Ok(person) => self.told(&person?),
            Err(problem) => {
                tracing::warn!(module = c.module, %problem, "which modules a person may be told of can't be worked out");
                Some(Vec::new())
            }
        }
    }

    /// An item no module claimed is the module's that holds its library. A module that isn't among `told_of` is left
    /// out of its items, with its word for them, its player and its fields ([`Inner::told_of`]).
    pub(crate) async fn add_holders(&self, items: &mut [Item], told_of: Option<&[String]>) -> Result<(), Problem> {
        let mut holders: BTreeMap<String, Option<String>> = BTreeMap::new();
        for item in items.iter_mut().filter(|i| i.module.is_none()) {
            if !holders.contains_key(&item.library) {
                let holder = self.holder(&item.library).await?;
                holders.insert(item.library.clone(), holder);
            }
            item.module = holders.get(&item.library).cloned().flatten();
        }
        if let Some(told) = told_of {
            let is_told = |m: Option<&str>| m.is_some_and(|m| told.iter().any(|t| t == m));
            for item in items {
                if !is_told(item.module.as_deref()) {
                    (item.module, item.module_kind) = (None, None);
                }
                // What names a module names it here too: its player, and what it keeps in the item.
                if !item.play_route.as_deref().is_none_or(|r| is_told(route_module(r))) {
                    item.play_route = None;
                }
                item.fields.retain(|name, _| is_told(name.split_once('.').map(|(m, _)| m)));
            }
        }
        Ok(())
    }

    /// Whether the calling module holds a library.
    pub(crate) async fn check_holds(&self, c: &Call, library: &str) -> Result<(), Problem> {
        match self.holder(library).await? {
            Some(m) if m == c.module => return Ok(()),
            Some(_) => return Err(not_held("library", library)),
            None => {}
        }
        let there = self.server().await?.libraries(None).await?.iter().any(|l| l.id == library);
        Err(if there { not_held("library", library) } else { missing("library", library) })
    }

    /// An item, when the calling module holds its library.
    async fn held_item(&self, c: &Call, id: &str) -> Result<Found, Problem> {
        let found = self.found(c, id).await?;
        match self.holder(&found.item.library).await? {
            Some(m) if m == c.module => Ok(found),
            _ => Err(not_held("item", id)),
        }
    }

    /// The people `watchedBy` names. A call that acts for someone who isn't an administrator may ask about them alone.
    async fn watched_by(&self, c: &Call, asked: Option<&str>) -> Result<Vec<i64>, Problem> {
        let ids: Vec<&str> = asked.unwrap_or_default().split(',').map(str::trim).filter(|i| !i.is_empty()).collect();
        if ids.is_empty() {
            return Ok(vec![]);
        }
        if !c.capabilities.iter().any(|x| x == "history.read") {
            let why = "watchedBy needs the capability history.read";
            return Err(Problem::new(403, "WM2003", "The module may not do this", why)
                .fix("Ask for history.read in witty.json's permissions."));
        }
        if ids.len() > MOST_PEOPLE {
            return Err(Problem::mismatch(format!("watchedBy has more than {MOST_PEOPLE} people")));
        }
        let mut out = Vec::with_capacity(ids.len());
        for i in ids {
            let person = account(i)?;
            if out.contains(&person) {
                continue;
            }
            match &c.person {
                Some(p) if !p.admin => self.acting_for(c, i).await?,
                _ => self.server().await?.person(person).await?,
            };
            out.push(person);
        }
        Ok(out)
    }

    async fn add_watched(&self, items: &mut [Item], people: Vec<i64>) -> Result<(), Problem> {
        if people.is_empty() || items.is_empty() {
            return Ok(());
        }
        let ids = items.iter().map(|i| i.id.clone()).collect();
        let watched = self.catalogue()?.watched(ids, people).await?;
        for (item, watched) in items.iter_mut().zip(watched) {
            item.watched = watched;
        }
        Ok(())
    }

    /// `getItem`, with what the people of `watchedBy` watched of it.
    pub(crate) async fn get_item_watched(
        &self,
        c: &Call,
        id: &str,
        detail: bool,
        watched_by: Option<&str>,
    ) -> Result<Item, Problem> {
        let people = self.watched_by(c, watched_by).await?;
        let mut item = self.get_item(c, id, detail).await?;
        self.add_watched(std::slice::from_mut(&mut item), people).await?;
        self.add_reactions(c, std::slice::from_mut(&mut item)).await?;
        Ok(item)
    }

    /// `listItems`. The detail of a disc is only there once `getItem` or a page asked for it: a list doesn't start a
    /// disc module for each of its rows.
    pub(crate) async fn list_items(&self, c: &Call, q: ListItemsParams) -> Result<ItemPage, Problem> {
        let reaction = q.reaction.map(|v| reaction_filter(c, v)).transpose()?;
        let wanted = wanted(q.r#where.as_deref())?;
        let sort = q
            .sort
            .as_deref()
            .map(|w| SortBy::from_word(w).ok_or_else(|| Problem::mismatch("sort is title, added, year or score")));
        let sort = sort.transpose()?;
        if q.desc.is_some() && sort.is_none() {
            return Err(Problem::mismatch("desc needs sort"));
        }
        if q.min_score.is_some_and(|s| !(0.0..=10.0).contains(&s)) {
            return Err(Problem::mismatch("minScore is 0 to 10"));
        }
        if q.offset.is_some() && q.cursor.is_some() {
            return Err(Problem::mismatch("offset doesn't go with cursor"));
        }
        let offset = usize::try_from(q.offset.unwrap_or(0)).map_err(|_| Problem::mismatch("offset is 0 or more"))?;
        let people = self.watched_by(c, q.watched_by.as_deref()).await?;
        let limit = usize::try_from(q.limit.unwrap_or(50).clamp(1, 500)).unwrap_or(50);
        let wrong = || Problem::mismatch("cursor isn't one of the host's");
        let detail = q.detail == Some(true);
        let held = self.held_by(q.module.as_deref()).await?;
        let told_of = self.told_of(c).await;
        let mut asked = ItemsAsked {
            told_of: told_of.clone(),
            module: q.module,
            held,
            module_kind: q.module_kind,
            person: c.person.as_ref().map(|p| account(&p.id)).transpose()?,
            library: q.library,
            kind: q.kind,
            library_kind: q.library_kind,
            min_score: q.min_score,
            sort,
            desc: q.desc == Some(true),
            words: q.q,
            detail,
            reaction,
            wanted,
            ..ItemsAsked::default()
        };
        let (mut items, next) = match q.ids.as_deref() {
            Some(ids) => {
                let ids: Vec<String> = ids.split(',').filter(|i| !i.is_empty()).map(str::to_owned).collect();
                if ids.len() > MOST_IDS {
                    return Err(Problem::mismatch(format!("ids has more than {MOST_IDS} ids")));
                }
                let from = q.cursor.as_deref().map_or(Ok(offset), str::parse).map_err(|_| wrong())?;
                asked.limit = ids.len();
                asked.ids = Some(ids.clone());
                let found = self.catalogue()?.items(asked).await?;
                // In the order asked, unless another was asked for.
                let by_id: BTreeMap<&str, &Item> = found.iter().map(|i| (i.id.as_str(), i)).collect();
                let all: Vec<&Item> = match sort {
                    Some(_) => found.iter().collect(),
                    None => ids.iter().filter_map(|id| by_id.get(id.as_str()).copied()).collect(),
                };
                let mut rest = all.into_iter().skip(from);
                let page: Vec<Item> = rest.by_ref().take(limit).cloned().collect();
                let next = rest.next().map(|_| (from + limit).to_string());
                (page, next)
            }
            // In an order of its own the next page is found by how many came before it.
            None if sort.is_some() => {
                asked.skip = q.cursor.as_deref().map_or(Ok(offset), str::parse).map_err(|_| wrong())?;
                asked.limit = limit + 1;
                let next = asked.skip.saturating_add(limit);
                let mut page = self.catalogue()?.items(asked).await?;
                let more = page.len() > limit;
                page.truncate(limit);
                (page, more.then(|| next.to_string()))
            }
            None => {
                if q.cursor.as_deref().is_some_and(|c| c.parse::<i64>().is_err()) {
                    return Err(wrong());
                }
                (asked.after, asked.limit, asked.skip) = (q.cursor, limit + 1, offset);
                let mut page = self.catalogue()?.items(asked).await?;
                let more = page.len() > limit;
                page.truncate(limit);
                let next = page.last().filter(|_| more).map(|i| i.id.clone());
                (page, next)
            }
        };
        if detail {
            let discs = self.discs.lock().unwrap_or_else(PoisonError::into_inner);
            for i in &mut items {
                if let Some(d) = discs.get(&i.id) {
                    i.detail.get_or_insert_default().disc = Some(d.clone());
                }
            }
        }
        self.add_holders(&mut items, told_of.as_deref()).await?;
        self.add_watched(&mut items, people).await?;
        self.add_reactions(c, &mut items).await?;
        Ok(ItemPage { items, next })
    }

    /// Says what the person the call acts for thinks of these items, to a module that may read it.
    async fn add_reactions(&self, c: &Call, items: &mut [Item]) -> Result<(), Problem> {
        let Some(person) = &c.person else { return Ok(()) };
        if items.is_empty() || !c.capabilities.iter().any(|x| x == "reactions.read") {
            return Ok(());
        }
        let Ok(catalogue) = self.catalogue() else { return Ok(()) };
        let ids = items.iter().map(|i| i.id.clone()).collect();
        let values = catalogue.reactions(account(&person.id)?, ids).await?;
        for (item, value) in items.iter_mut().zip(values) {
            item.reaction = Some(value);
        }
        Ok(())
    }

    /// `listFacets`: counted over what the person the call acts for may see.
    pub(crate) async fn list_facets(&self, c: &Call, q: ListFacetsParams) -> Result<ItemFacets, Problem> {
        let by: Vec<String> = q.by.split(',').filter(|n| !n.is_empty()).map(str::to_owned).collect();
        if by.is_empty() || by.len() > MOST_FACETS {
            return Err(Problem::mismatch(format!("by names 1 to {MOST_FACETS} facets")));
        }
        by.iter().try_for_each(|n| facet_name(n))?;
        if q.min_score.is_some_and(|s| !(0.0..=10.0).contains(&s)) {
            return Err(Problem::mismatch("minScore is 0 to 10"));
        }
        let held = self.held_by(q.module.as_deref()).await?;
        let asked = ItemsAsked {
            told_of: self.told_of(c).await,
            module: q.module,
            held,
            module_kind: q.module_kind,
            person: c.person.as_ref().map(|p| account(&p.id)).transpose()?,
            library: q.library,
            kind: q.kind,
            library_kind: q.library_kind,
            min_score: q.min_score,
            words: q.q,
            wanted: wanted(q.r#where.as_deref())?,
            ..ItemsAsked::default()
        };
        let (count, counted) = self.catalogue()?.facets(asked, by.clone()).await?;
        let value = |(value, count)| ItemFacetValue { value, count };
        let facets = by.into_iter().zip(counted);
        let facets = facets.map(|(name, values)| ItemFacet { name, values: values.into_iter().map(value).collect() });
        Ok(ItemFacets { count, facets: facets.collect() })
    }

    /// `putItemReaction`: the person's own, of an item they may see.
    pub(crate) async fn put_item_reaction(&self, c: &Call, id: &str, value: i64) -> Result<(), Problem> {
        let Some(person) = &c.person else { return Err(no_reaction_person("putItemReaction")) };
        if !(-1..=1).contains(&value) {
            return Err(bad_reaction());
        }
        // What a person may not see isn't there for them.
        let seen = self.library("an item")?.item(id, Some(person)).await?;
        seen.ok_or_else(|| missing("item", id))?;
        self.catalogue()?.set_reaction(account(&person.id)?, id.to_owned(), value).await
    }

    /// `updateItem`.
    pub(crate) async fn update_item(self: &Arc<Self>, c: &Call, id: &str, mut b: ItemPatch) -> Result<Item, Problem> {
        if let Some(t) = &mut b.title {
            *t = t.trim().to_owned();
            if t.is_empty() || t.chars().count() > 500 {
                return Err(Problem::mismatch("title is 1 to 500 characters"));
            }
        }
        if b.year.is_some_and(|y| !(0..=9999).contains(&y)) {
            return Err(Problem::mismatch("year is 1 to 9999, or 0 for none"));
        }
        b.rating.as_mut().map_or(Ok(()), check_rating).map_err(Problem::mismatch)?;
        check_fields(&c.module, &b.fields).map_err(Problem::mismatch)?;
        let found = self.found(c, id).await?;
        let held = (b.kind.is_some() || b.rating.is_some())
            && (found.identified_by.as_deref() == Some(&c.module)
                || self.holder(&found.item.library).await?.as_deref() == Some(&c.module));
        if b.rating.is_some() && !held {
            return Err(not_held("item", id));
        }
        if let Some(kind) = b.kind.map(kind_word) {
            let running = self.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).cloned();
            let scan = running.as_ref().and_then(|m| m.manifest.extends.scan.as_ref());
            let declared: Vec<&str> = scan.iter().flat_map(|s| s.item_kinds.iter().map(String::as_str)).collect();
            check_kind(held, &declared, kind).map_err(|why| why.unwrap_or_else(|| not_held("item", id)))?;
        }
        let names: BTreeSet<&String> = found.item.fields.keys().chain(b.fields.keys()).collect();
        if names.len() > MOST_FIELDS {
            return Err(Problem::mismatch(format!("an item has at most {MOST_FIELDS} fields")));
        }
        self.catalogue()?.change_item(id.to_owned(), b).await?;
        let item = self.get_item(c, id, false).await?;
        Ok(item)
    }

    /// `deleteItem`.
    pub(crate) async fn delete_item(&self, c: &Call, id: &str) -> Result<(), Problem> {
        let found = self.held_item(c, id).await?;
        self.drop_pictures(&found.item).await?;
        self.catalogue()?.delete_item(id.to_owned()).await
    }

    async fn drop_pictures(&self, item: &Item) -> Result<(), Problem> {
        if item.pictures.is_some() {
            for kind in PICTURES {
                self.catalogue()?.set_picture(item.id.clone(), kind.into(), None).await?;
            }
        }
        Ok(())
    }

    /// `setPlayRoute`: for the items of a library the module holds and those its scan hook identified; and for one its
    /// `scanDescribe` was asked about, while the item has no route or the one this module gave it.
    pub(crate) async fn set_play_route(self: &Arc<Self>, c: &Call, id: &str, route: String) -> Result<(), Problem> {
        if !route.is_empty() {
            check_route(&c.module, &route)?;
        }
        let found = self.found(c, id).await?;
        let owns = found.identified_by.as_deref() == Some(&c.module)
            || self.holder(&found.item.library).await?.as_deref() == Some(&c.module);
        let route = Some(route).filter(|r| !r.is_empty());
        if !self.catalogue()?.set_play_route(id.to_owned(), route, c.module.clone(), owns).await? {
            return Err(not_held("item", id));
        }
        Ok(())
    }

    /// `putHistory`.
    pub(crate) async fn put_history(&self, c: &Call, item: String, b: HistoryPut) -> Result<(), Problem> {
        if b.position.is_none() && b.done.is_none() {
            return Err(Problem::mismatch("give position or done"));
        }
        if b.position.is_some_and(|p| !(0.0..=1e9).contains(&p)) {
            return Err(Problem::mismatch("position is in seconds, 0 or more"));
        }
        let person = self.acting_for(c, &b.person).await?;
        // What a person may not see isn't there for them.
        let seen = self.library("an item")?.item(&item, Some(&person)).await?;
        seen.ok_or_else(|| missing("item", &item))?;
        self.catalogue()?.set_watched(account(&person.id)?, item, b.position, b.done).await
    }

    /// `createLibrary`.
    pub(crate) async fn create_library(&self, c: &Call, b: LibraryNew) -> Result<Library, Problem> {
        let name = library_name(&b.name)?;
        if !is_kind(&b.kind) {
            return Err(Problem::mismatch("a library's kind is lowercase letters, digits and dashes"));
        }
        let module = c.module.clone();
        let count = self.db.read(move |c| {
            let sql = "SELECT count(*) FROM module_libraries WHERE module = ?1";
            Ok::<_, Failed>(c.query_row(sql, [module], |r| r.get::<_, i64>(0))?)
        });
        if count.await? >= MOST_LIBRARIES {
            return Err(Problem::mismatch(format!("a module holds at most {MOST_LIBRARIES} libraries")));
        }
        let catalogue = self.catalogue()?;
        // A folder of its own in the server's library storage, which an administrator may move later.
        let folder = match b.folder {
            Some(true) => {
                Some(self.own_folder().join(crate::folders::LIBRARY_STORAGE).join(&witty_hostkit::secret()[..16]))
            }
            _ => None,
        };
        if let Some(dir) = &folder {
            tokio::fs::create_dir_all(dir).await.map_err(|error| {
                tracing::error!(%error, "a module's library folder couldn't be made");
                Problem::new(
                    500,
                    "WM3004",
                    "The server couldn't do that. Try again, or check Settings, Logs.",
                    "the folder couldn't be made",
                )
            })?;
        }
        let given = folder.as_ref().map(|d| d.to_string_lossy().into_owned());
        let held = self.db.read(|c| {
            let mut q = c.prepare_cached("SELECT library FROM module_libraries")?;
            Ok::<_, Failed>(q.query_map([], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?)
        });
        // An empty library of this name and kind that no module holds is taken over, not doubled.
        let taken = catalogue.empty_library(name.clone(), b.kind.clone(), given.clone(), held.await?).await;
        let (made, new) = match taken {
            Ok(Some(found)) => (Ok(found), false),
            Ok(None) => (catalogue.create_library(name, b.kind, given).await, true),
            Err(e) => (Err(e), true),
        };
        let mut made = match made {
            Ok(made) => made,
            Err(e) => {
                if let Some(dir) = &folder {
                    let _ = tokio::fs::remove_dir(dir).await;
                }
                return Err(e);
            }
        };
        made.paths.clear();
        let id: i64 = made.id.parse().map_err(|_| Problem::mismatch("the library has no number"))?;
        let module = c.module.clone();
        let kept = self.db.write(move |tx| {
            tx.execute("INSERT INTO module_libraries (library, module) VALUES (?1, ?2)", params![id, module])?;
            Ok::<_, Failed>(())
        });
        if let Err(e) = kept.await {
            // A library nobody holds would be one nobody can fill. One that was there before stays.
            if new {
                catalogue.delete_library(made.id).await?;
            }
            return Err(e.into());
        }
        Ok(made)
    }

    /// `renameLibrary`.
    pub(crate) async fn rename_library(&self, c: &Call, id: String, name: &str) -> Result<Library, Problem> {
        self.check_holds(c, &id).await?;
        self.catalogue()?.rename_library(id, library_name(name)?).await
    }

    /// `deleteLibrary`. The module isn't sent `library.removed` for it.
    pub(crate) async fn delete_library(&self, c: &Call, id: String) -> Result<(), Problem> {
        self.check_holds(c, &id).await?;
        self.removing.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), c.module.clone());
        let gone = self.catalogue()?.delete_library(id.clone()).await;
        self.removing.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
        gone
    }

    /// `putLibraryItems`.
    pub(crate) async fn put_library_items(
        &self,
        c: &Call,
        id: String,
        mut entries: Vec<LibraryEntry>,
    ) -> Result<Vec<LibraryItemId>, Problem> {
        self.check_holds(c, &id).await?;
        check_entries(&c.module, &mut entries)?;
        self.find_entry_files(c, &id, &mut entries).await?;
        let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        let ids = self.catalogue()?.put_items(c.module.clone(), id.clone(), entries).await?;
        // A file an entry let go of is an item of its own again, which a scan makes.
        self.scan_loose_files(c, &id).await?;
        Ok(paths.into_iter().zip(ids).map(|(path, id)| LibraryItemId { path, id }).collect())
    }

    /// Whether a module may change an item's pictures: of a library it holds, or one its scan hook identified.
    async fn may_picture(&self, c: &Call, id: &str) -> Result<(), Problem> {
        let found = self.found(c, id).await?;
        let own = found.identified_by.as_deref() == Some(&c.module)
            || self.holder(&found.item.library).await?.as_deref() == Some(&c.module);
        if !own {
            tracing::warn!(module = c.module, item = id, "a module may not change this item's picture");
        }
        own.then_some(()).ok_or_else(|| not_held("item", id))
    }

    /// `putItemPicture`. A picture's id is its item's with its kind.
    pub(crate) async fn put_item_picture(
        self: &Arc<Self>,
        c: &Call,
        headers: &HeaderMap,
        id: String,
        kind: String,
        data: Vec<u8>,
    ) -> Result<PictureMade, Problem> {
        check_picture_kind(&kind)?;
        if data.len() > MOST_PICTURE {
            return Err(Problem::new(413, "WM3003", "The body is too large", "at most 2 MB"));
        }
        let wrong = |why: String| Problem::new(415, "WM3002", "The request doesn't match the contract", why);
        let not = || wrong("the body isn't a PNG, JPEG or WebP picture (its first bytes say so)".into());
        let (found, extension) = picture_type(&data).ok_or_else(not)?;
        let said = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let said = said.map(|t| t.split(';').next().unwrap_or_default().trim().to_lowercase());
        if let Some(said) = said.filter(|t| t != found) {
            return Err(wrong(format!("Content-Type says {said}, but the picture is {found}")));
        }
        self.may_picture(c, &id).await?;
        self.catalogue()?.set_picture(id.clone(), kind.clone(), Some((extension, data.into()))).await?;
        Ok(PictureMade { id: format!("{id}-{kind}") })
    }

    /// `deleteItemPicture`.
    pub(crate) async fn delete_item_picture(
        self: &Arc<Self>,
        c: &Call,
        id: String,
        kind: String,
    ) -> Result<(), Problem> {
        check_picture_kind(&kind)?;
        self.may_picture(c, &id).await?;
        if !self.catalogue()?.set_picture(id, kind.clone(), None).await? {
            return Err(missing("picture", &kind));
        }
        Ok(())
    }

    /// The file of a picture, by its id: of an item the person may see.
    pub(crate) async fn picture_file(&self, c: &Call, id: &str) -> Result<PathBuf, Problem> {
        let none = || missing("picture", id);
        // The server's own ids end in a mark of which picture was meant.
        let named = id.split_once('.').map_or(id, |(named, _)| named);
        let (item, kind) = named.rsplit_once('-').filter(|(_, k)| PICTURES.contains(k)).ok_or_else(none)?;
        self.found(c, item).await.map_err(|e| if e.status == 404 { none() } else { e })?;
        self.catalogue()?.picture(item.to_owned(), kind.to_owned()).await?.ok_or_else(none)
    }

    /// `getPicture`: of an item the person may see. A module that names the one it has isn't sent it again.
    pub(crate) async fn get_picture(&self, c: &Call, headers: &HeaderMap, id: &str) -> Result<Response, Problem> {
        let none = || missing("picture", id);
        let path = self.picture_file(c, id).await?;
        let mut head = Vec::with_capacity(16);
        let file = tokio::fs::File::open(&path).await.map_err(|_| none())?;
        let about = file.metadata().await.map_err(|_| none())?;
        file.take(16).read_to_end(&mut head).await.map_err(|_| none())?;
        let media_type = picture_type(&head).map(|p| p.0).or_else(|| other_picture(&head)).ok_or_else(none)?;
        let changed = about.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        let tag = format!("\"{:x}-{:x}\"", about.len(), changed.map_or(0, |d| d.as_millis()));
        if headers.get(header::IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == tag.as_bytes()) {
            return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response());
        }
        let mut answer = send_file(&path, 0, None, u64::MAX, None, headers).await?;
        if let Ok(tag) = tag.parse() {
            answer.headers_mut().insert(header::ETAG, tag);
        }
        answer.headers_mut().insert(header::CONTENT_TYPE, header::HeaderValue::from_static(media_type));
        Ok(answer)
    }

    /// `readItemFile`: of an item the person may see, one of the files the library lists for it.
    pub(crate) async fn read_item_file(
        &self,
        c: &Call,
        headers: &HeaderMap,
        id: &str,
        index: i64,
        path: Option<String>,
    ) -> Result<Response, Problem> {
        let found = self.found(c, id).await?;
        let at = match &path {
            // A path wins over the index, and must stay inside the item.
            Some(p) => {
                relative(p, "path")?;
                found.item.files.iter().position(|f| f.path == *p).ok_or_else(|| missing("file", p))?
            }
            None => {
                let at = found.item.files.iter().position(|f| f.index == index);
                at.ok_or_else(|| missing("file", &index.to_string()))?
            }
        };
        let (file, place) = found.item.files.get(at).zip(found.places.get(at)).ok_or_else(|| missing("file", id))?;
        // A file inside an image ends where it ends, and not where the image does.
        let length = (place.offset > 0).then(|| u64::try_from(file.size).unwrap_or(0));
        // What a module is handed for someone goes on to them: where it was recorded is written over for who may
        // not see that, and a file that can't be sent so isn't handed over.
        let mut written = None;
        if let Some(person) = self.person_now(c).await?
            && person.sees_places != Some(true)
        {
            let (path, offset) = (place.path.clone(), place.offset);
            let looked = tokio::task::spawn_blocking(move || wms_media::places::find(&path, offset, length));
            written = match looked.await.map_err(|e| Problem::new(500, "WM5000", "It failed", &e.to_string()))? {
                Place::Nowhere => None,
                Place::Written(patches) => Some(patches),
                Place::Withheld(_) => {
                    let why = "the file may hold where it was recorded, which this person may not see";
                    return Err(Problem::new(403, "WM2003", "Not for this person", why));
                }
            };
        }
        send_file(&place.path, place.offset, length, MOST_RANGE, written, headers).await
    }
}

impl Modules {
    /// Lets modules list and change the library. Given once.
    pub fn set_catalogue(&self, c: Arc<dyn Catalogue>) -> Result<(), crate::Error> {
        self.0.catalogue.set(c).map_err(|_| crate::Error::Invalid("the catalog was given already".into()))
    }

    /// Removes the libraries a module holds, when the module is removed: nobody else could fill them.
    pub(crate) async fn drop_libraries(&self, module: &str) -> Result<(), crate::Error> {
        let Some(catalogue) = self.0.catalogue.get().cloned() else { return Ok(()) };
        let row = module.to_owned();
        let held = self.0.db.read(move |c| {
            let mut q = c.prepare_cached("SELECT library FROM module_libraries WHERE module = ?1")?;
            Ok::<_, crate::Error>(q.query_map([row], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?)
        });
        for id in held.await? {
            match catalogue.delete_library(id.to_string()).await {
                Err(e) if e.status != 404 => {
                    tracing::warn!(module, library = id, error = %e.detail, "a removed module's library stays");
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_only_for_own_items_declared_and_known() {
        assert!(check_kind(true, &["show"], "show").is_ok());
        assert!(check_kind(true, &["episode"], "episode").is_ok());
        assert!(check_kind(false, &["show"], "show").unwrap_err().is_none(), "not the module's item");
        for (declared, kind) in [(&["show"][..], "movie"), (&[][..], "show")] {
            assert_eq!(check_kind(true, declared, kind).unwrap_err().unwrap().code, "WM4064", "{kind}");
        }
    }

    #[test]
    fn a_play_route_stays_under_its_module() {
        for fine in ["/play/books/reader/12", "/play/disc/reader/12?title=1", "/play/books/reader/"] {
            assert!(check_route("reader", fine).is_ok(), "{fine}");
        }
        let long = format!("/play/books/reader/{}", "x".repeat(500));
        for bad in [
            "play/books/reader/1",
            "/play/books/other/1",
            "/play/books/reader",
            "/play/Books/reader/1",
            "/play/books/reader/../other/1",
            "/play/books/reader/%2E%2e/1",
            "/play/books/reader//example.org",
            "/play/books/reader/1#x",
            "https://example.org/play/books/reader/1",
            &long,
        ] {
            assert!(check_route("reader", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ranges_are_read_as_players_send_them() {
        let ask = |r: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::RANGE, r.parse().unwrap());
            asked_range(&h, 100)
        };
        assert_eq!(asked_range(&HeaderMap::new(), 100), Ok(None));
        assert_eq!(ask("bytes=0-9"), Ok(Some((0, 9))));
        assert_eq!(ask("bytes=90-"), Ok(Some((90, 99))));
        assert_eq!(ask("bytes=90-900"), Ok(Some((90, 99))));
        assert_eq!(ask("bytes=-10"), Ok(Some((90, 99))));
        assert_eq!(ask("bytes=100-"), Err(()));
        for whole in ["bytes=5-2", "bytes=0-1,3-4", "bytes=x-", "items=0-1", "bytes=-0"] {
            assert_eq!(ask(whole), Ok(None), "{whole}");
        }
    }
}
