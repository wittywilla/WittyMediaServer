// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What happens in the library, told to whoever listens (modules among them). Nobody listening costs nothing: nothing
//! is built, and nothing waits for a listener, which is let go when it falls behind.

use std::sync::Arc;

use tokio::sync::broadcast;

use crate::Library;

/// How many events a listener may fall behind by before it misses some.
const BEHIND: usize = 1024;

/// What happened to some titles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemChange {
    /// New titles.
    Added,
    /// Titles that were changed, by a scan or by a person.
    Changed,
    /// Titles that are gone.
    Removed,
}

/// Something that happened in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryEvent {
    /// A scan began.
    ScanStarted {
        /// The library.
        library: i64,
        /// The scan, as a word that is the same through its events.
        scan: String,
    },
    /// How far a scan has got. Sent at most once a second for a scan.
    ScanProgress {
        /// The library.
        library: i64,
        /// The scan.
        scan: String,
        /// How much of the phase is done.
        done: u64,
        /// How much there is to do, as far as is known.
        found: u64,
    },
    /// A scan ended, having got to the end. The counts are the titles the scan added, changed and took away, the
    /// same that were told as items.
    ScanFinished {
        /// The library.
        library: i64,
        /// The scan.
        scan: String,
        /// Titles added.
        added: u64,
        /// Titles changed.
        changed: u64,
        /// Titles taken away.
        removed: u64,
    },
    /// Titles were added, changed or removed. A scan tells a folder's worth at a time; a person's edit tells its own.
    Items {
        /// The library.
        library: i64,
        /// What happened.
        change: ItemChange,
        /// The titles' ids, as text.
        items: Vec<String>,
    },
}

pub(crate) type Sender = broadcast::Sender<Arc<LibraryEvent>>;

pub(crate) fn channel() -> Sender {
    broadcast::channel(BEHIND).0
}

impl Library {
    /// Listens to what happens in the library from now on. A listener that falls behind misses events (it is told how
    /// many), and never holds anything up. Drop it to stop listening.
    pub fn events(&self) -> broadcast::Receiver<Arc<LibraryEvent>> {
        self.events.subscribe()
    }

    /// Whether anyone listens, so what is only for them is not made when nobody does.
    pub(crate) fn listened_to(&self) -> bool {
        self.events.receiver_count() > 0
    }

    pub(crate) fn emit(&self, event: impl FnOnce() -> LibraryEvent) {
        if self.listened_to() {
            let _ = self.events.send(Arc::new(event()));
        }
    }

    /// Titles of a library were added, changed or removed.
    pub(crate) fn emit_items(&self, library: i64, change: ItemChange, ids: impl IntoIterator<Item = i64>) {
        if !self.listened_to() {
            return;
        }
        let items: Vec<String> = ids.into_iter().map(|i| i.to_string()).collect();
        if !items.is_empty() {
            self.emit(|| LibraryEvent::Items { library, change, items });
        }
    }

    /// The one place a person's change to titles is told: the devices are told the list changed, and listeners which
    /// titles.
    pub(crate) fn items_changed(&self, library: i64, ids: &[i64]) {
        self.core.tell(wms_core::Change::Items { library });
        if !ids.is_empty() {
            self.emit_items(library, ItemChange::Changed, ids.iter().copied());
        }
    }
}

impl LibraryEvent {
    /// What to publish to modules for this event: each a kind (`library.scan.started`, `library.scan.progress`,
    /// `library.item.added`, `library.item.changed`, `library.item.removed`) and its data as the Module API gives it
    /// (ids as strings). A batch of titles is one event for each title, in order.
    pub fn for_modules(&self) -> Vec<(&'static str, serde_json::Value)> {
        use serde_json::json;
        match self {
            LibraryEvent::ScanStarted { library, scan } => {
                vec![("library.scan.started", json!({ "library": library.to_string(), "scan": scan }))]
            }
            LibraryEvent::ScanProgress { library, scan, done, found } => vec![(
                "library.scan.progress",
                json!({ "library": library.to_string(), "scan": scan, "done": done, "found": found }),
            )],
            LibraryEvent::ScanFinished { library, scan, added, changed, removed } => vec![(
                "library.scan.finished",
                json!({ "library": library.to_string(), "scan": scan, "added": added, "changed": changed, "removed": removed }),
            )],
            LibraryEvent::Items { library, change, items } => {
                let kind = match change {
                    ItemChange::Added => "library.item.added",
                    ItemChange::Changed => "library.item.changed",
                    ItemChange::Removed => "library.item.removed",
                };
                items.iter().map(|i| (kind, json!({ "item": i, "library": library.to_string() }))).collect()
            }
        }
    }
}
