// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which commands the last page of each screen offered each session.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, PoisonError};

use serde_json::Value;

/// How many (session, screen) pairs are kept. The oldest go first.
const KEEP: usize = 4096;

#[derive(Default)]
pub(crate) struct Offered(Mutex<State>);

#[derive(Default)]
struct State {
    ops: HashMap<(i64, String), HashSet<String>>,
    order: VecDeque<(i64, String)>,
}

impl Offered {
    /// Keeps what a page sent to a session offers, in place of what its last one did.
    pub fn record(&self, session: i64, screen: &str, page: &Value) {
        let mut found = Vec::new();
        crate::commands(page, &mut found);
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (session, screen.to_owned());
        if s.ops.insert(key.clone(), found.into_iter().collect()).is_none() {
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
        let mut found = Vec::new();
        crate::commands(more, &mut found);
        if found.is_empty() {
            return;
        }
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ops) = s.ops.get_mut(&(session, screen.to_owned())) {
            ops.extend(found);
        }
    }

    pub fn has(&self, session: i64, screen: &str, op: &str) -> bool {
        let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.ops.get(&(session, screen.to_owned())).is_some_and(|ops| ops.contains(op))
    }

    pub fn forget(&self, session: i64) {
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.ops.retain(|(id, _), _| *id != session);
        s.order.retain(|(id, _)| *id != session);
    }
}
