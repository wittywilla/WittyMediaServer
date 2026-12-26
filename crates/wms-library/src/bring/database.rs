// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads the copy of another server's database that a person chose.
//!
//! SQLite opens it for reading only, as a file that nobody else changes, with its own defences on: no functions from the
//! file's schema, no views, no triggers, no extensions, and limits on sizes and time. From then on it may read the
//! columns in [`READS`] and nothing else: every other column, a password's or a token's among them, is refused by SQLite
//! itself, however a statement asks for it. A table that isn't a plain one is taken as missing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use wms_db::rusqlite::{
    Connection, ErrorCode, OpenFlags, Row,
    config::DbConfig,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::ValueRef,
};

use super::{BringSource, Brought, Builder, MOST_KEPT, Thing, Unread, add_id, end_of, time_of};
use crate::history_file::Kept;

/// How long all the reading of one file may take.
const LONGEST: Duration = Duration::from_secs(90);
/// The most rows looked at in one file.
const MOST_ROWS: usize = 20_000_000;
/// The longest single value.
const LONGEST_VALUE: i32 = 16 << 20;

/// Everything that may be read, by table. Never add a column that holds a password, a token, a key or an address.
const READS: &[(&str, &[&str])] = &[
    // With sections.
    ("metadata_items", &["id", "parent_id", "metadata_type", "guid", "title", "year", "index"]),
    ("metadata_item_settings", &["account_id", "guid", "rating", "view_offset", "view_count", "last_viewed_at"]),
    (
        "metadata_item_views",
        &["account_id", "guid", "metadata_type", "grandparent_title", "parent_index", "index", "title", "viewed_at"],
    ),
    ("metadata_item_accounts", &["account_id", "metadata_item_id"]),
    ("accounts", &["id", "name"]),
    ("tags", &["id", "tag", "tag_type"]),
    ("taggings", &["metadata_item_id", "tag_id"]),
    ("play_queue_generators", &["playlist_id", "metadata_item_id"]),
    ("media_items", &["id", "metadata_item_id"]),
    ("media_parts", &["media_item_id", "file"]),
    // Of items, before and after its two databases became one.
    (
        "TypedBaseItems",
        &[
            "guid",
            "type",
            "Name",
            "Path",
            "ProductionYear",
            "IndexNumber",
            "ParentIndexNumber",
            "SeriesName",
            "SeriesId",
            "UserDataKey",
            "ProviderIds",
            "Album",
            "Artists",
            "AlbumArtists",
            "data",
        ],
    ),
    (
        "UserDatas",
        &["key", "userId", "rating", "played", "playCount", "isFavorite", "playbackPositionTicks", "lastPlayedDate"],
    ),
    (
        "BaseItems",
        &[
            "Id",
            "Type",
            "Name",
            "Path",
            "ProductionYear",
            "IndexNumber",
            "ParentIndexNumber",
            "SeriesName",
            "SeriesId",
            "Album",
            "Artists",
            "AlbumArtists",
            "Data",
        ],
    ),
    ("BaseItemProviders", &["ItemId", "ProviderId", "ProviderValue"]),
    (
        "UserData",
        &[
            "ItemId",
            "UserId",
            "Rating",
            "Likes",
            "Played",
            "PlayCount",
            "IsFavorite",
            "PlaybackPositionTicks",
            "LastPlayedDate",
        ],
    ),
    ("Users", &["Id", "Username", "InternalId"]),
    // A player's.
    ("movie", &["idMovie", "idFile", "c00", "c07", "c09", "premiered", "idSet", "userrating"]),
    ("episode", &["idEpisode", "idFile", "idShow", "c00", "c12", "c13", "userrating"]),
    ("tvshow", &["idShow", "c00", "c05", "userrating"]),
    ("files", &["idFile", "idPath", "strFilename", "playCount", "lastPlayed"]),
    ("path", &["idPath", "strPath"]),
    ("bookmark", &["idFile", "timeInSeconds", "type"]),
    ("uniqueid", &["media_id", "media_type", "value", "type"]),
    ("sets", &["idSet", "strSet"]),
];

fn may_read(reads: &[(&str, &[&str])], table: &str, column: &str) -> bool {
    reads.iter().any(|(t, columns)| {
        // An empty column is a table read for how many rows it has.
        t.eq_ignore_ascii_case(table) && (column.is_empty() || columns.iter().any(|c| c.eq_ignore_ascii_case(column)))
    })
}

fn unread(error: &wms_db::rusqlite::Error) -> Unread {
    match error.sqlite_error_code() {
        Some(ErrorCode::OperationInterrupted) => Unread::TooSlow,
        Some(ErrorCode::TooBig) => Unread::TooMuch,
        _ => Unread::Broken,
    }
}

pub(super) struct File {
    c: Connection,
    /// The plain tables that are known here, with the columns each has, in lower case.
    tables: HashMap<String, HashSet<String>>,
    rows: usize,
}

