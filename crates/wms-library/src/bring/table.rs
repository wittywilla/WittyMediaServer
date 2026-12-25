// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads a list a person chose: CSV or JSON, with the columns docs/BRING-YOUR-THINGS.md names, this server's own history
//! file, or the NFO files of a folder gathered into one. A column nobody knows here is passed over: only its heading is
//! read, never what is under it.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde_json::{Map, Value};
use wms_scan::sidecars::nfo::{Nfo, NfoKind};

use super::{BringSource, Brought, Builder, MOST_LIST_BYTES, Mark, Thing, Unread, add_id, end_of, time_of};
use crate::history_file::Kept;

/// What the page calls the NFO files it gathered.
const GATHERED: &str = "nfo-files-1";
/// The largest NFO file that is read.
const MOST_NFO: usize = 1 << 20;

/// What a column holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Column {
    Title,
    Year,
    Kind,
    Show,
    Season,
    Episode,
    Artist,
    Album,
    Imdb,
    Tmdb,
    Tvdb,
    Watched,
    WatchedAt,
    Plays,
    Seconds,
    Milliseconds,
    Rating,
    Liked,
    Later,
    Person,
    Lists,
    File,
}

/// What a heading means, however it is written.
fn column(heading: &str) -> Option<Column> {
    let bare: String = heading.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect();
    Some(match bare.as_str() {
        "title" | "name" | "movie" => Column::Title,
        "year" | "releaseyear" => Column::Year,
        "type" | "kind" | "titletype" | "mediatype" => Column::Kind,
        "show" | "series" | "showtitle" | "seriesname" | "showname" => Column::Show,
        "season" | "seasonnumber" => Column::Season,
        "episode" | "episodenumber" | "number" | "track" => Column::Episode,
        "artist" => Column::Artist,
        "album" => Column::Album,
        "imdb" | "imdbid" | "const" => Column::Imdb,
        "tmdb" | "tmdbid" => Column::Tmdb,
        "tvdb" | "tvdbid" => Column::Tvdb,
        "watched" | "played" | "seen" => Column::Watched,
        "watchedat" | "watcheddate" | "lastwatchedat" | "lastwatched" | "lastplayed" | "dateplayed" | "viewedat" => {
            Column::WatchedAt
        }
        "plays" | "playcount" | "viewcount" => Column::Plays,
        "position" | "resume" | "positionseconds" => Column::Seconds,
        "positionms" => Column::Milliseconds,
        "rating" | "yourrating" | "userrating" | "myrating" => Column::Rating,
        "liked" | "like" | "favorite" | "favourite" => Column::Liked,
        "watchlist" | "watchlater" | "later" => Column::Later,
        "person" | "user" | "username" | "profile" => Column::Person,
        "list" | "lists" | "collection" | "collections" | "playlist" => Column::Lists,
        "file" | "path" | "filename" => Column::File,
        _ => return None,
    })
}

type Line = HashMap<Column, String>;

/// Yes, no, or neither of them.
fn yes(text: &str) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "1" | "yes" | "y" | "true" | "x" | "watched" | "played" => Some(true),
        "0" | "no" | "n" | "false" => Some(false),
        _ => None,
    }
}

/// Seconds, or 1:23:45.
fn seconds(text: &str) -> Option<f64> {
    let mut all = 0.0;
    for part in text.trim().split(':') {
        all = all * 60.0 + part.trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0)?;
    }
    Some(all.min(1e7))
}

pub(super) fn read(path: &Path) -> Result<Brought, Unread> {
    let size = std::fs::metadata(path).map_err(|_| Unread::Broken)?.len();
    if size > MOST_LIST_BYTES {
        // Too large for a list, and no database either.
        return Err(Unread::TooMuch);
    }
    let bytes = std::fs::read(path).map_err(|_| Unread::Broken)?;
    let text = String::from_utf8(bytes).map_err(|_| Unread::Unknown)?;
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with(['{', '[']) { json(text) } else { csv(text) }
}

