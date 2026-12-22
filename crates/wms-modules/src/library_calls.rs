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
        HistoryPut, Item, ItemPage, ItemPatch, ItemWatched, Library, LibraryEntry, LibraryItemId, LibraryNew,
        ListItemsParams, PictureMade,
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
    /// Only this module's: what its scan hook identified, and what is in these libraries, which it holds.
    pub module: Option<(String, Vec<i64>)>,
    /// Only what a module calls by this word of its own.
    pub module_kind: Option<String>,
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
}

/// The library as modules list and change it: the server gives one with [`Modules::set_catalogue`]. Who may do what
/// is asked here first.
pub trait Catalogue: Send + Sync + 'static {
    /// Items, in an order that stays the same from one page to the next.
    fn items(&self, asked: ItemsAsked) -> Answer<'_, Vec<Item>>;

    /// What each of these people watched of each of these items, in the order asked.
    fn watched(&self, items: Vec<String>, people: Vec<i64>) -> Answer<'_, Vec<Vec<ItemWatched>>>;

    /// Sets where a person got to in an item, in seconds, and whether they watched it to the end.
    fn set_watched(&self, person: i64, item: String, position: Option<f64>, done: Option<bool>) -> Answer<'_, ()>;

    /// Changes an item's title, year, module fields and kind. A kind someone fixed is 409 with WM4065, and then nothing
    /// changes.
    fn change_item(&self, id: String, change: ItemPatch) -> Answer<'_, ()>;

    /// Sets or clears the route an item plays with.
    fn set_play_route(&self, id: String, route: Option<String>) -> Answer<'_, ()>;

    /// Takes an item out of its library.
    fn delete_item(&self, id: String) -> Answer<'_, ()>;

    /// Where the picture of an item is, by its kind.
    fn picture(&self, item: String, kind: String) -> Answer<'_, Option<PathBuf>>;

    /// Keeps a picture for an item (`extension` is its type's), or takes the kept one away. Says whether there was
    /// one before.
    fn set_picture(&self, item: String, kind: String, picture: Option<(&'static str, Bytes)>) -> Answer<'_, bool>;

    /// Makes a library with no folders.
    fn create_library(&self, name: String, kind: String) -> Answer<'_, Library>;

    /// Renames a library.
    fn rename_library(&self, id: String, name: String) -> Answer<'_, Library>;

    /// Removes a library with its items and the pictures modules gave them.
    fn delete_library(&self, id: String) -> Answer<'_, ()>;

    /// Makes these entries all that a library holds: each stays the item it was, by its path. Gives their ids, in the
    /// same order.
    fn put_items(&self, library: String, entries: Vec<LibraryEntry>) -> Answer<'_, Vec<String>>;
}

fn missing(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

fn not_held(what: &str, id: &str) -> Problem {
    let why = format!("the {what} {id:?} isn't in a library this module holds");
    Problem::new(403, "WM4009", "The module doesn't hold it", why)
        .fix("A module changes only the libraries it made with createLibrary.")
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
        if let Some(file) = &e.file {
            // Modules write no files into libraries here (putLibraryFile isn't answered), so there is never such a one.
            let why = format!("entry {n}: there is no file {file:?} in this library that this module wrote");
            return Err(Problem::new(404, "WM4059", "The module wrote no such file", why)
                .fix("Write the file with putLibraryFile first, and name it by the same path."));
        }
        check_fields(module, &e.fields).map_err(|why| bad(&why))?;
    }
    Ok(())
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
    if !["movie", "show"].contains(&kind) {
        // It would need a place in a show or an album, which nobody gave.
        return Err(Some(Problem::not_answered("updateItem with a kind but movie and show")));
    }
    Ok(())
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
    let leaves = lower.contains("..") || lower.contains("%2e") || lower.contains("//") || lower.contains("://");
    let odd = route.chars().any(|c| c == '#' || c == '\\' || c.is_whitespace() || c.is_control());
    if !starts || leaves || odd || route.len() > 512 {
        let why = format!("a play route starts /play/<kind>/{module}/, has at most 512 characters, and no .. or #");
        return Err(Problem::mismatch(why));
    }
    Ok(())
}

/// What type a picture is, from its first bytes: its media type and its extension.
fn picture_type(b: &[u8]) -> Option<(&'static str, &'static str)> {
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
    headers: &HeaderMap,
) -> Result<Response, Problem> {
    let gone = |e: std::io::Error| {
        tracing::debug!(path = %path.display(), error = %e, "a module asked for a file that can't be read");
        Problem::new(404, "WM4001", "It isn't there", "the file can't be read now")
    };
    let mut file = tokio::fs::File::open(path).await.map_err(gone)?;
    let whole = file.metadata().await.map_err(gone)?.len().saturating_sub(start);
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
    file.seek(SeekFrom::Start(start + from)).await.map_err(gone)?;
    let left = file.take(to - from);
    let body = futures_util::stream::try_unfold(left, |mut left| async move {
        let mut part = Vec::with_capacity(CHUNK.min(usize::try_from(left.limit()).unwrap_or(CHUNK)));
        let read = (&mut left).take(CHUNK as u64).read_to_end(&mut part).await?;
        Ok::<_, std::io::Error>((read > 0).then(|| (Bytes::from(part), left)))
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

    /// The libraries a module holds.
    async fn holds(&self, module: &str) -> Result<Vec<i64>, Problem> {
        let module = module.to_owned();
        let read = self.db.read(move |c| {
            let mut q = c.prepare_cached("SELECT library FROM module_libraries WHERE module = ?1")?;
            Ok::<_, Failed>(q.query_map([module], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?)
        });
        Ok(read.await?)
    }

    /// Says of items in libraries that modules hold which module that is. Of the rest the library knows it.
    async fn say_whose(&self, items: &mut [Item]) -> Result<(), Problem> {
        let mut known: BTreeMap<String, Option<String>> = BTreeMap::new();
        for i in items.iter_mut().filter(|i| i.module.is_none()) {
            if !known.contains_key(&i.library) {
                known.insert(i.library.clone(), self.holder(&i.library).await?);
            }
            i.module = known.get(&i.library).cloned().flatten();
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
        Ok(item)
    }

    /// `listItems`. The detail of a disc is only there once `getItem` or a page asked for it: a list doesn't start a
    /// disc module for each of its rows.
    pub(crate) async fn list_items(&self, c: &Call, q: ListItemsParams) -> Result<ItemPage, Problem> {
        if q.reaction.is_some() {
            if !c.capabilities.iter().any(|x| x == "reactions.read") {
                let why = "reaction needs the capability reactions.read";
                return Err(Problem::new(403, "WM2003", "The module may not do this", why)
                    .fix("Ask for reactions.read in witty.json's permissions."));
            }
            // Nobody reacts to items on this server yet: a list without the filter would say that they did.
            return Err(Problem::not_answered("listItems with reaction"));
        }
        if q.r#where.is_some() {
            // The same: without the filter the answer would hold items that don't fit.
            return Err(Problem::not_answered("listItems with where"));
        }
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
        let mut asked = ItemsAsked {
            person: c.person.as_ref().map(|p| account(&p.id)).transpose()?,
            library: q.library,
            kind: q.kind,
            library_kind: q.library_kind,
            module: match q.module {
                Some(m) => Some((m.clone(), self.holds(&m).await?)),
                None => None,
            },
            module_kind: q.module_kind,
            min_score: q.min_score,
            sort,
            desc: q.desc == Some(true),
            words: q.q,
            detail,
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
        self.say_whose(&mut items).await?;
        self.add_watched(&mut items, people).await?;
        Ok(ItemPage { items, next })
    }

    /// `updateItem`.
    pub(crate) async fn update_item(self: &Arc<Self>, c: &Call, id: &str, mut b: ItemPatch) -> Result<Item, Problem> {
        if let Some(t) = &mut b.title {
            *t = t.trim().to_owned();
            if t.is_empty() || t.chars().count() > 500 {
                return Err(Problem::mismatch("title is 1 to 500 characters"));
            }
        }
        if b.year.is_some_and(|y| !(1..=9999).contains(&y)) {
            return Err(Problem::mismatch("year is 1 to 9999"));
        }
        check_fields(&c.module, &b.fields).map_err(Problem::mismatch)?;
        let found = self.found(c, id).await?;
        if let Some(kind) = b.kind {
            let kind = serde_json::to_value(kind).ok().and_then(|k| k.as_str().map(str::to_owned)).unwrap_or_default();
            let held = found.identified_by.as_deref() == Some(&c.module)
                || self.holder(&found.item.library).await?.as_deref() == Some(&c.module);
            let running = self.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).cloned();
            let scan = running.as_ref().and_then(|m| m.manifest.extends.scan.as_ref());
            let declared: Vec<&str> = scan.iter().flat_map(|s| s.item_kinds.iter().map(String::as_str)).collect();
            check_kind(held, &declared, &kind).map_err(|why| why.unwrap_or_else(|| not_held("item", id)))?;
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

    /// `setPlayRoute`: for the items of a library the module holds, and those its scan hook identified.
    pub(crate) async fn set_play_route(self: &Arc<Self>, c: &Call, id: &str, route: String) -> Result<(), Problem> {
        if !route.is_empty() {
            check_route(&c.module, &route)?;
        }
        let found = self.found(c, id).await?;
        if found.identified_by.as_deref() != Some(&c.module)
            && self.holder(&found.item.library).await?.as_deref() != Some(&c.module)
        {
            return Err(not_held("item", id));
        }
        self.catalogue()?.set_play_route(id.to_owned(), Some(route).filter(|r| !r.is_empty())).await?;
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
        if b.folder == Some(true) {
            // It would have nowhere to go: this server doesn't take a module's files into a library yet.
            return Err(Problem::not_answered("createLibrary with folder"));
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
        let made = catalogue.create_library(name, b.kind).await?;
        let id: i64 = made.id.parse().map_err(|_| Problem::mismatch("the library has no number"))?;
        let module = c.module.clone();
        let kept = self.db.write(move |tx| {
            tx.execute("INSERT INTO module_libraries (library, module) VALUES (?1, ?2)", params![id, module])?;
            Ok::<_, Failed>(())
        });
        if let Err(e) = kept.await {
            // A library nobody holds would be one nobody can fill.
            catalogue.delete_library(made.id).await?;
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
        let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        let ids = self.catalogue()?.put_items(id, entries).await?;
        Ok(paths.into_iter().zip(ids).map(|(path, id)| LibraryItemId { path, id }).collect())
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
        self.held_item(c, &id).await?;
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
        self.held_item(c, &id).await?;
        if !self.catalogue()?.set_picture(id, kind.clone(), None).await? {
            return Err(missing("picture", &kind));
        }
        Ok(())
    }

    /// The file of a picture, by its id: of an item the person may see.
    pub(crate) async fn picture_file(&self, c: &Call, id: &str) -> Result<PathBuf, Problem> {
        let none = || missing("picture", id);
        let (item, kind) = id.rsplit_once('-').filter(|(_, k)| PICTURES.contains(k)).ok_or_else(none)?;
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
        let mut answer = send_file(&path, 0, None, u64::MAX, headers).await?;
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
        send_file(&place.path, place.offset, length, MOST_RANGE, headers).await
    }
}

impl Modules {
    /// Lets modules list and change the library. Given once.
    pub fn set_catalogue(&self, c: Arc<dyn Catalogue>) -> Result<(), crate::Error> {
        self.0.catalogue.set(c).map_err(|_| crate::Error::Invalid("the catalogue was given already".into()))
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
        assert_eq!(check_kind(true, &["episode"], "episode").unwrap_err().unwrap().status, 501, "not done here");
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
