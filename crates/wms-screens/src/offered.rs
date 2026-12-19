// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which commands and uploads the last page of each screen offered each session.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, PoisonError};

use serde_json::Value;

/// How many (session, screen) pairs are kept. The oldest go first.
const KEEP: usize = 4096;

#[derive(Default)]
pub(crate) struct Offered(Mutex<State>);

#[derive(Default)]
struct State {
    offers: HashMap<(i64, String), Offer>,
    order: VecDeque<(i64, String)>,
}

#[derive(Default)]
struct Offer {
    ops: HashSet<String>,
    uploads: HashMap<String, crate::UploadAction>,
}

impl Offered {
    /// Keeps what a page sent to a session offers, in place of what its last one did.
    pub fn record(&self, session: i64, screen: &str, page: &Value) {
        let (mut ops, mut uploads) = (Vec::new(), Vec::new());
        crate::commands(page, &mut ops, &mut uploads);
        let offer = Offer {
            ops: ops.into_iter().collect(),
            uploads: uploads.into_iter().map(|u| (u.name.clone(), u)).collect(),
        };
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (session, screen.to_owned());
        if s.offers.insert(key.clone(), offer).is_none() {
            s.order.push_back(key);
        }
        while s.order.len() > KEEP {
            if let Some(old) = s.order.pop_front() {
                s.offers.remove(&old);
            }
        }
    }

    pub fn has(&self, session: i64, screen: &str, op: &str) -> bool {
        let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.offers.get(&(session, screen.to_owned())).is_some_and(|o| o.ops.contains(op))
    }

    pub fn upload(&self, session: i64, screen: &str, name: &str) -> Option<crate::UploadAction> {
        let s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.offers.get(&(session, screen.to_owned())).and_then(|o| o.uploads.get(name).cloned())
    }

    pub fn forget(&self, session: i64) {
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        s.offers.retain(|(id, _), _| *id != session);
        s.order.retain(|(id, _)| *id != session);
    }
}
