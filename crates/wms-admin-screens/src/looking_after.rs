// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The parts of a profile's page that are about the library: which genres, titles and collections it sees whatever its
//! age limit says, and what it watched and was refused lately.

use std::collections::BTreeMap;

use serde_json::json;
use witty_client_api::types::{
    Account, Activity, CollectionKind, CollectionList, Item as Title, ItemKind, ItemPage, LimitTitles, Limits,
    RefusedKind, ScreenTimeReason,
};
use witty_screens::{Action, Item, Page, Section};
use wms_core::Viewer;
use wms_words::{counted, isolate};

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    parts::*,
    people::shown_name,
    profiles::FEATURES,
};

/// The most titles named one by one that are listed.
const LISTED: usize = 200;

/// What a title or a collection is to a profile, whatever its other limits say.
const RULES: [(&str, &str); 3] = [("rating", "By their rating"), ("always", "Always"), ("never", "Never")];

/// The sections of the "Genres" tab.
pub(crate) fn genres(id: &str) -> Vec<Section> {
    vec![
        text(
            "genres-about",
            "body",
            "Hide a genre, or show only the ones you choose. A title with a hidden genre is hidden even when it has another.",
        ),
        list(
            "genres-list",
            "",
            "server.profileGenres",
            json!({"account": id}),
            "No genres yet. They come with the titles in your libraries.",
        ),
    ]
}

/// The sections of the "Titles and collections" tab.
pub(crate) fn titles(id: &str) -> Vec<Section> {
    vec![
        text(
            "titles-about",
            "body",
            "Titles chosen here are always or never shown to this profile, whatever its age limit says.",
        ),
        find(id),
        list("picked", "Chosen titles", "server.profilePicked", json!({"account": id}), "No title is chosen yet."),
        list(
            "collections",
            "Collections",
            "server.profileCollections",
            json!({"account": id}),
            "There are no collections to choose. One made from a rule can't be chosen here.",
        ),
    ]
}

/// The form that looks a title up.
fn find(id: &str) -> Section {
    let rows = list("find-rows", "", "server.profileFind", json!({"account": id}), "");
    form("find", "Find a title", "profiles.find", id, "Find", vec![rows])
}

/// The sections of the "Last two weeks" tab.
pub(crate) fn report(a: &Account) -> Vec<Section> {
    let of = json!({"account": a.id});
    vec![
        list("days", "Screen time", "server.profileDays", of.clone(), "Nothing was played."),
        list("watched", "What they watched", "server.profileWatched", of.clone(), "Nothing was watched."),
        list("refused", "What they were refused", "server.profileRefused", of.clone(), "Nothing was refused."),
        button(
            "forget",
            "Forget all this",
            "profiles.forget",
            of,
            &format!("Forget what {} watched and was refused? Today's screen time stays.", shown_name(a)),
            "secondary",
        ),
    ]
}

/// The page with what was found for some typed words.
pub(crate) fn found_page(a: &Account, words: &str) -> Option<Page> {
    let typed = typed(words)?;
    let found = list(
        "found",
        "",
        "server.profileFound",
        json!({"account": a.id, "words": words}),
        "No title has that in its name.",
    );
    let sections = vec![heading("found-for", &format!("Titles with \"{}\"", isolate(&typed))), found, find(&a.id)];
    Some(document("profile-find", &format!("Choose titles for {}", shown_name(a)), "search", sections))
}

/// The page that shows what is found for some typed words. An address holds only plain letters, so they are in hex.
pub fn found_at(account: &str, typed: &str) -> String {
    to_page(&format!("profiles/{account}/find/{}", in_hex(typed)))
}

pub(crate) fn in_hex(typed: &str) -> String {
    typed.trim().chars().take(40).collect::<String>().bytes().map(|b| format!("{b:02x}")).collect()
}

/// The words of such an address.
pub(crate) fn typed(words: &str) -> Option<String> {
    let bytes: Option<Vec<u8>> = words
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            std::str::from_utf8(pair).ok().filter(|p| p.len() == 2).and_then(|p| u8::from_str_radix(p, 16).ok())
        })
        .collect();
    String::from_utf8(bytes?).ok().filter(|w| !w.trim().is_empty())
}

