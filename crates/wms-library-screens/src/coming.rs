// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages of what comes when, of the calendar that goes with it, and of what is missing here.

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::civil::Date;
use serde_json::json;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_core::Role;
use wms_library::{Coming, MissingEpisode, MissingOf};
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::{counted, isolate};

use crate::sofa::{asks, page, section, side_by_side};
use crate::sources::title_id;
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "coming/";
/// The most episodes a show's own page lists of what comes, and of what isn't here of the season shown.
const ROWS_ON_A_SHOW: usize = 8;
/// The source types answered here.
pub(crate) const TYPES: &[&str] =
    &["server.comingUp", "server.followedShows", "server.missingShows", "server.missingEpisodes", "server.showGaps"];
/// The stretches of time the list is split in: their name for a request, for people, and their first and last day from
/// today.
const PARTS: [(&str, &str, i32, i32); 4] = [
    ("today", "Today", 0, 0),
    ("tomorrow", "Tomorrow", 1, 1),
    ("week", "In the next seven days", 2, 7),
    ("later", "Later", 8, i32::MAX),
];

fn words(id: &str, text: &str) -> ws::Section {
    section(id, "Text", json!({"text": text, "role": "body", "format": "plain"}))
}

fn button(id: &str, props: serde_json::Value) -> ws::Section {
    section(id, "Button", props)
}

fn list(id: &str, title: &str, kind: &str, source: serde_json::Value, empty: &str) -> ws::Section {
    let mut props = json!({"headingStyle": "plain", "empty": "hide"});
    if !title.is_empty() {
        props["title"] = title.into();
    }
    if !empty.is_empty() {
        props["empty"] = "message".into();
        props["emptyText"] = empty.into();
    }
    asks(section(id, "List", props), kind, source)
}

fn day(d: Date) -> String {
    d.strftime("%-d %b %Y").to_string()
}

fn days_off(d: Date) -> i32 {
    jiff::ZonedDateTime::now().date().until(d).map_or(0, |span| span.get_days())
}

fn numbers(season: i64, number: i64, title: &str) -> String {
    match title.is_empty() {
        true => format!("S{season} E{number}"),
        false => format!("S{season} E{number} \u{b7} {}", isolate(title)),
    }
}

pub(crate) struct ComingPages(pub(crate) Arc<LibrarySources>);

impl Pages for ComingPages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            let admin = ask.viewer.is_admin();
            Ok(match id.strip_prefix(PREFIX).unwrap_or_default() {
                "up" => self.up(ask, id, true).await,
                "every" => self.up(ask, id, false).await,
                "letter" => Some(self.letter(ask, id).await),
                "calendar" if ask.viewer.account.role != Role::Guest => self.calendar(ask, id).await,
                "missing" if admin => self.lacking(ask, id).await,
                rest if admin => match rest.strip_prefix("missing/").and_then(|n| n.parse::<i64>().ok()) {
                    Some(show) => self.missing(ask, id, show).await,
                    None => None,
                },
                _ => None,
            })
        })
    }
}

impl ComingPages {
    /// The week in one page, where the weekly letter leads: what is new, what the person is part way through, and what
    /// comes next.
    async fn letter(&self, ask: &Ask, id: &str) -> ws::Page {
        let shelf = |id: &str, title: &str, empty: &str, kind: &str, source: serde_json::Value| {
            let mut props = json!({"title": title, "headingStyle": "plain", "empty": "hide"});
            if !empty.is_empty() {
                props["empty"] = "message".into();
                props["emptyText"] = empty.into();
            }
            asks(section(id, "Shelf", props), kind, source)
        };
        let mut s = vec![
            shelf("new", "New this week", "Nothing new came in this week.", "recentlyAdded", json!({"days": 7})),
            shelf("going", "Go on where you left off", "", "continueWatching", json!({"media": "watch"})),
        ];
        let known = self.0.library.coming(&ask.viewer, true).await.unwrap_or_default();
        for (part, title, from, to) in &PARTS[..3] {
            if known.iter().any(|c| (*from..=*to).contains(&days_off(c.day))) {
                s.push(list(part, title, "server.comingUp", json!({"part": part, "followed": true}), ""));
            }
        }
        let choose =
            json!({"label": "What you're told about", "to": "/settings/notifications", "variant": "secondary"});
        s.push(button("choose", choose));
        page(id, "Your week", "calendar", s)
    }

