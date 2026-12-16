// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Replaces names, addresses and paths with placeholders. Stub until the real one lands.

/// Makes text safe to share: the same value gets the same placeholder throughout one `Sanitizer`.
#[derive(Debug, Default)]
pub struct Sanitizer {}

impl Sanitizer {
    /// A new one with nothing learned yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sanitized copy of `text`.
    pub fn text(&mut self, text: &str) -> String {
        text.to_string()
    }
}
