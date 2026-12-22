// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages each account was last sent, so that an app can be told what changed instead of being sent a page again.
//! Held in memory, a few at a time.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

/// The most renders kept, and the most they take together.
const MOST: usize = 24;
const MOST_BYTES: usize = 4 << 20;

struct Kept {
    account: i64,
    etag: String,
    json: Arc<[u8]>,
}

/// The newest last.
#[derive(Default)]
pub(crate) struct PastRenders(Mutex<VecDeque<Kept>>);

// What it holds is people's pages: never printed.
impl std::fmt::Debug for PastRenders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PastRenders")
    }
}

impl PastRenders {
    /// Keeps what this account was sent under its tag. The oldest go first.
    pub(crate) fn keep(&self, account: i64, etag: &str, json: &[u8]) {
        if json.len() > MOST_BYTES {
            return;
        }
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|k| k.account != account || k.etag != etag);
        kept.push_back(Kept { account, etag: etag.to_owned(), json: json.into() });
        while kept.len() > MOST || kept.iter().map(|k| k.json.len()).sum::<usize>() > MOST_BYTES {
            kept.pop_front();
        }
    }

    /// What this account was sent under this tag. Another account's is not found.
    pub(crate) fn get(&self, account: i64, etag: &str) -> Option<Arc<[u8]>> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.iter().find(|k| k.account == account && k.etag == etag).map(|k| k.json.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_render_is_only_its_own_accounts_and_the_oldest_go_first() {
        let kept = PastRenders::default();
        kept.keep(1, "a", b"one");
        assert_eq!(kept.get(1, "a").as_deref(), Some(&b"one"[..]));
        assert_eq!(kept.get(2, "a"), None);
        for n in 0..MOST {
            kept.keep(1, &n.to_string(), b"x");
        }
        assert_eq!(kept.get(1, "a"), None);
        kept.keep(1, "big", &vec![0; MOST_BYTES + 1]);
        assert_eq!(kept.get(1, "big"), None);
    }
}