    /// What is missing, and never "nothing" where nothing could be compared.
    async fn lacking(&self, ask: &Ask, id: &str) -> Option<ws::Page> {
        let (shows, matched, checked) = self.0.library.listing_state(&ask.viewer).await.ok()?;
        let mut s = vec![words("about", "Episodes that have come out and aren't here, of the shows a service knows.")];
        let settings = json!({"label": "Metadata and artwork", "to": "/settings/metadata", "variant": "secondary"});
        if shows == 0 {
            s.push(words("none", "There are no shows in your libraries yet, so there is nothing to compare."));
        } else if matched == 0 {
            s.push(words(
                "none",
                "Not checked: none of your shows is matched with a service yet. Turn on the title lookup, or use \
                 \"Fix the match\" on a show's page.",
            ));
            s.push(button("settings", settings));
        } else if checked == 0 {
            s.push(words(
                "none",
                "Not checked yet. The server asks about your shows by itself, a few at a time. Look again later.",
            ));
        } else {
            s.push(list("shows", "", "server.missingShows", json!({}), "Nothing is missing of the shows checked."));
            if checked < shows {
                let left = counted(
                    "{count} show hasn't been checked: it isn't matched with a service, or not asked about yet.",
                    "{count} shows haven't been checked: they aren't matched with a service, or not asked about yet.",
                    (shows - checked) as u64,
                );
                s.push(words("unchecked", &left));
            }
        }
        Some(page(id, "Missing episodes", "calendar", s))
    }

    async fn up(&self, ask: &Ask, id: &str, followed: bool) -> Option<ws::Page> {
        let known = self.0.library.coming(&ask.viewer, followed).await.ok()?;
        let mut s = Vec::new();
        for (part, title, from, to) in PARTS {
            if known.iter().any(|c| (from..=to).contains(&days_off(c.day))) {
                s.push(list(part, title, "server.comingUp", json!({"part": part, "followed": followed}), ""));
            }
        }
        if s.is_empty() {
            let mine = self.0.library.followed_shows(&ask.viewer).await.ok()?;
            s.push(words(
                "none",
                match (followed, mine.is_empty()) {
                    (true, true) => "Watch an episode of a show, or like it, and its new episodes appear here.",
                    (true, false) => "Nothing has a date yet. New episodes of these appear here once they have one.",
                    (false, _) => "No show here has a date for a new episode yet.",
                },
            ));
            if followed && !mine.is_empty() {
                let shelf = json!({"title": "Shows you follow", "headingStyle": "plain"});
                s.push(asks(section("follows", "Shelf", shelf), "server.followedShows", json!({})));
            }
        }
        let mut buttons = vec![match followed {
            true => button(
                "every",
                json!({"label": "Every show here", "to": "/page/coming%2Fevery", "variant": "secondary"}),
            ),
            false => button(
                "mine",
                json!({"label": "Only shows I follow", "to": "/page/coming%2Fup", "variant": "secondary"}),
            ),
        }];
        if ask.viewer.account.role != Role::Guest {
            let calendar = json!({"label": "In your own calendar", "icon": "calendar", "to": "/page/coming%2Fcalendar", "variant": "secondary"});
            buttons.push(button("calendar", calendar));
        }
        if ask.viewer.is_admin() {
            let missing = json!({"label": "Missing episodes", "to": "/page/coming%2Fmissing", "variant": "secondary"});
            buttons.push(button("missing", missing));
        }
        // In the title's row, so that a long list doesn't push them out of reach.
        Some(ws::Page { actions: buttons, ..page(id, "Coming up", "calendar", s) })
    }

    async fn calendar(&self, ask: &Ask, id: &str) -> Option<ws::Page> {
        let link = self.0.library.calendar_link(&ask.viewer).await.ok()?;
        let mut s = vec![words(
            "about",
            "The calendar on your phone or computer can show when new episodes come of the shows you watch or like. \
             Make an address, copy it, and add it there as a calendar to subscribe to.",
        )];
        match link {
            Some(link) => {
                let address = format!("{}/api/v2/calendars/{}.ics", link.base, link.secret);
                s.push(section(
                    "address",
                    "Text",
                    json!({"text": isolate(&address), "role": "title", "format": "plain"}),
                ));
                s.push(button("copy", json!({"label": "Copy the address", "icon": "copy", "copy": address})));
                s.push(words(
                    "care",
                    "Whoever has the address can read this calendar, and nothing else. It works where this server can be \
                     reached the way you reach it now.",
                ));
                let again = "The address you have now stops working. Make a new one?";
                let new = json!({"label": "Make a new address", "op": "calendar.make", "confirm": again, "variant": "secondary"});
                let stop = json!({"label": "Stop this calendar", "op": "calendar.end", "variant": "danger",
                    "confirm": "The address stops working. Stop it?"});
                s.push(side_by_side("change", vec![button("again", new), button("end", stop)]));
            }
            None => {
                s.push(button("make", json!({"label": "Make an address", "icon": "calendar", "op": "calendar.make"})))
            }
        }
        Some(page(id, "In your own calendar", "calendar", s))
    }

