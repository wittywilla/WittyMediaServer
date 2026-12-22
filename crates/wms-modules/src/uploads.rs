// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a person sent for a module's command, which the module reads while it works on them.
//!
//! The server keeps them (it can't be depended on from here, as it depends on this crate), and gives the route that
//! serves them to a module this small trait to ask through.

use std::{fs::File, sync::PoisonError};

use axum::{
    http::{HeaderMap, HeaderValue, header},
    response::Response,
};
use witty_api::Problem;

use crate::{Inner, host::Call, library_calls::send_open};

/// The most one range of a sent file gives.
const MOST_RANGE: u64 = 16 << 20;

fn not_there(id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no upload {id:?}"))
}

/// A sender's name as a header carries it.
fn name_header(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_graphic() && b != b'%' || b == b' ' {
            out.push(char::from(b));
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

impl Inner {
    /// `readUpload`: a file sent for one of the calling module's page commands, while the server keeps it. A command
    /// takes it once; after that only that module reads it, in ranges as it likes. Another module's, an unknown one
    /// and one whose time is over all look the same.
    pub(crate) async fn read_upload(&self, c: &Call, headers: &HeaderMap, id: &str) -> Result<Response, Problem> {
        let reader = self.uploads.read().unwrap_or_else(PoisonError::into_inner).clone();
        let reader = reader.ok_or_else(|| not_there(id))?;
        let (file, meta) = reader.open_for_module(&c.module, id).ok_or_else(|| not_there(id))?;
        let file = tokio::fs::File::from_std(file);
        let mut answer = send_open(file, 0, None, MOST_RANGE, headers).await.map_err(|error| {
            tracing::warn!(%error, "a file sent for a module can't be read");
            not_there(id)
        })?;
        if let Ok(kind) = HeaderValue::from_str(&meta.content_type) {
            answer.headers_mut().insert(header::CONTENT_TYPE, kind);
        }
        if let Ok(name) = HeaderValue::from_str(&name_header(&meta.name)) {
            answer.headers_mut().insert(witty_api::UPLOAD_NAME_HEADER, name);
        }
        Ok(answer)
    }
}

/// What is known of a file sent for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadMeta {
    /// The name the sender gave it, with no folders and no control characters; empty when it gave none.
    pub name: String,
    /// The type it was sent as (`image/png`), in lower case.
    pub content_type: String,
    /// Its size in bytes.
    pub size: u64,
}

/// Where a module reads a file that was sent for one of its commands.
pub trait UploadReader: Send + Sync {
    /// The file under `id`, opened for reading, when `module` is the module whose command received it, and the file
    /// is still kept: from when the command takes it until ten minutes after the command answered, and never past
    /// the hour it waited at most. Anything else (another module, an id nobody has, a file that is gone) is `None`.
    fn open_for_module(&self, module: &str, id: &str) -> Option<(File, UploadMeta)>;
}
