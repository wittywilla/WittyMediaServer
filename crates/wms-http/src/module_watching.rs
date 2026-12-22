// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who watches the streams modules started (`/module-transcodes`), such as live TV, and their screen time. Several
//! people may watch one stream: each of them is counted, and stopped, apart. It fails closed: when it can't be told
//! whether someone may watch, they may not.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use wms_core::{Core, Error, Playing, Refused, TimeRules, Viewer};
use wms_modules::{Modules, Watcher};

/// How long someone may ask for nothing before they stopped watching. A silence this long isn't counted either.
const IDLE: Duration = Duration::from_secs(90);
/// How often it's looked whether someone still watches, and whether the stream is still there.
const LOOK: Duration = Duration::from_secs(15);
/// A player that is refused asks on. That's written down for the parents once in this long.
const REFUSED_AGAIN: Duration = Duration::from_secs(10 * 60);

/// A stream, and the app session it's watched in.
type Key = (String, i64);

/// Someone watching a stream.
struct Watch {
    playing: Playing,
    /// The time rules it was started under: with others, it's asked again.
    rules: Option<TimeRules>,
    asked: Mutex<Instant>,
}

impl Watch {
    fn asked(&self) -> MutexGuard<'_, Instant> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Everyone watching a module's stream.
#[derive(Default)]
pub(crate) struct ModuleWatching {
    now: Mutex<HashMap<Key, Arc<Watch>>>,
    refused: Mutex<HashMap<Key, Instant>>,
}

impl std::fmt::Debug for ModuleWatching {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModuleWatching").finish_non_exhaustive()
    }
}

impl ModuleWatching {
    fn now(&self) -> MutexGuard<'_, HashMap<Key, Arc<Watch>>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What counts this person's watching, while it goes on under the rules they have now.
    fn goes_on(&self, key: &Key, viewer: &Viewer) -> Option<Arc<Watch>> {
        let mut now = self.now();
        let watch = now.get(key)?;
        if watch.playing.is_over() || watch.rules != viewer.limits.time {
            now.remove(key);
            return None;
        }
        Some(watch.clone())
    }

    /// Someone asks for a piece of a stream: they watch it from now on. Refused when their time is up.
    pub(crate) async fn start(
        self: &Arc<Self>,
        core: &Core,
        modules: &Modules,
        stream: &str,
        viewer: &Viewer,
    ) -> Result<Playing, Error> {
        let key = (stream.to_owned(), viewer.session);
        if let Some(watch) = self.goes_on(&key, viewer) {
            *watch.asked() = Instant::now();
            return Ok(watch.playing.clone());
        }
        // Asked first without starting: a refused player asks on, and starting would write each time down.
        let may = core.may_play_for(viewer.account.id, &viewer.limits).await;
        may.inspect_err(|e| self.note(&key, viewer, e))?;
        let playing = core.start_playing_for(viewer.account.id, &viewer.limits).await?;
        let watch = Arc::new(Watch { playing, rules: viewer.limits.time.clone(), asked: Mutex::new(Instant::now()) });
        // Two pieces asked for at once are one person watching: the later one is what counts from here.
        self.now().insert(key.clone(), watch.clone());
        let who = Watcher::Session { account: viewer.account.id, session: viewer.session };
        tokio::spawn(follow(self.clone(), modules.clone(), key, who, watch.clone()));
        Ok(watch.playing.clone())
    }

    /// Someone asks for what is only about a stream, such as its playlist. It's refused like a piece of it, and not
    /// counted.
    pub(crate) async fn look(&self, core: &Core, stream: &str, viewer: &Viewer) -> Option<Result<Playing, Error>> {
        let key = (stream.to_owned(), viewer.session);
        if let Some(watch) = self.goes_on(&key, viewer) {
            return Some(Ok(watch.playing.clone()));
        }
        let may = core.may_play_for(viewer.account.id, &viewer.limits).await;
        may.inspect_err(|e| self.note(&key, viewer, e)).err().map(Err)
    }

    /// Writes down for whoever looks after them that they were refused.
    fn note(&self, key: &Key, viewer: &Viewer, error: &Error) {
        let Error::ScreenTime(verdict) = error else { return };
        let Some(reason) = verdict.reason else { return };
        let mut refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        refused.retain(|_, at| at.elapsed() < REFUSED_AGAIN);
        if !refused.contains_key(key) {
            refused.insert(key.clone(), Instant::now());
            viewer.was_refused(Refused::Time(reason));
        }
    }

    fn holds(&self, key: &Key, watch: &Arc<Watch>) -> bool {
        self.now().get(key).is_some_and(|w| Arc::ptr_eq(w, watch))
    }
}

/// Lets go of someone watching once their time is up, they ask for nothing more, or the stream is gone.
async fn follow(all: Arc<ModuleWatching>, modules: Modules, key: Key, who: Watcher, watch: Arc<Watch>) {
    loop {
        tokio::select! {
            () = watch.playing.ended() => break,
            () = tokio::time::sleep(LOOK) => {}
        }
        let left = watch.asked().elapsed() >= IDLE;
        if left || !all.holds(&key, &watch) || modules.transcode_for(&key.0, who).is_err() {
            break;
        }
    }
    let mut now = all.now();
    if now.get(&key).is_some_and(|w| Arc::ptr_eq(w, &watch)) {
        now.remove(&key);
    }
}
