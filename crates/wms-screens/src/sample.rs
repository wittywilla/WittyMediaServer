// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Made-up titles for drawing a look before there is a library: the setup screen's preview. Nothing here is real, and
//! nothing is read.

use witty_screens as ws;

/// The libraries of the preview.
pub(crate) const LIBRARIES: [(i64, &str, &str); 3] =
    [(1, "Movies", "movies"), (2, "Shows", "shows"), (3, "Music", "music")];

/// Answers every source with a few numbered sample titles of the kind it gives.
pub(crate) struct Sample;

/// How many titles each source gives.
const TITLES: usize = 12;

impl ws::Resolver for Sample {
    fn items(&self, req: &ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let kind = req.source.get("type").and_then(serde_json::Value::as_str).unwrap_or_default();
        let item_kind =
            ws::catalogue::source(kind).and_then(|s| s.yields.first().cloned()).unwrap_or_else(|| "movie".into());
        let label = match item_kind.as_str() {
            "episode" => "Episode",
            "album" | "track" => "Album",
            "person" => "Person",
            "library" => "Library",
            _ => "Title",
        };
        let items: Vec<ws::Item> = (req.offset..TITLES)
            .take(req.limit.max(1))
            .map(|n| ws::Item {
                id: format!("sample-{kind}-{n}"),
                kind: item_kind.clone(),
                title: format!("{label} {}", n + 1),
                year: 2020 + (n as i64 % 6),
                progress: if kind == "continueWatching" { 0.4 } else { 0.0 },
                ..ws::Item::default()
            })
            .collect();
        let more = req.offset + items.len() < TITLES;
        Ok(ws::SourceResult { total: TITLES, more, items, ..ws::SourceResult::default() })
    }

    fn each(&self, over: &str, kinds: &[String], limit: usize) -> Result<Vec<ws::Each>, ws::SourceError> {
        if over != "libraries" {
            return Ok(Vec::new());
        }
        Ok(LIBRARIES
            .iter()
            .filter(|(_, _, k)| kinds.is_empty() || kinds.iter().any(|w| w == k))
            .take(limit)
            .map(|(id, name, kind)| ws::Each {
                key: id.to_string(),
                label: (*name).into(),
                kind: (*kind).into(),
                id: String::new(),
            })
            .collect())
    }

    fn subject(&self) -> Result<ws::Item, ws::SourceError> {
        Err(ws::SourceError::NotFound)
    }

    fn seasons(&self, _: &str) -> Result<Vec<ws::Item>, ws::SourceError> {
        Ok(Vec::new())
    }

    fn facets(&self, _: &str, _: &[String]) -> Result<Vec<ws::Facet>, ws::SourceError> {
        Ok(Vec::new())
    }
}
