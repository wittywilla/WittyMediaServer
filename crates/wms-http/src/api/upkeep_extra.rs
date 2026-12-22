// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's settings file, and what decided the data folder. The rules are in `wms_config`.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::UpkeepExtraApi};
use wms_config::{DataFrom, Mistake};

use crate::{App, Caller};

/// What decided the data folder, as the contract says it.
pub(super) fn chosen_by(from: DataFrom) -> DataChosenBy {
    match from {
        DataFrom::Default => DataChosenBy::Default,
        DataFrom::Config => DataChosenBy::File,
        DataFrom::Env => DataChosenBy::Environment,
        DataFrom::Flag => DataChosenBy::Command,
        DataFrom::Pointer => DataChosenBy::Moved,
        DataFrom::Portable => DataChosenBy::Portable,
        DataFrom::Install => DataChosenBy::Install,
        DataFrom::Container => DataChosenBy::Container,
        DataFrom::Service => DataChosenBy::Service,
    }
}

fn mistake(m: Mistake) -> SettingsFileMistake {
    let number = |line: usize| i32::try_from(line).unwrap_or(i32::MAX);
    let (kind, line, key, message) = match m {
        Mistake::Unknown { line, key } => {
            let message = "The server has no setting with this name.".to_owned();
            (SettingsFileMistakeKind::Name, Some(line), Some(key), message)
        }
        Mistake::Value { line, key, message } => (SettingsFileMistakeKind::Value, Some(line), Some(key), message),
        Mistake::Syntax { line, message } => (SettingsFileMistakeKind::Syntax, line, None, message),
    };
    SettingsFileMistake { kind, line: line.map(number), key, message }
}

impl UpkeepExtraApi for App {
    async fn get_settings_file(&self, caller: Caller) -> Outcome<SettingsFile> {
        // Where files are on the server's computer is for administrators only.
        if !caller.viewer()?.is_admin() {
            return Err(Problem::forbidden());
        }
        let kept =
            self.place.clone().ok_or_else(|| super::unavailable("This server can't say where its settings are."))?;
        let path = kept.place.settings_file.clone();
        let shown = path.display().to_string();
        let check = tokio::task::spawn_blocking(move || wms_config::check_file(&path))
            .await
            .map_err(|e| Problem::internal(&e))?;
        Ok(SettingsFile {
            path: shown,
            exists: check.exists,
            unreadable: check.unreadable,
            mistakes: check.mistakes.into_iter().map(mistake).collect(),
        }
        .into())
    }
}
