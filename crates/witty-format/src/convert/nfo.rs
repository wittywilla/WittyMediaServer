// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! NFO files: of a film, a show and an episode for `.wittyinfo`, of an album and an artist for `.wittyaudio`.

use std::fmt::Write as _;

use serde_json::{Map, Value};

use super::xml::{self, escape};
use super::{Lost, clean, lose, map, raw};
use crate::{Error, Package, WITTYAUDIO};

const MAX_LIST: usize = 50;
const MAX_PEOPLE: usize = 500;

/// Pairs of (our field, their element).
type Names = &'static [(&'static str, &'static str)];

/// Details that are one text in both: (ours, the element).
const TEXTS: [(&str, &str); 7] = [
    ("title", "title"),
    ("originalTitle", "originaltitle"),
    ("sortTitle", "sorttitle"),
    ("overview", "plot"),
    ("tagline", "tagline"),
    ("contentRating", "mpaa"),
    ("releaseDate", "premiered"),
];
/// Details that are lists in both.
const LISTS: [(&str, &str); 4] =
    [("genres", "genre"), ("tags", "tag"), ("studios", "studio"), ("countries", "country")];
const AUDIO_TEXTS: [(&str, &str); 3] = [("title", "title"), ("publisher", "label"), ("biography", "biography")];
const AUDIO_LISTS: [(&str, &str); 3] = [("genres", "genre"), ("moods", "mood"), ("artists", "artist")];
/// Ids with their own element, beside `uniqueid`.
const ID_ELEMENTS: [(&str, &str); 7] = [
    ("imdb", "imdbid"),
    ("tmdb", "tmdbid"),
    ("tvdb", "tvdbid"),
    ("musicbrainz-artist", "musicBrainzArtistID"),
    ("musicbrainz-release", "musicbrainzalbumid"),
    ("musicbrainz-release-group", "musicbrainzreleasegroupid"),
    ("barcode", "barcode"),
];

fn object<'a>(m: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Map<String, Value>> {
    m.entry(key).or_insert_with(|| Value::Object(Map::new())).as_object_mut()
}

fn set_missing(o: &mut Map<String, Value>, key: &str, value: Value) {
    if !o.contains_key(key) {
        o.insert(key.to_owned(), value);
    }
}

