// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What happened, for the parts of the server beside the core that act on it, such as the modules. Devices hear of
//! changes through [`Change`](crate::Change) instead.

use std::sync::{
    Arc, PoisonError, RwLock,
    atomic::{AtomicUsize, Ordering},
};

use crate::{Core, LibraryKind};

/// Something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    /// An account was deleted.
    AccountDeleted(i64),
    /// A library was taken off the server.
    LibraryRemoved {
        /// Its number.
        id: i64,
        /// What it held.
        kind: LibraryKind,
    },
    /// The server went from nobody playing to someone playing (1), or back (0). Only those crossings are told.
    Playing(usize),
}

type Listener = Arc<dyn Fn(&Happened) + Send + Sync>;

#[derive(Default)]
pub(crate) struct Listeners {
    all: RwLock<Vec<Listener>>,
    /// How many are playing now.
    playing: AtomicUsize,
}

impl std::fmt::Debug for Listeners {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listeners").field("playing", &self.playing).finish_non_exhaustive()
    }
}

impl Core {
    /// Calls `f` with each thing that happens from now on. It must not wait.
    pub fn listen(&self, f: impl Fn(&Happened) + Send + Sync + 'static) {
        self.inner.listeners.all.write().unwrap_or_else(PoisonError::into_inner).push(Arc::new(f));
    }

    pub(crate) fn happened(&self, h: Happened) {
        let all = self.inner.listeners.all.read().unwrap_or_else(PoisonError::into_inner).clone();
        all.iter().for_each(|f| f(&h));
    }

    /// One more is playing.
    pub(crate) fn play_started(&self) {
        if self.inner.listeners.playing.fetch_add(1, Ordering::AcqRel) == 0 {
            self.happened(Happened::Playing(1));
        }
    }

    /// One fewer is playing.
    pub(crate) fn play_ended(&self) {
        if self.inner.listeners.playing.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.happened(Happened::Playing(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LibraryDraft;
    use std::sync::Mutex;

    #[tokio::test]
    async fn a_removed_library_and_playing_are_told() {
        let folder = tempfile::tempdir().expect("folder");
        let media = tempfile::tempdir().expect("media");
        let core = Core::new(wms_db::Db::open(folder.path()).expect("database")).await.expect("core");
        let heard = Arc::new(Mutex::new(vec![]));
        let ears = heard.clone();
        core.listen(move |h| ears.lock().expect("heard").push(h.clone()));
        let folders = vec![media.path().to_string_lossy().into_owned()];
        let draft = LibraryDraft { name: "Films".into(), kind: LibraryKind::Movies, folders };
        let library = core.create_library(draft).await.expect("library");
        core.delete_library(library.id).await.expect("deleted");
        core.play_started();
        core.play_started();
        core.play_ended();
        core.play_ended();
        let heard = heard.lock().expect("heard").clone();
        let removed = Happened::LibraryRemoved { id: library.id, kind: LibraryKind::Movies };
        assert_eq!(heard, [removed, Happened::Playing(1), Happened::Playing(0)], "only the crossings");
    }
}
