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
/// How many languages are unpacked in one second. Unpacking one takes a processor about a millisecond, and anyone may
/// ask for another language with every request, signed in or not: past this they are answered in English.
const UNPACKED_A_SECOND: u32 = 4;

struct Kept {
    language: &'static str,
    catalogue: Arc<Catalogue>,
    used: Instant,
}

struct All {
    kept: Vec<Kept>,
    /// The second that is being counted, and how many languages were unpacked in it.
    lately: Option<(Instant, u32)>,
}

static ALL: Mutex<All> = Mutex::new(All { kept: Vec::new(), lately: None });

fn all() -> MutexGuard<'static, All> {
    // The list is whole after every step, so one that panicked elsewhere left it usable.
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The languages in memory now.
pub fn loaded() -> Vec<&'static str> {
    all().kept.iter().map(|k| k.language).collect()
}

/// A language's catalogue, unpacked if it isn't in memory. English has none, and there is none when too many others
/// were asked for just now.
pub fn catalogue(language: &'static str) -> Option<Arc<Catalogue>> {
    if language == "en" {
        return None;
    }
    let now = Instant::now();
    let mut all = all();
    if let Some(kept) = all.kept.iter_mut().find(|k| k.language == language) {
        kept.used = now;
        return Some(kept.catalogue.clone());
    }
    let (since, count) = all.lately.filter(|(since, _)| now - *since < Duration::from_secs(1)).unwrap_or((now, 0));
    if count >= UNPACKED_A_SECOND {
        return None;
    }
    all.lately = Some((since, count + 1));
    let catalogue = Arc::new(Catalogue::unpack(language)?);
    if all.kept.len() >= KEPT
        && let Some(oldest) = all.kept.iter().enumerate().min_by_key(|(_, k)| k.used).map(|(n, _)| n)
    {
        all.kept.swap_remove(oldest);
    }
    // One task looks after them all, and only while there are any: a server that speaks English never has it.
    if all.kept.is_empty()
        && let Ok(runtime) = Handle::try_current()
    {
        runtime.spawn(let_go());
    }
    all.kept.push(Kept { language, catalogue: catalogue.clone(), used: now });
    Some(catalogue)
}

/// Forgets each language once it hasn't been used for a while, until there are none.
async fn let_go() {
    loop {
        let next = {
            let mut all = all();
            let now = Instant::now();
            all.kept.retain(|k| k.used + UNUSED > now);
            let Some(next) = all.kept.iter().map(|k| k.used + UNUSED).min() else {
                all.kept.shrink_to_fit();
                return;
            };
            next
        };
        tokio::time::sleep_until(next).await;
    }
}
