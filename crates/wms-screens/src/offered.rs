// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which commands, and which uploads, the last page of each screen (and the last list of module entries) offered
//! each session, and what the app a page was made for can do.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, PoisonError};

use serde_json::Value;

/// How many (session, screen) pairs are kept. The oldest go first.
const KEEP: usize = 4096;

#[derive(Default)]
pub(crate) struct Offered(Mutex<State>);

#[derive(Default)]
struct State {
    ops: HashMap<(i64, String), Page>,
    order: VecDeque<(i64, String)>,
}

/// What the app a page was made for can do: its capabilities, and the built-in views it draws.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Can {
    pub capabilities: Vec<String>,
    pub native_views: Vec<String>,
}

/// What one page offered.
#[derive(Default)]
struct Page {
    can: Can,
    ops: HashSet<String>,
    /// Each upload action, by its name.
    uploads: HashMap<String, crate::UploadAction>,
}

impl Offered {
    /// Keeps what a page sent to a session offers, in place of what its last one did.
    pub fn record(&self, session: i64, screen: &str, can: Can, page: &Value) {
        let (mut found, mut uploads) = (Vec::new(), Vec::new());
        crate::commands(page, &mut found);
        crate::uploads(page, &mut uploads);
        let offered = Page {
            can,
            ops: found.into_iter().collect(),
            uploads: uploads.into_iter().map(|u| (u.name.clone(), u)).collect(),
        };
        self.keep((session, screen.to_owned()), offered);
    }

    /// Keeps the commands of a list sent to a session, under `slot`, in place of what its last one held. It counts
    /// against the same bound as a page.
    pub fn list(&self, session: i64, slot: String, ops: HashSet<String>) {
        self.keep((session, slot), Page { ops, ..Page::default() });
    }

    fn keep(&self, key: (i64, String), offered: Page) {
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if s.ops.insert(key.clone(), offered).is_none() {
            s.order.push_back(key);
        }
        while s.order.len() > KEEP {
            if let Some(old) = s.order.pop_front() {
                s.ops.remove(&old);
            }
        }
    }

    /// Adds what more of a page offers (its next items) to what the page offered.
    pub fn add(&self, session: i64, screen: &str, more: &Value) {
        let (mut found, mut uploads) = (Vec::new(), Vec::new());
        crate::commands(more, &mut found);
        crate::uploads(more, &mut uploads);
        if found.is_empty() && uploads.is_empty() {
            return;
        }
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(page) = s.ops.get_mut(&(session, screen.to_owned())) {
            page.ops.extend(found);
            page.uploads.extend(uploads.into_iter().map(|u| (u.name.clone(), u)));
        }
    }

    /// What the app the last page of this screen was made for can do. A section is asked for again by its address
    /// alone, which doesn't say.
    pub fn can(&self, session: i64, screen: &str) -> Option<Can> {
        let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.ops.get(&(session, screen.to_owned())).map(|p| p.can.clone())
    }

    pub fn has(&self, session: i64, screen: &str, op: &str) -> bool {
        let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.ops.get(&(session, screen.to_owned())).is_some_and(|p| p.ops.contains(op))
    }

    pub fn upload(&self, session: i64, screen: &str, name: &str) -> Option<crate::UploadAction> {
        let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.ops.get(&(session, screen.to_owned())).and_then(|p| p.uploads.get(name).cloned())
    }

    pub fn forget(&self, session: i64) {
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.ops.retain(|(id, _), _| *id != session);
        s.order.retain(|(id, _)| *id != session);
    }
}