impl File {
    fn open(path: &Path) -> Result<File, Unread> {
        File::open_with(path, READS)
    }

    /// Opens a database of which only the columns named in `reads` can be read.
    pub(super) fn open_with(
        path: &Path,
        reads: &'static [(&'static str, &'static [&'static str])],
    ) -> Result<File, Unread> {
        let bad = |e: wms_db::rusqlite::Error| unread(&e);
        // As an address, so that SQLite is told nobody changes the file: it then makes no files beside it either.
        let text = path.to_str().ok_or(Unread::Broken)?.replace('\\', "/");
        let mut address = String::from(if text.starts_with('/') { "file:" } else { "file:/" });
        for b in text.bytes() {
            match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b':' => address.push(b as char),
                _ => address.push_str(&format!("%{b:02x}")),
            }
        }
        address.push_str("?mode=ro&immutable=1");
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut c = Connection::open_with_flags(address, flags).map_err(bad)?;
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true).map_err(bad)?;
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false).map_err(bad)?;
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false).map_err(bad)?;
        c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false).map_err(bad)?;
        for (limit, most) in [
            (Limit::SQLITE_LIMIT_LENGTH, LONGEST_VALUE),
            (Limit::SQLITE_LIMIT_ATTACHED, 0),
            (Limit::SQLITE_LIMIT_SQL_LENGTH, 1 << 20),
            (Limit::SQLITE_LIMIT_EXPR_DEPTH, 50),
            (Limit::SQLITE_LIMIT_WORKER_THREADS, 0),
        ] {
            c.set_limit(limit, most).map_err(bad)?;
        }
        c.pragma_update(None, "cell_size_check", true).map_err(bad)?;
        c.pragma_update(None, "mmap_size", 0).map_err(bad)?;
        c.pragma_update(None, "query_only", true).map_err(bad)?;
        c.pragma_update(None, "cache_size", -4096).map_err(bad)?;
        let end = Instant::now() + LONGEST;
        c.progress_handler(20_000, Some(move || Instant::now() > end)).map_err(bad)?;

        let mut tables = HashMap::new();
        {
            let mut q = c.prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'table'").map_err(bad)?;
            let mut rows = q.query([]).map_err(bad)?;
            while let Some(r) = rows.next().map_err(bad)? {
                let (Ok(name), Ok(sql)) = (r.get::<_, String>(0), r.get::<_, String>(1)) else { continue };
                let known = reads.iter().any(|(t, _)| t.eq_ignore_ascii_case(&name));
                let plain = sql.trim_start().get(..12).is_some_and(|s| s.eq_ignore_ascii_case("CREATE TABLE"));
                if known && plain {
                    tables.insert(name.to_ascii_lowercase(), HashSet::new());
                }
            }
        }
        for (name, columns) in &mut tables {
            let each = |r: &Row<'_>| {
                columns.insert(r.get::<_, String>("name")?.to_ascii_lowercase());
                Ok(())
            };
            c.pragma(None, "table_info", name, each).map_err(bad)?;
        }
        // From here on only what is in `READS` can be read, and no function run.
        let only = move |asked: AuthContext<'_>| match asked.action {
            AuthAction::Select => Authorization::Allow,
            AuthAction::Read { table_name, column_name } if may_read(reads, table_name, column_name) => {
                Authorization::Allow
            }
            _ => Authorization::Deny,
        };
        c.authorizer(Some(only)).map_err(bad)?;
        Ok(File { c, tables, rows: 0 })
    }

    pub(super) fn has(&self, table: &str) -> bool {
        self.tables.contains_key(&table.to_ascii_lowercase())
    }

    /// Every row of a table, in no order. A column this version of the file doesn't have reads as nothing.
    pub(super) fn each(
        &mut self,
        table: &str,
        columns: &[&str],
        filter: &str,
        mut row: impl FnMut(&Cells<'_, '_>) -> Result<(), Unread>,
    ) -> Result<(), Unread> {
        let Some(there) = self.tables.get(&table.to_ascii_lowercase()) else { return Ok(()) };
        let asked = columns.iter().map(|c| match there.contains(&c.to_ascii_lowercase()) {
            true => format!("\"{c}\""),
            false => "NULL".to_owned(),
        });
        let asked = asked.collect::<Vec<_>>().join(", ");
        // By the table itself: an index may be sorted in a way only the other server knows.
        let sql = format!("SELECT {asked} FROM \"{table}\" NOT INDEXED{filter}");
        let mut q = self.c.prepare(&sql).map_err(|e| unread(&e))?;
        let mut rows = q.query([]).map_err(|e| unread(&e))?;
        while let Some(r) = rows.next().map_err(|e| unread(&e))? {
            self.rows += 1;
            if self.rows > MOST_ROWS {
                return Err(Unread::TooMuch);
            }
            row(&Cells(r))?;
        }
        Ok(())
    }
}