fn csv(text: &str) -> Result<Brought, Unread> {
    let heading = text.lines().next().unwrap_or_default();
    let most = (*b",;\t").into_iter().max_by_key(|d| heading.bytes().filter(|b| b == d).count());
    let mut reader =
        ::csv::ReaderBuilder::new().delimiter(most.unwrap_or(b',')).flexible(true).from_reader(text.as_bytes());
    let columns: Vec<Option<Column>> = reader.headers().map_err(|_| Unread::Unknown)?.iter().map(column).collect();
    if !columns.contains(&Some(Column::Title)) && !columns.contains(&Some(Column::Show)) {
        return Err(Unread::Unknown);
    }
    let mut lines = Vec::new();
    for row in reader.records() {
        let row = row.map_err(|_| Unread::Broken)?;
        if lines.len() >= super::MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let mut line = Line::new();
        for (column, cell) in columns.iter().zip(row.iter()) {
            if let Some(column) = column.filter(|_| !cell.trim().is_empty()) {
                line.entry(column).or_insert_with(|| cell.trim().to_owned());
            }
        }
        lines.push(line);
    }
    taken(lines)
}

/// The value of a cell as text.
fn word(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        // Several lists.
        Value::Array(all) if all.iter().all(Value::is_string) => {
            Some(all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|"))
        }
        _ => None,
    }
    .filter(|s| !s.is_empty())
}

fn json(text: &str) -> Result<Brought, Unread> {
    let whole: Value = serde_json::from_str(text).map_err(|_| Unread::Broken)?;
    if whole["format"] == GATHERED {
        return sidecars(&whole);
    }
    if whole["format"] == "witty-history-1" {
        return own(&whole);
    }
    let Some(all) = whole.as_array().or_else(|| whole["titles"].as_array()) else { return Err(Unread::Unknown) };
    if all.len() > super::MOST_KEPT {
        return Err(Unread::TooMuch);
    }
    taken(all.iter().filter_map(Value::as_object).map(line_of).collect())
}

/// One entry of a JSON list: flat, as a line of a CSV is, or with the title in a `movie`, `show` or `episode` of its own.
fn line_of(entry: &Map<String, Value>) -> Line {
    fn put(line: &mut Line, column: Column, value: Option<String>) {
        if let Some(value) = value {
            line.entry(column).or_insert(value);
        }
    }
    fn ids(line: &mut Line, from: Option<&Value>) {
        for (key, column) in [("imdb", Column::Imdb), ("tmdb", Column::Tmdb), ("tvdb", Column::Tvdb)] {
            put(line, column, from.and_then(|v| word(&v[key])));
        }
    }
    let mut line = Line::new();
    let part = |name: &str| entry.get(name).filter(|v| v.is_object());
    let other = || part("movie").map(|m| ("movie", m)).or_else(|| part("show").map(|s| ("show", s)));
    if let Some(episode) = part("episode") {
        put(&mut line, Column::Kind, Some("episode".into()));
        put(&mut line, Column::Title, word(&episode["title"]));
        put(&mut line, Column::Season, word(&episode["season"]));
        put(&mut line, Column::Episode, word(&episode["number"]));
        put(&mut line, Column::Show, part("show").and_then(|s| word(&s["title"])));
        ids(&mut line, episode.get("ids"));
    } else if let Some((kind, title)) = other() {
        put(&mut line, Column::Kind, Some(kind.into()));
        put(&mut line, Column::Title, word(&title["title"]));
        put(&mut line, Column::Year, word(&title["year"]));
        ids(&mut line, title.get("ids"));
    }
    ids(&mut line, entry.get("ids"));
    for (key, value) in entry {
        if let Some(column) = column(key) {
            put(&mut line, column, word(value));
        }
    }
    line
}

