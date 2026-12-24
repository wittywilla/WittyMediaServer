// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The closed rooms that programs of modules run in, for administrators.

use witty_client_api::types::{ModuleRoom, ModuleRooms};
use wms_api::{Outcome, Problem, server::ModuleRoomsApi};
use wms_modules::rooms::RoomSeen;

use super::{modules::trouble, store::actor};
use crate::{App, Caller};

fn shown(r: RoomSeen) -> ModuleRoom {
    let whole = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    ModuleRoom {
        id: r.id,
        module: r.module,
        module_name: r.module_name,
        room: r.room,
        why: r.why,
        since: r.since.to_string(),
        memory_mb: whole(r.memory_mb),
        seconds: whole(r.seconds),
        gpu: r.gpu,
    }
}

impl ModuleRoomsApi for App {
    async fn list_module_rooms(&self, _: Caller) -> Outcome<ModuleRooms> {
        let m = self.running_modules()?;
        let support = m.room_support().await;
        let rooms = m.rooms().into_iter().map(shown).collect();
        Ok(ModuleRooms { available: support.available, missing: support.missing, rooms }.into())
    }

    async fn end_module_room(&self, caller: Caller, room_id: String) -> Outcome<()> {
        let ended = self.running_modules()?.end_room(&room_id, &actor(&caller)?).await.map_err(trouble)?;
        if ended { Ok(().into()) } else { Err(Problem::not_found()) }
    }
}