/// One row, read without minding which type a value has.
pub(super) struct Cells<'a, 'b>(&'a Row<'b>);

impl Cells<'_, '_> {
    pub(super) fn value(&self, at: usize) -> ValueRef<'_> {
        self.0.get_ref(at).unwrap_or(ValueRef::Null)
    }

    pub(super) fn text(&self, at: usize) -> String {
        match self.value(at) {
            ValueRef::Text(t) => String::from_utf8_lossy(&t[..t.len().min(4096)]).into_owned(),
            ValueRef::Integer(n) => n.to_string(),
            ValueRef::Real(n) => n.to_string(),
            _ => String::new(),
        }
    }

    /// A text that may be longer than a name or a path.
    pub(super) fn long_text(&self, at: usize, most: usize) -> String {
        match self.value(at) {
            ValueRef::Text(t) => String::from_utf8_lossy(&t[..t.len().min(most)]).into_owned(),
            _ => String::new(),
        }
    }

    pub(super) fn some_text(&self, at: usize) -> Option<String> {
        Some(self.text(at)).filter(|t| !t.trim().is_empty())
    }

    pub(super) fn real(&self, at: usize) -> Option<f64> {
        match self.value(at) {
            ValueRef::Integer(n) => Some(n as f64),
            ValueRef::Real(n) => Some(n),
            ValueRef::Text(t) => std::str::from_utf8(t).ok()?.trim().parse().ok(),
            _ => None,
        }
        .filter(|n: &f64| n.is_finite())
    }

    pub(super) fn whole(&self, at: usize) -> Option<i64> {
        match self.value(at) {
            ValueRef::Integer(n) => Some(n),
            _ => self.real(at).map(|n| n as i64),
        }
    }

    pub(super) fn yes(&self, at: usize) -> bool {
        self.whole(at).is_some_and(|n| n != 0)
    }

    fn time(&self, at: usize, utc: bool) -> Option<i64> {
        time_of(&self.text(at), utc)
    }

    /// An id that is written as sixteen bytes in one version and as text in another.
    fn id(&self, at: usize) -> String {
        match self.value(at) {
            ValueRef::Blob(b) if b.len() == 16 => {
                // The first three groups are written with their last byte first.
                let order = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
                order.iter().map(|i| format!("{:02x}", b[*i])).collect()
            }
            _ => bare_id(&self.text(at)),
        }
    }

    pub(super) fn json(&self, at: usize) -> Option<serde_json::Value> {
        match self.value(at) {
            ValueRef::Text(b) | ValueRef::Blob(b) => serde_json::from_slice(b).ok(),
            _ => None,
        }
    }
}

fn bare_id(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).take(64).map(|c| c.to_ascii_lowercase()).collect()
}

fn rating(r: Option<f64>) -> Option<f64> {
    r.filter(|r| (0.0..=10.0).contains(r) && *r > 0.0)
}

/// Reads one server's database, or its two.
pub(super) fn read(files: &[&Path]) -> Result<Brought, Unread> {
    let now = crate::now();
    let mut names = None;
    let mut main = None;
    for path in files {
        let file = File::open(path)?;
        let holds = (file.has("metadata_items") && file.has("metadata_item_settings"))
            || (file.has("TypedBaseItems") && file.has("UserDatas"))
            || (file.has("BaseItems") && file.has("UserData"))
            || (file.has("movie") && file.has("files") && file.has("tvshow"));
        let place = if holds {
            &mut main
        } else if file.has("Users") && file.tables["users"].contains("internalid") {
            &mut names
        } else {
            return Err(Unread::Unknown);
        };
        if place.replace(file).is_some() {
            return Err(Unread::Mixed);
        }
    }
    let Some(mut main) = main else { return Err(Unread::OnlyNames) };
    if main.has("metadata_items") {
        return if names.is_some() { Err(Unread::Mixed) } else { sections(&mut main, now) };
    }
    if main.has("movie") {
        return if names.is_some() { Err(Unread::Mixed) } else { player(&mut main, now) };
    }
    items(&mut main, names.as_mut(), now)
}

// ---- With sections -------------------------------------------------------------------------------------------------

struct Section {
    parent: Option<i64>,
    kind: i64,
    title: String,
    year: Option<i64>,
    index: Option<i64>,
}

/// The catalogue and number in an address such as `agents.imdb://tt0000001?lang=en`, when it is one title's own.
fn id_in(address: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = address.split_once("://")?;
    let name = scheme.rsplit('.').next()?;
    let id = rest.split('?').next()?;
    (!id.contains('/')).then_some((name, id))
}

