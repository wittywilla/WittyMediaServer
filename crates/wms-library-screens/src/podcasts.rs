// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages where an administrator follows podcasts: those of a library, and one of them with its episodes.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, PropSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_library::{Podcast, PodcastEpisode};
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::isolate;

use crate::sofa::{asks, page, row, section, select, side_by_side};
use crate::{Answer, FoundPodcast, LibrarySources, failed};

const PREFIX: &str = "podcasts/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] =
    &["server.podcasts", "server.podcastFind", "server.podcastForm", "server.podcastEpisodes"];
/// How many episodes a podcast's page lists: the newest, which are those worth keeping. All are in the library.
const LISTED: i64 = 50;
/// The numbers of newest episodes to choose from.
const KEEPS: [(&str, &str); 7] = [
    ("0", "None"),
    ("1", "The newest one"),
    ("3", "The newest 3"),
    ("5", "The newest 5"),
    ("10", "The newest 10"),
    ("25", "The newest 25"),
    ("50", "The newest 50"),
];

pub(crate) struct PodcastPages(pub(crate) Arc<LibrarySources>);

fn words(id: &str, role: &str, text: &str) -> ws::Section {
    section(id, "Text", json!({"text": text, "role": role, "format": "plain"}))
}

fn list(id: &str, title: &str, kind: &str, source: serde_json::Value, empty: &str) -> ws::Section {
    let props = json!({"title": title, "headingStyle": "plain", "empty": "message", "emptyText": empty});
    asks(section(id, "List", props), kind, source)
}

fn form(id: &str, op: &str, item: i64, submit: &str, part: &str) -> ws::Section {
    let rows = section(&format!("{id}-rows"), "List", json!({"headingStyle": "plain"}));
    let rows = asks(rows, "server.podcastForm", json!({"item": item.to_string(), "part": part}));
    let props = json!({"op": op, "submitLabel": submit, "item": item.to_string()});
    ws::Section { children: vec![rows], ..section(id, "Form", props) }
}

impl Pages for PodcastPages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            if !ask.viewer.is_admin() {
                return Ok(None);
            }
            let rest = id.strip_prefix(PREFIX).unwrap_or_default();
            Ok(match rest.strip_prefix("one/") {
                Some(one) => match one.parse() {
                    Ok(podcast) => self.one(ask, id, podcast).await,
                    Err(_) => None,
                },
                None => match rest.parse() {
                    Ok(library) => self.all(ask, id, library).await,
                    Err(_) => None,
                },
            })
        })
    }
}

impl PodcastPages {
    async fn all(&self, ask: &Ask, id: &str, library: i64) -> Option<ws::Page> {
        self.0.library.podcasts(&ask.viewer, library).await.ok()?;
        let find = json!({"placeholder": "Type a podcast's name to find it", "target": "found", "minLength": 2,
            "debounceMs": 300});
        let looked = json!({"item": library.to_string(), "filterable": true});
        let s = vec![
            words("about", "body", "New episodes of the podcasts you follow appear in this library by themselves."),
            section("find", "SearchBox", find),
            list(
                "found",
                "",
                "server.podcastFind",
                looked,
                "Type two letters of a name to see podcasts. The names you type go to the public Apple Podcasts directory.",
            ),
            form("follow", "podcast.follow", library, "Follow", "follow"),
            list(
                "podcasts",
                "You follow",
                "server.podcasts",
                json!({"item": library.to_string()}),
                "No podcasts yet. Find one by its name, or paste the address of its feed.",
            ),
        ];
        Some(page(id, "Podcasts you follow", "podcast", s))
    }

