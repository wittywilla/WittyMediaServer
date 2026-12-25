// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Browsing for the pages: titles by what they are about (a genre, a studio, a year), by how they sort, and by what the
//! viewer did with them (liked, watched), with the choices a filter bar offers, a show's seasons and episodes, the
//! people in a title and the titles of a person. Every list is read with the viewer's limits in the query, so a child
//! still gets full pages and a true total, and what they may not see is not there.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, ToSql, params_from_iter, types::Value};
use wms_pictures::logos::brand_key;

use crate::facets::language;
use crate::items::{self, COLUMNS, FROM, Item, ItemKind};
use crate::{Error, Library};

/// The most a list gives at once.
pub const MAX_BROWSE: usize = 500;
/// The most ids one browse for ids alone gives.
pub const MAX_BROWSE_IDS: usize = 20_000;

/// The console or system a module says a title is for, over `items i`; NULL when it says none.
pub(crate) const PLATFORM_OF: &str = "coalesce(nullif(json_extract(i.extra, '$.facets.platform'), ''), \
    nullif(json_extract(i.extra, '$.facets.console'), ''), \
    nullif(json_extract(i.extra, '$.fields.\"' || i.identified_by || '.platform\"'), ''), \
    nullif(json_extract(i.extra, '$.fields.\"' || i.identified_by || '.console\"'), ''))";

/// How a browse is ordered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BrowseSort {
    /// By name.
    #[default]
    Title,
    /// Newest to the library first.
    Added,
    /// Newest release first.
    Newest,
    /// Oldest release first.
    Oldest,
    /// Best scored first.
    Rating,
    /// The biggest picture first; a show by its best episode.
    Quality,
    /// In an order that follows the seed, so a page and the next one agree.
    Shuffle,
    /// By its number in what holds it (a season's episodes, an album's songs).
    Number,
    /// By the artist or author, then the name.
    Artist,
    /// By series (a comic's, a book's), then its number.
    Series,
    /// By the album, then the song's place on it.
    Album,
    /// The shortest first.
    Length,
    /// What the viewer played last first: a song, or an album by its songs.
    Played,
    /// What the viewer plays most first: a song, or an album by its songs.
    Plays,
    /// The artist with the most albums first.
    Albums,
    /// By the console or system a module says a title is for, then the name; those without one last.
    Platform,
    /// The photo taken last first; one whose camera noted no day by when it was added.
    Taken,
    /// How well the name answers the search: the words themselves first, then names that begin with them, then those
    /// with a word that does, then the rest. Without a search, by name.
    Relevance,
}

/// Whether a title is a disc. A show is when one of its episodes is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDisc {
    /// It isn't.
    No,
    /// Any disc.
    Any,
    /// A DVD.
    Dvd,
    /// A Blu-ray.
    Bluray,
}

/// What to find. Everything left out is no restriction.
#[derive(Debug, Clone, Default)]
pub struct Browse {
    /// Only this library.
    pub library: Option<i64>,
    /// Only these libraries, when there is more than one (the viewer's own libraries of one kind).
    pub libraries: Vec<i64>,
    /// Only what this title holds.
    pub parent: Option<i64>,
    /// Only these kinds. Without them, only the top level (films, shows, artists, books) is found.
    pub kinds: Vec<ItemKind>,
    /// Only this genre.
    pub genre: Option<String>,
    /// Only this studio.
    pub studio: Option<String>,
    /// Only this network.
    pub network: Option<String>,
    /// Only this tag.
    pub tag: Option<String>,
    /// Only this year.
    pub year: Option<i64>,
    /// Only this decade, by its first year (1990).
    pub decade: Option<i64>,
    /// Only what was added since this time, in seconds since 1970.
    pub added_since: Option<i64>,
    /// Only photos taken on one of these days of any year (MM-DD), and before a day (YYYY-MM-DD).
    pub taken: Option<(Vec<String>, String)>,
    /// Only photos with this person in them, by the name in their files.
    pub pictured: Option<String>,
    /// Nothing longer than this many minutes. A show counts by its first episode, and what has no known length isn't found.
    pub within: Option<i64>,
    /// Only this certificate, as the title says it.
    pub content: Option<String>,
    /// At least this score out of 10.
    pub min_rating: Option<f64>,
    /// Only this size of picture: 4k, 1080p, 720p or sd.
    pub resolution: Option<String>,
    /// Only what the viewer finished (true) or didn't (false).
    pub watched: Option<bool>,
    /// Only what the viewer liked.
    pub liked: bool,
    /// Only songs, and albums with songs, that the viewer has played.
    pub played: bool,
    /// Only what the viewer is part way through, finished, or hasn't started: reading, finished or unread.
    pub reading: Option<String>,
    /// Only this file format (epub, pdf, cbz).
    pub format: Option<String>,
    /// Only what has sound in this language. A show is found by what any of its episodes has, here and below.
    pub audio: Option<String>,
    /// Only what has subtitles in this language, in the file or beside it.
    pub subtitles: Option<String>,
    /// Only what has this format of sound, such as AC-3 5.1.
    pub audio_format: Option<String>,
    /// Only this edition, such as Director's Cut.
    pub edition: Option<String>,
    /// Only the films of this film series.
    pub film_series: Option<String>,
    /// Only what is a disc, or isn't.
    pub on_disc: Option<OnDisc>,
    /// Only what this streaming service lists. Nothing while listings are off.
    pub service: Option<String>,
    /// Only what this person is in.
    pub person: Option<i64>,
    /// Leave out the artists whose name only says that a record is by several people.
    pub somebody: bool,
    /// Only what this artist, author or series is of: the name it holds.
    pub artist: Option<String>,
    /// Only this series (a comic's, a book's).
    pub series: Option<String>,
    /// Only the games of this console or system.
    pub platform: Option<String>,
    /// Words to search for.
    pub search: Option<String>,
    /// Only titles with a backdrop.
    pub with_backdrop: bool,
    /// Only titles with a poster or a cover.
    pub with_poster: bool,
    /// Without this title.
    pub exclude: Option<i64>,
    /// What is kept off the menus instead of what is on them: a library's commercials, for an administrator alone.
    pub off_the_menus: bool,
    /// The order.
    pub sort: BrowseSort,
    /// The other way round.
    pub descending: bool,
    /// What a shuffle follows.
    pub seed: i64,
    /// How many to pass over.
    pub offset: usize,
    /// How many to give, 1 to 500.
    pub limit: usize,
}

/// Where a list in order of name can be started: at one letter, or at what doesn't start with a letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Letter {
    /// What starts with this small letter, a to z.
    Of(u8),
    /// What starts with none of them, which a list writes as `#`.
    Other,
}

impl Letter {
    /// Reads one letter, a to z in either case, or `#`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.as_bytes() {
            [b'#'] => Some(Self::Other),
            [c] if c.is_ascii_alphabetic() => Some(Self::Of(c.to_ascii_lowercase())),
            _ => None,
        }
    }
}

/// What a browse found.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The page.
    pub items: Vec<Item>,
    /// How many there are in all.
    pub total: usize,
}

/// A season of a show and what is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonRow {
    /// Its number.
    pub id: i64,
    /// Its season number: 0 for the specials.
    pub number: i64,
    /// Its name, when it has one of its own.
    pub title: String,
    /// How many episodes.
    pub episodes: i64,
    /// How many the viewer hasn't finished.
    pub unwatched: i64,
}

/// How many a show, season or album holds, and how many of those the viewer hasn't finished.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Episodes, or songs.
    pub total: i64,
    /// Those not finished.
    pub unwatched: i64,
}

