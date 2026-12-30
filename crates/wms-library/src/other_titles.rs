// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's names in other languages. What a service gave with a match and what the title's own file says are noted in
//! the item's `extra`, so that search finds the title by any of them, and so that a file the server makes when a
//! library is converted says the service's. They are never the name a title is shown by: that comes from its file.
//!
//! All of them come from outside: each is one line without hidden characters, and there are only so many.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use witty_format::{Package, info::MAX_TITLE, lang};
use wms_db::rusqlite::{self, Connection, OptionalExtension, params};
use wms_metadata::model::Source;
use wms_scan::sidecars::clean;

/// Where a service's names are noted: `of` (the match they came with) and `by` (by language).
const SERVICE: &str = "titles";
/// Where the names in the title's own file are noted: only for search.
const FILE: &str = "fileTitles";
/// The most names of one title that are kept from each.
const MOST: usize = 100;

/// Names as they may be kept, by language tag in its usual form. One that is too long is left out, not cut.
fn usable<'a>(all: impl IntoIterator<Item = (&'a String, &'a String)>) -> BTreeMap<String, String> {
    all.into_iter()
        .filter_map(|(tag, title)| {
            let title = clean::line(title, 0);
            (!title.is_empty() && title.chars().count() <= MAX_TITLE).then_some((lang::canonical(tag)?, title))
        })
        .take(MOST)
        .collect()
}

fn match_word((source, id): &(Source, String)) -> String {
    format!("{}:{id}", source.as_str())
}

/// Notes what a service calls the title, with the match it said so for.
pub(crate) fn note(extra: &mut Map<String, Value>, provider: Option<&(Source, String)>, d: &wms_metadata::Details) {
    let titles = usable(&d.titles);
    let from = d.source.clone().map(|s| (s, d.id.clone()));
    match (provider, from) {
        (Some(p), Some(from)) if *p == from && !titles.is_empty() => {
            extra.insert(SERVICE.into(), json!({"of": match_word(p), "by": titles}));
        }
        _ => {}
    }
}

/// Lets go of a service's names when the title is matched with something else by now.
pub(crate) fn keep_only(extra: &mut Map<String, Value>, provider: Option<&(Source, String)>) {
    let of = extra.get(SERVICE).and_then(|t| t.get("of")).and_then(Value::as_str);
    if of.is_some() && of != provider.map(match_word).as_deref() {
        extra.remove(SERVICE);
    }
}

/// Notes the names in a title's own file.
pub(crate) fn note_file(extra: &mut Map<String, Value>, titles: &[(String, String)]) {
    let titles = usable(titles.iter().map(|(tag, title)| (tag, title)));
    if titles.is_empty() {
        extra.remove(FILE);
    } else {
        extra.insert(FILE.into(), json!(titles.into_values().collect::<Vec<_>>()));
    }
}