/// Reads an NFO into the details, the ids and the people. Only what the file doesn't say yet is taken.
pub fn import(p: &mut Package, data: &[u8]) -> Result<Lost, Error> {
    let mut lost = Lost::new();
    if data.len() > super::MAX_TEXT {
        return Err(Error::one("", "the file is too big to import"));
    }
    let root = xml::parse(data).map_err(|e| Error::one("nfo", e))?;
    let audio = p.doc.format == &WITTYAUDIO;
    let kind = match (audio, root.name.as_str()) {
        (false, "movie") => "film",
        (false, "tvshow") => "show",
        (false, "episodedetails") => "episode",
        (true, "album") => "album",
        (true, "artist") => "artist",
        _ => return Err(Error::one("nfo", "this NFO is not for this kind of file")),
    };
    let mut details = Map::new();
    let mut ids = Map::new();
    let mut people: Vec<(String, &str, String)> = Vec::new();
    let (texts, lists): (Names, Names) = if audio { (&AUDIO_TEXTS, &AUDIO_LISTS) } else { (&TEXTS, &LISTS) };
    let long = ["overview", "biography"];
    for e in &root.children {
        let name = e.name.as_str();
        let value = e.text.trim();
        let name = match (name, kind) {
            ("aired", "episode") => "premiered",
            ("releasedate", "artist" | "album") => "year",
            ("name", "artist") => "title",
            _ => name,
        };
        if let Some((ours, _)) = texts.iter().find(|(_, theirs)| *theirs == name) {
            let v = clean(value, if long.contains(ours) { 20_000 } else { 200 }, &mut lost);
            let date = v.len() == 10 && v.parse::<jiff::civil::Date>().is_ok();
            if !v.is_empty() && (*ours != "releaseDate" || date) {
                set_missing(&mut details, ours, v.into());
            }
        } else if let Some((ours, _)) = lists.iter().find(|(_, theirs)| *theirs == name) {
            let v = clean(value, 200, &mut lost);
            if let Some(list) = details.entry(*ours).or_insert_with(|| Value::Array(Vec::new())).as_array_mut()
                && !v.is_empty()
                && list.len() < MAX_LIST
            {
                list.push(v.into());
            }
        } else if let Some((system, _)) = ID_ELEMENTS.iter().find(|(_, theirs)| *theirs == name) {
            if !value.is_empty() {
                set_missing(&mut ids, system, clean(value, 200, &mut lost).into());
            }
        } else {
            match name {
                "year" => match value.parse::<u32>().ok().filter(|y| (1000..=9999).contains(y)) {
                    Some(y) => set_missing(&mut details, "year", y.into()),
                    None => lose(&mut lost, "a year that isn't one"),
                },
                "uniqueid" => {
                    let system = e.attr("type").unwrap_or("").trim().to_lowercase();
                    let word = (1..=40).contains(&system.len())
                        && system.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                    if word && !value.is_empty() {
                        set_missing(&mut ids, &system, clean(value, 200, &mut lost).into());
                    }
                }
                "set" if kind == "film" => {
                    let set = if e.child("name").is_some() { e.child_text("name") } else { value };
                    if !set.is_empty() {
                        set_missing(&mut details, "collection", clean(set, 200, &mut lost).into());
                    }
                }
                "actor" => people.push((
                    clean(e.child_text("name"), 200, &mut lost),
                    "actor",
                    clean(e.child_text("role"), 200, &mut lost),
                )),
                "director" => people.push((clean(value, 200, &mut lost), "director", String::new())),
                "credits" => people.push((clean(value, 200, &mut lost), "writer", String::new())),
                "season" | "episode" if kind == "episode" => {}
                other => lose(&mut lost, clean(other, 40, &mut Lost::new())),
            }
        }
    }
    let number = |name: &str| root.child_text(name).parse::<u32>().ok().filter(|n| *n <= 9999);
    let (season, episode) = (number("season"), number("episode"));
    let had_people = raw(p, "people").next().is_some() || raw(p, "credits").next().is_some();
    if had_people && !people.is_empty() {
        lose(&mut lost, "the people, for the file names its own");
        people.clear();
    }
    people.retain(|(name, ..)| !name.is_empty());
    if people.len() > MAX_PEOPLE {
        lose(&mut lost, format!("people after the first {MAX_PEOPLE}"));
        people.truncate(MAX_PEOPLE);
    }
    let taken: std::collections::HashSet<String> = people_ids(p);
    let had_ids = p.doc.manifest.get("work").and_then(|w| w.get("ids")).and_then(Value::as_object).cloned();
    p.change(|m| {
        if let Some(work) = object(m, "work") {
            set_missing(work, "kind", kind.into());
            if kind == "episode" {
                season.into_iter().for_each(|s| set_missing(work, "season", s.into()));
                episode.into_iter().for_each(|e| set_missing(work, "episode", e.into()));
            }
            if !ids.is_empty() {
                let mut all = had_ids.unwrap_or_default();
                ids.into_iter().for_each(|(k, v)| set_missing(&mut all, &k, v));
                work.insert("ids".into(), all.into());
            }
        }
        if let Some(mine) = object(m, "details") {
            details.into_iter().filter(|(_, v)| !v.as_array().is_some_and(Vec::is_empty)).for_each(|(k, v)| {
                set_missing(mine, &k, v);
            });
        }
        if !people.is_empty() {
            let (mut list, mut credits, mut by_name) = (Vec::new(), Vec::new(), Vec::<(String, String)>::new());
            let mut n = 0;
            for (name, role, character) in people {
                let id = match by_name.iter().find(|(known, _)| *known == name) {
                    Some((_, id)) => id.clone(),
                    None => {
                        let id = loop {
                            n += 1;
                            let id = format!("person-{n}");
                            if !taken.contains(&id) {
                                break id;
                            }
                        };
                        list.push(Value::Object(map([("id", id.clone().into()), ("name", name.clone().into())])));
                        by_name.push((name, id.clone()));
                        id
                    }
                };
                let mut credit = map([("person", id.into()), ("role", role.into())]);
                if !character.is_empty() {
                    credit.insert("character".into(), character.into());
                }
                credits.push(Value::Object(credit));
            }
            m.insert("people".into(), list.into());
            m.insert("credits".into(), credits.into());
        }
    })?;
    Ok(lost)
}

