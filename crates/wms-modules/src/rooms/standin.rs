// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the host kit's rooms look like from here, and what stands in for them until it has them: nothing is started.
//!
//! [`Owner`] and [`Find`] are the host kit's in name and shape, so they go when its own come. [`Rooms`] stays, with its
//! calls handed on to the host kit's type of that name.

use std::{collections::BTreeMap, future::Future, path::PathBuf, pin::Pin, sync::Arc};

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
}

/// Finds what only the host knows.
pub trait Find: Send + Sync {
    /// The file on disk of an item's file, when the module may read it.
    fn item(&self, item: &str, file: i64) -> impl Future<Output = Result<PathBuf, Problem>> + Send;

    /// A native file that was accepted, and the SHA-256 it must have.
    fn native(&self, name: &str) -> impl Future<Output = Result<(PathBuf, [u8; 32]), Problem>> + Send;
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

    /// Ends all of a module's rooms.
    fn end<'a>(&'a self, module: &'a str) -> Doing<'a, ()>;

    /// The folder of a module's channels, to be made before the module starts.
    fn folder(&self, module: &str) -> PathBuf;
}

/// Why there is no room.
const NONE: &str = "This server can't start programs in closed rooms yet.";

/// No rooms: nothing is ever started.
pub struct NoRooms {
    dir: PathBuf,
}

impl NoRooms {
    /// Made as the host kit's are.
    pub fn new(dir: PathBuf, _: Ended) -> NoRooms {
        NoRooms { dir }
    }
}

impl Rooms for NoRooms {
    fn support(&self) -> Doing<'_, RoomSupport> {
        Box::pin(async { RoomSupport { available: false, missing: vec![NONE.into()], ..Default::default() } })
    }

    fn start<'a>(&'a self, _: &'a Owner, _: &'a Finder, _: RoomStart) -> Doing<'a, Result<RoomStarted, Problem>> {
        Box::pin(async {
            Err(Problem::new(501, "WM4066", "This system can't close a room", NONE)
                .fix("Do without the room. No setting starts the program without one."))
        })
    }

    fn stop<'a>(&'a self, _: &'a str, _: &'a str) -> Doing<'a, Result<(), Problem>> {
        Box::pin(async { Err(Problem::new(404, "WM4001", "It isn't there", "there is no such room")) })
    }

    fn end<'a>(&'a self, _: &'a str) -> Doing<'a, ()> {
        Box::pin(async {})
    }

    fn folder(&self, module: &str) -> PathBuf {
        self.dir.join(module)
    }
}