/// A person in a title's credits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    /// The person's number.
    pub person: i64,
    /// Their name.
    pub name: String,
    /// cast, guest or crew.
    pub role: String,
    /// Crew: the department.
    pub department: String,
    /// Crew: the job.
    pub job: String,
    /// Who they played.
    pub character: String,
    /// Whether they have a photo (`person-{id}` for getPicture).
    pub photo: bool,
}

/// A person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Their number.
    pub id: i64,
    /// Their name.
    pub name: String,
    /// When and where they were born, when it is known.
    pub born: String,
    /// When they died, when it is known.
    pub died: String,
    /// What they are known for.
    pub known_for: String,
    /// How many titles of the viewer's they are in.
    pub titles: i64,
    /// Whether they have a photo (`person-{id}` for getPicture).
    pub photo: bool,
}

/// Placeholders as the number of the value they stand for, so a clause can say where its values are.
struct Args(Vec<Value>);

impl Args {
    fn push(&mut self, v: impl Into<Value>) -> String {
        self.0.push(v.into());
        format!("?{}", self.0.len())
    }
}

/// The department words a crew filter takes, and the departments each holds.
pub(crate) const DEPARTMENTS: [(&str, &[&str]); 9] = [
    ("directing", &["directing"]),
    ("writing", &["writing"]),
    ("production", &["production"]),
    ("camera", &["camera"]),
    ("lighting", &["lighting"]),
    ("editing", &["editing"]),
    ("sound", &["sound"]),
    ("art", &["art", "visual effects"]),
    ("costume", &["costume & make-up", "costume"]),
];

/// The picture size word of a title or episode (the alias `of`), from its width and height.
pub(crate) fn size_of(of: &str) -> String {
    let (w, h) = (format!("json_extract({of}.extra, '$.width')"), format!("json_extract({of}.extra, '$.height')"));
    format!(
        "CASE WHEN coalesce({w}, 0) >= 3800 OR coalesce({h}, 0) >= 2100 THEN '4k' \
         WHEN coalesce({w}, 0) >= 1900 OR coalesce({h}, 0) >= 1000 THEN '1080p' \
         WHEN coalesce({w}, 0) >= 1200 OR coalesce({h}, 0) >= 700 THEN '720p' \
         WHEN coalesce({w}, 0) > 0 THEN 'sd' END"
    )
}

/// The kind of disc a title or episode (the alias `of`) is, or nothing.
pub(crate) fn title_disc(of: &str) -> String {
    format!("coalesce(json_extract({of}.extra, '$.disc.format'), '')")
}

/// A condition on a title that a show meets when one of its episodes does. `on` writes it for an alias.
fn held(on: impl Fn(&str) -> String) -> String {
    format!(
        "CASE WHEN i.kind = 'show' THEN EXISTS (SELECT 1 FROM items e JOIN items s ON s.id = e.parent_id \
            WHERE s.parent_id = i.id AND e.kind = 'episode' AND e.missing = 0 AND e.hidden = 0 AND ({})) \
         ELSE ({}) END",
        on("e"),
        on("i")
    )
}