fn people_ids(p: &Package) -> std::collections::HashSet<String> {
    fn walk(v: &Value, out: &mut std::collections::HashSet<String>) {
        match v {
            Value::Object(o) => o.iter().for_each(|(k, v)| match v.as_str() {
                Some(s) if k == "id" => {
                    out.insert(s.to_owned());
                }
                _ => walk(v, out),
            }),
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = std::collections::HashSet::new();
    p.doc.manifest.values().for_each(|v| walk(v, &mut out));
    out
}

fn element(out: &mut String, name: &str, value: &str) {
    let _ = writeln!(out, "  <{name}>{}</{name}>", escape(value));
}

/// The NFO of what the file says.
pub fn export(p: &Package) -> (String, Lost) {
    let mut lost = Lost::new();
    let audio = p.doc.format == &WITTYAUDIO;
    let text_of = |v: &Value| v.as_str().map(str::to_owned).or_else(|| v.as_u64().map(|n| n.to_string()));
    let at = |place: &str| p.doc.get(place).and_then(text_of);
    let scope = at("/scope").unwrap_or_default();
    let kind = at("/work/kind").unwrap_or_default();
    let is = |word: &str| kind == word || scope == word;
    let root = match audio {
        true if is("artist") => "artist",
        true => "album",
        false if is("episode") => "episodedetails",
        false if is("show") => "tvshow",
        false => "movie",
    };
    let details = crate::info::part(&p.doc, "details");
    let (texts, lists): (Names, Names) = if audio { (&AUDIO_TEXTS, &AUDIO_LISTS) } else { (&TEXTS, &LISTS) };
    let mut out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<{root}>\n");
    for (ours, theirs) in texts {
        if let Some(v) = details.get(*ours).and_then(text_of) {
            let theirs = match (*theirs, root) {
                ("premiered", "episodedetails") => "aired",
                ("title", "artist") => "name",
                (t, _) => t,
            };
            element(&mut out, theirs, &v);
        }
    }
    if let Some(year) = details.get("year").and_then(text_of) {
        element(&mut out, "year", &year);
    }
    for (ours, theirs) in lists {
        for v in details.get(*ours).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            element(&mut out, theirs, v);
        }
    }
    if let Some(set) = details.get("collection").and_then(Value::as_str) {
        let _ = writeln!(out, "  <set>\n    <name>{}</name>\n  </set>", escape(set));
    }
    if root == "episodedetails" {
        for key in ["season", "episode"] {
            if let Some(v) = at(&format!("/work/{key}")) {
                element(&mut out, key, &v);
            }
        }
    }
    let work = crate::info::part(&p.doc, "work");
    for (system, v) in work.get("ids").and_then(Value::as_object).into_iter().flatten() {
        let all = v.as_array().map_or_else(|| std::slice::from_ref(v), Vec::as_slice);
        for id in all.iter().filter_map(Value::as_str) {
            let _ = writeln!(out, "  <uniqueid type=\"{}\">{}</uniqueid>", escape(system), escape(id));
        }
    }
    let people = p.doc.entries("/people");
    for (_, c) in p.doc.entries("/credits") {
        let field = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        let found = people.iter().find(|(_, p)| p.get("id").and_then(Value::as_str) == Some(field("person")));
        let Some(name) = found.and_then(|(_, p)| p.get("name")).and_then(Value::as_str) else { continue };
        match field("role") {
            "actor" if !audio => {
                let _ = writeln!(
                    out,
                    "  <actor>\n    <name>{}</name>\n    <role>{}</role>\n  </actor>",
                    escape(name),
                    escape(field("character"))
                );
            }
            "director" if !audio => element(&mut out, "director", name),
            "writer" if !audio => element(&mut out, "credits", name),
            other => lose(&mut lost, format!("people with the role {other}")),
        }
    }
    let _ = writeln!(out, "</{root}>");
    for (key, what) in [
        ("segments", "the times to skip"),
        ("filters", "the filters"),
        ("chapters", "the chapters"),
        ("lyrics", "the lyrics"),
        ("translations", "the translations"),
        ("disc", "what is on the disc"),
        ("pictures", "the pictures and what they show"),
        ("origins", "who says what"),
    ] {
        if p.doc.manifest.contains_key(key) {
            lose(&mut lost, what);
        }
    }
    (out, lost)
}
