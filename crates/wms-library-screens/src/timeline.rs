// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The timeline of a home: a year month by month, or one month, with pictures. In each month what the person watched and
//! listened to stands beside what was added. Year in review has the totals; this has the titles.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::SourceSpec;
use witty_screens::{self as ws, PropsExt};
use wms_library::{TimelineCard, TimelinePart};
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::counted;

use crate::sofa::{asks, page, section, side_by_side};
use crate::sources::{MONTHS, hours};
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "timeline/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.timeline"];
/// How many cards of a part a month shows on the page of a whole year.
const PEEK: usize = 6;

const NOTHING_YET: &str = "Nothing here yet. What you watch and listen to, and what is added, shows up month by month.";
const NOTHING_OWN: &str = "Nothing watched or listened to.";
const NOTHING_ADDED: &str = "Nothing added.";

/// The page of a month, `month` counting from 1.
pub(crate) fn month_address(year: i64, month: usize) -> String {
    format!("/page/timeline%2F{year}-{month:02}")
}

fn year_address(year: i64) -> String {
    format!("/page/timeline%2F{year}")
}

/// What an ID after the prefix asks for: the latest year, a year, or a month of one.
fn asked(rest: &str) -> Option<(Option<i64>, Option<u32>)> {
    if rest == "latest" {
        return Some((None, None));
    }
    let (year, month) = match rest.split_once('-') {
        Some((year, month)) => (year, Some(month.parse().ok().filter(|m| (1..=12).contains(m))?)),
        None => (rest, None),
    };
    let year = year.parse().ok().filter(|y| (2000..=3000).contains(y))?;
    Some((Some(year), month))
}

fn name(month: u32) -> &'static str {
    MONTHS[(month.clamp(1, 12) - 1) as usize]
}

fn words(id: &str, text: &str, role: &str) -> ws::Section {
    section(id, "Text", json!({"text": text, "role": role, "align": "center", "format": "plain"}))
}

fn button(id: &str, label: &str, to: &str, variant: &str) -> ws::Section {
    section(id, "Button", json!({"label": label, "to": to, "variant": variant}))
}

/// A month with its year, in one line.
const MONTH_OF: [&str; 12] = [
    "January {year}",
    "February {year}",
    "March {year}",
    "April {year}",
    "May {year}",
    "June {year}",
    "July {year}",
    "August {year}",
    "September {year}",
    "October {year}",
    "November {year}",
    "December {year}",
];

fn month_of(year: i64, month: u32) -> String {
    MONTH_OF[(month.clamp(1, 12) - 1) as usize].replace("{year}", &year.to_string())
}

/// The heading of a part, and the look of its cards.
fn look(part: TimelinePart) -> (&'static str, &'static str) {
    match part {
        TimelinePart::Watched => ("Watched", "poster"),
        TimelinePart::Listened => ("Listened to", "square"),
        TimelinePart::Titles => ("New movies and shows", "poster"),
        TimelinePart::Games => ("New games", "poster"),
        TimelinePart::Music => ("New music and audio", "square"),
        TimelinePart::Books => ("New books", "poster"),
        TimelinePart::Photos => ("New photos", "photo"),
    }
}

/// The two columns of a month: the person's own, and what was added. Someone who keeps no record has only the second.
fn columns(month: (i64, u32), parts: &[TimelinePart], own: bool, whole: bool) -> ws::Section {
    let (year, m) = month;
    let column = |mine: bool| {
        let side = if mine { "mine" } else { "new" };
        // Each part's own heading says which column this is.
        let mut inside = Vec::new();
        for part in parts.iter().copied().filter(|p| p.own() == mine) {
            let (title, card) = look(part);
            let props = json!({"title": title, "headingStyle": "plain", "cardStyle": card, "empty": "hide"});
            let mut source = json!({"year": year, "month": m, "part": part.word()});
            let component = if whole { "Grid" } else { "Shelf" };
            if !whole {
                source["limit"] = PEEK.into();
            }
            let id = format!("{}-{year}-{m}", part.word());
            inside.push(asks(section(&id, component, props), "server.timeline", source));
        }
        if inside.is_empty() {
            let nothing = if mine { NOTHING_OWN } else { NOTHING_ADDED };
            inside.push(words(&format!("{side}-{m}-none"), nothing, "body"));
        }
        ws::Section { children: inside, ..section(&format!("{side}-{m}"), "Stack", json!({"gap": "m"})) }
    };
    if !own {
        return column(false);
    }
    let props = json!({"ratio": "1:1", "gap": "xl", "stackBelow": "expanded"});
    ws::Section { children: vec![column(true), column(false)], ..section(&format!("month-{m}"), "Split", props) }
}

pub(crate) struct TimelinePages(pub(crate) Arc<LibrarySources>);

impl Pages for TimelinePages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            let Some((year, month)) = id.strip_prefix(PREFIX).and_then(asked) else { return Ok(None) };
            Ok(self.build(ask, id, year, month).await)
        })
    }
}

