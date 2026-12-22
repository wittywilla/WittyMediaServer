// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the rest of the server does with what a scan found.

use std::future::Future;

/// What the rest of the server does with what a scan found. Every method has a do-nothing default.
pub trait ScanHooks: Send + Sync + 'static {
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
    /// A library that was scanned before has been again. What this scan added has ids past `after`.
    fn grown(&self, library: i64, after: i64) -> impl Future<Output = ()> + Send {
        let _ = (library, after);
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