fn sections(f: &mut File, now: i64) -> Result<Brought, Unread> {
    const MOVIE: i64 = 1;
    const SHOW: i64 = 2;
    const EPISODE: i64 = 4;
    const TRACK: i64 = 10;
    const CLIP: i64 = 12;
    const PLAYLIST: i64 = 15;
    let mut b = Builder::default();
    let mut all: HashMap<i64, Section> = HashMap::new();
    let mut at_address: HashMap<String, i64> = HashMap::new();
    let mut ids: HashMap<i64, BTreeMap<String, String>> = HashMap::new();
    let columns = ["id", "parent_id", "metadata_type", "title", "year", "index", "guid"];
    f.each("metadata_items", &columns, " WHERE metadata_type IN (1, 2, 3, 4, 8, 9, 10, 12, 15)", |r| {
        let Some(id) = r.whole(0) else { return Ok(()) };
        if all.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let address = r.text(6);
        if let Some((name, number)) = id_in(&address) {
            add_id(ids.entry(id).or_default(), name, number);
        }
        at_address.entry(address).or_insert(id);
        let title = super::clipped(&r.text(3));
        let kind = r.whole(2).unwrap_or_default();
        all.insert(id, Section { parent: r.whole(1), kind, title, year: r.whole(4), index: r.whole(5) });
        Ok(())
    })?;

    // What titles are tagged with: the catalogues' numbers, and the collections they are in.
    let mut outside: HashMap<i64, String> = HashMap::new();
    let mut collections: BTreeMap<i64, (String, Vec<i64>)> = BTreeMap::new();
    f.each("tags", &["id", "tag", "tag_type"], " WHERE tag_type IN (2, 314)", |r| {
        let (Some(id), tag) = (r.whole(0), r.text(1)) else { return Ok(()) };
        if outside.len() + collections.len() >= 4 * MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        if r.whole(2) == Some(2) {
            collections.insert(id, (tag, Vec::new()));
        } else {
            outside.insert(id, tag);
        }
        Ok(())
    })?;
    f.each("taggings", &["metadata_item_id", "tag_id"], "", |r| {
        let (Some(item), Some(tag)) = (r.whole(0), r.whole(1)) else { return Ok(()) };
        if !all.contains_key(&item) {
            return Ok(());
        }
        if let Some((name, number)) = outside.get(&tag).and_then(|t| t.split_once("://")) {
            add_id(ids.entry(item).or_default(), name, number);
        } else if let Some((_, held)) = collections.get_mut(&tag) {
            held.push(item);
        }
        Ok(())
    })?;
    drop(outside);

    let mut parts: HashMap<i64, i64> = HashMap::new();
    f.each("media_items", &["id", "metadata_item_id"], "", |r| {
        if let (Some(id), Some(item)) = (r.whole(0), r.whole(1)) {
            if parts.len() >= 2 * MOST_KEPT {
                return Err(Unread::TooMuch);
            }
            parts.insert(id, item);
        }
        Ok(())
    })?;
    let mut files: HashMap<i64, String> = HashMap::new();
    f.each("media_parts", &["media_item_id", "file"], "", |r| {
        let item = r.whole(0).and_then(|id| parts.get(&id)).filter(|i| all.contains_key(i));
        if let Some((item, end)) = item.zip(end_of(&r.text(1))) {
            files.entry(*item).or_insert(end);
        }
        Ok(())
    })?;
    drop(parts);

    let above = |id: i64| all.get(&id).and_then(|s| s.parent).and_then(|p| all.get(&p).map(|s| (p, s)));
    let ids_of = |id: i64| ids.get(&id).cloned().unwrap_or_default();
    let mut placed: HashMap<i64, usize> = HashMap::new();
    let mut place = |b: &mut Builder, id: i64| -> Result<Option<usize>, Unread> {
        if let Some(at) = placed.get(&id) {
            return Ok(Some(*at));
        }
        let Some(s) = all.get(&id) else { return Ok(None) };
        let mut told = Kept { title: s.title.clone(), year: s.year, ids: ids_of(id), ..Kept::default() };
        let up = above(id);
        let top = up.and_then(|(p, _)| above(p));
        told.kind = match s.kind {
            MOVIE => "movie",
            SHOW => "show",
            CLIP => "video",
            EPISODE => {
                told.season = up.and_then(|(_, s)| s.index);
                told.number = s.index;
                told.show = top.map(|(_, s)| s.title.clone());
                told.show_ids = top.map(|(id, _)| ids_of(id)).unwrap_or_default();
                "episode"
            }
            TRACK => {
                told.number = s.index;
                told.album = up.map(|(_, s)| s.title.clone());
                told.artist = top.map(|(_, s)| s.title.clone());
                "track"
            }
            _ => return Ok(None),
        }
        .to_owned();
        let at = b.thing(Thing { told, file: files.get(&id).cloned() })?;
        placed.insert(id, at);
        Ok(Some(at))
    };

    let mut people: HashMap<i64, String> = HashMap::new();
    f.each("accounts", &["id", "name"], "", |r| {
        if people.len() >= 100_000 {
            return Err(Unread::TooMuch);
        }
        people.extend(r.whole(0).map(|id| (id, r.text(1))));
        Ok(())
    })?;
    let person = |b: &mut Builder, id: i64| b.person(&id.to_string(), people.get(&id).map_or("", String::as_str));

    let columns = ["account_id", "guid", "rating", "view_offset", "view_count", "last_viewed_at"];
    f.each("metadata_item_settings", &columns, "", |r| {
        let (rated, offset, count) = (rating(r.real(2)), r.whole(3).unwrap_or(0), r.whole(4).unwrap_or(0));
        if rated.is_none() && offset <= 0 && count <= 0 {
            return Ok(());
        }
        let (Some(account), Some(item)) = (r.whole(0), at_address.get(&r.text(1))) else { return Ok(()) };
        // A show's own row counts its episodes: only what it is rated is its own.
        let whole = all.get(item).is_some_and(|s| s.kind != SHOW);
        let Some(thing) = place(&mut b, *item)? else { return Ok(()) };
        let person = person(&mut b, account)?;
        let m = b.mark(person, thing)?;
        m.rating = m.rating.or(rated);
        if whole {
            m.watched |= count > 0;
            m.plays = m.plays.max(count);
            m.position_ms = m.position_ms.max(offset);
            m.at = m.at.max(r.time(5, false));
        }
        Ok(())
    })?;

    // Each time something was watched, also what is no longer in that server's library.
    let mut gone: HashMap<String, usize> = HashMap::new();
    let columns =
        ["account_id", "guid", "metadata_type", "grandparent_title", "parent_index", "index", "title", "viewed_at"];
    f.each("metadata_item_views", &columns, " WHERE metadata_type IN (1, 4)", |r| {
        let (Some(account), Some(at)) = (r.whole(0), r.time(7, false)) else { return Ok(()) };
        let address = r.text(1);
        let thing = match at_address.get(&address) {
            Some(item) => place(&mut b, *item)?,
            None => gone.get(&address).copied(),
        };
        let thing = match thing {
            Some(thing) => thing,
            None => {
                let mut told = Kept { title: r.text(6), ..Kept::default() };
                if r.whole(2) == Some(EPISODE) {
                    told.kind = "episode".into();
                    (told.show, told.season, told.number) = (r.some_text(3), r.whole(4), r.whole(5));
                } else {
                    told.kind = "movie".into();
                }
                if let Some((name, number)) = id_in(&address) {
                    add_id(&mut told.ids, name, number);
                }
                let at = b.thing(Thing { told, file: None })?;
                gone.insert(address, at);
                at
            }
        };
        let person = person(&mut b, account)?;
        let m = b.mark(person, thing)?;
        m.watched = true;
        if m.times.len() < super::MOST_DATES {
            m.times.push(at);
        }
        m.plays = m.plays.max(m.times.len() as i64);
        Ok(())
    })?;

    for (name, held) in collections.into_values() {
        let mut things = Vec::new();
        for item in held {
            things.extend(place(&mut b, item)?);
        }
        b.list(None, &name, things)?;
    }
    let mut owners: HashMap<i64, i64> = HashMap::new();
    f.each("metadata_item_accounts", &["metadata_item_id", "account_id"], "", |r| {
        if let (Some(item), Some(account)) = (r.whole(0), r.whole(1))
            && all.get(&item).is_some_and(|s| s.kind == PLAYLIST)
        {
            owners.insert(item, account);
        }
        Ok(())
    })?;
    let mut lists: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    f.each("play_queue_generators", &["playlist_id", "metadata_item_id"], "", |r| {
        let (Some(list), Some(item)) = (r.whole(0), r.whole(1)) else { return Ok(()) };
        if all.get(&list).is_some_and(|s| s.kind == PLAYLIST) {
            lists.entry(list).or_default().extend(place(&mut b, item)?);
        }
        Ok(())
    })?;
    for (list, things) in lists {
        // One whose owner isn't known is nobody's to give away.
        let Some(owner) = owners.get(&list) else { continue };
        let owner = person(&mut b, *owner)?;
        b.list(Some(owner), &all[&list].title, things)?;
    }
    Ok(b.done(BringSource::Sections, now))
}

