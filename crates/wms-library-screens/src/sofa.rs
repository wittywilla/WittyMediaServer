// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watching with others: the page that finds something for everyone on the sofa, and the one that marks a title seen for
//! all who watched it. Only people who said yes to that are ever offered, and the profiles the person looks after.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, PropSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_core::Viewer;
use wms_library::SofaWish;
use wms_screens::{Ask, BoxFuture, Pages, SourceError};

use crate::{Answer, LibrarySources, failed};

/// The start of these pages' ids.
const PREFIX: &str = "together/";
/// How many titles are offered at once: enough to choose from, few enough to agree on.
const OFFERED: usize = 3;
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.sofaPeople", "server.sofaSeen"];

/// What someone looks for, as a page's id carries it: `together/pick/<people>/<minutes>/<kind>/<draw>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Looking {
    /// Who else is there, by account.
    pub people: Vec<i64>,
    /// At most this long. 0: any length.
    pub minutes: i64,
    /// `film`, `show`, or nothing for both.
    pub kind: String,
    /// Which draw it is. 0: the first.
    pub draw: i64,
    /// Titles they said "not today" to, while they look.
    pub skip: Vec<i64>,
    /// Home videos too.
    pub home: bool,
}

impl Looking {
    /// Reads the end of a page's id.
    fn read(rest: &str) -> Looking {
        let mut parts = rest.split('/');
        let mut next = || parts.next().unwrap_or_default();
        let people = next().split('-').filter_map(|p| p.parse().ok()).filter(|p| *p > 0).take(20).collect();
        let minutes = next().parse().unwrap_or(0).clamp(0, 1440);
        let kind = Some(next()).filter(|k| matches!(*k, "film" | "show")).unwrap_or_default().to_owned();
        let draw = next().parse().unwrap_or(0).max(0);
        let skip = next().split('-').filter_map(|p| p.parse().ok()).filter(|p| *p > 0).take(30).collect();
        Looking { people, minutes, kind, draw, skip, home: next() == "1" }
    }

    /// The page that shows it.
    pub fn page(&self) -> String {
        let people: Vec<String> = self.people.iter().map(i64::to_string).collect();
        let people = if people.is_empty() { "0".to_owned() } else { people.join("-") };
        let kind = if self.kind.is_empty() { "any" } else { &self.kind };
        let mut page = format!("/page/together%2Fpick%2F{people}%2F{}%2F{kind}%2F{}", self.minutes, self.draw);
        if !self.skip.is_empty() || self.home {
            let skip: Vec<String> = self.skip.iter().map(i64::to_string).collect();
            let skip = if skip.is_empty() { "0".to_owned() } else { skip.join("-") };
            page.push_str(&format!("%2F{skip}%2F{}", u8::from(self.home)));
        }
        page
    }

    fn wish(&self, count: usize) -> SofaWish {
        SofaWish {
            films: self.kind != "show",
            shows: self.kind != "film",
            minutes: (self.minutes > 0).then_some(self.minutes),
            seed: self.draw,
            count,
            skip: self.skip.clone(),
            home: self.home,
        }
    }

    /// As a command's params.
    fn props(&self) -> serde_json::Value {
        let join = |ids: &[i64]| ids.iter().map(i64::to_string).collect::<Vec<_>>().join("-");
        json!({"people": join(&self.people), "minutes": self.minutes.to_string(), "kind": self.kind,
            "draw": self.draw.to_string(), "skip": join(&self.skip), "home": if self.home { "1" } else { "" }})
    }
}

pub(crate) fn section(id: &str, component: &str, props: serde_json::Value) -> ws::Section {
    let props = props.as_object().cloned().unwrap_or_default();
    ws::Section { id: id.into(), component: component.into(), props, ..ws::Section::default() }
}

/// Buttons side by side, going on to a new line where there is no room.
pub(crate) fn side_by_side(id: &str, buttons: Vec<ws::Section>) -> ws::Section {
    let mut row = section(id, "Stack", json!({"direction": "row", "gap": "s", "wrap": true}));
    row.children = buttons;
    row
}

pub(crate) fn asks(mut s: ws::Section, kind: &str, more: serde_json::Value) -> ws::Section {
    s.source = more.as_object().cloned().unwrap_or_default();
    s.source.insert("type".into(), kind.into());
    s
}

