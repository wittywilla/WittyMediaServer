// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Answers a page's data sources while it renders, on its blocking thread.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::runtime::Handle;
use witty_screens as ws;
use wms_core::Library;
use wms_words::{Words, isolate};

use crate::{
    Ask, ItemOffer, Modules, Settings, Source, Titles,
    ask::library_kind,
    module_settings,
    modules::with_buttons,
    words::{facet_texts, item_texts},
};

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
    /// What modules add to titles' pages.
    pub offers: &'a [ItemOffer],
    pub libraries: &'a [Library],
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
            return self.handle.block_on(modules.items(self.ask, module, name, req.clone()));
        };
        let mut found = self.handle.block_on(source.items(self.ask, req.clone()))?;
        for it in &mut found.items {
            item_texts(it, source.own_words(), &mut |s| self.words.put(s));
        }
        self.words.put(&mut found.reason);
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
        Ok(with_buttons(about, self.offers, viewer.is_admin(), viewer.account.role == wms_core::Role::Kids))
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
}