// ---- Of items ------------------------------------------------------------------------------------------------------

#[derive(Default)]
struct Entry {
    kind: &'static str,
    name: String,
    file: Option<String>,
    path: u64,
    year: Option<i64>,
    index: Option<i64>,
    above: Option<i64>,
    show: Option<String>,
    show_id: String,
    album: Option<String>,
    artist: Option<String>,
}

/// A path as a number, for finding the title a list names by its path.
fn path_number(path: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    h.finish()
}

/// The kinds that are brought over, by the last word of what the file calls them.
fn kind_of(word: &str) -> Option<&'static str> {
    Some(match word.rsplit('.').next()? {
        "Movie" => "movie",
        "Series" => "show",
        "Episode" => "episode",
        "Audio" => "track",
        "Video" | "MusicVideo" => "video",
        "Book" => "book",
        "BoxSet" => "set",
        "Playlist" => "playlist",
        _ => return None,
    })
}

fn items(f: &mut File, mut names: Option<&mut File>, now: i64) -> Result<Brought, Unread> {
    let mut b = Builder::default();
    let newer = f.has("BaseItems");
    if newer && names.is_some() {
        return Err(Unread::Mixed);
    }
    let table = if newer { "BaseItems" } else { "TypedBaseItems" };
    let mut all: HashMap<String, Entry> = HashMap::new();
    let mut at_key: HashMap<String, String> = HashMap::new();
    let mut ids: HashMap<String, BTreeMap<String, String>> = HashMap::new();
    let mut list_words: HashSet<String> = HashSet::new();
    let columns = [
        if newer { "Id" } else { "guid" },
        if newer { "Type" } else { "type" },
        "Name",
        "Path",
        "ProductionYear",
        "IndexNumber",
        "ParentIndexNumber",
        "SeriesName",
        "SeriesId",
        "Album",
        "Artists",
        "AlbumArtists",
        "UserDataKey",
        "ProviderIds",
    ];
    f.each(table, &columns, "", |r| {
        let word = r.text(1);
        let Some(kind) = kind_of(&word) else { return Ok(()) };
        if all.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let id = r.id(0);
        if matches!(kind, "set" | "playlist") {
            list_words.insert(word);
        }
        if let Some(key) = r.some_text(12) {
            at_key.entry(key).or_insert_with(|| id.clone());
        }
        for pair in r.text(13).split('|') {
            if let Some((name, number)) = pair.split_once('=') {
                add_id(ids.entry(id.clone()).or_default(), name, number);
            }
        }
        let first = |at: usize| r.some_text(at).and_then(|t| t.split('|').next().map(str::to_owned));
        let path = r.text(3);
        let entry = Entry {
            kind,
            name: super::clipped(&r.text(2)),
            file: end_of(&path),
            path: path_number(&path),
            year: r.whole(4),
            index: r.whole(5),
            above: r.whole(6),
            show: r.some_text(7),
            show_id: r.id(8),
            album: r.some_text(9),
            artist: first(11).or_else(|| first(10)),
        };
        all.insert(id, entry);
        Ok(())
    })?;
    f.each("BaseItemProviders", &["ItemId", "ProviderId", "ProviderValue"], "", |r| {
        let id = r.id(0);
        if all.contains_key(&id) {
            add_id(ids.entry(id).or_default(), &r.text(1), &r.text(2));
        }
        Ok(())
    })?;

    // The people: by their number in the older version, by their id in the newer. Lists always go by the id.
    let mut people: HashMap<String, String> = HashMap::new();
    let mut number_of: HashMap<String, String> = HashMap::new();
    let mut note = |r: &Cells<'_, '_>| {
        if people.len() >= 100_000 {
            return Err(Unread::TooMuch);
        }
        let key = if newer { r.id(0) } else { r.text(2) };
        number_of.insert(r.id(0), key.clone());
        people.insert(key, r.text(1));
        Ok(())
    };
    let columns = ["Id", "Username", "InternalId"];
    match names.as_deref_mut() {
        Some(names) => names.each("Users", &columns, "", &mut note)?,
        None => f.each("Users", &columns, "", &mut note)?,
    }
    let person = |b: &mut Builder, key: &str| b.person(key, people.get(key).map_or("", String::as_str));

    let mut placed: HashMap<String, usize> = HashMap::new();
    let mut place = |b: &mut Builder, id: &str| -> Result<Option<usize>, Unread> {
        if let Some(at) = placed.get(id) {
            return Ok(Some(*at));
        }
        let Some(e) = all.get(id).filter(|e| !matches!(e.kind, "set" | "playlist")) else { return Ok(None) };
        let mut told = Kept {
            kind: e.kind.into(),
            title: e.name.clone(),
            year: e.year,
            ids: ids.get(id).cloned().unwrap_or_default(),
            ..Kept::default()
        };
        if e.kind == "episode" {
            (told.show, told.season, told.number) = (e.show.clone(), e.above, e.index);
            told.show_ids = ids.get(&e.show_id).cloned().unwrap_or_default();
        } else if e.kind == "track" {
            (told.album, told.artist, told.number) = (e.album.clone(), e.artist.clone(), e.index);
        }
        let at = b.thing(Thing { told, file: e.file.clone() })?;
        placed.insert(id.to_owned(), at);
        Ok(Some(at))
    };

    let (marks, columns) = if newer {
        (
            "UserData",
            [
                "ItemId",
                "UserId",
                "Rating",
                "Played",
                "PlayCount",
                "IsFavorite",
                "PlaybackPositionTicks",
                "LastPlayedDate",
                "Likes",
            ],
        )
    } else {
        (
            "UserDatas",
            [
                "key",
                "userId",
                "rating",
                "played",
                "playCount",
                "isFavorite",
                "playbackPositionTicks",
                "lastPlayedDate",
                "likes",
            ],
        )
    };
    let mut unnamed = false;
    f.each(marks, &columns, "", |r| {
        let found = if newer { Some(r.id(0)) } else { at_key.get(&r.text(0)).cloned() };
        let Some(item) = found else { return Ok(()) };
        let (rated, played, ticks, favorite) = (rating(r.real(2)), r.yes(3), r.whole(6).unwrap_or(0), r.yes(5));
        let (liked, disliked) = (r.whole(8) == Some(1), r.whole(8) == Some(0));
        if rated.is_none() && !played && ticks <= 0 && !favorite && !liked && !disliked {
            return Ok(());
        }
        let whole = all.get(&item).is_some_and(|e| e.kind != "show");
        let Some(thing) = place(&mut b, &item)? else { return Ok(()) };
        let key = if newer { r.id(1) } else { r.text(1) };
        unnamed |= !people.contains_key(&key);
        let person = person(&mut b, &key)?;
        let m = b.mark(person, thing)?;
        m.rating = m.rating.or(rated);
        m.liked |= favorite || liked;
        m.disliked |= disliked && !favorite;
        if whole {
            m.watched |= played;
            m.plays = m.plays.max(r.whole(4).unwrap_or(0));
            // Ten million to a second.
            m.position_ms = m.position_ms.max(ticks / 10_000);
            m.at = m.at.max(r.time(7, true));
        }
        Ok(())
    })?;

    // Lists keep what they hold in a text of their own.
    let mut at_path: HashMap<u64, &str> = HashMap::new();
    if !list_words.is_empty() {
        at_path.extend(all.iter().map(|(id, e)| (e.path, id.as_str())));
    }
    let mut held: Vec<(Option<String>, String, Vec<String>)> = Vec::new();
    if !list_words.is_empty() {
        let columns = [if newer { "Type" } else { "type" }, "Name", if newer { "Data" } else { "data" }];
        f.each(table, &columns, "", |r| {
            // The word came from the file, so it is compared here and not put into a statement.
            let is = r.text(0);
            if !list_words.contains(&is) {
                return Ok(());
            }
            let Some(data) = r.json(2) else { return Ok(()) };
            let owner = data["OwnerUserId"].as_str().map(bare_id);
            let children = data["LinkedChildren"].as_array().into_iter().flatten().filter_map(|child| {
                let by_id = ["ItemId", "LibraryItemId"].iter().filter_map(|k| child[*k].as_str()).map(bare_id);
                let by_id = by_id.filter(|id| !id.is_empty()).find(|id| all.contains_key(id));
                by_id.or_else(|| {
                    let path = child["Path"].as_str().filter(|p| !p.is_empty())?;
                    at_path.get(&path_number(path)).map(|id| (*id).to_owned())
                })
            });
            let children: Vec<String> = children.take(MOST_KEPT).collect();
            if held.len() >= super::MOST_LISTS {
                return Err(Unread::TooMuch);
            }
            let set = kind_of(&is) == Some("set");
            // A playlist nobody is named for isn't given to anybody.
            match owner.and_then(|o| number_of.get(&o).cloned()) {
                owner @ Some(_) if !set => held.push((owner, r.text(1), children)),
                _ if set => held.push((None, r.text(1), children)),
                _ => {}
            }
            Ok(())
        })?;
    }
    for (owner, name, children) in held {
        let mut things = Vec::new();
        for id in children {
            things.extend(place(&mut b, &id)?);
        }
        let owner = owner.map(|o| person(&mut b, &o)).transpose()?;
        b.list(owner, &name, things)?;
    }
    let mut done = b.done(BringSource::Items, now);
    done.names_missing = unnamed && !newer && names.is_none();
    Ok(done)
}

