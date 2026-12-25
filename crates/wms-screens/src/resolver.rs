// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Answers a page's data sources while it renders, on its blocking thread.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde_json::Value;
use tokio::runtime::Handle;
use witty_screens as ws;
use wms_core::{Library, Viewer};
use wms_words::{Words, isolate};

use crate::{
    Ask, ItemOffer, Modules, Settings, Source, Titles,
    ask::library_kind,
    module_settings,
    modules::{is_child, with_buttons},
    words::{facet_texts, item_texts},
};

/// Makes the address of this server's that a player fetches a stream from outside by.
pub trait OutsideStreams: Send + Sync {
    /// The address for this sign-in with its limits as they are now, or `None` for one that is never fetched. `asked` is
    /// what the request said: a host named there isn't signed.
    fn address(&self, viewer: &Viewer, url: &str, asked: &[&str]) -> Option<String>;
}

/// Puts this server's address in place of every outside one that a card's `play` names, before the page is drawn: the
/// renderer drops a `play` of any address that isn't this server's.
fn own_addresses(items: &mut [ws::Item], address: impl Fn(&str) -> Option<String>) {
    let one = |a: &mut ws::Action| {
        let begins = |p: &str| a.url.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p));
        if a.kind == "play" && (begins("http://") || begins("https://")) {
            a.url = address(&a.url).unwrap_or_default();
        }
    };
    for it in items {
        let row = it
            .schedule
            .iter_mut()
            .flat_map(|p| p.action.iter_mut().chain(p.actions.iter_mut().filter_map(|b| b.action.as_mut())));
        let buttons = it.actions.iter_mut().filter_map(|b| b.action.as_mut());
        it.action.iter_mut().chain(buttons).chain(row).for_each(&one);
    }
}

/// What a page asks while it renders, passed to the sources the areas registered.
pub(crate) struct Bridge<'a> {
    pub handle: Handle,
    pub words: &'a Words,
    pub ask: &'a Ask,
    pub sources: &'a HashMap<&'static str, Arc<dyn Source>>,
    pub modules: Option<&'a dyn Modules>,
    pub settings: Option<&'a dyn Settings>,
    pub ui: &'a ws::ModuleSet,
    pub titles: Option<&'a dyn Titles>,
    pub outside: Option<&'a dyn OutsideStreams>,
    /// What modules add to titles' pages.
    pub offers: &'a [ItemOffer],
    pub libraries: &'a [Library],
    /// What this person set in modules, read once for a page.
    pub own: RefCell<HashMap<String, BTreeMap<String, Value>>>,
}

impl Bridge<'_> {
    /// See [`own_addresses`].
    fn play_here(&self, items: &mut [ws::Item]) {
        let Some(outside) = self.outside else { return };
        let asked: Vec<&str> = self.ask.params.values().map(String::as_str).collect();
        own_addresses(items, |url| outside.address(&self.ask.viewer, url, &asked));
    }
}

/// A source the server doesn't answer yet: the section says it failed, and the rest of the page is shown.
fn not_served(what: &str) -> ws::SourceError {
    ws::SourceError::Failed(format!("This server doesn't answer {what} yet."))
}