/// The lines of a list, whichever way it was written.
fn taken(lines: Vec<Line>) -> Result<Brought, Unread> {
    let now = crate::now();
    // Stars are out of five in some lists and out of ten in others. One where nobody gave more than five is out of five.
    let rated = |l: &Line| l.get(&Column::Rating).and_then(|r| r.replace(',', ".").parse::<f64>().ok());
    let highest = lines.iter().filter_map(rated).filter(|r| r.is_finite()).fold(0.0, f64::max);
    let scale = if highest > 10.0 {
        0.1
    } else if highest > 5.0 {
        1.0
    } else {
        2.0
    };
    let mut b = Builder::default();
    let mut lists: BTreeMap<(usize, String), Vec<usize>> = BTreeMap::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    for line in &lines {
        let get = |c: Column| line.get(&c).map(String::as_str);
        let whole = |c: Column| get(c).and_then(|t| t.parse::<f64>().ok()).map(|n| n as i64);
        let (show, season, number) = (get(Column::Show), whole(Column::Season), whole(Column::Episode));
        let kind = match get(Column::Kind).unwrap_or_default().to_lowercase().as_str() {
            "movie" | "film" | "tv movie" | "tvmovie" => "movie",
            "episode" | "tv episode" | "tvepisode" => "episode",
            "show" | "series" | "tv series" | "tvseries" | "tv mini series" | "tvminiseries" => "show",
            "song" | "track" | "music" => "track",
            "video" => "video",
            "book" => "book",
            _ if show.is_some() => "episode",
            _ if get(Column::Artist).is_some() => "track",
            _ => "movie",
        };
        let mut told = Kept {
            kind: kind.into(),
            title: get(Column::Title).unwrap_or_default().into(),
            year: whole(Column::Year).filter(|y| (1800..3000).contains(y)),
            artist: get(Column::Artist).map(Into::into),
            album: get(Column::Album).map(Into::into),
            show: show.filter(|_| kind == "episode").map(Into::into),
            season: season.filter(|_| kind == "episode"),
            number: number.filter(|_| matches!(kind, "episode" | "track")),
            ..Kept::default()
        };
        for (column, name) in [(Column::Imdb, "imdb"), (Column::Tmdb, "tmdb"), (Column::Tvdb, "tvdb")] {
            if let Some(id) = get(column) {
                add_id(&mut told.ids, name, id);
            }
        }
        if told.title.is_empty() && told.show.is_none() {
            continue;
        }
        // The same title on many lines, once for each time it was watched, is one title.
        let key = format!("{told:?}");
        let thing = match known.get(&key) {
            Some(thing) => *thing,
            None => {
                let thing = b.thing(Thing { told, file: get(Column::File).and_then(end_of) })?;
                known.insert(key, thing);
                thing
            }
        };
        let name = get(Column::Person).unwrap_or_default();
        let person = b.person(&name.to_lowercase(), name)?;
        let at = get(Column::WatchedAt).and_then(|t| time_of(t, false));
        let plays = whole(Column::Plays).unwrap_or(0).clamp(0, 100_000);
        let place = get(Column::Milliseconds).and_then(|t| t.parse::<f64>().ok());
        let place = place.or_else(|| get(Column::Seconds).and_then(seconds).map(|s| s * 1000.0)).unwrap_or(0.0) as i64;
        let said = get(Column::Watched).map(|t| yes(t).unwrap_or(time_of(t, false).is_some()));
        // Without a word on it, a title with a date and no place in it was watched.
        let watched = said.unwrap_or(plays > 0 || (at.is_some() && place <= 0)) && kind != "show";
        let m = b.mark(person, thing)?;
        m.watched |= watched;
        m.plays = m.plays.max(plays);
        m.position_ms = m.position_ms.max(place);
        m.at = m.at.max(at);
        if m.times.len() < super::MOST_DATES {
            m.times.extend(at.filter(|_| watched));
        }
        m.rating = rated(line).map(|r| r * scale).filter(|r| (0.0..=10.0).contains(r)).or(m.rating);
        m.liked |= get(Column::Liked).and_then(yes) == Some(true);
        m.later |= get(Column::Later).and_then(yes) == Some(true);
        for list in get(Column::Lists).unwrap_or_default().split('|').filter(|l| !l.trim().is_empty()) {
            let held = lists.entry((person, super::clipped(list))).or_default();
            if held.last() != Some(&thing) {
                held.push(thing);
            }
        }
    }
    for ((person, name), things) in lists {
        b.list(Some(person), &name, things)?;
    }
    Ok(b.done(BringSource::List, now))
}