pub(crate) fn page(id: &str, title: &str, icon: &str, sections: Vec<ws::Section>) -> ws::Page {
    ws::Page {
        id: id.into(),
        kind: "custom".into(),
        title: title.into(),
        icon: icon.into(),
        sections,
        ..ws::Page::default()
    }
}

/// Said where nobody else can be chosen, so that it isn't a riddle why.
const HOUSE_EMPTY: &str = "The house's list is empty. It is what people here want to watch: add to it from any title's \u{22ef} menu.";

const HOUSE_FIRST: &str = "What the house has voted for is suggested first.";

const NOBODY: &str = "Others appear here once they turn on \u{201c}Watching with others\u{201d} under Watching and playing in their own settings.";

const NOTHING: &str = "Nothing fits all of that. Try more time, or another kind.";

const NOTHING_FOR_ALL: &str = "Nothing suits everyone and fits all of that. Try more time, or another kind. With a child, titles that have no age rating are left out.";

/// The pages about watching with others.
pub(crate) struct SofaPages(pub(crate) Arc<LibrarySources>);

impl Pages for SofaPages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            let Some(rest) = id.strip_prefix(PREFIX).filter(|_| ask.viewer.account.role.is_adult()) else {
                return Ok(None);
            };
            if let Some(item) = rest.strip_prefix("seen/") {
                return Ok(self.seen(ask, id, item).await);
            }
            let Some(rest) = rest.strip_prefix("pick").map(|r| r.trim_start_matches('/')) else { return Ok(None) };
            let looking = Looking::read(rest);
            let others = self.0.core.watches_with(&ask.viewer).await?;
            // The question first, as chips: pressing one shows the answers at once.
            let mut s = Vec::new();
            if !others.is_empty() {
                let mut source = looking.props();
                source["type"] = "server.sofaPeople".into();
                let mut who =
                    section("sofa-who", "Shelf", json!({"cardStyle": "person", "headingStyle": "plain", "empty": "hide"}));
                if let serde_json::Value::Object(source) = source {
                    who.source = source.into_iter().collect();
                }
                s.push(who);
                if looking.people.is_empty() {
                    s.push(middle("sofa-alone", "Just you so far. Choose who else is watching.", "caption"));
                }
            }
            s.push(self.0.sofa_chips(&looking));
            let found = self.0.sofa_titles(&ask.viewer, &looking, OFFERED).await.unwrap_or_default();
            if found.is_empty() {
                let text = if looking.people.is_empty() { NOTHING } else { NOTHING_FOR_ALL };
                s.push(middle("sofa-none", text, "body"));
            } else {
                let mut cards = Vec::new();
                for id in found {
                    cards.extend(self.0.sofa_card(ask, &looking, id).await);
                }
                let mut row = side_by_side("sofa-picks", cards);
                row.props.insert("gap".into(), "l".into());
                row.props.insert("align".into(), "start".into());
                s.push(row);
                let again = Looking { draw: looking.draw % 1_000_000 + 1, ..looking.clone() };
                let surprise = json!({"label": "Surprise me", "icon": "shuffle", "variant": "ghost",
                    "op": "sofa.chance", "params": looking.props()});
                let more = json!({"label": "Show three others", "variant": "primary", "to": again.page()});
                s.push(side_by_side(
                    "sofa-more",
                    vec![section("others", "Button", more), section("chance", "Button", surprise)],
                ));
            }
            // The way to the house's list, and what it is while it is empty.
            let listed = self.0.library.house_list(&ask.viewer).await.map_or(0, |l| l.len());
            let (words, label, to) = if listed == 0 {
                (HOUSE_EMPTY, "Add something", "/search")
            } else {
                (HOUSE_FIRST, "The house's list", "/page/house%2Flist")
            };
            s.push(middle("sofa-house-words", words, "caption"));
            let go = json!({"label": label, "icon": "users", "variant": "secondary", "to": to});
            let home = Looking { home: !looking.home, draw: 0, ..looking.clone() };
            let words = if looking.home { "Leave home videos out" } else { "Include home videos" };
            let home = json!({"label": words, "variant": "ghost", "to": home.page()});
            s.push(side_by_side(
                "sofa-house",
                vec![section("house", "Button", go), section("home", "Button", home)],
            ));
            if others.is_empty() {
                s.push(middle("sofa-nobody", NOBODY, "caption"));
            }
            Ok(Some(page(id, "What shall we watch?", "users", s)))
        })
    }
}