    async fn one(&self, ask: &Ask, id: &str, podcast: i64) -> Option<ws::Page> {
        let p = self.0.library.podcast(&ask.viewer, podcast).await.ok()?;
        let number = p.id.to_string();
        let mut s = Vec::new();
        if let Some(cover) = cover(&p) {
            // Beside its picture stands what it is; on a narrow screen, under it.
            let picture = json!({"src": cover, "aspect": "1/1", "alt": isolate(&p.title)});
            let about = section("what", "Stack", json!({"direction": "column", "gap": "m"}));
            let mut head = section("head", "Split", json!({"ratio": "1:3", "gap": "l", "stackBelow": "medium"}));
            head.children = vec![section("cover", "Image", picture), about];
            s.push(head);
        }
        let mut what = Vec::new();
        if !p.author.is_empty() {
            what.push(words("by", "caption", &isolate(&p.author)));
        }
        if !p.failed.is_empty() {
            let notice =
                json!({"tone": "warning", "title": "The last look for new episodes didn't work", "text": p.failed});
            what.push(section("failed", "Notice", notice));
        }
        if !p.description.is_empty() {
            let short: String = p.description.chars().take(600).collect();
            let more = if short.len() < p.description.len() { "\u{2026}" } else { "" };
            what.push(words("about", "body", &isolate(&format!("{}{more}", short.trim_end()))));
        }
        let refresh = json!({"label": "Look for new episodes", "icon": "refresh", "variant": "secondary",
            "op": "podcast.refresh", "item": number});
        let stop = json!({"label": "Stop following", "variant": "danger", "op": "podcast.unfollow", "item": number,
            "confirm": "Episodes on the server's disk stay in the library. The others go. Stop following it?"});
        let buttons = vec![section("refresh", "Button", refresh), section("stop", "Button", stop)];
        what.push(side_by_side("change", buttons));
        match s.first_mut().and_then(|head| head.children.last_mut()) {
            Some(about) => about.children = what,
            None => s = what,
        }
        let keep = section("keep", "List", json!({"headingStyle": "plain"}));
        s.push(asks(keep, "server.podcastForm", json!({"item": number, "part": "keep"})));
        s.push(list(
            "episodes",
            "Newest episodes",
            "server.podcastEpisodes",
            json!({"item": number}),
            "Its feed has no episodes yet.",
        ));
        Some(page(id, &isolate(&p.title), "podcast", s))
    }
}

/// Where a podcast's picture is: its album's in the library.
fn cover(p: &Podcast) -> Option<String> {
    p.album.map(|album| format!("/api/v2/pictures/{album}-cover"))
}

fn followed(p: &Podcast) -> ws::Item {
    let count = match p.episodes {
        1 => "1 episode".to_owned(),
        n => format!("{n} episodes"),
    };
    let kept = if p.kept > 0 { format!(" \u{b7} {} on the server's disk", p.kept) } else { String::new() };
    let failed = if p.failed.is_empty() { "" } else { " \u{b7} The last look didn't work" };
    ws::Item {
        id: format!("podcast-{}", p.id),
        kind: "view".into(),
        title: isolate(&p.title),
        subtitle: format!("{count}{kept}{failed}"),
        route: format!("/page/podcasts%2Fone%2F{}", p.id),
        images: cover(p).map(|c| ("poster".to_owned(), c)).into_iter().collect(),
        icon: "podcast".into(),
        ..ws::Item::default()
    }
}

fn found(n: usize, library: &str, known: &[Podcast], f: FoundPodcast) -> ws::Item {
    let there = known.iter().find(|p| p.url == f.url);
    let mut row = ws::Item {
        id: format!("found-{n}"),
        kind: "view".into(),
        title: isolate(&f.title),
        subtitle: match there {
            Some(_) => "You follow it".into(),
            None => isolate(&f.author),
        },
        ..ws::Item::default()
    };
    if !f.picture.is_empty() {
        row.images.insert("poster".into(), f.picture);
    }
    match there {
        Some(p) => row.route = format!("/page/podcasts%2Fone%2F{}", p.id),
        None => {
            let follow = ws::Action::command("podcast.follow", library).with("library", library).with("url", f.url);
            row.actions = vec![ws::ItemAction {
                id: "follow".into(),
                label: "Follow".into(),
                icon: "plus".into(),
                action: Some(follow),
                ..ws::ItemAction::default()
            }];
        }
    }
    row
}

/// A day as it is read: 18 Dec 2026.
fn day(written: &str) -> String {
    let day = written.get(..10).and_then(|d| d.parse::<jiff::civil::Date>().ok());
    day.map_or_else(|| written.to_owned(), |d| d.strftime("%-d %b %Y").to_string())
}

/// An episode, with a switch that has it on the server's disk or not.
fn episode(e: &PodcastEpisode) -> ws::Item {
    let id = e.item.to_string();
    let minutes = e.runtime_ms.map(|ms| (ms / 60_000).max(1)).map(|m| format!("{m} min"));
    let kept = e.kept.then(|| "On the server's disk".to_owned());
    let facts: Vec<String> = [e.released.as_deref().map(day), minutes, kept].into_iter().flatten().collect();
    let control = ws::Control {
        kind: "switch".into(),
        // Its own name: switches of one name on a page go together.
        name: format!("kept-{id}"),
        value: Some(e.kept.into()),
        save: Some(ws::Action::command("episode.keep", id.clone())),
        ..ws::Control::default()
    };
    row(&format!("episode-{id}"), &isolate(&e.title), &facts.join(" \u{b7} "), control)
}

