// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What happened, for the parts of the server beside the core that act on it, such as the modules. Devices hear of
//! changes through [`Change`](crate::Change) instead.

use std::sync::{
    Arc, PoisonError, RwLock,
    atomic::{AtomicUsize, Ordering},
};

use wms_db::rusqlite::{Connection, Params};

use crate::{Core, Error, LibraryKind};

/// Something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    /// An account was deleted.
    AccountDeleted(i64),
    /// Something about an account changed, such as its limits or its extra time.
    AccountChanged(i64),
    /// What an account may see or do changed: its limits, or which of the modules' own switches are off for it.
    LimitsChanged(i64),
    /// A title lent for this once or for today is over, by its time or because it was taken back.
    LendingEnded {
        /// Whom it was lent to.
        account: i64,
        /// The request it came from.
        request: i64,
    },
    /// A sign-in ended: its person signed out, it was revoked or ran out, or its account is gone.
    SessionEnded(i64),
    /// A library was taken off the server.
    LibraryRemoved {
        /// Its number.
        id: i64,
        /// What it held.
        kind: LibraryKind,
    },
    /// The server went from nobody playing to someone playing (1), or back (0). Only those crossings are told.
    Playing(usize),
    /// The server's settings were saved: whether everything is now made the way that takes least from the computer.
    LowPower(bool),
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

    /// How many are playing something now.
    pub fn playing_now(&self) -> usize {
        self.inner.listeners.playing.load(Ordering::Acquire)
    }

    pub(crate) fn happened(&self, h: Happened) {
        let all = self.inner.listeners.all.read().unwrap_or_else(PoisonError::into_inner).clone();
        all.iter().for_each(|f| f(&h));
    }

    /// Sign-ins ended: their open streams close, and everyone who listens hears it. Told once it's written.
    pub(crate) fn sessions_ended(&self, sessions: &[i64]) {
        for &session in sessions {
            self.session_ended(session);
        }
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

/// Ends the sign-ins the `rest` of the statement picks, and answers which they were.
pub(crate) fn end_sessions(c: &Connection, rest: &str, with: impl Params) -> Result<Vec<i64>, Error> {
    let mut q = c.prepare_cached(&format!("DELETE FROM sessions WHERE {rest} RETURNING id"))?;
    let ended = q.query_map(with, |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(ended)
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

    #[tokio::test]
    async fn saved_settings_say_whether_power_is_to_be_saved() {
        let folder = tempfile::tempdir().expect("folder");
        let core = Core::new(wms_db::Db::open(folder.path()).expect("database")).await.expect("core");
        let heard = Arc::new(Mutex::new(vec![]));
        let ears = heard.clone();
        core.listen(move |h| ears.lock().expect("heard").push(h.clone()));
        for on in [true, false] {
            let playback = crate::PlaybackSettingsChange { low_power: Some(on), ..Default::default() };
            let change = crate::SettingsChange { playback: Some(playback), ..Default::default() };
            core.change_settings(change).await.expect("saved");
        }
        let heard = heard.lock().expect("heard").clone();
        assert_eq!(heard, [Happened::LowPower(true), Happened::LowPower(false)]);
    }

    #[tokio::test]
    async fn every_way_a_sign_in_ends_is_told() {
        use crate::{Origin, Role};
        let folder = tempfile::tempdir().expect("folder");
        let core = Core::new(wms_db::Db::open(folder.path()).expect("database")).await.expect("core");
        let heard = Arc::new(Mutex::new(vec![]));
        let ears = heard.clone();
        core.listen(move |h| {
            // A new password changes the account too, which isn't what this test is about.
            if !matches!(h, Happened::AccountChanged(_)) {
                ears.lock().expect("heard").push(h.clone());
            }
        });
        let told = || std::mem::take(&mut *heard.lock().expect("heard"));
        let address = std::net::IpAddr::from([127, 0, 0, 1]);
        let origin = Origin { address, here: true, home: true, secure: false, proxied: false };
        let (first, code) = ("a long password", Some(core.setup_code()));
        let ada = core.create_first_account("Ada", first.into(), "PC".into(), code, origin).await.expect("set up");
        let ada = core.viewer(&ada.token).await.expect("read").expect("signed in");
        core.finish_first_run("0.10.0").await.expect("set up");
        let again = async |name: &str, password: &str| {
            let s = core.sign_in(name, Some(password.into()), None, "TV".into(), origin).await.expect("signed in");
            core.viewer(&s.token).await.expect("read").expect("signed in").session
        };

        let tv = again("Ada", first).await;
        core.sign_out(&ada, tv).await.expect("signed out");
        assert_eq!(told(), [Happened::SessionEnded(tv)], "signed out");

        let tv = again("Ada", first).await;
        core.change_password(&ada, first.into(), "another password".into(), address).await.expect("changed");
        assert_eq!(told(), [Happened::SessionEnded(tv)], "the other devices, not this one");

        let sam = core.create_account(&ada, "Sam", Role::Adult, Some(first.into()), None).await.expect("added").id;
        let tv = again("Sam", first).await;
        core.reset_password(&ada, sam, "a third password".into()).await.expect("reset");
        assert_eq!(told(), [Happened::SessionEnded(tv)], "a new password from an administrator");

        let tv = again("Sam", "a third password").await;
        core.delete_account(&ada, sam).await.expect("deleted");
        assert_eq!(told(), [Happened::SessionEnded(tv), Happened::AccountDeleted(sam)], "the account went");
    }
}