/// This server's own file of one account's history, for an account of any name.
fn own(whole: &Value) -> Result<Brought, Unread> {
    let mut b = Builder::default();
    let me = b.person("", whole["name"].as_str().unwrap_or_default())?;
    let ids = |list: &Value| {
        let mut ids = BTreeMap::new();
        for id in list.as_array().into_iter().flatten() {
            add_id(&mut ids, id["catalogue"].as_str().unwrap_or_default(), id["id"].as_str().unwrap_or_default());
        }
        ids
    };
    for t in whole["titles"].as_array().ok_or(Unread::Broken)? {
        let text = |name: &str| t[name].as_str().map(str::to_owned);
        let told = Kept {
            kind: text("kind").unwrap_or_default(),
            title: text("title").unwrap_or_default(),
            year: t["year"].as_i64(),
            ids: ids(&t["ids"]),
            show: text("show"),
            show_ids: ids(&t["showIds"]),
            season: t["season"].as_i64(),
            number: t["number"].as_i64(),
            artist: text("artist"),
            album: text("album"),
            ..Kept::default()
        };
        let thing = b.thing(Thing { told, file: None })?;
        let days = t["days"].as_array().into_iter().flatten().filter_map(|d| {
            let day = d["day"].as_i64()?;
            time_of(&format!("{:04}-{:02}-{:02}", day / 10_000, day / 100 % 100, day % 100), false)
        });
        let watched = t["watched"].as_bool().unwrap_or(false);
        *b.mark(me, thing)? = Mark {
            watched,
            plays: t["plays"].as_i64().unwrap_or(0),
            position_ms: t["positionMs"].as_i64().unwrap_or(0),
            at: t["at"].as_i64(),
            liked: t["liked"] == true,
            disliked: t["liked"] == false,
            later: t["later"] == true,
            times: if watched { days.take(super::MOST_DATES).collect() } else { Vec::new() },
            rating: None,
        };
    }
    Ok(b.done(BringSource::List, crate::now()))
}

