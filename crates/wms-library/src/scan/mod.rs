// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The scan job: turns a library's folders into items, files, markers and side files.
//!
//! One library at a time has its folders listed; reading files and describing follow in short batches. A scan streams the walk one folder at a time, skips files that did not
//! change, keeps what has gone as missing, carries on after a restart, gives up when nothing moves, and waits while
//! people are being served. What it finds is handed on through [`ScanHooks`].

mod odd;
pub(crate) use odd::learn_kept;
mod books;
mod by_module;
mod claims;
pub(crate) mod creators;
mod disc;
mod disc_length;
mod hashes;
mod health;
mod hooks;
pub(crate) mod index;
mod job;
mod modules;
pub(crate) mod music;
mod photo_facts;
mod photo_names;
mod photos;
mod schedule;
mod sound;
pub(crate) mod store;
mod turns;
mod tv;
mod types;
mod video;

pub use books::{Protection, parse_comic_name, pdf_title, protection};
pub use disc::{DiscKind, disc_source_of, image_kind};
pub use hashes::{HashKind, Hashes};
pub use health::{HealthGuard, OneAtATime};
pub use hooks::{NoHooks, ScanHooks};
pub use job::{ScanNow, Scanner, Stage};
pub use modules::{
    Boxed, Claimer, MAX_FOLDER_BATCH, ModuleArtwork, ModuleFile, ModuleInfo, ModuleItem, ScanModules, ScanNotes,
    own_scan,
};
pub use photo_facts::PhotoFacts;
pub use schedule::{RESCAN_EVERY, rescan_due};
pub use turns::Held;
pub use types::{Ending, Phase, Problem, Progress, STUCK_AFTER, ScanConfig, ScanMode, Scope, Started, State, Status};
