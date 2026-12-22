// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the rest of the server does with what a scan found.

use std::future::Future;

use tokio::sync::oneshot;

use super::{Ending, ScanMode, Scanner};

/// A scan that has just begun, for who shows how it goes.
#[derive(Debug)]
pub struct Begun {
    /// The library.
    pub library: i64,
    /// The scan's own id.
    pub scan: String,
    /// How much it reads again.
    pub mode: ScanMode,
    /// It is kept to part of the library: what a watched folder said changed.
    pub part: bool,
    /// What it can be asked with, paused and stopped.
    pub scanner: Scanner,
    /// Told once, when it has ended.
    pub over: oneshot::Receiver<Over>,
}

/// How a scan ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Over {
    /// The way it ended.
    pub ending: Ending,
    /// The same in a sentence.
    pub words: String,
    /// How many titles it added, changed and took away.
    pub changed: u64,
}

/// What the rest of the server does with what a scan found. Every method has a do-nothing default.
pub trait ScanHooks: Send + Sync + 'static {
    /// A scan was started. It waits for this, so it should be short.
    fn begun(&self, scan: Begun) -> impl Future<Output = ()> + Send {
        let _ = scan;
        async {}
    }
    /// Items added or whose files changed, to be identified and described. `full` is a full rescan (LIB-003).
    fn describe(&self, library: i64, items: Vec<i64>, full: bool) -> impl Future<Output = ()> + Send {
        let _ = (library, items, full);
        async {}
    }
    /// Items that want pictures made or fetched.
    fn pictures(&self, library: i64, items: Vec<i64>) -> impl Future<Output = ()> + Send {
        let _ = (library, items);
        async {}
    }
    /// A scan of this library finished (logos, the image cache trim and conversion run here).
    fn finished(&self, library: i64) -> impl Future<Output = ()> + Send {
        let _ = library;
        async {}
    }
}

/// Hooks that do nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHooks;

impl ScanHooks for NoHooks {}
