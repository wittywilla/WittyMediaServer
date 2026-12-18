// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The owner's match tools (LIB-036 to LIB-051): search for a match, preview it, apply it with a choice of fields,
//! undo, remove it, and the queue of titles that need a look. What a person owns is never moved by any of them.

mod episodes;
mod queue;
mod tools;

pub use episodes::{EpisodeListing, EpisodeMap, EpisodeRow};
pub use queue::{MatchQueue, QueueQuery, QueueRow, SuggestReport, SuggestStatus, suggest_status};
pub use tools::{FieldRow, MatchApplied, MatchPage, RefreshReport, UndoneStep};