impl LibrarySources {
    pub(crate) fn podcast_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            if !ask.viewer.is_admin() {
                return Err(SourceError::NotFound);
            }
            let item: i64 = req.source.id("item").parse().map_err(|_| SourceError::NotFound)?;
            let items = match req.source.text("type") {
                "server.podcasts" => {
                    self.library.podcasts(&ask.viewer, item).await.map_err(failed)?.iter().map(followed).collect()
                }
                "server.podcastFind" => {
                    let all = crate::sources::merged(&req.source, &req.filter);
                    let typed: String = all.text("search").trim().chars().take(100).collect();
                    match &self.podcasts {
                        Some(finder) if typed.chars().count() >= 2 => {
                            let known = self.library.podcasts(&ask.viewer, item).await.map_err(failed)?;
                            let all = finder.find(ask.viewer.account.id, typed).await.map_err(SourceError::Said)?;
                            let all = all.into_iter().enumerate();
                            all.map(|(n, f)| found(n, &item.to_string(), &known, f)).collect()
                        }
                        _ => Vec::new(),
                    }
                }
                "server.podcastEpisodes" => {
                    let all = self.library.podcast_episodes(&ask.viewer, item, LISTED).await.map_err(failed)?;
                    all.iter().map(episode).collect()
                }
                _ if req.source.text("part") == "keep" => {
                    let p = self.library.podcast(&ask.viewer, item).await.map_err(failed)?;
                    let own = (p.keep.to_string(), format!("The newest {}", p.keep));
                    let mut choices = KEEPS.to_vec();
                    // Another number, set through the API, is one to choose too.
                    if !choices.iter().any(|(n, _)| *n == own.0) {
                        choices.push((&own.0, &own.1));
                    }
                    let mut control = select("keep", &own.0, &choices);
                    control.save = Some(ws::Action::command("podcast.keep", item.to_string()));
                    let help = "They play without the internet. Older ones are cleared again. Switch on any other below to keep it too.";
                    vec![row("keep", "Keep on the server's disk", help, control)]
                }
                _ => {
                    let url = ws::Control {
                        kind: "field".into(),
                        name: "url".into(),
                        value: Some("".into()),
                        input: "url".into(),
                        placeholder: "https://".into(),
                        max_length: 4000,
                        ..ws::Control::default()
                    };
                    let help =
                        "The address of its feed (RSS), for a podcast the search doesn't know or one of your own.";
                    vec![row("url", "Or paste its address", help, url)]
                }
            };
            Ok(crate::sources::cut(items, &req))
        })
    }
}

/// The pages' data sources and commands.
pub(crate) fn declaration() -> ws::ModuleUi {
    let source = |kind: &str, label: &str| SourceSpec {
        kind: kind.into(),
        label: label.into(),
        yields: vec!["view".into()],
        card_style: "tile".into(),
        params: crate::sofa::params(&["item", "part", "search"]),
        ..SourceSpec::default()
    };
    let mut find = source("server.podcastFind", "Podcasts found by name");
    find.params.push(PropSpec {
        name: "filterable".into(),
        kind: "bool".into(),
        label: "filterable".into(),
        ..PropSpec::default()
    });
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
            source("server.podcasts", "Podcasts a library follows"),
            find,
            source("server.podcastForm", "Following a podcast"),
            source("server.podcastEpisodes", "A podcast's newest episodes"),
        ],
        commands: vec![
            command("podcast.follow", "Follow", "Follows a podcast in a library (library, url, keep)."),
            command("podcast.refresh", "Look for new episodes", "Looks at a podcast's feed now (item)."),
            command("podcast.keep", "Save", "Says how many of its newest episodes are kept on the disk (item, keep)."),
            command("podcast.unfollow", "Stop following", "Stops following a podcast (item)."),
            command(
                "episode.keep",
                "Keep on the server's disk",
                "Fetches an episode to the server's disk (item), or takes it off (item, kept-<item>: false).",
            ),
            command("episode.drop", "Take off the server's disk", "Removes an episode's file from the disk (item)."),
        ],
        ..ws::ModuleUi::default()
    }
}
