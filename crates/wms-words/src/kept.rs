// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The catalogues in memory: at most two, each let go once nobody has used it for a while.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{runtime::Handle, time::Instant};

use crate::catalogue::Catalogue;

/// How many languages are kept at once. A home has one or two; a third takes the place of the one used longest ago.
const KEPT: usize = 2;
/// How long a language stays after its last use.
const UNUSED: Duration = Duration::from_secs(10 * 60);

struct Kept {
    language: &'static str,
    catalogue: Arc<Catalogue>,
    used: Instant,
}

static ALL: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

fn all() -> MutexGuard<'static, Vec<Kept>> {
    // The list is whole after every step, so one that panicked elsewhere left it usable.
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The languages in memory now.
pub fn loaded() -> Vec<&'static str> {
    all().iter().map(|k| k.language).collect()
}

/// A language's catalogue, unpacked if it isn't in memory. English has none.
pub fn catalogue(language: &'static str) -> Option<Arc<Catalogue>> {
    if language == "en" {
        return None;
    }
    let mut all = all();
    if let Some(kept) = all.iter_mut().find(|k| k.language == language) {
        kept.used = Instant::now();
        return Some(kept.catalogue.clone());
    }
    let catalogue = Arc::new(Catalogue::unpack(language)?);
    if all.len() >= KEPT
        && let Some(oldest) = all.iter().enumerate().min_by_key(|(_, k)| k.used).map(|(n, _)| n)
    {
        all.swap_remove(oldest);
    }
    all.push(Kept { language, catalogue: catalogue.clone(), used: Instant::now() });
    // The task lives only as long as the language does: a server that speaks English never has one.
    if let Ok(runtime) = Handle::try_current() {
        runtime.spawn(let_go(language));
    }
    Some(catalogue)
}

/// Waits until a language hasn't been used for a while, and forgets it.
async fn let_go(language: &'static str) {
    loop {
        let until = {
            let mut all = all();
            let Some(at) = all.iter().position(|k| k.language == language) else { return };
            let until = all[at].used + UNUSED;
            if until <= Instant::now() {
                all.swap_remove(at);
                return;
            }
            until
        };
        tokio::time::sleep_until(until).await;
    }
}