// ---- A player's ----------------------------------------------------------------------------------------------------

fn player(f: &mut File, now: i64) -> Result<Brought, Unread> {
    let mut b = Builder::default();
    let me = b.person("", "")?;
    let mut paths: HashMap<i64, String> = HashMap::new();
    f.each("path", &["idPath", "strPath"], "", |r| {
        if paths.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        paths.extend(r.whole(0).map(|id| (id, r.text(1))));
        Ok(())
    })?;
    struct Seen {
        end: Option<String>,
        plays: i64,
        at: Option<i64>,
        place: f64,
    }
    let mut files: HashMap<i64, Seen> = HashMap::new();
    f.each("files", &["idFile", "idPath", "strFilename", "playCount", "lastPlayed"], "", |r| {
        let Some(id) = r.whole(0) else { return Ok(()) };
        if files.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let folder = r.whole(1).and_then(|p| paths.get(&p)).map_or("", String::as_str);
        let end = end_of(&format!("{folder}/{}", r.text(2)));
        files.insert(id, Seen { end, plays: r.whole(3).unwrap_or(0), at: r.time(4, false), place: 0.0 });
        Ok(())
    })?;
    // Type 1 is where somebody stopped; the others are places they marked.
    f.each("bookmark", &["idFile", "timeInSeconds"], " WHERE type = 1", |r| {
        if let Some(seen) = r.whole(0).and_then(|id| files.get_mut(&id)) {
            seen.place = r.real(1).unwrap_or(0.0).clamp(0.0, 1e6);
        }
        Ok(())
    })?;
    let mut ids: HashMap<(String, i64), BTreeMap<String, String>> = HashMap::new();
    f.each("uniqueid", &["media_id", "media_type", "value", "type"], "", |r| {
        let Some(id) = r.whole(0) else { return Ok(()) };
        if ids.len() >= 2 * MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        add_id(ids.entry((super::clipped(&r.text(1)), id)).or_default(), &r.text(3), &r.text(2));
        Ok(())
    })?;
    let mut ids_of = |kind: &str, id: i64| ids.remove(&(kind.to_owned(), id)).unwrap_or_default();
    let watch = |b: &mut Builder, thing: usize, file: Option<&Seen>, rated: Option<f64>| {
        let m = b.mark(me, thing)?;
        m.rating = rated;
        if let Some(seen) = file {
            m.watched = seen.plays > 0;
            m.plays = seen.plays;
            m.position_ms = (seen.place * 1000.0) as i64;
            m.at = seen.at;
        }
        Ok::<_, Unread>(())
    };

    let mut sets: BTreeMap<i64, (String, Vec<usize>)> = BTreeMap::new();
    f.each("sets", &["idSet", "strSet"], "", |r| {
        if sets.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        sets.extend(r.whole(0).map(|id| (id, (r.text(1), Vec::new()))));
        Ok(())
    })?;
    let year = |text: String| text.get(..4).and_then(|y| y.parse::<i64>().ok()).filter(|y| (1800..3000).contains(y));
    let columns = ["idMovie", "idFile", "c00", "premiered", "c07", "c09", "idSet", "userrating"];
    f.each("movie", &columns, "", |r| {
        let Some(id) = r.whole(0) else { return Ok(()) };
        let mut told = Kept {
            kind: "movie".into(),
            title: r.text(2),
            year: year(r.text(3)).or_else(|| year(r.text(4))),
            ids: ids_of("movie", id),
            ..Kept::default()
        };
        // Older versions keep one catalogue's number in the film itself.
        add_id(&mut told.ids, "imdb", &r.text(5));
        let seen = r.whole(1).and_then(|f| files.get(&f));
        let thing = b.thing(Thing { told, file: seen.and_then(|s| s.end.clone()) })?;
        watch(&mut b, thing, seen, rating(r.real(7)))?;
        if let Some((_, held)) = r.whole(6).and_then(|s| sets.get_mut(&s)) {
            held.push(thing);
        }
        Ok(())
    })?;
    let mut shows: HashMap<i64, (String, BTreeMap<String, String>)> = HashMap::new();
    f.each("tvshow", &["idShow", "c00", "c05", "userrating"], "", |r| {
        let Some(id) = r.whole(0) else { return Ok(()) };
        let ids = ids_of("tvshow", id);
        let told =
            Kept { kind: "show".into(), title: r.text(1), year: year(r.text(2)), ids: ids.clone(), ..Kept::default() };
        shows.insert(id, (r.text(1), ids));
        let thing = b.thing(Thing { told, file: None })?;
        watch(&mut b, thing, None, rating(r.real(3)))
    })?;
    f.each("episode", &["idEpisode", "idFile", "idShow", "c00", "c12", "c13", "userrating"], "", |r| {
        let Some(id) = r.whole(0) else { return Ok(()) };
        let show = r.whole(2).and_then(|s| shows.get(&s));
        let told = Kept {
            kind: "episode".into(),
            title: r.text(3),
            ids: ids_of("episode", id),
            show: show.map(|(name, _)| name.clone()),
            show_ids: show.map(|(_, ids)| ids.clone()).unwrap_or_default(),
            season: r.whole(4),
            number: r.whole(5),
            ..Kept::default()
        };
        let seen = r.whole(1).and_then(|f| files.get(&f));
        let thing = b.thing(Thing { told, file: seen.and_then(|s| s.end.clone()) })?;
        watch(&mut b, thing, seen, rating(r.real(6)))
    })?;
    for (name, things) in sets.into_values() {
        b.list(None, &name, things)?;
    }
    Ok(b.done(BringSource::Player, now))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
