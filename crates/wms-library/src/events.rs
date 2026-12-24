// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What happens in the library, told to whoever listens (modules among them). Nobody listening costs nothing: nothing
//! is built, and nothing waits for a listener, which is let go when it falls behind.

use std::sync::Arc;

use tokio::sync::broadcast;

use crate::{Error, Library, items::TOLD_KIND};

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

/// A title that something happened to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedItem {
    /// Its id, as text.
    pub id: String,
    /// What it is, such as `movie`. What a module identified or holds may be of kinds the server doesn't know.
    pub kind: String,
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
        /// How many files the scan looks at, once that is known.
        total: Option<u64>,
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
        /// The titles.
        items: Vec<ChangedItem>,
    },
    /// Someone liked or disliked a title, or took that back.
    Reaction {
        /// The title.
        item: i64,
        /// Whose it is.
        account: i64,
        /// 1, -1, or 0 for none.
        value: i64,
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
    pub(crate) async fn emit_items(&self, library: i64, change: ItemChange, ids: Vec<i64>) {
        if ids.is_empty() || !self.listened_to() {
            return;
        }
        let kinds = self.db.read(move |c| {
            let sql =
                format!("SELECT i.id, {TOLD_KIND} FROM json_each(?1) j JOIN items i ON i.id = j.value ORDER BY j.key");
            let one = |r: &wms_db::rusqlite::Row<'_>| {
                Ok(ChangedItem { id: r.get::<_, i64>(0)?.to_string(), kind: r.get(1)? })
            };
            let ids = serde_json::json!(ids).to_string();
            Ok::<_, Error>(c.prepare_cached(&sql)?.query_map([ids], one)?.collect::<Result<Vec<_>, _>>()?)
        });
        match kinds.await {
            Ok(items) => self.emit_known(library, change, items),
            Err(error) => tracing::warn!(library, %error, "what changed in a library couldn't be told"),
        }
    }

    /// The same, for titles that may not be in the database any more.
    pub(crate) fn emit_known(&self, library: i64, change: ItemChange, items: Vec<ChangedItem>) {
        if !items.is_empty() {
            self.emit(|| LibraryEvent::Items { library, change, items });
        }
    }

    /// The one place a person's change to titles is told: the devices are told the list changed, and listeners which
    /// titles.
    pub(crate) async fn items_changed(&self, library: i64, ids: &[i64]) {
        self.core.tell(wms_core::Change::Items { library });
        self.emit_items(library, ItemChange::Changed, ids.to_vec()).await;
    }
}

impl LibraryEvent {
    /// What to publish to modules for this event: each a kind (`library.scan.started`, `library.scan.progress`,
    /// `library.item.added`, `library.item.changed`, `library.item.removed`) and its data as the Module API gives it
    /// (ids as strings, and what each title is). A batch of titles is one event for each title, in order.
    pub fn for_modules(&self) -> Vec<(&'static str, serde_json::Value)> {
        use serde_json::json;
        match self {
            LibraryEvent::ScanStarted { library, scan } => {
                vec![("library.scan.started", json!({ "library": library.to_string(), "scan": scan }))]
            }
            LibraryEvent::ScanProgress { library, scan, done, found, total } => {
                let mut data = json!({ "library": library.to_string(), "scan": scan, "done": done, "found": found });
                if let Some(total) = total {
                    data["total"] = json!(total);
                }
                vec![("library.scan.progress", data)]
            }
            LibraryEvent::ScanFinished { library, scan, added, changed, removed } => vec![(
                "library.scan.finished",
                json!({ "library": library.to_string(), "scan": scan, "added": added, "changed": changed, "removed": removed }),
            )],
            LibraryEvent::Reaction { item, account, value } => vec![(
                "item.reaction.changed",
                json!({ "item": item.to_string(), "person": account.to_string(), "value": value }),
            )],
            LibraryEvent::Items { library, change, items } => {
                let kind = match change {
                    ItemChange::Added => "library.item.added",
                    ItemChange::Changed => "library.item.changed",
                    ItemChange::Removed => "library.item.removed",
                };
                let data = |i: &ChangedItem| json!({ "item": i.id, "library": library.to_string(), "kind": i.kind });
                items.iter().map(|i| (kind, data(i))).collect()
            }
        }
    }
}
