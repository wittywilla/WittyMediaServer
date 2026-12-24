// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Choosing a library's local artwork again, as a task. The rules are in `wms_library`.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::ArtworkCheckApi};
use wms_core::{Progress, TaskSpec, Unfinished};

use super::{problem, task};
use crate::{App, Caller};

impl ArtworkCheckApi for App {
    async fn check_library_artwork(&self, caller: Caller, library_id: String) -> Outcome<Task> {
        let viewer = caller.viewer()?;
        let id: i64 = library_id.parse().map_err(|_| Problem::not_found())?;
        let library = self.core.library(viewer, id).await.map_err(problem)?;
        let sources = self.describing().await?;
        let ffmpeg = self.scan.ffmpeg();
        let titles = self.library.clone();
        let spec = TaskSpec {
            key: Some(id.to_string()),
            by: Some(viewer.account.id),
            library: Some((library.id, library.name)),
            ..TaskSpec::new("artwork", "Checking local artwork")
        };
        let work = move |progress: Progress| async move {
            let failed = |error: wms_library::Error| {
                tracing::warn!(library = id, %error, "local artwork couldn't be checked");
                Unfinished::Failed(error.to_string())
            };
            let told = progress.clone();
            let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
            let heard = move |done, total| {
                told.report_count(count(done), count(total), "pictures");
                told.check().is_ok()
            };
            let changed = titles.recheck_local_art(id, heard).await.map_err(failed)?;
            progress.check()?;
            if changed > 0 {
                titles.make_posters(id, &sources, ffmpeg).await.map_err(failed)?;
            }
            Ok(format!("{changed} pictures changed"))
        };
        Ok(task(self.core.start_task(spec, work).await.map_err(problem)?).into())
    }
}