/// The values titles have in a list, of one library or of all, as they are written.
fn written(c: &Connection, library: Option<i64>, list: &str) -> Result<Vec<String>, Error> {
    // `?1` is there either way, so that there is one thing to bind.
    let place = match library {
        Some(l) => items::listed_in(c, l)?.replace('?', "?1"),
        None => "?1 IS NULL".to_owned(),
    };
    // Titles with an empty list have no values: said here, the genres are read from their own index, which has none of
    // the episodes and songs.
    let some = if list == "i.genres" { " AND i.genres <> '[]'" } else { "" };
    let sql = format!(
        "SELECT DISTINCT v.value FROM items i, json_each({list}) v \
         WHERE {place}{some} AND v.type = 'text'"
    );
    Ok(c.prepare(&sql)?.query_map([library], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Episodes of a show as (episode) rows, for what a show counts.
const EPISODES_OF_SHOW: &str = "SELECT e.id FROM items e JOIN items s ON s.id = e.parent_id \
    WHERE s.parent_id = i.id AND e.kind = 'episode' AND e.missing = 0 AND e.hidden = 0";

/// Whether the account (the value at `account`) finished a title; a show when it finished every episode it has.
fn watched_sql(account: &str) -> String {
    format!(
        "CASE WHEN i.kind = 'show' THEN (EXISTS ({EPISODES_OF_SHOW}) AND NOT EXISTS (SELECT 1 FROM ({EPISODES_OF_SHOW}) w \
            WHERE NOT EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {account} AND q.item_id = w.id AND q.watched = 1))) \
         ELSE EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {account} AND q.item_id = i.id AND q.watched = 1) END"
    )
}

/// The conditions of a browse, with `spelled` in place of the search words when that is given.
fn clauses(viewer: &Viewer, b: &Browse, c: &Connection, spelled: Option<&str>) -> Result<(String, Vec<Value>), Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let mut a = Args(limit_args);
    let mut filters: Vec<String> = vec![
        "i.missing = 0".into(),
        if b.off_the_menus && viewer.is_admin() { "i.hidden = 1" } else { "i.hidden = 0" }.into(),
        format!("({limits_sql})"),
        "i.id NOT IN (SELECT item_id FROM item_links)".into(),
    ];
    let account = viewer.account.id;
    if let Some(library) = b.library {
        if !viewer.limits.allows_library(library) {
            return Err(Error::NotFound);
        }
        let n = a.push(library);
        filters.push(items::listed_in(c, library)?.replace('?', &n));
    }
    if !b.libraries.is_empty() {
        let marks: Vec<String> =
            b.libraries.iter().filter(|l| viewer.limits.allows_library(**l)).map(|l| a.push(*l)).collect();
        filters.push(if marks.is_empty() { "0".into() } else { format!("i.library_id IN ({})", marks.join(", ")) });
    }
    match (b.parent, b.kinds.is_empty()) {
        (Some(parent), _) => {
            let parent = items::get(c, viewer, parent)?;
            let n = a.push(parent.id);
            filters.push(format!("i.parent_id = {n}"));
        }
        (None, true) => filters.push("i.parent_id IS NULL AND i.kind != 'extra'".into()),
        (None, false) => {}
    }
    if !b.kinds.is_empty() {
        let marks: Vec<String> = b.kinds.iter().map(|k| a.push(k.word().to_owned())).collect();
        filters.push(format!("i.kind IN ({})", marks.join(", ")));
    }
    // What holds a title shares its genres and studios: an episode has its show's. Only the title's own are matched.
    if let Some(genre) = &b.genre {
        // Every spelling the category stands for.
        let all = written(c, b.library, "i.genres")?;
        let names = crate::categories::Arranged::read(c, b.library)?.spellings(genre, &all);
        let marks: Vec<String> = names.into_iter().map(|n| a.push(n)).collect();
        filters.push(format!(
            "EXISTS (SELECT 1 FROM json_each(i.genres) g WHERE g.value COLLATE NOCASE IN ({}))",
            marks.join(", ")
        ));
    }
    if let Some(studio) = &b.studio {
        let key = brand_key(studio);
        let names = written(c, b.library, "i.studios")?.into_iter().filter(|s| brand_key(s) == key);
        let marks: Vec<String> = names.map(|n| a.push(n)).collect();
        filters.push(format!("EXISTS (SELECT 1 FROM json_each(i.studios) g WHERE g.value IN ({}))", marks.join(", ")));
    }
    if let Some(network) = &b.network {
        let key = brand_key(network);
        let names = written(c, b.library, "json_array(json_extract(i.extra, '$.network'))")?;
        let marks: Vec<String> = names.into_iter().filter(|s| brand_key(s) == key).map(|n| a.push(n)).collect();
        filters.push(format!("json_extract(i.extra, '$.network') IN ({})", marks.join(", ")));
    }
    if let Some(tag) = &b.tag {
        let n = a.push(tag.clone());
        filters.push(format!("EXISTS (SELECT 1 FROM json_each(i.tags) g WHERE g.value = {n} COLLATE NOCASE)"));
    }
    if let Some(year) = b.year {
        let n = a.push(year);
        filters.push(format!("i.year = {n}"));
    }
    if let Some(decade) = b.decade {
        let (from, to) = (a.push(decade), a.push(decade + 9));
        filters.push(format!("i.year BETWEEN {from} AND {to}"));
    }
    if let Some(minutes) = b.within {
        let n = a.push(minutes.saturating_mul(60_000));
        filters.push(format!("({}) BETWEEN 1 AND {n}", crate::sofa::LENGTH));
    }
    if let Some(content) = &b.content {
        let n = a.push(content.clone());
        filters.push(format!("i.content_rating = {n} COLLATE NOCASE"));
    }
    if let Some((days, before)) = &b.taken {
        let days: Vec<String> = days.iter().map(|d| a.push(d.clone())).collect();
        let before = a.push(before.clone());
        filters.push(format!(
            "i.id IN (SELECT f.item_id FROM photo_facts f WHERE f.taken_at IS NOT NULL
               AND substr(f.taken_at, 6, 5) IN ({}) AND f.taken_at < {before})",
            days.join(", ")
        ));
    }
    if let Some(name) = &b.pictured {
        let n = a.push(name.clone());
        filters.push(format!("i.id IN (SELECT w.item_id FROM photo_people w WHERE w.name = {n})"));
    }
    if let Some(since) = b.added_since {
        let n = a.push(since);
        filters.push(format!("i.added_at >= {n}"));
    }
    if let Some(min) = b.min_rating {
        let n = a.push(min);
        filters.push(format!("i.rating >= {n}"));
    }
    if let Some(size) = &b.resolution {
        let n = a.push(size.to_ascii_lowercase());
        filters.push(held(|of| format!("({}) = {n}", size_of(of))));
    }
    if let Some(watched) = b.watched {
        let n = a.push(account);
        let sql = watched_sql(&n);
        filters.push(if watched { format!("({sql})") } else { format!("NOT ({sql})") });
    }
    if b.liked {
        let n = a.push(account);
        filters.push(format!(
            "EXISTS (SELECT 1 FROM item_reactions r WHERE r.account_id = {n} AND r.item_id = i.id AND r.value = 1)"
        ));
    }
    if b.played {
        let n = a.push(account);
        filters.push(format!("EXISTS (SELECT 1 FROM {} WHERE {})", LISTENED, listened(&n)));
    }
    if let Some(state) = &b.reading {
        let n = a.push(account);
        let started = format!(
            "EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {n} AND q.item_id = i.id AND q.watched = 0 AND q.position_ms > 0)"
        );
        let finished = format!(
            "EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {n} AND q.item_id = i.id AND q.watched = 1)"
        );
        filters.push(match state.as_str() {
            "reading" => started,
            "finished" => finished,
            _ => format!("NOT {started} AND NOT {finished}"),
        });
    }
    if let Some(format) = &b.format {
        let wanted: Vec<&str> = match format.as_str() {
            "cbz" => vec!["cbz", "cbr", "cb7", "cbt"],
            other => vec![other],
        };
        let marks: Vec<String> = wanted.iter().map(|f| a.push((*f).to_owned())).collect();
        filters.push(format!("json_extract(i.extra, '$.format') IN ({})", marks.join(", ")));
    }
    if let Some(wanted) = b.audio.as_deref().and_then(language) {
        let tags = written(c, b.library, "json_extract(i.extra, '$.audioLangs')")?;
        let marks: Vec<String> =
            tags.into_iter().filter(|t| language(t).as_ref() == Some(&wanted)).map(|t| a.push(t)).collect();
        let marks = marks.join(", ");
        filters.push(held(|of| {
            format!(
                "EXISTS (SELECT 1 FROM json_each(json_extract({of}.extra, '$.audioLangs')) l WHERE l.value IN ({marks}))"
            )
        }));
    }
    if let Some(wanted) = b.subtitles.as_deref().and_then(language) {
        let mut tags = written(c, b.library, "json_extract(i.extra, '$.subLangs')")?;
        let mut beside = c.prepare(
            "SELECT DISTINCT json_extract(facts, '$.language') FROM side_files
             WHERE role = 'subtitle' AND json_extract(facts, '$.language') IS NOT NULL",
        )?;
        for tag in beside.query_map([], |r| r.get::<_, String>(0))? {
            tags.push(tag?);
        }
        let marks: Vec<String> =
            tags.into_iter().filter(|t| language(t).as_ref() == Some(&wanted)).map(|t| a.push(t)).collect();
        let marks = marks.join(", ");
        filters.push(held(|of| {
            format!(
                "EXISTS (SELECT 1 FROM json_each(json_extract({of}.extra, '$.subLangs')) l WHERE l.value IN ({marks})) \
                 OR EXISTS (SELECT 1 FROM side_files f WHERE f.item_id = {of}.id AND f.role = 'subtitle' \
                   AND json_extract(f.facts, '$.language') IN ({marks}))"
            )
        }));
    }
    if let Some(format) = &b.audio_format {
        let n = a.push(format.clone());
        filters.push(held(|of| format!("json_extract({of}.extra, '$.audioFormat') = {n} COLLATE NOCASE")));
    }
    if let Some(edition) = &b.edition {
        let n = a.push(edition.trim().to_lowercase());
        filters.push(format!(
            "instr('|' || lower(coalesce(json_extract(i.extra, '$.edition'), '')) || '|', '|' || {n} || '|') > 0"
        ));
    }
    if let Some(series) = &b.film_series {
        let n = a.push(series.clone());
        filters.push(format!("json_extract(i.extra, '$.series') = {n} COLLATE NOCASE"));
    }
    if let Some(on) = b.on_disc {
        filters.push(held(|of| {
            let disc = title_disc(of);
            match on {
                OnDisc::No => format!("{disc} = ''"),
                OnDisc::Any => format!("{disc} != ''"),
                OnDisc::Dvd => format!("{disc} = 'dvd'"),
                OnDisc::Bluray => format!("{disc} = 'bluray'"),
            }
        }));
    }
    if let Some(service) = &b.service {
        if crate::describe::listings::listings_on(c) {
            let n = a.push(service.clone());
            filters.push(format!("i.id IN (SELECT l.item_id FROM item_listings l WHERE l.service = {n})"));
        } else {
            filters.push("0".into());
        }
    }
    if let Some(person) = b.person {
        let n = a.push(person);
        filters.push(format!(
            "(i.id IN (SELECT cr.item_id FROM credits cr WHERE cr.person_id = {n}) OR EXISTS (SELECT 1 FROM credits cr \
               JOIN items e ON e.id = cr.item_id JOIN items s ON s.id = e.parent_id \
             WHERE cr.person_id = {n} AND s.parent_id = i.id AND e.kind = 'episode' AND e.missing = 0 AND e.hidden = 0))"
        ));
    }
    if b.somebody {
        filters.push(crate::browse_music::names_somebody("i"));
    }
    if let Some(artist) = &b.artist {
        let n = a.push(artist.clone());
        filters.push(format!("(i.album_artist = {n} COLLATE NOCASE OR i.artist = {n} COLLATE NOCASE)"));
    }
    if let Some(series) = &b.series {
        let n = a.push(series.clone());
        filters.push(format!("i.album = {n} COLLATE NOCASE"));
    }
    if let Some(platform) = &b.platform {
        let n = a.push(platform.clone());
        filters.push(format!("{PLATFORM_OF} = {n} COLLATE NOCASE"));
    }
    if let Some(words) = b.search.as_ref().filter(|_| b.off_the_menus) {
        // What is kept off the menus isn't in the search index: its name is looked at.
        for word in words.split_whitespace().take(12) {
            let n = a.push(word.to_owned());
            filters.push(format!("instr(lower(i.title), lower({n})) > 0"));
        }
    } else if let Some(words) = &b.search {
        let Some(fts) = spelled.map(str::to_owned).or_else(|| crate::search::fts_query(words)) else {
            filters.push("0".into());
            return Ok((filters.join(" AND "), a.0));
        };
        let n = a.push(fts);
        filters.push(format!("i.id IN (SELECT rowid FROM items_search WHERE items_search MATCH {n})"));
    }
    if b.with_backdrop {
        filters.push("EXISTS (SELECT 1 FROM item_pictures bp WHERE bp.item_id = i.id AND bp.role = 'backdrop')".into());
    }
    if b.with_poster {
        filters.push(
            "EXISTS (SELECT 1 FROM item_pictures pp WHERE pp.item_id = i.id AND pp.role IN ('poster', 'cover'))".into(),
        );
    }
    if let Some(id) = b.exclude {
        let n = a.push(id);
        filters.push(format!("i.id != {n}"));
    }
    Ok((filters.join(" AND "), a.0))
}

/// What an account did with a song, or with the songs of an album.
const LISTENED: &str = "items t JOIN progress q ON q.item_id = t.id";

fn listened(account: &str) -> String {
    format!(
        "q.account_id = {account} AND (q.play_count > 0 OR q.position_ms > 0) AND t.missing = 0 AND t.hidden = 0 \
           AND t.id IN (SELECT i.id UNION ALL SELECT k.id FROM items k WHERE k.parent_id = i.id AND i.kind = 'album')"
    )
}

/// The name a list in order of name is sorted by.
const BY_NAME: &str = "i.sort_title COLLATE NOCASE";

/// What a browse finds by: its conditions and their values, how many titles meet them, and the words it was answered
/// with. A search that finds next to nothing is tried again with its words put right.
struct FoundBy {
    conditions: String,
    args: Vec<Value>,
    total: usize,
    words: Option<String>,
}

fn found_by(c: &Connection, viewer: &Viewer, b: &Browse) -> Result<FoundBy, Error> {
    let count = |conditions: &str, args: &[Value]| -> Result<usize, Error> {
        let sql = format!("SELECT count(*) FROM {FROM} WHERE {conditions}");
        let found: i64 = c.query_row(&sql, params_from_iter(args), |r| r.get(0))?;
        Ok(usize::try_from(found).unwrap_or(0))
    };
    let (conditions, args) = clauses(viewer, b, c, None)?;
    let total = count(&conditions, &args)?;
    let typed = b.search.as_deref().filter(|_| !b.off_the_menus);
    if let Some(typed) = typed.filter(|_| total < crate::search::FEW)
        && let Some(put_right) = crate::search::respelled(c, typed)?
    {
        let (conditions, args) = clauses(viewer, b, c, Some(&put_right.query))?;
        let total = count(&conditions, &args)?;
        return Ok(FoundBy { conditions, args, total, words: Some(put_right.words) });
    }
    let words = b.search.as_deref().map(|typed| crate::search::words_of(typed).join(" "));
    Ok(FoundBy { conditions, args, total, words })
}

fn order_of(b: &Browse, a: &mut Vec<Value>, account: i64, words: Option<&str>) -> String {
    let turned = |natural_desc: bool| if natural_desc != b.descending { "DESC" } else { "ASC" };
    let (key, natural_desc) = match b.sort {
        // By name as a reader sorts it, capitals or not. The id settles titles of one name.
        BrowseSort::Title => {
            let dir = turned(false);
            return format!("{BY_NAME} {dir}, i.id {dir}");
        }
        BrowseSort::Added => ("i.added_at", true),
        BrowseSort::Relevance => {
            let dir = turned(false);
            let by_name = format!("{BY_NAME} {dir}, i.id {dir}");
            let Some(words) = words.filter(|w| !w.is_empty()) else { return by_name };
            a.push(Value::Text(words.to_owned()));
            let q = format!("?{}", a.len());
            // The name as written, and as it sorts: without its article.
            let (title, sorted) = ("lower(i.title)", "lower(i.sort_title)");
            return format!(
                "CASE WHEN {title} = {q} OR {sorted} = {q} THEN 0 \
                      WHEN instr({title}, {q}) = 1 OR instr({sorted}, {q}) = 1 THEN 1 \
                      WHEN instr(' ' || {title}, ' ' || {q}) > 0 THEN 2 ELSE 3 END {dir}, {by_name}"
            );
        }
        BrowseSort::Taken => (
            "coalesce((SELECT substr(f.taken_at, 1, 19) FROM photo_facts f WHERE f.item_id = i.id),
               strftime('%Y-%m-%dT%H:%M:%S', i.added_at, 'unixepoch'))",
            true,
        ),
        BrowseSort::Newest => ("coalesce(i.year, 0)", true),
        BrowseSort::Oldest => ("coalesce(i.year, 9999)", false),
        BrowseSort::Rating => ("coalesce(i.rating, 0)", true),
        // An author's books keep their series together and in order, whichever way the authors run.
        BrowseSort::Artist if b.kinds.iter().any(|k| matches!(k, ItemKind::Book | ItemKind::Comic)) => {
            return format!(
                "lower(coalesce(i.album_artist, i.artist, '')) {}, lower(coalesce(i.album, '')), coalesce(i.number, 0), i.sort_title, i.id",
                turned(false)
            );
        }
        BrowseSort::Number => ("coalesce(i.disc_number, 1) * 100000 + coalesce(i.number, 0)", false),
        BrowseSort::Artist => ("lower(coalesce(i.album_artist, i.artist, ''))", false),
        BrowseSort::Series => ("lower(coalesce(i.album, '')) || printf('%08d', coalesce(i.number, 0))", false),
        BrowseSort::Album => {
            // Turned around, an album's songs keep their order.
            return format!(
                "lower(coalesce(i.album, '')) {}, coalesce(i.disc_number, 0), coalesce(i.number, 0), i.sort_title, i.id",
                turned(false)
            );
        }
        BrowseSort::Length => ("coalesce(i.runtime_ms, 0)", false),
        BrowseSort::Platform => {
            let dir = turned(false);
            return format!("lower(coalesce({PLATFORM_OF}, char(1114111))) {dir}, i.sort_title {dir}, i.id {dir}");
        }
        BrowseSort::Played | BrowseSort::Plays => {
            a.push(Value::Integer(account));
            let what = listened(&format!("?{}", a.len()));
            let of = |sum: &str| format!("coalesce((SELECT {sum} FROM {LISTENED} WHERE {what}), 0) {}", turned(true));
            if b.sort == BrowseSort::Played {
                // What was never played is last, whichever way round.
                return format!(
                    "EXISTS (SELECT 1 FROM {LISTENED} WHERE {what}) DESC, {}, i.sort_title, i.id",
                    of("max(q.updated_at)")
                );
            }
            // As often played: the one listened to for longer.
            let long =
                "sum((SELECT sum(l.seconds) FROM play_log l WHERE l.account_id = q.account_id AND l.item_id = t.id))";
            return format!("{}, {}, i.sort_title, i.id", of("sum(q.play_count)"), of(long));
        }
        BrowseSort::Albums => {
            return format!(
                "(SELECT count(*) FROM items k WHERE k.library_id = i.library_id AND k.kind = 'album' AND k.missing = 0 AND k.hidden = 0 \
                   AND (k.parent_id = i.id OR k.album_artist = i.title COLLATE NOCASE)) {}, i.sort_title, i.id",
                turned(true)
            );
        }
        BrowseSort::Quality => {
            let pixels = |of: &str| {
                format!(
                    "coalesce(json_extract({of}.extra, '$.width'), 0) * coalesce(json_extract({of}.extra, '$.height'), 0)"
                )
            };
            let dir = if b.descending { "ASC" } else { "DESC" };
            return format!(
                "CASE WHEN i.kind = 'show' THEN (SELECT coalesce(max({}), 0) FROM items e JOIN items s ON s.id = e.parent_id \
                   WHERE s.parent_id = i.id AND e.kind = 'episode' AND e.missing = 0 AND e.hidden = 0) \
                 ELSE {} END {dir}, i.sort_title, i.id",
                pixels("e"),
                pixels("i")
            );
        }
        BrowseSort::Shuffle => {
            a.push(Value::Integer(b.seed.rem_euclid(1 << 31)));
            return format!("((i.id + ?{}) * 2654435761) % 4294967296, i.id", a.len());
        }
    };
    let desc = natural_desc != b.descending;
    let dir = if desc { "DESC" } else { "ASC" };
    format!("{key} {dir}, i.sort_title {dir}, i.id {dir}")
}