/// A time of day as the person's clock says it, as the guide's: twelve hours where clocks have twelve.
fn clock_of(locale: &str, hour: i8, minute: i8) -> String {
    const TWELVE: [&str; 9] = ["en", "en-US", "en-CA", "en-AU", "en-NZ", "en-PH", "en-IN", "hi", "hi-IN"];
    if locale.is_empty() || TWELVE.iter().any(|l| locale.eq_ignore_ascii_case(l)) {
        let h = if hour % 12 == 0 { 12 } else { hour % 12 };
        format!("{h}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

/// A line of words in the middle of the page.
fn middle(id: &str, text: &str, role: &str) -> ws::Section {
    section(id, "Text", json!({"text": text, "role": role, "align": "center", "format": "plain"}))
}

/// The lengths offered as chips.
const CHIP_LENGTHS: [(i64, &str); 4] = [(0, "Any length"), (45, "45 min"), (90, "1\u{bd} hours"), (120, "2 hours")];

impl LibrarySources {
    /// How long and what kind, each a chip that changes the suggestions.
    fn sofa_chips(&self, looking: &Looking) -> ws::Section {
        let chip = |id: String, label: String, on: bool, to: Looking| {
            let variant = if on { "primary" } else { "secondary" };
            section(&id, "Button", json!({"label": label, "variant": variant, "to": to.page()}))
        };
        let from = Looking { draw: 0, ..looking.clone() };
        let mut groups = Vec::new();
        let lengths = CHIP_LENGTHS.iter().map(|(minutes, label)| {
            let to = Looking { minutes: *minutes, ..from.clone() };
            chip(format!("length-{minutes}"), (*label).to_owned(), looking.minutes == *minutes, to)
        });
        groups.push(side_by_side("sofa-lengths", lengths.collect()));
        let kinds = [("", "Anything"), ("film", "A movie"), ("show", "A show to start")];
        let kinds = kinds.iter().map(|(value, label)| {
            let to = Looking { kind: (*value).to_owned(), ..from.clone() };
            chip(format!("kind-{value}"), (*label).to_owned(), looking.kind == *value, to)
        });
        groups.push(side_by_side("sofa-kinds", kinds.collect()));
        // The two groups stand on one line where there is room.
        let mut row = side_by_side("sofa-chips", groups);
        row.props.insert("gap".into(), "m".into());
        row
    }

    /// One suggestion: its picture, why it is here, and what to do with it.
    async fn sofa_card(&self, ask: &Ask, looking: &Looking, id: i64) -> Option<ws::Section> {
        let found = self.library.item(&ask.viewer, id).await.ok()?;
        let minutes = self.library.sofa_length(id).await.map_or(0, |ms| (ms / 60_000).max(1));
        let votes = self.library.house_state(&ask.viewer, id).await.ok().filter(|h| h.listed).map(|h| h.votes);
        let shown = self.shown(ask).items(vec![found]).await.ok()?.into_iter().next()?;
        let reason = match votes {
            Some(votes) => wms_words::counted(
                "On the house's list, {count} vote",
                "On the house's list, {count} votes",
                u64::try_from(votes).unwrap_or(0),
            ),
            None if shown.progress > 0.0 => "You haven't finished it".to_owned(),
            None => "Nobody watching has seen it yet".to_owned(),
        };
        let mut length = witty_screens::format_runtime((minutes * 60) as f64);
        if minutes > 0 {
            let end = (jiff::Timestamp::now() + jiff::SignedDuration::from_mins(minutes))
                .to_zoned_datetime(wms_settings::clock::zone());
            let end = clock_of(&ask.locale, end.hour(), end.minute());
            length = format!("{length} \u{b7} ends {end}");
        }
        let mut column = section(&format!("sofa-pick-{id}"), "Stack", json!({"direction": "column", "gap": "s"}));
        let route = format!("/item/{id}");
        // One with no poster keeps its place: the app draws that there is no picture.
        let none = format!("/api/v2/pictures/{id}-poster");
        let poster = json!({"src": shown.images.get("poster").unwrap_or(&none), "aspect": "2/3", "alt": shown.title,
            "to": route});
        column.children.push(section(&format!("sofa-poster-{id}"), "Image", poster));
        let name = json!({"text": shown.title, "role": "title", "align": "center", "maxLines": 2, "format": "plain"});
        column.children.push(section(&format!("sofa-name-{id}"), "Text", name));
        if !length.is_empty() {
            column.children.push(middle(&format!("sofa-length-{id}"), &length, "caption"));
        }
        column.children.push(middle(&format!("sofa-why-{id}"), &reason, "body"));
        let play = json!({"label": "Play", "icon": "play", "variant": "secondary", "op": "sofa.play",
            "params": {"item": id.to_string()}});
        let play = section("play", "Button", play);
        let mut skip = looking.skip.clone();
        skip.push(id);
        let skip = skip.split_off(skip.len().saturating_sub(30));
        let to = Looking { skip, ..looking.clone() };
        let not = json!({"label": "Not today", "variant": "ghost", "to": to.page()});
        let buttons = side_by_side(&format!("sofa-do-{id}"), vec![play, section("not", "Button", not)]);
        column.children.push(buttons);
        Some(column)
    }
}

impl SofaPages {
    async fn seen(&self, ask: &Ask, id: &str, item: &str) -> Option<ws::Page> {
        let title = self.0.library.item(&ask.viewer, item.parse().ok()?).await.ok()?;
        let others = self.0.sees_too(ask, title.id).await.ok()?;
        let mut s = vec![crate::notes::the_title(title.id)];
        if others.is_empty() {
            s.push(section("nobody", "Text", json!({"text": NOBODY, "role": "body", "format": "plain"})));
        } else {
            let mut form = section(
                "seen",
                "Form",
                json!({"title": "Who watched it with you?", "op": "sofa.seen", "item": title.id.to_string(),
                    "submitLabel": "Mark it as watched"}),
            );
            let rows = section("seen-rows", "List", json!({"headingStyle": "plain"}));
            form.children = vec![asks(rows, "server.sofaSeen", json!({"item": title.id.to_string()}))];
            s.push(form);
        }
        Some(page(id, "We watched it together", "users", s))
    }
}

/// A row with a control of a form.
pub(crate) fn row(id: &str, title: &str, help: &str, control: ws::Control) -> ws::Item {
    ws::Item {
        id: id.into(),
        kind: "view".into(),
        title: title.into(),
        subtitle: help.into(),
        control: Some(control),
        ..ws::Item::default()
    }
}

fn person(v: &Viewer, on: bool) -> ws::Item {
    let name = format!("person-{}", v.account.id);
    let control =
        ws::Control { kind: "switch".into(), name: name.clone(), value: Some(on.into()), ..ws::Control::default() };
    row(&name, &wms_words::isolate(v.account.shown_name()), "", control)
}

pub(crate) fn select(name: &str, value: &str, options: &[(&str, &str)]) -> ws::Control {
    ws::Control {
        kind: "select".into(),
        name: name.into(),
        value: Some(value.into()),
        options: options
            .iter()
            .map(|(v, l)| ws::EnumOption { value: (*v).into(), label: (*l).into(), ..ws::EnumOption::default() })
            .collect(),
        ..ws::Control::default()
    }
}

/// How long there is, as a filter and a form offer it.
pub(crate) const LENGTHS: [(&str, &str); 6] = [
    ("30", "Half an hour"),
    ("45", "45 minutes"),
    ("60", "An hour"),
    ("90", "An hour and a half"),
    ("120", "Two hours"),
    ("150", "Two and a half hours"),
];

impl LibrarySources {
    /// The people the viewer may count in who may see this title too. Who may not is left out without a word.
    pub async fn sees_too(&self, ask: &Ask, item: i64) -> Result<Vec<Viewer>, SourceError> {
        let mut out = Vec::new();
        for v in self.core.watches_with(&ask.viewer).await.map_err(|e| failed(e.into()))? {
            if self.library.may_open(&v, item).await.map_err(failed)? {
                out.push(v);
            }
        }
        Ok(out)
    }

    pub(crate) fn sofa<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            if !ask.viewer.account.role.is_adult() {
                return Err(SourceError::NotFound);
            }
            let items = match req.source.text("type") {
                "server.sofaPeople" => {
                    let text = |key: &str| req.source.id(key).to_string();
                    let looking = Looking {
                        people: text("people").split('-').filter_map(|p| p.parse().ok()).collect(),
                        minutes: text("minutes").parse().unwrap_or(0),
                        kind: text("kind"),
                        draw: 0,
                        skip: text("skip").split('-').filter_map(|p| p.parse().ok()).collect(),
                        home: text("home") == "1",
                    };
                    let others = self.core.watches_with(&ask.viewer).await.map_err(|e| failed(e.into()))?;
                    others
                        .iter()
                        .map(|v| {
                            let id = v.account.id;
                            let mut face = ws::Item {
                                id: format!("person-{id}"),
                                kind: "person".into(),
                                title: v.account.shown_name().to_owned(),
                                ..ws::Item::default()
                            };
                            let on = looking.people.contains(&id);
                            let mut people: Vec<i64> =
                                looking.people.iter().copied().filter(|p| *p != id).collect();
                            if !on {
                                people.push(id);
                            }
                            face.route = Looking { people, ..looking.clone() }.page();
                            face.subtitle = if on { "Watching".into() } else { String::new() };
                            face
                        })
                        .collect()
                }
                "server.sofaSeen" => {
                    let item = req.source.id("item").parse().map_err(|_| SourceError::NotFound)?;
                    self.sees_too(ask, item).await?.iter().map(|v| person(v, false)).collect()
                }
                _ => return Err(SourceError::NotFound),
            };
            Ok(crate::sources::cut(items, &req))
        })
    }

    async fn sofa_titles(&self, viewer: &Viewer, looking: &Looking, count: usize) -> Result<Vec<i64>, SourceError> {
        sofa_titles(&self.core, &self.library, viewer, looking, count).await.map_err(failed)
    }
}