/// The rows of one of these lists. The caller made sure that `a` is someone this person looks after.
pub(crate) async fn items(
    backend: &dyn Backend,
    v: &Viewer,
    kind: &str,
    a: &Account,
    words: &str,
) -> Result<Listing, Fault> {
    if word(&a.role) == "admin" {
        return Ok(Vec::new().into());
    }
    if let "server.profileDays" | "server.profileWatched" | "server.profileRefused" = kind {
        let report: Activity = get(backend, v, Read::Activity(a.id.clone())).await?;
        return Ok(match kind {
            "server.profileDays" => days(&report),
            "server.profileWatched" => watched(&report),
            _ => refused(&report, &a.id),
        }
        .into());
    }
    if kind == "server.profileFind" {
        let mut words = field("words", "", "search", "");
        (words.max_length, words.required) = (40, true);
        return Ok(vec![with_control(item("words", "Part of its name", ""), words)].into());
    }
    let l: Limits = get(backend, v, Read::Limits(a.id.clone())).await?;
    Ok(match kind {
        "server.profileGenres" => {
            let mut all: Vec<String> = get(backend, v, Read::Genres).await?;
            // One that is chosen and no title has any more can still be let go.
            for named in [&l.only_genres, &l.blocked_genres].into_iter().flatten().flatten() {
                if !all.iter().any(|g| same(g, named)) {
                    all.push(named.clone());
                }
            }
            all.sort_by_key(|g| g.to_lowercase());
            all.iter().enumerate().map(|(n, genre)| genre_row(n, genre, &l, &a.id)).collect::<Vec<_>>().into()
        }
        "server.profilePicked" => {
            let ids: Vec<String> = [&l.allowed, &l.blocked]
                .into_iter()
                .flatten()
                .flat_map(|t| [&t.item_ids, &t.show_ids])
                .flatten()
                .flatten()
                .take(LISTED)
                .cloned()
                .collect();
            if ids.is_empty() {
                return Ok(Vec::new().into());
            }
            let titles: Vec<Title> = get(backend, v, Read::Titles(ids)).await?;
            titles.iter().map(|t| title_row(t, &l, &a.id)).collect::<Vec<_>>().into()
        }
        "server.profileFound" => {
            let Some(typed) = typed(words) else { return Ok(Vec::new().into()) };
            let found: ItemPage = get(backend, v, Read::Find(typed)).await?;
            found
                .items
                .iter()
                .filter(|t| can_choose(t.kind))
                .map(|t| title_row(t, &l, &a.id))
                .collect::<Vec<_>>()
                .into()
        }
        "server.profileCollections" => {
            let list: CollectionList = get(backend, v, Read::Collections).await?;
            let rows = list.collections.iter().filter(|c| c.kind == CollectionKind::Manual).map(|c| {
                let count = counted("{count} title", "{count} titles", c.count.unsigned_abs());
                let it = item(&format!("collection-{}", c.id), &isolate(&c.name), &count);
                ruled(it, rule_of(&l, |t| t.collection_ids.as_ref(), &c.id), &a.id, "collection", &c.id)
            });
            rows.collect::<Vec<_>>().into()
        }
        _ => Vec::new().into(),
    })
}

/// What can be chosen by itself: a season or a song goes by what it is in.
pub(crate) fn can_choose(kind: ItemKind) -> bool {
    use ItemKind::*;
    matches!(kind, Movie | Show | Episode | Video | Book | Comic)
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Whether the limits name something always, never, or not at all.
fn rule_of<'a>(l: &'a Limits, of: impl Fn(&'a LimitTitles) -> Option<&'a Vec<String>>, id: &str) -> &'static str {
    let named = |t: &'a Option<LimitTitles>| t.as_ref().and_then(&of).is_some_and(|ids| ids.iter().any(|i| i == id));
    match (named(&l.blocked), named(&l.allowed)) {
        (true, _) => "never",
        (_, true) => "always",
        _ => "rating",
    }
}

/// A row that says which rule holds, with a button for each of the others.
fn ruled(mut it: Item, now: &str, account: &str, kind: &str, id: &str) -> Item {
    it.trailing = RULES.iter().find(|(rule, _)| *rule == now).map(|(_, label)| (*label).to_owned()).unwrap_or_default();
    let others = RULES.iter().filter(|(rule, _)| *rule != now);
    let buttons = others.map(|(rule, label)| {
        let params = json!({"account": account, "kind": kind, "id": id, "rule": rule});
        (*rule, *label, command("profiles.title", params, ""))
    });
    with_actions(it, buttons.collect())
}

fn title_row(t: &Title, l: &Limits, account: &str) -> Item {
    let (what, show) = match t.kind {
        ItemKind::Show => ("Show", true),
        ItemKind::Episode => ("Episode", false),
        ItemKind::Movie => ("Movie", false),
        ItemKind::Book => ("Book", false),
        ItemKind::Comic => ("Comic", false),
        _ => ("Video", false),
    };
    let about = match t.year {
        Some(year) => format!("{what} · {year}"),
        None => what.to_owned(),
    };
    let it = item(&format!("title-{}", t.id), &isolate(&t.title), &about);
    let now = rule_of(l, |t| if show { t.show_ids.as_ref() } else { t.item_ids.as_ref() }, &t.id);
    ruled(it, now, account, if show { "show" } else { "item" }, &t.id)
}

