// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changes of items, gathered into one `library.items.changed` for each library and kind, so that a scan of a large
//! library is a few events and not one for every file. They are gathered as the SDK's witty-host gathers them.

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use witty_api::host::events;

/// The most ids in each list of one event.
pub(crate) const MOST: usize = 500;

/// How long changes are gathered before they are told, from the first of them.
pub(crate) const GATHER: Duration = Duration::from_secs(5);

/// What happened to an item of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemChange {
    /// It is new.
    Added,
    /// It was there, and isn't what it was.
    Changed,
    /// It went.
    Removed,
}

impl ItemChange {
    /// The host's event that says it of one item.
    pub(crate) fn event(self) -> &'static str {
        match self {
            ItemChange::Added => events::LIBRARY_ITEM_ADDED,
            ItemChange::Changed => events::LIBRARY_ITEM_CHANGED,
            ItemChange::Removed => events::LIBRARY_ITEM_REMOVED,
        }
    }

    /// What an event says happened to an item, when it is about one.
    pub(crate) fn of(event: &str) -> Option<ItemChange> {
        [ItemChange::Added, ItemChange::Changed, ItemChange::Removed].into_iter().find(|c| c.event() == event)
    }
}

/// The changes that wait, by library and kind.
#[derive(Debug, Default)]
pub(crate) struct Gathered(BTreeMap<(String, String), Lists>);

#[derive(Debug, Default)]
struct Lists {
    added: BTreeSet<String>,
    changed: BTreeSet<String>,
    removed: BTreeSet<String>,
}

impl Gathered {
    /// Takes one in. Says whether nothing waited before it.
    pub(crate) fn add(&mut self, library: &str, kind: &str, item: &str, change: ItemChange) -> bool {
        let first = self.0.is_empty();
        let l = self.0.entry((library.to_owned(), kind.to_owned())).or_default();
        match change {
            // One that went and came back is there, and may be another.
            ItemChange::Added if l.removed.remove(item) => {
                l.changed.insert(item.to_owned());
            }
            ItemChange::Added => {
                l.added.insert(item.to_owned());
            }
            ItemChange::Changed if l.added.contains(item) => {}
            ItemChange::Changed => {
                l.changed.insert(item.to_owned());
            }
            // One that came and went was never there for a module.
            ItemChange::Removed if l.added.remove(item) => {}
            ItemChange::Removed => {
                l.changed.remove(item);
                l.removed.insert(item.to_owned());
            }
        }
        first
    }

    /// Takes them all, as the data of the events that tell them.
    pub(crate) fn take(&mut self) -> Vec<Value> {
        let mut out = vec![];
        for ((library, kind), l) in std::mem::take(&mut self.0) {
            let lists = [l.added, l.changed, l.removed].map(|s| s.into_iter().collect::<Vec<_>>());
            let events = lists.iter().map(|l| l.len().div_ceil(MOST)).max().unwrap_or(0);
            for i in 0..events {
                let [added, changed, removed] = lists.each_ref().map(|l| l.chunks(MOST).nth(i).unwrap_or_default());
                out.push(json!({"library": library, "kind": kind,
                    "added": added, "changed": changed, "removed": removed}));
            }
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_happened_to_an_item_is_told_once() {
        let mut g = Gathered::default();
        let mut add = |i: &str, c| g.add("l", "comic", i, c);
        assert!(add("new", ItemChange::Added), "the first");
        assert!(!add("new", ItemChange::Changed));
        add("came and went", ItemChange::Added);
        add("came and went", ItemChange::Removed);
        add("old", ItemChange::Changed);
        add("gone", ItemChange::Changed);
        add("gone", ItemChange::Removed);
        add("back", ItemChange::Removed);
        add("back", ItemChange::Added);
        let all = json!([{"library": "l", "kind": "comic", "added": ["new"], "changed": ["back", "old"],
            "removed": ["gone"]}]);
        assert_eq!(json!(g.take()), all);
        assert!(g.take().is_empty());
    }

    #[test]
    fn a_large_scan_is_a_few_events() {
        let mut g = Gathered::default();
        for i in 0..1200 {
            g.add("l", "song", &format!("{i:04}"), ItemChange::Added);
        }
        g.add("l", "song", "x", ItemChange::Removed);
        g.add("m", "comic", "y", ItemChange::Added);
        let all = g.take();
        let count = |e: &Value, k: &str| e[k].as_array().unwrap().len();
        let counts: Vec<_> = all.iter().map(|e| (count(e, "added"), count(e, "removed"))).collect();
        assert_eq!(counts, [(500, 1), (500, 0), (200, 0), (1, 0)]);
    }
}
