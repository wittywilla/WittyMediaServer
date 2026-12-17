// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playing: owned by the playback session (RUST-SERVER.md, Who edits what). Planned until it's built.

use wms_api::server::PlaybackApi;

use crate::App;

impl PlaybackApi for App {}