pub(crate) fn browse(c: &Connection, viewer: &Viewer, b: &Browse) -> Result<Found, Error> {
    let FoundBy { conditions: base, mut args, total, words } = found_by(c, viewer, b)?;
    let order = order_of(b, &mut args, viewer.account.id, words.as_deref());
    let limit = b.limit.clamp(1, MAX_BROWSE) as i64;
    args.push(Value::Integer(limit));
    let n = args.len();
    args.push(Value::Integer(b.offset as i64));
    let sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE {base} ORDER BY {order} LIMIT ?{n} OFFSET ?{}", n + 1);
    let found = c
        .prepare(&sql)?
        .query_map(params_from_iter(args.iter().map(|v| v as &dyn ToSql)), items::item)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Found { items: found, total })
}

/// How far into a list in order of name a letter begins: where the first title of that letter stands, or else where the
/// next one after it does, or the end. One count along the index of names, under the same conditions as the list.
pub(crate) fn starts_at(c: &Connection, viewer: &Viewer, b: &Browse, letter: Letter) -> Result<usize, Error> {
    if b.sort != BrowseSort::Title {
        return Err(Error::Invalid {
            field: "startsAt".into(),
            message: "You can jump to a letter only when the list is in order of name.".into(),
        });
    }
    let (base, args) = match b.search {
        // A search counts first, to know whether its words were put right.
        Some(_) => {
            let found = found_by(c, viewer, b)?;
            (found.conditions, found.args)
        }
        None => clauses(viewer, b, c, None)?,
    };
    let count = |beyond: &str, bound: char| -> Result<usize, Error> {
        let mut args = args.clone();
        args.push(Value::Text(bound.into()));
        let sql = format!("SELECT count(*) FROM {FROM} WHERE {base} AND {BY_NAME} {beyond} ?{}", args.len());
        let found: i64 = c.query_row(&sql, params_from_iter(&args), |r| r.get(0))?;
        Ok(usize::try_from(found).unwrap_or(0))
    };
    // How many stand before the letter: those of earlier names, or turned around those of later ones. What isn't a
    // letter stands on both sides of them, digits and marks before `a` and other alphabets after `z`, which `{` follows.
    match (letter, b.descending) {
        (Letter::Of(l), false) => count("<", char::from(l)),
        (Letter::Of(l), true) => count(">=", char::from(l + 1)),
        (Letter::Other, false) => {
            // With nothing before `a`: the first of what stands after `z`, or else the next names there are, from `a`.
            if count("<", 'a')? == 0 && count(">=", '{')? > 0 { count("<", '{') } else { Ok(0) }
        }
        (Letter::Other, true) => {
            if count(">=", '{')? > 0 {
                Ok(0)
            } else {
                count(">=", 'a')
            }
        }
    }
}

