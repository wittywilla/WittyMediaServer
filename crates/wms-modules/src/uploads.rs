// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a person sent for a module's command, which the module reads while it works on them.
//!
//! The server keeps them (it can't be depended on from here, as it depends on this crate), and gives the route that
//! serves them to a module this small trait to ask through.

use std::fs::File;

/// What is known of a file sent for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadMeta {
    /// The type it was sent as (`image/png`), in lower case.
    pub content_type: String,
    /// Its size in bytes.
    pub length: u64,
    /// The name the sender gave it, with no folders and no control characters; empty when it gave none.
    pub file_name: String,
}

/// Where a module reads a file that was sent for one of its commands.
pub trait ModuleUploads: Send + Sync {
    /// The file under `id`, opened for reading, when `module` is the module whose command received it, and the file
    /// is still kept: from when the command takes it until ten minutes after the command answered, and never past
    /// the hour it waited at most. Anything else (another module, an id nobody has, a file that is gone) is `None`.
    fn open_for_module(&self, module: &str, id: &str) -> Option<(File, UploadMeta)>;
}