/// The NFO files of a folder, as the page gathered them: `{"format", "files": [{"path", "text"}]}`.
fn sidecars(whole: &Value) -> Result<Brought, Unread> {
    let mut b = Builder::default();
    let me = b.person("", "")?;
    let mut sets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for file in whole["files"].as_array().ok_or(Unread::Broken)? {
        let text = file["text"].as_str().unwrap_or_default();
        // One that can't be read, such as a release's own text, is no reason to leave the others.
        let Some(nfo) = Some(text).filter(|t| t.len() <= MOST_NFO).and_then(|t| Nfo::parse(t.as_bytes(), None).ok())
        else {
            continue;
        };
        let own = &nfo.own;
        let kind = match nfo.kind {
            Some(NfoKind::Movie) => "movie",
            Some(NfoKind::Show) => "show",
            Some(NfoKind::Episode) => "episode",
            _ => "video",
        };
        let mut told = Kept {
            kind: kind.into(),
            title: nfo.title.clone(),
            year: nfo.year.or_else(|| nfo.premiered.get(..4)?.parse().ok()).map(i64::from),
            season: nfo.season.map(i64::from),
            number: nfo.episode.map(i64::from),
            show: Some(own.show.clone()).filter(|s| kind == "episode" && !s.is_empty()),
            ..Kept::default()
        };
        for (name, id) in &nfo.unique_ids {
            add_id(&mut told.ids, name, id);
        }
        add_id(&mut told.ids, "tmdb", &nfo.tmdb_id);
        add_id(&mut told.ids, "tvdb", &nfo.tvdb_id);
        let thing = b.thing(Thing { told, file: file["path"].as_str().and_then(end_of) })?;
        let m = b.mark(me, thing)?;
        m.rating = own.rating;
        if kind != "show" {
            m.watched = own.watched || own.plays > 0;
            m.plays = own.plays;
            m.position_ms = (own.position_s * 1000.0) as i64;
            m.at = time_of(&own.last_played, false);
        }
        if !own.set.is_empty() {
            sets.entry(own.set.clone()).or_default().push(thing);
        }
    }
    for (name, things) in sets {
        b.list(None, &name, things)?;
    }
    Ok(b.done(BringSource::Sidecars, crate::now()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read_text(text: &str) -> Result<Brought, Unread> {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), text).unwrap();
        super::super::read_brought(&[file.path()])
    }

    #[test]
    fn a_csv_is_read_by_its_headings_and_nothing_else_of_it() {
        let text = "\u{feff}Title;Year;Type;Show;Season;Episode;Watched;Watched at;Position;Rating;User;Password;List\n\
                    Paper Boats;2020;movie;;;;yes;2024-01-05 20:00:00;;4,5;Ann;hunter2;Rainy days|Best\n\
                    First Light;;episode;Moon Garden;1;2;no;2024-02-01;0:10:00;1;Bob;hunter2;\n\
                    \"Quotes; \"\"here\"\"\";;movie;;;;;;;3;Ann;hunter2;\n";
        let got = read_text(text).unwrap();
        assert!(!format!("{got:?}").contains("hunter2"), "a password is never read");
        assert_eq!(got.people, ["Ann", "Bob"]);
        let each = got.each();
        assert_eq!((each[0].watched, each[0].rated, each[0].between, each[0].lists), (1, 1, 1, 2));
        assert_eq!((each[1].watched, each[1].started, each[1].rated), (0, 1, 1));
        let bob = got.marks.iter().find(|m| m.0 == 1).unwrap();
        assert_eq!(bob.2.position_ms, 600_000);
        assert_eq!(got.things[bob.1].told.show.as_deref(), Some("Moon Garden"));
        assert!(got.things.iter().any(|t| t.told.title == "Quotes; \"here\""));
    }

    #[test]
    fn json_is_read_flat_and_nested() {
        let got = read_text(
            r#"[{"plays": 2, "last_watched_at": "2024-01-05T20:00:00.000Z",
                 "movie": {"title": "Paper Boats", "year": 2020, "ids": {"imdb": "tt0000001", "tmdb": 7}}},
                {"rating": 9, "type": "episode", "episode": {"season": 1, "number": 2, "title": "First Light", "ids": {}},
                 "show": {"title": "Moon Garden"}},
                {"title": "Night Harbour", "watched": true, "token": "s3cret", "lists": ["Best"]}]"#,
        )
        .unwrap();
        assert!(!format!("{got:?}").contains("s3cret"));
        assert_eq!(got.things[0].told.ids["tmdb"], "7");
        assert!(got.marks[0].2.watched && got.marks[0].2.plays == 2);
        assert_eq!((got.things[1].told.kind.as_str(), got.marks[1].2.reaction()), ("episode", 1));
        assert_eq!(got.lists[0].name, "Best");
    }

    #[test]
    fn nfo_files_say_what_was_watched() {
        let nfo = "<movie><title>Paper Boats</title><year>2020</year><playcount>3</playcount><lastplayed>2024-01-05 \
                   20:00:00</lastplayed><userrating>8</userrating><set><name>Boats</name></set></movie>";
        let started = "<episodedetails><title>First Light</title><showtitle>Moon Garden</showtitle><season>1</season>\
                       <episode>2</episode><resume><position>600.5</position><total>1200</total></resume></episodedetails>";
        let whole = serde_json::json!({ "format": GATHERED, "files": [
            { "path": "Films/Paper Boats/movie.nfo", "text": nfo }, { "path": "a/b.nfo", "text": started },
            { "path": "c/d.nfo", "text": "a release's own words" } ] });
        let got = read_text(&whole.to_string()).unwrap();
        assert_eq!(got.source, BringSource::Sidecars);
        assert_eq!((got.marks[0].2.watched, got.marks[0].2.plays, got.marks[0].2.reaction()), (true, 3, 1));
        assert_eq!(got.marks[1].2.position_ms, 600_500);
        assert_eq!((got.lists[0].person, got.lists[0].name.as_str()), (None, "Boats"));
    }

    #[test]
    fn what_is_no_list_is_refused() {
        assert_eq!(read_text("hello there"), Err(Unread::Unknown));
        assert_eq!(read_text("{\"a\": 1}"), Err(Unread::Unknown));
        assert_eq!(read_text("[{\"title\": "), Err(Unread::Broken));
        assert_eq!(read_text("title,year\nPaper Boats,2020\n"), Err(Unread::Nothing));
    }
}