/// The ids alone of what [`browse`] finds, in the same order, up to [`MAX_BROWSE_IDS`] from the offset.
fn browse_ids(c: &Connection, viewer: &Viewer, b: &Browse) -> Result<(Vec<i64>, usize), Error> {
    let FoundBy { conditions: base, mut args, total, words } = found_by(c, viewer, b)?;
    let order = order_of(b, &mut args, viewer.account.id, words.as_deref());
    args.push(Value::Integer(MAX_BROWSE_IDS as i64));
    let n = args.len();
    args.push(Value::Integer(b.offset as i64));
    let sql = format!("SELECT i.id FROM {FROM} WHERE {base} ORDER BY {order} LIMIT ?{n} OFFSET ?{}", n + 1);
    let found = c
        .prepare(&sql)?
        .query_map(params_from_iter(args.iter().map(|v| v as &dyn ToSql)), |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((found, total))
}

/// How many episodes each show, season or album holds and how many of those the viewer hasn't finished.
fn counts(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<HashMap<i64, Counts>, Error> {
    let mut found = HashMap::new();
    for id in ids {
        let (total, unwatched): (i64, i64) = c.query_row(
            "SELECT count(*), coalesce(sum(NOT EXISTS (SELECT 1 FROM progress q WHERE q.account_id = ?2 AND q.item_id = x.id AND q.watched = 1)), 0)
             FROM items x
             WHERE x.missing = 0 AND x.hidden = 0 AND x.kind IN ('episode', 'track')
               AND (x.parent_id = ?1 OR x.parent_id IN (SELECT s.id FROM items s WHERE s.parent_id = ?1))",
            [id, &viewer.account.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        found.insert(*id, Counts { total, unwatched });
    }
    Ok(found)
}

fn seasons(c: &Connection, viewer: &Viewer, show: i64) -> Result<Vec<SeasonRow>, Error> {
    let show = items::get(c, viewer, show)?;
    if show.kind != ItemKind::Show {
        return Err(Error::NotFound);
    }
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(show.id));
    let n = args.len();
    let sql = format!(
        "SELECT {COLUMNS} FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.parent_id = ?{n} AND i.kind = 'season' \
         ORDER BY coalesce(i.number, 0) < 1, coalesce(i.number, 0), i.id"
    );
    let found: Vec<Item> =
        c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<_, _>>()?;
    let ids: Vec<i64> = found.iter().map(|s| s.id).collect();
    let held = counts(c, viewer, &ids)?;
    Ok(found
        .into_iter()
        .map(|s| {
            let k = held.get(&s.id).copied().unwrap_or_default();
            // A season's own name, unless it is only "Season 2" again.
            let number = s.number.unwrap_or(0);
            let plain = format!("Season {number}");
            let title = if s.title.eq_ignore_ascii_case(&plain) { String::new() } else { s.title };
            SeasonRow { id: s.id, number, title, episodes: k.total, unwatched: k.unwatched }
        })
        .filter(|s| s.episodes > 0)
        .collect())
}

/// The season to show when none was asked for: the first with something left to watch, else the first that isn't the
/// specials.
fn default_season(rows: &[SeasonRow]) -> Option<i64> {
    let next = rows.iter().find(|s| s.number > 0 && s.unwatched > 0);
    let first = rows.iter().find(|s| s.number > 0).or(rows.first());
    next.or(first).map(|s| s.number)
}

fn credits(c: &Connection, viewer: &Viewer, item: i64) -> Result<Vec<Credit>, Error> {
    let found = items::get(c, viewer, item)?;
    let sql = "SELECT p.id, p.name, cr.role, cr.department, cr.job, cr.character, coalesce(p.photo, '') != '' FROM credits cr
               JOIN people p ON p.id = cr.person_id WHERE cr.item_id = ?1 ORDER BY cr.role = 'crew', cr.position, p.name";
    Ok(c.prepare(sql)?
        .query_map([found.id], |r| {
            Ok(Credit {
                person: r.get(0)?,
                name: r.get(1)?,
                role: r.get(2)?,
                department: r.get(3)?,
                job: r.get(4)?,
                character: r.get(5)?,
                photo: r.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// The guest stars of a season, those in the most episodes first.
fn season_guests(c: &Connection, viewer: &Viewer, show: i64, season: i64) -> Result<Vec<Credit>, Error> {
    let show = items::get(c, viewer, show)?;
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(show.id));
    args.push(Value::Integer(season));
    let (s, n) = (args.len() - 1, args.len());
    let sql = format!(
        "SELECT ps.id, ps.name, min(cr.character), coalesce(ps.photo, '') != '' FROM {FROM}
           JOIN credits cr ON cr.item_id = i.id JOIN people ps ON ps.id = cr.person_id
         WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.kind = 'episode' AND g.id = ?{s}
           AND coalesce(p.number, 0) = ?{n} AND cr.role = 'guest'
         GROUP BY ps.id ORDER BY count(DISTINCT i.id) DESC, min(cr.position), ps.name"
    );
    Ok(c.prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            Ok(Credit {
                person: r.get(0)?,
                name: r.get(1)?,
                role: "guest".into(),
                department: String::new(),
                job: String::new(),
                character: r.get(2)?,
                photo: r.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Whether a credit belongs to a part of the credits: all, cast, guests, a department, or crew (everyone behind the
/// camera).
pub fn credit_in_part(credit: &Credit, part: &str) -> bool {
    match part {
        "" | "all" => true,
        "cast" => credit.role == "cast",
        "guests" | "guest" => credit.role == "guest",
        "crew" => credit.role == "crew",
        other => {
            let departments = DEPARTMENTS.iter().find(|(word, _)| *word == other).map(|(_, d)| *d);
            credit.role == "crew"
                && departments.is_some_and(|d| d.iter().any(|d| credit.department.eq_ignore_ascii_case(d)))
        }
    }
}

fn person(c: &Connection, viewer: &Viewer, id: i64) -> Result<Person, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(id));
    let n = args.len();
    let titles: i64 = c.query_row(
        &format!(
            "SELECT count(DISTINCT i.id) FROM credits cr JOIN items i ON i.id = cr.item_id
               LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
             WHERE cr.person_id = ?{n} AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})"
        ),
        params_from_iter(&args),
        |r| r.get(0),
    )?;
    let (name, details, photo): (String, String, bool) = c
        .query_row("SELECT name, details, coalesce(photo, '') != '' FROM people WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?
        .ok_or(Error::NotFound)?;
    if titles == 0 {
        // Someone who is only in what the viewer may not see isn't there for them.
        return Err(Error::NotFound);
    }
    let d: serde_json::Value = serde_json::from_str(&details).unwrap_or_default();
    let text = |k: &str| d[k].as_str().unwrap_or_default().to_owned();
    let place = |when: String, place: String| match (when.is_empty(), place.is_empty()) {
        (false, false) => format!("{when}, {place}"),
        (false, true) => when,
        _ => place,
    };
    Ok(Person {
        id,
        name,
        born: place(text("born"), text("birthplace")),
        died: text("died"),
        known_for: text("knownFor"),
        titles,
        photo,
    })
}

/// The films and shows of a person (not their episodes, which the show stands for), newest first. A part keeps the
/// credits of that part.
fn filmography(
    c: &Connection,
    viewer: &Viewer,
    person: i64,
    part: &str,
    offset: usize,
    limit: usize,
) -> Result<Found, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(person));
    let n = args.len();
    let mut kept: Vec<String> = Vec::new();
    match part {
        "" | "all" => {}
        "cast" | "guests" | "guest" | "crew" => {
            kept.push(format!("cr.role = '{}'", if part == "guests" { "guest" } else { part }));
        }
        other => {
            let Some((_, departments)) = DEPARTMENTS.iter().find(|(word, _)| *word == other) else {
                return Ok(Found::default());
            };
            let list: Vec<String> = departments.iter().map(|d| format!("'{d}'")).collect();
            kept.push(format!("cr.role = 'crew' AND lower(cr.department) IN ({})", list.join(", ")));
        }
    }
    let filter = if kept.is_empty() { String::new() } else { format!("AND {}", kept.join(" AND ")) };
    let base = format!(
        "FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.kind IN ('movie', 'show', 'video') \
         AND i.id IN (SELECT cr.item_id FROM credits cr WHERE cr.person_id = ?{n} {filter})"
    );
    let total: i64 = c.query_row(&format!("SELECT count(*) {base}"), params_from_iter(&args), |r| r.get(0))?;
    args.push(Value::Integer(limit.clamp(1, MAX_BROWSE) as i64));
    args.push(Value::Integer(offset as i64));
    let (l, o) = (args.len() - 1, args.len());
    let sql =
        format!("SELECT {COLUMNS} {base} ORDER BY coalesce(i.year, 0) DESC, i.sort_title, i.id LIMIT ?{l} OFFSET ?{o}");
    let items = c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<Vec<_>, _>>()?;
    Ok(Found { items, total: usize::try_from(total).unwrap_or(0) })
}

/// The title with this name and artist, such as an album.
fn named(
    c: &Connection,
    viewer: &Viewer,
    library: i64,
    kind: ItemKind,
    title: &str,
    artist: Option<&str>,
) -> Result<Item, Error> {
    if !viewer.limits.allows_library(library) {
        return Err(Error::NotFound);
    }
    let (limits_sql, mut args) = items::limits(viewer);
    let mut filters = vec!["i.missing = 0".to_owned(), "i.hidden = 0".to_owned(), format!("({limits_sql})")];
    for (sql, value) in [
        ("i.library_id = ?", Value::Integer(library)),
        ("i.kind = ?", Value::Text(kind.word().to_owned())),
        ("i.title = ? COLLATE NOCASE", Value::Text(title.to_owned())),
    ] {
        args.push(value);
        filters.push(sql.replace('?', &format!("?{}", args.len())));
    }
    if let Some(artist) = artist.filter(|a| !a.is_empty()) {
        args.push(Value::Text(artist.to_owned()));
        let n = args.len();
        filters.push(format!("(i.album_artist = ?{n} COLLATE NOCASE OR i.artist = ?{n} COLLATE NOCASE)"));
    }
    let sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE {} ORDER BY i.id LIMIT 1", filters.join(" AND "));
    c.prepare(&sql)?.query_row(params_from_iter(&args), items::item).optional()?.ok_or(Error::NotFound)
}

/// The formats of a title's files, with their sizes.
fn formats_of(c: &Connection, viewer: &Viewer, item: i64) -> Result<Vec<(String, i64)>, Error> {
    let found = items::get(c, viewer, item)?;
    let mut stmt = c.prepare("SELECT path, size FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part")?;
    let rows: Vec<(String, i64)> =
        stmt.query_map([found.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(path, size)| (path.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase()), size))
        .collect())
}

/// The one kind of reading a books library holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlyBooks {
    /// Comics, some of which may be documents: many comics are PDFs.
    Comics,
    /// Documents of fixed pages: PDF, DjVu and XPS.
    Documents,
}

impl Library {
    /// The ids alone of a browse, for choosing everything at once.
    pub async fn browse_ids(&self, viewer: &Viewer, query: Browse) -> Result<(Vec<i64>, usize), Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| browse_ids(c, &viewer, &query)).await
    }

    /// Titles by what they are about and how they sort, a page at a time.
    pub async fn browse(&self, viewer: &Viewer, query: Browse) -> Result<Found, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| browse(c, &viewer, &query)).await
    }

    /// Where a letter begins in what [`Self::browse`] finds: the offset to ask for. Only in order of name.
    pub async fn starts_at(&self, viewer: &Viewer, query: Browse, letter: Letter) -> Result<usize, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| starts_at(c, &viewer, &query, letter)).await
    }

    /// A show's seasons, with how many episodes each holds and how many the viewer hasn't finished.
    pub async fn seasons(&self, viewer: &Viewer, show: i64) -> Result<Vec<SeasonRow>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| seasons(c, &viewer, show)).await
    }

    /// A season of a show, in order: the one asked for, else the one of the next episode to watch, else the first that
    /// isn't the specials. Gives the episodes and the season's number.
    pub async fn season_episodes(
        &self,
        viewer: &Viewer,
        show: i64,
        season: Option<i64>,
        offset: usize,
        limit: usize,
    ) -> Result<(Found, Option<i64>), Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let rows = seasons(c, &viewer, show)?;
                let number = match season {
                    Some(n) => Some(n),
                    None => default_season(&rows),
                };
                let Some(row) = number.and_then(|n| rows.iter().find(|s| s.number == n)) else {
                    return Ok((Found::default(), number));
                };
                let query = Browse {
                    parent: Some(row.id),
                    kinds: vec![ItemKind::Episode],
                    sort: BrowseSort::Number,
                    offset,
                    limit,
                    ..Browse::default()
                };
                Ok((browse(c, &viewer, &query)?, number))
            })
            .await
    }

    /// How many episodes (or songs) each of these shows, seasons or albums holds, and how many the viewer hasn't
    /// finished.
    pub async fn counts(&self, viewer: &Viewer, ids: &[i64]) -> Result<HashMap<i64, Counts>, Error> {
        let (viewer, ids) = (viewer.clone(), ids.to_vec());
        self.db.read(move |c| counts(c, &viewer, &ids)).await
    }

    /// When each library was last scanned, in seconds; one that never was isn't in it.
    pub async fn last_scans(&self) -> Result<HashMap<i64, i64>, Error> {
        self.db.read(crate::scan::store::last_scans).await
    }

    /// Which of these titles are on the viewer's Watch later list.
    pub async fn on_watch_later(&self, viewer: &Viewer, ids: &[i64]) -> Result<HashSet<i64>, Error> {
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        let (account, ids) = (viewer.account.id, ids.to_vec());
        self.db
            .read(move |c| {
                let marks = vec!["?"; ids.len()].join(", ");
                let sql = format!(
                    "SELECT x.item_id FROM collection_items x JOIN collections l ON l.id = x.collection_id
                     WHERE l.owner_id = ? AND l.system = 'watchlater' AND x.item_id IN ({marks})"
                );
                let mut args = vec![Value::Integer(account)];
                args.extend(ids.into_iter().map(Value::Integer));
                Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The people in a title, in billing order and then the crew.
    pub async fn credits(&self, viewer: &Viewer, item: i64) -> Result<Vec<Credit>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| credits(c, &viewer, item)).await
    }

    /// The people in a show with the guest stars of one season: those in most of its episodes first.
    pub async fn season_credits(&self, viewer: &Viewer, show: i64, season: i64) -> Result<Vec<Credit>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut all = credits(c, &viewer, show)?;
                all.retain(|k| k.role != "guest");
                let crew = all.iter().position(|k| k.role == "crew").unwrap_or(all.len());
                // Whoever is in the cast already isn't said again.
                let cast: BTreeSet<i64> = all[..crew].iter().map(|k| k.person).collect();
                let guests = season_guests(c, &viewer, show, season)?.into_iter();
                all.splice(crew..crew, guests.filter(|g| !cast.contains(&g.person)).collect::<Vec<_>>());
                Ok(all)
            })
            .await
    }

    /// A person, when they are in something the viewer may see.
    pub async fn person(&self, viewer: &Viewer, id: i64) -> Result<Person, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| person(c, &viewer, id)).await
    }

    /// The films and shows a person is in, newest first, narrowed to a part of their work.
    pub async fn filmography(
        &self,
        viewer: &Viewer,
        person: i64,
        part: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Found, Error> {
        let (viewer, part) = (viewer.clone(), part.to_owned());
        self.db.read(move |c| filmography(c, &viewer, person, &part, offset, limit)).await
    }

    /// The album or artist with this name in a library.
    pub async fn named(
        &self,
        viewer: &Viewer,
        library: i64,
        kind: ItemKind,
        title: &str,
        artist: Option<&str>,
    ) -> Result<Item, Error> {
        let (viewer, title, artist) = (viewer.clone(), title.to_owned(), artist.map(str::to_owned));
        self.db.read(move |c| named(c, &viewer, library, kind, &title, artist.as_deref())).await
    }

    /// The formats of a title's files (`epub`, `pdf`) with their sizes in bytes.
    pub async fn formats_of(&self, viewer: &Viewer, item: i64) -> Result<Vec<(String, i64)>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| formats_of(c, &viewer, item)).await
    }

    /// Where each of these titles' files come from, for a list: a plain file, a disc image or a disc's folder.
    pub async fn item_sources(&self, ids: &[i64]) -> Result<BTreeMap<i64, items::ItemSource>, Error> {
        let mut found = BTreeMap::new();
        for id in ids {
            if let Ok(s) = self.item_source(*id).await {
                found.insert(*id, s);
            }
        }
        Ok(found)
    }
}

