// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Libraries, as records.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::LibrariesApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

fn library(l: core::Library) -> Library {
    // The same words on both sides.
    let kind = serde_json::from_value(serde_json::Value::from(l.kind.word())).unwrap_or(LibraryKind::Unknown);
    let folders = (!l.folders.is_empty()).then_some(l.folders);
    Library { id: l.id.to_string(), name: l.name, kind, folders, created_at: when(l.created_at) }
}

fn draft(l: LibraryInput) -> Result<core::LibraryDraft, Problem> {
    let word = serde_json::to_value(l.kind).ok();
    // The contract's checks have refused a word it doesn't know already.
    let kind =
        word.as_ref().and_then(|w| w.as_str()).and_then(core::LibraryKind::from_word).ok_or_else(Problem::not_found)?;
    Ok(core::LibraryDraft { name: l.name, kind, folders: l.folders })
}

impl LibrariesApi for App {
    async fn list_libraries(&self, caller: Caller) -> Outcome<LibraryList> {
        let libraries = self.core.libraries(caller.viewer()?).await.map_err(problem)?;
        Ok(LibraryList { libraries: libraries.into_iter().map(library).collect() }.into())
    }

    async fn create_library(&self, _: Caller, body: LibraryInput) -> Outcome<Library> {
        Ok(library(self.core.create_library(draft(body)?).await.map_err(problem)?).into())
    }

    async fn get_library(&self, caller: Caller, library_id: String) -> Outcome<Library> {
        let found = self.core.library(caller.viewer()?, number(&library_id)?).await;
        Ok(library(found.map_err(problem)?).into())
    }

    async fn update_library(&self, _: Caller, library_id: String, body: LibraryInput) -> Outcome<Library> {
        let changed = self.core.update_library(number(&library_id)?, draft(body)?).await;
        Ok(library(changed.map_err(problem)?).into())
    }

    async fn delete_library(&self, _: Caller, library_id: String) -> Outcome<()> {
        self.core.delete_library(number(&library_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}
