// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The disc commands, which now live in the disc modules' own projects.

use super::Error;

/// Whatever follows a command that has gone.
#[derive(Debug, clap::Args)]
pub struct Gone {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
    _rest: Vec<String>,
}

/// The refusal that points at the modules.
pub fn refuse(command: &str) -> Error {
    Error::Gone(format!(
        "wittymediaserver {command} has gone. Looking inside a disc is now a developer's tool in each disc module's \
         project, wittydvd, wittybluray or wittycd, which playing discs doesn't need. The DVD, Blu-ray and Music \
         guides say how to get it."
    ))
}