/// What holds an episode: its show and season.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// The show's number.
    pub show: i64,
    /// The show's name.
    pub show_title: String,
    /// The season's number.
    pub season: i64,
}

impl Library {
    /// The show and season each of these episodes is in, for a list.
    pub async fn homes_of(&self, ids: &[i64]) -> Result<HashMap<i64, Home>, Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = ids.to_vec();
        self.db
            .read(move |c| {
                let marks = vec!["?"; ids.len()].join(", ");
                let sql = format!(
                    "SELECT e.id, sh.id, sh.title, coalesce(s.number, 0) FROM items e JOIN items s ON s.id = e.parent_id
                     JOIN items sh ON sh.id = s.parent_id WHERE e.kind = 'episode' AND e.id IN ({marks})"
                );
                let args: Vec<Value> = ids.into_iter().map(Value::Integer).collect();
                Ok(c.prepare(&sql)?
                    .query_map(params_from_iter(&args), |r| {
                        Ok((r.get(0)?, Home { show: r.get(1)?, show_title: r.get(2)?, season: r.get(3)? }))
                    })?
                    .collect::<Result<_, _>>()?)
            })
            .await
    }
}

/// A section of a title: where it starts and ends, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// intro, credits, recap and the like.
    pub kind: String,
    /// Where it came from: file, chapters, detected or manual.
    pub source: String,
    /// Where it starts.
    pub start_ms: i64,
    /// Where it ends.
    pub end_ms: i64,
    /// What it is called.
    pub label: String,
    /// What the player does with it: `button`, `auto`, `mark`, or nothing for the way of its kind.
    pub action: String,
}

