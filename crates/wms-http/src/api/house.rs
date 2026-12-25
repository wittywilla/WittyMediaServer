// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The house's list. What a person sees of it, and may do to it, is decided in the library.

use wms_api::{Outcome, server::HouseApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

fn standing(s: lib::HouseState) -> HouseState {
    HouseState { listed: s.listed, votes: s.votes, voted: s.voted, may_remove: s.may_remove }
}

impl HouseApi for App {
    async fn get_house_list(&self, caller: Caller) -> Outcome<HouseList> {
        let found = self.library.house_list(caller.viewer()?).await.map_err(library_problem)?;
        let shown = self.shown(&caller, found.iter().map(|e| e.item.clone()).collect()).await?;
        let entries = found
            .into_iter()
            .zip(shown)
            .map(|(e, item)| HouseEntry {
                item,
                added_by: e.added_by,
                votes: e.votes,
                voted: e.voted,
                may_remove: e.may_remove,
                watched: e.watched,
            })
            .collect();
        Ok(HouseList { entries }.into())
    }

    async fn clear_watched_from_house_list(&self, caller: Caller) -> Outcome<HouseCleared> {
        let removed = self.library.house_clear_watched(caller.viewer()?).await.map_err(library_problem)?;
        Ok(HouseCleared { removed }.into())
    }

    async fn get_house_list_title(&self, caller: Caller, item_id: String) -> Outcome<HouseState> {
        let id = collections::title(&item_id)?;
        Ok(standing(self.library.house_state(caller.viewer()?, id).await.map_err(library_problem)?).into())
    }

    async fn add_to_house_list(&self, caller: Caller, item_id: String) -> Outcome<HouseState> {
        let (viewer, id) = (caller.viewer()?, collections::title(&item_id)?);
        self.library.house_add(viewer, id).await.map_err(library_problem)?;
        Ok(standing(self.library.house_state(viewer, id).await.map_err(library_problem)?).into())
    }

    async fn remove_from_house_list(&self, caller: Caller, item_id: String) -> Outcome<()> {
        let id = collections::title(&item_id)?;
        self.library.house_remove(caller.viewer()?, id).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn vote_on_house_list(&self, caller: Caller, item_id: String, body: HouseVote) -> Outcome<HouseState> {
        let (viewer, id) = (caller.viewer()?, collections::title(&item_id)?);
        self.library.house_vote(viewer, id, body.on).await.map_err(library_problem)?;
        Ok(standing(self.library.house_state(viewer, id).await.map_err(library_problem)?).into())
    }
}