impl TimelinePages {
    async fn build(&self, ask: &Ask, id: &str, year: Option<i64>, month: Option<u32>) -> Option<ws::Page> {
        let years = self.0.library.timeline_years(&ask.viewer).await.ok()?;
        let own = ask.viewer.may(wms_core::Feature::Activity).is_ok();
        let year = year.or_else(|| years.first().copied());
        let months = match year {
            Some(year) => self.0.library.timeline_months(&ask.viewer, year).await.ok()?,
            None => Vec::new(),
        };
        let mut s = Vec::new();
        let title = match (year, month) {
            (Some(year), Some(month)) => {
                let parts = months.iter().find(|(m, _)| *m == month).map(|(_, p)| p.as_slice()).unwrap_or_default();
                s.push(columns((year, month), parts, own, true));
                // The months before and after that have something, and the way back to the year.
                let earlier = months.iter().map(|(m, _)| *m).filter(|m| *m < month).max();
                let later = months.iter().map(|(m, _)| *m).filter(|m| *m > month).min();
                let to = |m: u32| month_address(year, m as usize);
                let mut ways = Vec::new();
                ways.extend(earlier.map(|m| button("earlier", name(m), &to(m), "secondary")));
                ways.push(button("whole-year", "The whole year", &year_address(year), "secondary"));
                ways.extend(later.map(|m| button("later", name(m), &to(m), "secondary")));
                s.push(side_by_side("ways", ways));
                month_of(year, month)
            }
            _ => {
                if years.len() > 1 {
                    let buttons = years
                        .iter()
                        .map(|y| {
                            let variant = if Some(*y) == year { "primary" } else { "secondary" };
                            button(&format!("year-{y}"), &y.to_string(), &year_address(*y), variant)
                        })
                        .collect();
                    s.push(side_by_side("years", buttons));
                }
                match year {
                    Some(year) if !months.is_empty() => {
                        for (month, parts) in &months {
                            s.push(words(&format!("name-{month}"), &month_of(year, *month), "title"));
                            s.push(columns((year, *month), parts, own, false));
                            let to = month_address(year, *month as usize);
                            let more = button(&format!("all-{month}"), "See the whole month", &to, "secondary");
                            s.push(side_by_side(&format!("more-{month}"), vec![more]));
                        }
                    }
                    _ => s.push(words("none", NOTHING_YET, "body")),
                }
                "Timeline".to_owned()
            }
        };
        let mut actions = Vec::new();
        if own {
            actions.push(button("review", "Your year", "/review", "secondary"));
        }
        Some(ws::Page { actions, ..page(id, &title, "calendar", s) })
    }
}

/// What a card says under its name.
fn under(card: &TimelineCard, part: TimelinePart, before: &str) -> String {
    let more = if part.own() {
        hours(card.seconds)
    } else if card.item.kind == wms_library::ItemKind::Show {
        let count = card.count.unsigned_abs();
        return counted("{count} new episode", "{count} new episodes", count);
    } else {
        return before.to_owned();
    };
    // An album keeps its artist.
    match card.item.kind {
        wms_library::ItemKind::Album if !before.is_empty() => format!("{before} \u{b7} {more}"),
        _ => more,
    }
}

impl LibrarySources {
    pub(crate) fn timeline_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            let part = TimelinePart::from_word(req.source.text("part")).ok_or(SourceError::NotFound)?;
            let year = req.source.loose_int("year");
            let month = u32::try_from(req.source.loose_int("month")).map_err(|_| SourceError::NotFound)?;
            if !(2000..=3000).contains(&year) || !(1..=12).contains(&month) {
                return Err(SourceError::NotFound);
            }
            let (cards, total) = self
                .library
                .timeline(&ask.viewer, (year, month), part, req.offset, crate::sources::want(&req))
                .await
                .map_err(failed)?;
            let titles = cards.iter().map(|c| c.item.clone()).collect();
            let shown = self.shown(ask).items(titles).await.map_err(failed)?;
            let items: Vec<ws::Item> = shown
                .into_iter()
                .zip(&cards)
                .map(|(i, card)| ws::Item { subtitle: under(card, part, &i.subtitle), ..i })
                .collect();
            let more = req.offset + req.limit < total;
            Ok(ws::SourceResult { items, more, total, ..ws::SourceResult::default() })
        })
    }
}

/// The page's data source.
pub(crate) fn declaration() -> ws::ModuleUi {
    ws::ModuleUi {
        sdui: ws::VERSION,
        module: wms_screens::SERVER.into(),
        sources: vec![SourceSpec {
            kind: "server.timeline".into(),
            label: "A month of the timeline".into(),
            yields: vec!["movie".into(), "show".into(), "album".into(), "photo".into()],
            card_style: "poster".into(),
            params: crate::sofa::params(&["year", "month", "part"]),
            paged: true,
            ..SourceSpec::default()
        }],
        ..ws::ModuleUi::default()
    }
}

#[cfg(test)]
mod tests {
    use super::asked;

    #[test]
    fn an_address_names_a_year_or_a_month() {
        assert_eq!(asked("latest"), Some((None, None)));
        assert_eq!(asked("2025"), Some((Some(2025), None)));
        assert_eq!(asked("2025-03"), Some((Some(2025), Some(3))));
        for bad in ["", "25", "2025-13", "2025-0", "2025-03-01", "next"] {
            assert_eq!(asked(bad), None, "{bad}");
        }
    }
}