impl Library {
    /// The sections of a title the viewer may see, in order.
    pub async fn markers_of(&self, viewer: &Viewer, item: i64) -> Result<Vec<Marker>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found = items::get(c, &viewer, item)?;
                let mut stmt = c.prepare(
                    "SELECT kind, source, start_ms, end_ms, label, action FROM markers WHERE item_id = ?1
                     ORDER BY start_ms, kind",
                )?;
                let rows = stmt.query_map([found.id], |r| {
                    Ok(Marker {
                        kind: r.get(0)?,
                        source: r.get(1)?,
                        start_ms: r.get(2)?,
                        end_ms: r.get(3)?,
                        label: r.get(4)?,
                        action: r.get(5)?,
                    })
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// People in what the viewer may see whose names hold these words, the best known first.
    pub async fn find_people(
        &self,
        viewer: &Viewer,
        words: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Person>, Error> {
        if crate::search::fts_query(words).is_none() {
            return Ok(Vec::new());
        }
        let like = format!("%{}%", words.trim().replace(['%', '_'], ""));
        let (viewer, limit) = (viewer.clone(), limit.clamp(1, MAX_BROWSE) as i64);
        self.db
            .read(move |c| {
                let ids: Vec<i64> = c
                    .prepare(
                        "SELECT p.id FROM people p WHERE p.name LIKE ?1 ORDER BY (SELECT count(*) FROM credits x WHERE x.person_id = p.id) DESC, p.sort_name, p.id LIMIT ?2 OFFSET ?3",
                    )?
                    .query_map(params_from_iter([Value::Text(like), Value::Integer(limit * 4), Value::Integer(offset as i64)]), |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                // Someone only in what the viewer may not see isn't there for them.
                let mut found = Vec::new();
                for id in ids {
                    if let Ok(p) = person(c, &viewer, id) {
                        found.push(p);
                    }
                    if found.len() as i64 >= limit {
                        break;
                    }
                }
                Ok(found)
            })
            .await
    }
}

impl Library {
    /// The parts of a person's work that have titles the viewer may see, in the order a page lists them: cast, guest
    /// appearances, the departments, and the rest of the crew.
    pub async fn person_parts(&self, viewer: &Viewer, person: i64) -> Result<Vec<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(person));
                let n = args.len();
                let sql = format!(
                    "SELECT DISTINCT cr.role, lower(cr.department) FROM {FROM} JOIN credits cr ON cr.item_id = i.id
                     WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.kind IN ('movie', 'show', 'video')
                       AND cr.person_id = ?{n}"
                );
                let found: Vec<(String, String)> = c
                    .prepare(&sql)?
                    .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                let mut parts: HashSet<&'static str> = HashSet::new();
                for (role, department) in found {
                    parts.insert(match role.as_str() {
                        "cast" => "cast",
                        "guest" => "guests",
                        _ => DEPARTMENTS
                            .iter()
                            .find(|(_, held)| held.contains(&department.as_str()))
                            .map_or("crew", |(word, _)| *word),
                    });
                }
                let order = [
                    "cast",
                    "guests",
                    "directing",
                    "writing",
                    "production",
                    "camera",
                    "lighting",
                    "editing",
                    "sound",
                    "art",
                    "costume",
                    "crew",
                ];
                Ok(order.into_iter().filter(|p| parts.contains(p)).map(str::to_owned).collect())
            })
            .await
    }

