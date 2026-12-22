// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures and videos people send into a library.

use http::StatusCode;
use witty_client_api::types::UploadedFile;
use wms_api::{Problem, rt::Upload};
use wms_library::{UploadError, UploadSender};

use super::*;
use crate::{App, Caller};

fn upload_problem(error: UploadError) -> Problem {
    let words = error.to_string();
    match error {
        UploadError::Library(e) => library_problem(e),
        UploadError::Refused(why) => {
            Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "wrong_file", "This file isn't taken here").detail(why)
        }
        UploadError::DiskFull => {
            Problem::new(StatusCode::INSUFFICIENT_STORAGE, "no_room", "There isn't room for this file").detail(words)
        }
        UploadError::AccountFull => {
            Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "account_full", "There isn't room for this file").detail(words)
        }
        UploadError::Io(e) => Problem::internal(&e),
    }
}

impl App {
    pub(super) async fn take_upload(
        &self,
        caller: &Caller,
        library: &str,
        name: &str,
        mut body: Upload,
    ) -> Result<UploadedFile, Problem> {
        let viewer = caller.viewer()?;
        let library = self.core.library(viewer, number(library)?).await.map_err(problem)?.id;
        let settings = self.core.settings().await.map_err(problem)?;
        if !settings.uploads {
            return Err(Problem::new(StatusCode::FORBIDDEN, "uploads_off", "Uploads are turned off on this server"));
        }
        let room = u64::from(settings.upload_account_mb) << 20;
        let from = UploadSender {
            account: viewer.account.id,
            name: viewer.account.name.clone(),
            room: (room > 0 && !viewer.is_admin()).then_some(room),
            free: wms_diag::machine::free_bytes,
        };
        let most = u64::from(settings.upload_max_mb) << 20;
        let mut file = self.library.begin_upload(library, name, from).await.map_err(upload_problem)?;
        let mut size = 0;
        while let Some(piece) = body.chunk().await? {
            size += piece.len() as u64;
            if size > most {
                return Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "This file is too large")
                    .detail(format!("Files of up to {} MB can be sent.", settings.upload_max_mb)));
            }
            file.write(&piece).await.map_err(upload_problem)?;
        }
        let kept = file.finish().await.map_err(upload_problem)?;
        self.library.uploaded(&self.scan()?.scanner, library, &kept);
        tracing::info!(library, by = viewer.account.id, size, "a file was sent into a library");
        Ok(UploadedFile {
            name: kept.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            size: i64::try_from(size).unwrap_or(i64::MAX),
        })
    }
}
