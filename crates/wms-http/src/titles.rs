// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library's titles, for watch parties and remote control.

use wms_library::{ItemKind, Library};
use wms_together::{ItemInfo, Items};

/// The library's titles, for watch parties and remote control: each account finds only what its limits let it see.
#[derive(Debug, Clone)]
pub struct Titles(pub Library);

impl Items for Titles {
    fn find(&self, user_id: i64, item_id: i64) -> Option<ItemInfo> {
        let item = self.0.item_for(user_id, item_id)?;
        // As a device says what it can play: every kind of film is a video to it.
        let kind = match item.kind {
            ItemKind::Movie
            | ItemKind::Show
            | ItemKind::Season
            | ItemKind::Episode
            | ItemKind::Video
            | ItemKind::Extra => "video",
            ItemKind::Artist | ItemKind::Album | ItemKind::Track => "audio",
            ItemKind::Photo => "photo",
            ItemKind::Book | ItemKind::Comic => "book",
        };
        Some(ItemInfo { title: item.title, kind: kind.into() })
    }
}