    async fn missing(&self, ask: &Ask, id: &str, show: i64) -> Option<ws::Page> {
        let all = self.0.library.missing_episodes(&ask.viewer).await.ok()?;
        let of = all.into_iter().find(|m| m.show == show)?;
        let (label, op) = match of.quiet {
            true => ("Collect this show again", "missing.tell"),
            false => ("I don't collect this show", "missing.hush"),
        };
        let source = format!("As {} lists them.", isolate(&of.source));
        let season = |op: &str, label: &str, n: i64| {
            let props = json!({"label": label.replace("{season}", &n.to_string()), "op": op,
                "params": {"item": show.to_string(), "season": n.to_string()}, "variant": "secondary"});
            button(&format!("season-{n}"), props)
        };
        let mut lacking: Vec<i64> = of.episodes.iter().map(|e| e.season).collect();
        lacking.dedup();
        let mut seasons: Vec<ws::Section> =
            lacking.iter().map(|n| season("missing.skip", "I don't collect season {season}", *n)).collect();
        seasons.extend(of.skipped.iter().map(|n| season("missing.collect", "Collect season {season} again", *n)));
        let mut s = vec![
            crate::notes::the_title(show),
            words("count", &format!("{}. {source}", here_of(&of))),
            list("episodes", "", "server.missingEpisodes", json!({"item": show.to_string()}), "Nothing is missing."),
        ];
        if !seasons.is_empty() {
            s.push(side_by_side("seasons", seasons));
        }
        let actions = vec![button(
            "hush",
            json!({"label": label, "op": op, "params": {"item": show.to_string()}, "variant": "secondary"}),
        )];
        Some(ws::Page { actions, ..page(id, "Missing episodes", "calendar", s) })
    }
}

impl LibrarySources {
    pub(crate) fn coming_up<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            let viewer = &ask.viewer;
            let items = match req.source.text("type") {
                // A show's own page: what comes of it.
                "server.comingUp" if title_id(&req.source, "show").is_some() => {
                    let show = title_id(&req.source, "show").unwrap_or_default();
                    let known = self.library.coming_of(viewer, show).await.map_err(failed)?;
                    known
                        .iter()
                        .take(ROWS_ON_A_SHOW)
                        .map(|c| ws::Item {
                            id: format!("coming-{show}-{}-{}", c.season, c.number),
                            kind: "view".into(),
                            title: numbers(c.season, c.number, &c.title),
                            trailing: day(c.day),
                            ..ws::Item::default()
                        })
                        .collect()
                }
                "server.comingUp" => {
                    let wanted = req.source.text("part");
                    // "all" is the whole of what is known, for the view beside a library's shelves.
                    let (from, to) = match PARTS.into_iter().find(|p| p.0 == wanted) {
                        Some((_, _, from, to)) => (from, to),
                        None if wanted == "all" => (0, i32::MAX),
                        None => return Err(SourceError::NotFound),
                    };
                    let known = self.library.coming(viewer, req.source.flag("followed", true)).await.map_err(failed)?;
                    let dated = to > 1;
                    known.iter().filter(|c| (from..=to).contains(&days_off(c.day))).map(|c| comes(c, dated)).collect()
                }
                "server.followedShows" => {
                    let mine = self.library.followed_shows(viewer).await.map_err(failed)?;
                    mine.iter()
                        .map(|(show, title)| ws::Item {
                            id: format!("follows-{show}"),
                            kind: "show".into(),
                            title: isolate(title),
                            images: poster(*show),
                            route: format!("/show/{show}"),
                            ..ws::Item::default()
                        })
                        .collect()
                }
                "server.showGaps" => {
                    let show = title_id(&req.source, "show").ok_or(SourceError::NotFound)?;
                    self.gaps(ask, show, &req).await?
                }
                "server.missingShows" => {
                    let all = self.library.missing_episodes(viewer).await.map_err(failed)?;
                    all.iter().map(lacks).collect()
                }
                _ => {
                    let show = req.source.id("item").parse::<i64>().map_err(|_| SourceError::NotFound)?;
                    let all = self.library.missing_episodes(viewer).await.map_err(failed)?;
                    let of = all.into_iter().find(|m| m.show == show).ok_or(SourceError::NotFound)?;
                    of.episodes.iter().map(|e| absent(show, e)).collect()
                }
            };
            Ok(crate::sources::cut(items, &req))
        })
    }
}

/// An episode that isn't here, as a row of a list.
fn absent(show: i64, e: &MissingEpisode) -> ws::Item {
    ws::Item {
        id: format!("missing-{show}-{}-{}", e.season, e.number),
        kind: "view".into(),
        title: numbers(e.season, e.number, &e.title),
        trailing: day(e.day),
        ..ws::Item::default()
    }
}

