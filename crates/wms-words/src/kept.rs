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
///
/// Someone who asks for another language with every request has one unpacked each time. That is let be: it takes a
/// processor about 0.3 milliseconds (`every_language_unpacks_and_is_small` prints it), no more than the request itself,
/// and a limit would let them keep everyone else from their own language.
pub fn catalogue(language: &'static str) -> Option<Arc<Catalogue>> {
    if language == "en" {
        return None;
    }
    let now = Instant::now();
    let mut all = all();
    if let Some(kept) = all.iter_mut().find(|k| k.language == language) {
        kept.used = now;
        return Some(kept.catalogue.clone());
    }
    let catalogue = Arc::new(Catalogue::unpack(language)?);
    if all.len() >= KEPT
        && let Some(oldest) = all.iter().enumerate().min_by_key(|(_, k)| k.used).map(|(n, _)| n)
    {
        all.swap_remove(oldest);
    }
    // One task looks after them all, and only while there are any: a server that speaks English never has it.
    if all.is_empty()
        && let Ok(runtime) = Handle::try_current()
    {
        runtime.spawn(let_go());
    }
    all.push(Kept { language, catalogue: catalogue.clone(), used: now });
    Some(catalogue)
}

/// Forgets each language once it hasn't been used for a while, until there are none.
async fn let_go() {
    loop {
        let next = {
            let mut all = all();
            let now = Instant::now();
            all.retain(|k| k.used + UNUSED > now);
            let Some(next) = all.iter().map(|k| k.used + UNUSED).min() else {
                all.shrink_to_fit();
                return;
            };
            next
        };
        tokio::time::sleep_until(next).await;
    }
}
