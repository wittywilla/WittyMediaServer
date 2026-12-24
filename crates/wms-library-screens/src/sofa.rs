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
pub(crate) const TYPES: &[&str] = &["server.sofaAsk", "server.sofaPicks", "server.sofaSeen"];

/// What someone looks for, as a page's id carries it: `together/pick/<people>/<minutes>/<kind>/<draw>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Looking {
    /// Who else is there, by account.
    pub people: Vec<i64>,
    /// At most this long. 0: any length.
    pub minutes: i64,
    /// `film`, `show`, or nothing for both.
    pub kind: String,
    /// Which draw it is. 0: nothing was asked yet.
    pub draw: i64,
}

impl Looking {
    /// Reads the end of a page's id.
    fn read(rest: &str) -> Looking {
        let mut parts = rest.split('/');
        let mut next = || parts.next().unwrap_or_default();
        let people = next().split('-').filter_map(|p| p.parse().ok()).filter(|p| *p > 0).take(20).collect();
        let minutes = next().parse().unwrap_or(0).clamp(0, 1440);
        let kind = Some(next()).filter(|k| matches!(*k, "film" | "show")).unwrap_or_default().to_owned();
        Looking { people, minutes, kind, draw: next().parse().unwrap_or(0).max(0) }
    }

    /// The page that shows it.
    pub fn page(&self) -> String {
        let people: Vec<String> = self.people.iter().map(i64::to_string).collect();
        let people = if people.is_empty() { "0".to_owned() } else { people.join("-") };
        let kind = if self.kind.is_empty() { "any" } else { &self.kind };
        format!("/page/together%2Fpick%2F{people}%2F{}%2F{kind}%2F{}", self.minutes, self.draw)
    }

    fn wish(&self, count: usize) -> SofaWish {
        SofaWish {
            films: self.kind != "show",
            shows: self.kind != "film",
            minutes: (self.minutes > 0).then_some(self.minutes),
            seed: self.draw,
            count,
        }
    }

    fn props(&self) -> serde_json::Value {
        let people: Vec<String> = self.people.iter().map(i64::to_string).collect();
        json!({"people": people.join("-"), "minutes": self.minutes.to_string(), "kind": self.kind, "draw": self.draw.to_string()})
    }

    fn of(source: &ws::Props) -> Looking {
        let part = |name: &str| source.text(name).to_owned();
        Looking::read(&format!("{}/{}/{}/{}", part("people"), part("minutes"), part("kind"), part("draw")))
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
            let alone = self.0.core.watches_with(&ask.viewer).await?.is_empty();
            let mut s = Vec::new();
            // Three are shown at once, for anything and any length; the choices below only narrow them.
            let found = self.0.sofa_titles(&ask.viewer, &looking, OFFERED).await.unwrap_or_default();
            if found.is_empty() {
                let text = match (looking.draw, looking.people.is_empty()) {
                    (0, _) => "There is nothing to suggest yet.",
                    (_, true) => NOTHING,
                    (_, false) => NOTHING_FOR_ALL,
                };
                s.push(section("none", "Text", json!({"text": text, "role": "body", "format": "plain"})));
            } else {
                let shelf = json!({"title": "How about one of these?", "cardStyle": "landscape"});
                s.push(asks(section("picks", "Shelf", shelf), "server.sofaPicks", looking.props()));
                let again = Looking { draw: looking.draw % 1_000_000 + 1, ..looking.clone() };
                let buttons = vec![
                    section(
                        "chance",
                        "Button",
                        json!({"label": "One by chance", "icon": "shuffle", "op": "sofa.chance", "params": looking.props()}),
                    ),
                    section(
                        "others",
                        "Button",
                        json!({"label": "Three others", "variant": "secondary", "to": again.page()}),
                    ),
                ];
                s.push(side_by_side("buttons", buttons));
            }
            let mut form = section(
                "ask",
                "Form",
                json!({"title": "Who is watching, and how long have you got?", "op": "sofa.look",
                    "submitLabel": "Find something", "sendAsIs": true}),
            );
            form.children = vec![asks(
                section("ask-rows", "List", json!({"headingStyle": "plain"})),
                "server.sofaAsk",
                looking.props(),
            )];
            s.push(form);
            if alone {
                s.push(section("nobody", "Text", json!({"text": NOBODY, "role": "caption", "format": "plain"})));
            }
            Ok(Some(page(id, "What shall we watch?", "users", s)))
        })
    }
}

impl SofaPages {
    async fn seen(&self, ask: &Ask, id: &str, item: &str) -> Option<ws::Page> {
        let title = self.0.library.item(&ask.viewer, item.parse().ok()?).await.ok()?;
        let others = self.0.sees_too(ask, title.id).await.ok()?;
        let mut s = vec![section(
            "about",
            "Text",
            json!({"text": wms_words::isolate(&title.title), "role": "heading", "format": "plain"}),
        )];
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
                "server.sofaAsk" => {
                    let looking = Looking::of(&req.source);
                    let people = self.core.watches_with(&ask.viewer).await.map_err(|e| failed(e.into()))?;
                    let mut rows: Vec<ws::Item> =
                        people.iter().map(|v| person(v, looking.people.contains(&v.account.id))).collect();
                    let mut lengths = vec![("0", "Any length")];
                    lengths.extend(LENGTHS);
                    let minutes = looking.minutes.to_string();
                    rows.push(row(
                        "minutes",
                        "How much time have you got?",
                        "Of a show, the length of its first episode.",
                        select("minutes", &minutes, &lengths),
                    ));
                    let kinds = [("", "Anything"), ("film", "A film"), ("show", "A show to start")];
                    rows.push(row("kind", "What are you in the mood for?", "", select("kind", &looking.kind, &kinds)));
                    rows
                }
                "server.sofaPicks" => {
                    let looking = Looking::of(&req.source);
                    let found = self.sofa_titles(&ask.viewer, &looking, OFFERED).await?;
                    let list = self.library.items_among(&ask.viewer, found.clone()).await.map_err(failed)?;
                    let mut shown = self.shown(ask).items(list).await.map_err(failed)?;
                    shown.sort_by_key(|i| found.iter().position(|f| f.to_string() == i.id));
                    shown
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
    const LOOKING: &[&str] = &["people", "minutes", "kind", "draw"];
    ws::ModuleUi {
        sdui: ws::VERSION,
        module: wms_screens::SERVER.into(),
        sources: vec![
            source("server.sofaAsk", "Who is watching, and for how long", LOOKING),
            source("server.sofaPicks", "Titles for everyone watching", LOOKING),
            source("server.sofaSeen", "Who watched a title with you", &["item"]),
        ],
        commands: vec![
            command("sofa.look", "Find something to watch together", "Shows titles for the people chosen."),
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
        let looking = Looking { people: vec![2, 5], minutes: 90, kind: "film".into(), draw: 7 };
        assert_eq!(looking.page(), "/page/together%2Fpick%2F2-5%2F90%2Ffilm%2F7");
        assert_eq!(Looking::read("2-5/90/film/7"), looking);
        assert_eq!(Looking::read("0/0/any/0"), Looking::default());
        assert_eq!(Looking::read(""), Looking::default());
        assert_eq!(Looking::read("x-2/-5/game/z"), Looking { people: vec![2], ..Looking::default() });
    }
}