impl LibrarySources {
    /// What a show's own page says isn't here, to an administrator who collects it: the episodes of the season shown,
    /// then the other seasons with how many each lacks.
    async fn gaps(&self, ask: &Ask, show: i64, req: &ws::SourceRequest) -> Result<Vec<ws::Item>, SourceError> {
        if !ask.viewer.is_admin() {
            return Ok(Vec::new());
        }
        let of = self.library.missing_of(&ask.viewer, show).await.map_err(failed)?;
        let Some(of) = of.filter(|m| !m.quiet) else { return Ok(Vec::new()) };
        let season = req.source.text("season").parse::<i64>().ok();
        let shown = self.library.season_episodes(&ask.viewer, show, season, 0, 1).await.map_err(failed)?.1;
        let route = format!("/page/coming%2Fmissing%2F{show}");
        let mut items: Vec<ws::Item> =
            of.episodes.iter().filter(|e| Some(e.season) == shown).map(|e| absent(show, e)).collect();
        if items.len() > ROWS_ON_A_SHOW {
            let more = (items.len() - ROWS_ON_A_SHOW) as u64;
            items.truncate(ROWS_ON_A_SHOW);
            items.push(ws::Item {
                id: format!("missing-{show}-more"),
                kind: "view".into(),
                title: counted("{count} more episode", "{count} more episodes", more),
                route: route.clone(),
                ..ws::Item::default()
            });
        }
        let mut others: BTreeMap<i64, u64> = BTreeMap::new();
        for e in of.episodes.iter().filter(|e| Some(e.season) != shown) {
            *others.entry(e.season).or_default() += 1;
        }
        items.extend(others.into_iter().map(|(season, lacking)| ws::Item {
            id: format!("missing-{show}-{season}"),
            kind: "view".into(),
            title: format!("Season {season}"),
            subtitle: counted("{count} episode", "{count} episodes", lacking),
            route: route.clone(),
            ..ws::Item::default()
        }));
        Ok(items)
    }
}

fn poster(show: i64) -> std::collections::BTreeMap<String, String> {
    [("poster".to_owned(), format!("/api/v2/pictures/{show}-poster"))].into()
}

fn comes(c: &Coming, dated: bool) -> ws::Item {
    let mut subtitle = numbers(c.season, c.number, &c.title);
    if dated {
        subtitle = format!("{} \u{b7} {subtitle}", day(c.day));
    }
    ws::Item {
        id: format!("coming-{}-{}-{}", c.show, c.season, c.number),
        // A show's own kind keeps its poster upright.
        kind: "show".into(),
        title: isolate(&c.show_title),
        subtitle,
        images: poster(c.show),
        route: format!("/show/{}", c.show),
        ..ws::Item::default()
    }
}

/// How much of what came out is here.
fn here_of(m: &MissingOf) -> String {
    let (here, out) = (m.here, m.out);
    format!("{here} of {out} episodes are here")
}

fn lacks(m: &MissingOf) -> ws::Item {
    let count = here_of(m);
    ws::Item {
        id: format!("lacks-{}", m.show),
        kind: "show".into(),
        title: isolate(&m.title),
        subtitle: if m.quiet { format!("{count} \u{b7} Not collected") } else { count },
        images: poster(m.show),
        route: format!("/page/coming%2Fmissing%2F{}", m.show),
        ..ws::Item::default()
    }
}

/// The pages' data sources and commands.
pub(crate) fn declaration() -> ws::ModuleUi {
    let source = |kind: &str, label: &str| SourceSpec {
        kind: kind.into(),
        label: label.into(),
        yields: vec!["view".into()],
        card_style: "tile".into(),
        params: crate::sofa::params(&["item", "part", "followed", "show", "season"]),
        ..SourceSpec::default()
    };
    let command = |op: &str, label: &str, what: &str| CommandSpec {
        op: op.into(),
        label: label.into(),
        description: what.into(),
        ..CommandSpec::default()
    };
    ws::ModuleUi {
        sdui: ws::VERSION,
        module: wms_screens::SERVER.into(),
        sources: vec![
            source("server.comingUp", "Episodes that come"),
            SourceSpec { card_style: "poster".into(), ..source("server.followedShows", "Shows you follow") },
            source("server.missingShows", "Shows with episodes missing"),
            source("server.missingEpisodes", "Missing episodes of a show"),
            source("server.showGaps", "What a show's page says isn't here"),
        ],
        commands: vec![
            command(
                "calendar.make",
                "Make an address",
                "Makes a new address for the person's own calendar of episodes.",
            ),
            command("calendar.end", "Stop this calendar", "Ends the address of the person's own calendar."),
            command("missing.hush", "I don't collect this show", "Leaves a show out of what is missing (item)."),
            command("missing.tell", "Collect this show again", "Puts it back (item)."),
            command(
                "missing.skip",
                "I don't collect a season",
                "Leaves a season out of what is missing (item, season).",
            ),
            command("missing.collect", "Collect a season again", "Puts a season back (item, season)."),
        ],
        ..ws::ModuleUi::default()
    }
}