fn genre_row(n: usize, genre: &str, l: &Limits, account: &str) -> Item {
    let named = |list: &Option<Vec<String>>| list.as_ref().is_some_and(|g| g.iter().any(|g| same(g, genre)));
    let now = match (named(&l.blocked_genres), named(&l.only_genres)) {
        (true, _) => "hide",
        (_, true) => "only",
        _ => "clear",
    };
    let mut it = item(&format!("genre-{n}"), &isolate(genre), "");
    it.trailing = match now {
        "hide" => "Hidden",
        "only" => "Only these",
        _ if l.only_genres.is_some() => "Not shown",
        _ => "Shown",
    }
    .into();
    let choice = |rule: &'static str, label: &'static str| {
        (rule, label, command("profiles.genre", json!({"account": account, "genre": genre, "rule": rule}), ""))
    };
    let buttons = match now {
        "clear" => vec![choice("hide", "Hide"), choice("only", "Show only this and others chosen so")],
        "hide" => vec![choice("clear", "Don't hide")],
        _ => vec![choice("clear", "Don't choose")],
    };
    with_actions(it, buttons)
}

/// Each day's screen time, the newest first.
fn days(report: &Activity) -> Vec<Item> {
    let row = |d: &witty_client_api::types::ActivityDay| {
        let extra = match d.extra_seconds {
            0 => String::new(),
            more => format!("{} of extra time was given", span(more)),
        };
        let mut it = item(&format!("day-{}", d.day), &isolate(&d.day), &extra);
        it.trailing = span(d.used_seconds);
        it
    };
    report.days.iter().map(row).collect()
}

/// What was watched, each title once with the time of every day added up.
fn watched(report: &Activity) -> Vec<Item> {
    let mut seconds: BTreeMap<&str, i64> = BTreeMap::new();
    for w in &report.watched {
        *seconds.entry(&w.item_id).or_default() += w.seconds;
    }
    let mut rows = Vec::new();
    for w in &report.watched {
        // The newest day comes first, so that is where a title stays.
        let Some(total) = seconds.remove(w.item_id.as_str()) else { continue };
        let show = w.show.as_deref().map(|s| format!("{} · ", isolate(s))).unwrap_or_default();
        let about = format!("{show}{}", when(&w.at));
        let mut it = item(&format!("watched-{}", w.item_id), &isolate(&w.title), &about);
        it.trailing = span(total);
        rows.push(it);
    }
    rows
}

/// What was refused, the newest first. A title can be let through from here.
fn refused(report: &Activity, account: &str) -> Vec<Item> {
    let row = |(n, r): (usize, &witty_client_api::types::RefusedRequest)| {
        let feature = r.feature.as_ref().map(word).unwrap_or_default();
        let title = match r.kind {
            RefusedKind::Title => isolate(r.title.as_deref().unwrap_or("?")),
            RefusedKind::Feature => FEATURES
                .iter()
                .find(|(f, ..)| *f == feature)
                .map_or("Something turned off", |(_, label, _)| *label)
                .into(),
            _ => match r.reason {
                Some(ScreenTimeReason::Bedtime) => "Watching past bedtime".into(),
                Some(ScreenTimeReason::Early) => "Watching before the first hour".into(),
                Some(ScreenTimeReason::Episodes) => "Another episode after the last one for the day".into(),
                _ => "Watching with no screen time left".into(),
            },
        };
        let times = counted("{count} time", "{count} times", r.times.unsigned_abs());
        let it = item(&format!("refused-{n}"), &title, &format!("{times} · {}", when(&r.at)));
        match r.item_id.as_deref().filter(|_| r.kind == RefusedKind::Title) {
            Some(id) => {
                let params = json!({"account": account, "kind": "refused", "id": id, "rule": "always"});
                let allow: Action = command("profiles.title", params, "");
                with_actions(it, vec![("allow", "Always allow", allow)])
            }
            None => it,
        }
    };
    report.refused.iter().enumerate().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_survive_the_address() {
        let at = found_at("5", " Straßenlaterne 灯 ");
        let words = at.rsplit("%2F").next().unwrap_or_default();
        assert!(at.starts_with("/page/profiles%2F5%2Ffind%2F") && words.bytes().all(|b| b.is_ascii_hexdigit()), "{at}");
        assert_eq!(typed(words).as_deref(), Some("Straßenlaterne 灯"));
        for wrong in ["", "4", "zz", "ff", "2020", "é"] {
            assert_eq!(typed(wrong), None, "{wrong}");
        }
    }
}