impl ws::Resolver for Bridge<'_> {
    fn items(&self, req: &ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let kind = req.source.get("type").and_then(serde_json::Value::as_str).unwrap_or_default();
        if let Some(settings) = self.settings.filter(|_| kind == module_settings::SOURCE) {
            return self.handle.block_on(module_settings::items(settings, self.ask, &req.source));
        }
        if kind == module_settings::PLACE {
            return module_settings::placed(self.ui, self.ask, &req.source);
        }
        let Some(source) = self.sources.get(kind) else {
            // `<module>.<name>` is a module's; the server's own areas registered theirs.
            let (module, name) = kind.split_once('.').ok_or_else(|| not_served(kind))?;
            let modules = self.modules.ok_or_else(|| not_served(kind))?;
            let mut found = self.handle.block_on(modules.items(self.ask, module, name, req.clone()))?;
            self.play_here(&mut found.items);
            return Ok(found);
        };
        let mut found = self.handle.block_on(source.items(self.ask, req.clone()))?;
        for it in &mut found.items {
            item_texts(it, source.own_words(), &mut |s| self.words.put(s));
        }
        self.words.put(&mut found.reason);
        self.play_here(&mut found.items);
        Ok(found)
    }

    fn each(&self, over: &str, kinds: &[String], limit: usize) -> Result<Vec<ws::Each>, ws::SourceError> {
        match over {
            "libraries" => Ok(self
                .libraries
                .iter()
                .filter(|l| kinds.is_empty() || kinds.iter().any(|k| k == library_kind(l.kind)))
                .take(limit)
                .map(|l| ws::Each {
                    key: l.id.to_string(),
                    label: if self.words.right_to_left() { isolate(&l.name) } else { l.name.clone() },
                    kind: library_kind(l.kind).into(),
                    id: String::new(),
                })
                .collect()),
            other => {
                let titles = self.titles.ok_or_else(|| not_served(other))?;
                let mut found = self.handle.block_on(titles.each(self.ask, other.to_owned(), kinds.to_vec(), limit))?;
                // What was found is in groups the server names; anything else is what somebody called it.
                if other == "searchGroups" {
                    found.iter_mut().for_each(|e| self.words.put(&mut e.label));
                }
                Ok(found)
            }
        }
    }

    fn subject(&self) -> Result<ws::Item, ws::SourceError> {
        let titles = self.titles.ok_or_else(|| not_served("titles"))?;
        let mut about = self.handle.block_on(titles.subject(self.ask))?;
        item_texts(&mut about.item, false, &mut |s| self.words.put(s));
        // A module's own words stay as it wrote them.
        let viewer = &self.ask.viewer;
        Ok(with_buttons(about, self.offers, viewer.is_admin(), is_child(viewer)))
    }

    fn seasons(&self, show: &str) -> Result<Vec<ws::Item>, ws::SourceError> {
        let titles = self.titles.ok_or_else(|| not_served("seasons"))?;
        self.handle.block_on(titles.seasons(self.ask, show.to_owned()))
    }

    fn facets(&self, library: &str, fields: &[String]) -> Result<Vec<ws::Facet>, ws::SourceError> {
        let titles = self.titles.ok_or_else(|| not_served("filters"))?;
        let mut facets = self.handle.block_on(titles.facets(self.ask, library.to_owned(), fields.to_vec()))?;
        facets.iter_mut().for_each(|f| facet_texts(f, &mut |s| self.words.put(s)));
        Ok(facets)
    }

    fn setting(&self, module: &str, key: &str) -> Option<Value> {
        let settings = self.settings?;
        let mut own = self.own.borrow_mut();
        let values = own.entry(module.to_owned()).or_insert_with(|| {
            let sheet = self.handle.block_on(settings.sheet(self.ask, module, true));
            // The world then has its first theme, and the page is shown.
            let sheet = sheet.inspect_err(|error| tracing::warn!(module, %error, "a person's settings can't be read"));
            sheet.map(|s| s.values).unwrap_or_default()
        });
        values.get(key).cloned()
    }

    fn world_picture(&self, module: &str, file: &str) -> String {
        let file = percent_encoding::utf8_percent_encode(file, percent_encoding::NON_ALPHANUMERIC);
        format!("/api/v2/store/installed/{module}/world-picture?file={file}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cards_outside_stream_is_played_from_here() {
        let play = |url: &str| ws::Action { kind: "play".into(), url: url.into(), ..ws::Action::default() };
        let open =
            ws::Action { kind: "external".into(), url: "https://a.example/page".into(), ..ws::Action::default() };
        let mut items = [
            ws::Item { action: Some(play("HTTPS://a.example/live")), ..ws::Item::default() },
            ws::Item { action: Some(play("http://refused.example/x")), ..ws::Item::default() },
            ws::Item { action: Some(play("/api/v2/modules/x/s")), ..ws::Item::default() },
            ws::Item { action: Some(open), ..ws::Item::default() },
        ];
        own_addresses(&mut items, |url| (!url.contains("refused")).then(|| "/api/v2/streams/outside/1".into()));
        let urls: Vec<_> = items.iter().filter_map(|i| i.action.as_ref()).map(|a| a.url.as_str()).collect();
        assert_eq!(urls, ["/api/v2/streams/outside/1", "", "/api/v2/modules/x/s", "https://a.example/page"]);
    }
}