    /// What the viewer may see of a books library, when all of it is of one kind. Nothing for an empty or a mixed one.
    pub async fn only_books(&self, viewer: &Viewer, library: i64) -> Result<Option<OnlyBooks>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(library));
                let n = args.len();
                let sql = format!(
                    "SELECT DISTINCT CASE
                       WHEN i.kind = 'comic' THEN 'comic'
                       WHEN i.kind = 'book' AND EXISTS (SELECT 1 FROM media_files d WHERE d.item_id = i.id)
                         AND NOT EXISTS (SELECT 1 FROM media_files d WHERE d.item_id = i.id AND lower(d.path) NOT LIKE '%.pdf'
                           AND lower(d.path) NOT LIKE '%.djvu' AND lower(d.path) NOT LIKE '%.xps') THEN 'document'
                       ELSE 'other' END
                     FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.library_id = ?{n}"
                );
                let kinds: Vec<String> =
                    c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?;
                let has = |kind: &str| kinds.iter().any(|k| k == kind);
                Ok(match (has("comic"), has("document"), has("other")) {
                    (true, _, false) => Some(OnlyBooks::Comics),
                    (false, true, false) => Some(OnlyBooks::Documents),
                    _ => None,
                })
            })
            .await
    }

    /// Which of these file endings (lower case, without the dot) the titles the viewer may see in a library have. It stops
    /// looking once it has found them all.
    pub async fn file_endings(
        &self,
        viewer: &Viewer,
        library: i64,
        of: std::collections::BTreeSet<String>,
    ) -> Result<std::collections::BTreeSet<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(library));
                let n = args.len();
                let sql = format!(
                    "SELECT (SELECT d.path FROM media_files d WHERE d.item_id = i.id AND d.missing = 0 ORDER BY d.part LIMIT 1)
                     FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.library_id = ?{n}"
                );
                let mut found = std::collections::BTreeSet::new();
                let mut stmt = c.prepare(&sql)?;
                let mut rows = stmt.query(params_from_iter(&args))?;
                while found.len() < of.len()
                    && let Some(row) = rows.next()?
                {
                    let path: Option<String> = row.get(0)?;
                    let ending = path.as_deref().and_then(|p| std::path::Path::new(p).extension());
                    if let Some(e) = ending.map(|e| e.to_string_lossy().to_lowercase()).filter(|e| of.contains(e)) {
                        found.insert(e);
                    }
                }
                Ok(found)
            })
            .await
    }

    /// The series, or the authors, of the books and comics in a library the viewer may see, by name.
    pub async fn book_groups(&self, viewer: &Viewer, library: i64, authors: bool) -> Result<Vec<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                if !viewer.limits.allows_library(library) {
                    return Err(Error::NotFound);
                }
                let column = if authors { "i.album_artist" } else { "i.album" };
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(library));
                let n = args.len();
                let sql = format!(
                    "SELECT {column} FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.library_id = ?{n}
                       AND i.kind IN ('book', 'comic') AND coalesce({column}, '') != ''
                     GROUP BY {column} COLLATE NOCASE ORDER BY {column} COLLATE NOCASE"
                );
                Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }
}

impl Library {
    /// Where a person's photo is: a web address, `cache:NAME`, or a file inside one of the libraries' folders. Nothing for
    /// someone the viewer may not see (they are only in titles it may not), or with no photo.
    pub async fn person_photo(&self, viewer: &Viewer, id: i64) -> Result<Option<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                person(c, &viewer, id)?;
                let photo: Option<String> =
                    c.query_row("SELECT photo FROM people WHERE id = ?1", [id], |r| r.get(0))?;
                let Some(photo) = photo.filter(|p| !p.is_empty()) else { return Ok(None) };
                if photo.starts_with("http://") || photo.starts_with("https://") || photo.starts_with("cache:") {
                    return Ok(Some(photo));
                }
                let roots: Vec<String> = c
                    .prepare("SELECT path FROM library_folders")?
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let inside = std::fs::canonicalize(&photo).is_ok_and(|real| {
                    roots.iter().any(|root| std::fs::canonicalize(root).is_ok_and(|r| real.starts_with(r)))
                });
                Ok(inside.then_some(photo))
            })
            .await
    }

    /// Keeps a person's photo as the cached picture it was fetched into, so it is not fetched again.
    pub async fn set_person_photo(&self, id: i64, reference: &str) -> Result<(), Error> {
        let reference = reference.to_owned();
        self.db
            .write(move |c| {
                c.execute("UPDATE people SET photo = ?2 WHERE id = ?1", wms_db::rusqlite::params![id, reference])?;
                Ok(())
            })
            .await
    }
}

/// The group of credits a credit is in, by the words a page lists them under.
pub fn credit_group(credit: &Credit) -> &'static str {
    match credit.role.as_str() {
        "cast" => "cast",
        "guest" => "guests",
        _ => {
            let department = credit.department.to_lowercase();
            DEPARTMENTS.iter().find(|(_, held)| held.contains(&department.as_str())).map_or("crew", |(word, _)| *word)
        }
    }
}