/// Titles for the viewer and the people they named, as far as they may count them in.
pub async fn sofa_titles(
    core: &wms_core::Core,
    library: &wms_library::Library,
    viewer: &Viewer,
    looking: &Looking,
    count: usize,
) -> Result<Vec<i64>, wms_library::Error> {
    let mut people = vec![viewer.clone()];
    people.extend(core.watches_with(viewer).await?.into_iter().filter(|v| looking.people.contains(&v.account.id)));
    library.sofa_picks(people, looking.wish(count)).await
}

/// The texts a source is asked with.
pub(crate) fn params(names: &[&str]) -> Vec<PropSpec> {
    let one = |name: &&str| PropSpec {
        name: (*name).into(),
        kind: "string".into(),
        label: (*name).into(),
        ..PropSpec::default()
    };
    names.iter().map(one).collect()
}

/// The pages' data sources and commands.
pub(crate) fn declaration() -> ws::ModuleUi {
    let source = |kind: &str, label: &str, params: &[&str]| SourceSpec {
        kind: kind.into(),
        label: label.into(),
        yields: vec!["view".into(), "movie".into(), "show".into()],
        card_style: "poster".into(),
        params: self::params(params),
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
            source("server.sofaPeople", "Who is watching", &["people", "minutes", "kind", "draw", "skip", "home"]),
            source("server.sofaSeen", "Who watched a title with you", &["item"]),
        ],
        commands: vec![
            command("sofa.play", "Play a suggestion", "Plays the title (item)."),
            command("sofa.chance", "Let chance decide", "Opens one title for the people chosen."),
            command("sofa.seen", "We watched it together", "Marks a title watched for the people chosen (item)."),
        ],
        ..ws::ModuleUi::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_says_what_was_looked_for() {
        let looking = Looking { people: vec![2, 5], minutes: 90, kind: "film".into(), draw: 7, ..Looking::default() };
        assert_eq!(looking.page(), "/page/together%2Fpick%2F2-5%2F90%2Ffilm%2F7");
        assert_eq!(Looking::read("2-5/90/film/7"), looking);
        let not = Looking { skip: vec![3, 9], home: true, ..looking.clone() };
        assert_eq!(Looking::read("2-5/90/film/7/3-9/1"), not);
        assert!(not.page().ends_with("%2F3-9%2F1"));
        assert_eq!(Looking::read("0/0/any/0"), Looking::default());
        assert_eq!(Looking::read(""), Looking::default());
        assert_eq!(Looking::read("x-2/-5/game/z"), Looking { people: vec![2], ..Looking::default() });
    }
}
