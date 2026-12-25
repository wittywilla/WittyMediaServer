// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's special features on its page, one row for each group, and what a television says about adding them.

use serde_json::json;
use witty_screens::{self as ws, PropsExt};
use wms_library::{ItemKind, SPECIAL_GROUPS, Special};
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::counted;

use crate::sofa::{page, section};
use crate::sources::{cut, title_id};
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "specials/";
/// The source type answered here.
pub(crate) const TYPES: &[&str] = &["server.specials"];

/// Said on a television, where nothing is typed or sent well.
const ON_A_PHONE: &str = "Add special features from your phone or computer: open this title there.";

pub(crate) struct SpecialPages;

impl Pages for SpecialPages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            let item = id.strip_prefix(PREFIX).and_then(|i| i.parse::<i64>().ok());
            let Some(item) = item.filter(|_| ask.viewer.is_admin()) else { return Ok(None) };
            let said = section("phone", "Text", json!({"text": ON_A_PHONE, "role": "body", "format": "plain"}));
            let sections = vec![crate::notes::the_title(item), said];
            Ok(Some(page(id, "Add special features", "plus", sections)))
        })
    }
}

/// "3 min", "Season 1, episode 2".
fn about(special: &Special, on: Option<(i64, i64)>) -> String {
    let mut parts = Vec::new();
    if let Some((season, episode)) = on {
        parts.push(format!("S{season} E{episode}"));
    }
    if let Some(ms) = special.item.runtime_ms.filter(|ms| *ms > 0) {
        parts.push(counted("{count} min", "{count} min", u64::try_from((ms + 30_000) / 60_000).unwrap_or(1).max(1)));
    }
    // A downloaded one says who made it and under which license.
    if let Some(from) = &special.from {
        if !from.credit.is_empty() {
            parts.push(wms_words::isolate(&from.credit));
        }
        parts.push(match from.license.as_str() {
            "public-domain" => "Public domain".to_owned(),
            code => code.to_uppercase().replacen("CC-", "CC ", 1),
        });
    }
    parts.join(" \u{b7} ")
}

impl LibrarySources {
    /// The titles whose special features a page lists: its own, and on a series' page those of the season shown.
    async fn specials_of(&self, ask: &Ask, req: &ws::SourceRequest) -> Result<Vec<i64>, SourceError> {
        let viewer = &ask.viewer;
        let text = |key: &str| req.source.text(key).to_owned();
        if let Some(show) = title_id(&req.source, "show") {
            let season = Some(text("season")).filter(|s| !s.is_empty()).and_then(|s| s.parse::<i64>().ok());
            let (_, chosen) = self.library.season_episodes(viewer, show, season, 0, 1).await.map_err(failed)?;
            let seasons = self.library.seasons(viewer, show).await.map_err(failed)?;
            let shown = seasons.iter().filter(|s| Some(s.number) == chosen).map(|s| s.id);
            return Ok(std::iter::once(show).chain(shown).collect());
        }
        if let Some(item) = title_id(&req.source, "item") {
            return Ok(vec![item]);
        }
        let library = req.source.id("library").parse::<i64>().unwrap_or(0);
        let (album, artist) = (text("album"), text("artist"));
        let (kind, title, by) = match album.is_empty() {
            false => (ItemKind::Album, album, Some(artist).filter(|a| !a.is_empty())),
            true => (ItemKind::Artist, artist, None),
        };
        let found = self.library.named(viewer, library, kind, &title, by.as_deref()).await.map_err(failed)?;
        Ok(vec![found.id])
    }

    pub(crate) fn special_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            let group = req.source.text("group").to_owned();
            let Some((_, kinds)) = SPECIAL_GROUPS.iter().find(|(name, _)| *name == group) else {
                return Ok(ws::SourceResult::default());
            };
            let on = match self.specials_of(ask, &req).await {
                Ok(on) => on,
                // A title that isn't theirs to see has none.
                Err(SourceError::NotFound) => return Ok(ws::SourceResult::default()),
                Err(e) => return Err(e),
            };
            let mut found = self.library.specials(&ask.viewer, &on).await.map_err(failed)?;
            found.retain(|s| kinds.contains(&s.kind.as_str()));
            let shown = self.shown(ask).items(found.iter().map(|s| s.item.clone()).collect()).await.map_err(failed)?;
            // Which episode, on a page that lists more than one.
            let episodes: Vec<i64> = found.iter().map(|s| s.on).collect();
            let homes = self.library.homes_of(&episodes).await.map_err(failed)?;
            let mut rows = Vec::new();
            for (mut row, special) in shown.into_iter().zip(&found) {
                let episode = match homes.get(&special.on) {
                    Some(home) if on.len() > 1 || special.on != on[0] => {
                        let number = self.library.item(&ask.viewer, special.on).await.map_err(failed)?.number;
                        number.map(|n| (home.season, n))
                    }
                    _ => None,
                };
                row.subtitle = about(special, episode);
                if row.images.is_empty() && special.item.kind != ItemKind::Photo {
                    let at = special.item.runtime_ms.map_or(1, |ms| ms / 10_000);
                    let url = format!("/api/v2/items/{}/frame?at={at}&width=480", special.item.id);
                    row.images.insert("backdrop".into(), url);
                }
                row.action = match special.item.kind {
                    ItemKind::Photo => Some(ws::Action::navigate(format!("/photo/{}", special.item.id))),
                    _ if row.play_id.is_empty() => None,
                    _ => Some(ws::Action::play(row.play_id.clone())),
                };
                rows.push(row);
            }
            Ok(cut(rows, &req))
        })
    }
}
