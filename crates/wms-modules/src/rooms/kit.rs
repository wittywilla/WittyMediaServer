// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the host kit's rooms look like from here, and what answers on a system it has none for: nothing is started.

use std::{collections::BTreeMap, future::Future, path::PathBuf, pin::Pin, sync::Arc};

use jiff::Timestamp;
use witty_api::{
    Problem,
    host::{RoomEnded, RoomStart, RoomStarted, RoomSupport},
};

use super::Finder;

/// Something that takes a while.
pub type Doing<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Hears that a room ended: whose it was, and how.
pub type Ended = Arc<dyn Fn(&str, RoomEnded) + Send + Sync>;

/// The module a room is for.
#[derive(Debug, Clone)]
pub struct Owner {
    /// Its id.
    pub module: String,
    /// The rooms its manifest lists.
    pub rooms: BTreeMap<String, witty_manifest::Room>,
    /// The folder of the installed version.
    pub package: PathBuf,
    /// Its data folder.
    pub data: PathBuf,
    /// The box its program is in, where the channel itself has to say who may open it.
    pub sandbox: Option<witty_hostkit::contained::Sandbox>,
}

/// Finds what only the host knows.
pub trait Find: Send + Sync {
    /// The file on disk of an item's file, when the module may read it.
    fn item(&self, item: &str, file: i64) -> impl Future<Output = Result<PathBuf, Problem>> + Send;

    /// A native file that was accepted, and the SHA-256 it must have.
    fn native(&self, name: &str) -> impl Future<Output = Result<(PathBuf, [u8; 32]), Problem>> + Send;
}

/// What the maker of rooms knows of one that is there: when it was asked for, and what it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// Its id.
    pub id: String,
    /// When it was asked for.
    pub since: Timestamp,
    /// The most memory it may use, in MB.
    pub memory_mb: u64,
    /// The longest it may run, in seconds.
    pub seconds: u64,
    /// Whether it has the graphics card.
    pub gpu: bool,
}

/// The rooms of a server. Whatever a start may not have is its to refuse, but for what [`Find`] says.
pub trait Rooms: Send + Sync {
    /// Whether this system can close a room, and what it lacks.
    fn support(&self) -> Doing<'_, RoomSupport>;

    /// Starts a program in a room of its own.
    fn start<'a>(
        &'a self,
        owner: &'a Owner,
        find: &'a Finder,
        start: RoomStart,
    ) -> Doing<'a, Result<RoomStarted, Problem>>;

    /// Ends one of a module's rooms. 404 for one that isn't there, or is another module's.
    fn stop<'a>(&'a self, module: &'a str, id: &'a str) -> Doing<'a, Result<(), Problem>>;

    /// The rooms there are now.
    fn list(&self) -> Vec<Facts>;

    /// Ends all of a module's rooms.
    fn end<'a>(&'a self, module: &'a str) -> Doing<'a, ()>;

    /// The folder of a module's channels, which only this account opens. It is there from then on.
    ///
    /// # Errors
    /// It can't be made.
    fn folder(&self, module: &str) -> std::io::Result<PathBuf>;
}

/// The host kit's own rooms, where it has them for this system.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod closed {
    use super::*;
    use witty_hostkit::rooms as kit;

    /// What the server finds, as the host kit asks for it.
    struct Asked<'a>(&'a Finder);

    impl kit::Find for Asked<'_> {
        async fn item(&self, item: &str, file: i64) -> Result<PathBuf, Problem> {
            self.0.item(item, file).await
        }

        async fn native(&self, name: &str) -> Result<(PathBuf, [u8; 32]), Problem> {
            self.0.native(name).await
        }
    }

    impl Rooms for kit::Rooms {
        fn support(&self) -> Doing<'_, RoomSupport> {
            let rooms = self.clone();
            // It tries what the system has.
            let asked = tokio::task::spawn_blocking(move || kit::Rooms::support(&rooms));
            Box::pin(async move {
                asked.await.unwrap_or_else(|_| RoomSupport {
                    available: false,
                    missing: vec!["What this system can close couldn't be found out.".into()],
                    ..Default::default()
                })
            })
        }

        fn start<'a>(
            &'a self,
            owner: &'a Owner,
            find: &'a Finder,
            start: RoomStart,
        ) -> Doing<'a, Result<RoomStarted, Problem>> {
            Box::pin(async move {
                let Owner { module, rooms, package, data, sandbox } = owner.clone();
                let owner = kit::Owner { module, rooms, package, data, sandbox };
                kit::Rooms::start(self, &owner, &Asked(find), start).await
            })
        }

        fn stop<'a>(&'a self, module: &'a str, id: &'a str) -> Doing<'a, Result<(), Problem>> {
            Box::pin(async move { kit::Rooms::stop(self, module, id) })
        }

        fn list(&self) -> Vec<Facts> {
            let facts = |r: kit::Running| Facts {
                id: r.id,
                since: Timestamp::try_from(r.since).unwrap_or_default(),
                memory_mb: r.memory >> 20,
                seconds: r.seconds,
                gpu: r.gpu,
            };
            kit::Rooms::list(self).into_iter().map(facts).collect()
        }

        fn end<'a>(&'a self, module: &'a str) -> Doing<'a, ()> {
            Box::pin(async move { kit::Rooms::end(self, module) })
        }

        fn folder(&self, module: &str) -> std::io::Result<PathBuf> {
            kit::Rooms::folder(self, module)
        }
    }
}

/// The rooms of a server, with their channels under `dir`. Where there can't be any, each start says why.
pub(super) fn made(dir: PathBuf, ended: Ended) -> Arc<dyn Rooms> {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    match witty_hostkit::rooms::Rooms::new(dir.clone(), ended) {
        Ok(rooms) => Arc::new(rooms),
        Err(error) => {
            tracing::error!(%error, "the folder for the channels of rooms can't be made");
            Arc::new(NoRooms { dir, why: "The folder for their channels can't be made. The server's log says more." })
        }
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = ended;
        Arc::new(NoRooms { dir, why: "This system has no way to close a room." })
    }
}

/// No rooms: nothing is ever started.
struct NoRooms {
    dir: PathBuf,
    why: &'static str,
}

impl Rooms for NoRooms {
    fn support(&self) -> Doing<'_, RoomSupport> {
        Box::pin(async { RoomSupport { available: false, missing: vec![self.why.into()], ..Default::default() } })
    }

    fn start<'a>(&'a self, _: &'a Owner, _: &'a Finder, _: RoomStart) -> Doing<'a, Result<RoomStarted, Problem>> {
        Box::pin(async {
            Err(Problem::new(501, "WM4066", "This system can't close a room", self.why)
                .fix("Do without the room. No setting starts the program without one."))
        })
    }

    fn stop<'a>(&'a self, _: &'a str, _: &'a str) -> Doing<'a, Result<(), Problem>> {
        Box::pin(async { Err(Problem::new(404, "WM4001", "It isn't there", "there is no such room")) })
    }

    fn list(&self) -> Vec<Facts> {
        Vec::new()
    }

    fn end<'a>(&'a self, _: &'a str) -> Doing<'a, ()> {
        Box::pin(async {})
    }

    fn folder(&self, module: &str) -> std::io::Result<PathBuf> {
        crate::boxed::own(self.dir.join(module))
    }
}