/// The same for a title in the database, and puts it into the search index again when that changed anything.
pub(crate) fn save_file(c: &Connection, item: i64, titles: &[(String, String)]) -> Result<(), rusqlite::Error> {
    let row: Option<(String, bool)> = c
        .query_row("SELECT extra, hidden != 0 FROM items WHERE id = ?1", [item], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((was, hidden)) = row else { return Ok(()) };
    let Ok(mut extra) = serde_json::from_str::<Map<String, Value>>(&was) else { return Ok(()) };
    let before = extra.get(FILE).cloned();
    note_file(&mut extra, titles);
    if extra.get(FILE) == before.as_ref() {
        return Ok(());
    }
    c.execute("UPDATE items SET extra = ?2 WHERE id = ?1", params![item, Value::Object(extra).to_string()])?;
    if hidden { Ok(()) } else { crate::search::index(c, item) }
}

/// Every name noted in an item's `extra`, for the search index.
pub(crate) fn for_search(extra: &str) -> String {
    let Ok(extra) = serde_json::from_str::<Map<String, Value>>(extra) else { return String::new() };
    let service = extra.get(SERVICE).and_then(|t| t.get("by")).and_then(Value::as_object);
    let file = extra.get(FILE).and_then(Value::as_array);
    let mut out: Vec<&str> =
        service.into_iter().flat_map(Map::values).chain(file.into_iter().flatten()).filter_map(Value::as_str).collect();
    out.sort_unstable();
    out.dedup();
    out.join(" ")
}

/// What a service calls an item, by language. Nothing for one whose name a person typed: the service's names aren't
/// theirs in another language.
pub(crate) fn of_service(c: &Connection, item: i64) -> Result<BTreeMap<String, String>, rusqlite::Error> {
    let row: Option<(String, Option<String>)> = c
        .query_row(
            "SELECT extra, CASE WHEN json_valid(sources) THEN sources ->> '$.title' END FROM items WHERE id = ?1",
            [item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((extra, named_by)) = row else { return Ok(BTreeMap::new()) };
    if named_by.as_deref() == Some(Source::You.as_str().as_str()) {
        return Ok(BTreeMap::new());
    }
    let by = serde_json::from_str::<Value>(&extra).ok().and_then(|e| e.get(SERVICE)?.get("by").cloned());
    Ok(by.and_then(|by| serde_json::from_value(by).ok()).unwrap_or_default())
}

/// Puts a service's names into a file as `translations.<tag>.details.title`. A language that has a title keeps it. The
/// file's own language is said when it is known: when its title is one of these.
pub(crate) fn put(a: &mut Package, titles: &BTreeMap<String, String>) -> Result<(), String> {
    let manifest = &a.doc.manifest;
    let own_title = manifest.get("details").and_then(|d| d.get("title")).and_then(Value::as_str);
    let mut own = manifest.get("language").and_then(Value::as_str).and_then(lang::canonical);
    let tell = own.is_none();
    if tell {
        // English first: a name that is the same in several languages is most likely shown for that one.
        let same = |tag: &str| titles.get(tag).is_some_and(|t| Some(t.as_str()) == own_title);
        own = ["en"].into_iter().chain(titles.keys().map(String::as_str)).find(|t| same(t)).map(str::to_owned);
    }
    let Some(own) = own else { return Ok(()) };
    let mut all = manifest.get("translations").and_then(Value::as_object).cloned().unwrap_or_default();
    // In order of their tags, so a plain language stands before its longer ones (`ja` before `ja-Latn`).
    for (tag, title) in titles.iter().filter(|(tag, _)| **tag != own) {
        let known = all.keys().find(|k| lang::canonical(k).as_ref() == Some(tag)).cloned();
        if known.is_none() && all.len() >= MOST {
            continue;
        }
        let words = all.entry(known.unwrap_or_else(|| tag.clone())).or_insert_with(|| json!({}));
        let Some(words) = words.as_object_mut() else { continue };
        let Some(details) = words.entry("details").or_insert_with(|| json!({})).as_object_mut() else { continue };
        if !details.contains_key("title") {
            details.insert("title".into(), title.as_str().into());
        }
    }
    a.change(|m| {
        if tell {
            m.insert("language".into(), own.into());
        }
        if !all.is_empty() {
            m.insert("translations".into(), all.into());
        }
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_format::WITTYINFO;

    fn names(all: &[(&str, &str)]) -> BTreeMap<String, String> {
        all.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
    }

    fn file(details: Value) -> Package {
        let mut a = Package::new(&WITTYINFO);
        a.change(|m| {
            for (k, v) in details.as_object().cloned().unwrap_or_default() {
                m.insert(k, v);
            }
        })
        .expect("a file");
        a
    }

    #[test]
    fn a_services_names_fill_only_what_is_empty() {
        let mut a = file(json!({
            "details": {"title": "The Paper Lantern"},
            "translations": {"de": {"details": {"title": "Meine Laterne", "tagline": "Leuchtet."}}, "fr": {"details": {"overview": "Une lampe."}}},
        }));
        let from = names(&[
            ("en", "The Paper Lantern"),
            ("de", "Die Papierlaterne"),
            ("fr", "La lanterne en papier"),
            ("ja-Latn", "Kami no Akari"),
            ("ja", "紙のあかり"),
        ]);
        put(&mut a, &from).expect("written");
        let m = &a.doc.manifest;
        assert_eq!(m["language"], "en");
        let t = &m["translations"];
        assert_eq!(t["de"]["details"], json!({"title": "Meine Laterne", "tagline": "Leuchtet."}), "a person's stays");
        assert_eq!(t["fr"]["details"], json!({"overview": "Une lampe.", "title": "La lanterne en papier"}));
        let tags: Vec<&String> = t.as_object().expect("an object").keys().collect();
        assert_eq!(tags, ["de", "fr", "ja", "ja-Latn"], "the plain tag first, and none for the file's own language");
    }

    #[test]
    fn nothing_is_written_when_the_files_own_language_is_not_known() {
        let mut a = file(json!({"details": {"title": "Holiday by the lake"}}));
        put(&mut a, &names(&[("en", "The Paper Lantern"), ("de", "Die Papierlaterne")])).expect("no error");
        assert!(!a.doc.manifest.contains_key("translations") && !a.doc.manifest.contains_key("language"));
    }

    #[test]
    fn names_from_outside_are_tidied_and_limited() {
        let long = "x".repeat(MAX_TITLE + 1);
        let odd = names(&[
            ("GER", "Die \u{202E}Papier\nlaterne\u{0}"),
            ("not a tag", "Lost"),
            ("fr", &long),
            ("it", "  "),
            ("es", "<b>La linterna</b>"),
        ]);
        assert_eq!(usable(&odd), names(&[("de", "Die Papier laterne"), ("es", "La linterna")]));
        let many: BTreeMap<String, String> =
            (0..500).map(|n| (format!("x{}-{n:03}", "ab"), format!("Name {n}"))).collect();
        assert!(usable(&many).len() <= MOST);
    }

    #[test]
    fn a_new_match_lets_go_of_the_old_ones_names() {
        let was = (Source::Tmdb, "11".to_owned());
        let d = wms_metadata::Details {
            source: Some(Source::Tmdb),
            id: "11".into(),
            titles: names(&[("de", "Die Papierlaterne")]),
            ..Default::default()
        };
        let mut extra = Map::new();
        note(&mut extra, Some(&(Source::Tmdb, "12".into())), &d);
        assert!(extra.is_empty(), "names of something else aren't this title's");
        note(&mut extra, Some(&was), &d);
        assert_eq!(for_search(&Value::Object(extra.clone()).to_string()), "Die Papierlaterne");
        keep_only(&mut extra, Some(&was));
        assert!(!extra.is_empty());
        keep_only(&mut extra, None);
        assert!(extra.is_empty());
    }
}
