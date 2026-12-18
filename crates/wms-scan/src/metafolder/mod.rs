// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The metadata folder (LIB-061 to LIB-066): one editable file per title, so what the server knows about a film, show or
//! episode can be fixed in a text editor. A preview says what would change, apply does it and locks what was edited, and
//! undo puts it back. Everything here is pure over files and plain records: the library supplies the titles and keeps the
//! history, through the closures of [`plan::apply`].
//!
//! - [`doc`]: reading one file (JSON with line numbers, or an NFO), checked field by field.
//! - [`folder`]: walking the folder without following links and within limits, the record of what was last written,
//!   atomic writes, the encoding of a file, and the README.
//! - [`plan`]: the diff, preview, apply and undo.
//! - [`export`]: writing the folder from the library's titles, never over an edit that wasn't applied.

pub mod doc;
pub mod export;
pub mod folder;
pub mod plan;

#[cfg(test)]
mod tests;
