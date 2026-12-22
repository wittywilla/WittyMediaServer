// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Converting a library's files to a recipe (LIB2-092 and on): plan what happens to each file, build FFmpeg's command,
//! run it at low priority, check the result, and swap it in so a crash at any moment leaves the old file or the new one,
//! never half of each. No database lives here: the library stores the history, and calls the pieces below.

pub mod args;
pub mod auto;
pub mod control;
pub mod encoders;
pub mod engine;
pub mod estimate;
pub mod manager;
pub mod parts;
pub mod plan;
pub mod policy;
pub mod source;
pub mod state;
pub mod swap;
pub mod verify;

pub use args::{Inputs, OutFiles, cover_args, with_range};
pub use control::RunControl;
pub use encoders::Env;
pub use plan::{Action, Container, Plan, PlanOptions, Step, StepKind, Verdict, decide};
pub use policy::{Policy, PresetId, Rule, Settings, preset_policy, presets};
pub use source::Source;
pub use state::{FileState, RunRecord, RunState, Summary};

/// Why something in conversion didn't work.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A setting isn't allowed.
    #[error("{0}")]
    Invalid(String),
    /// The guard (or a recipe) leaves this file alone.
    #[error("{0}")]
    Refused(String),
    /// A new file didn't pass its checks.
    #[error("{0}")]
    Verify(String),
    /// FFmpeg, or something it needs, went wrong.
    #[error("{0}")]
    Failed(String),
    /// Stopped by a person.
    #[error("The conversion was cancelled.")]
    Cancelled,
    /// Someone is playing the file.
    #[error("This file is being played. Try again when it's finished.")]
    InUse,
    /// A disk problem.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// Reading a file's facts failed.
    #[error("{0}")]
    Media(#[from] wms_media::MediaError),
}

impl Error {
    /// A setting that isn't allowed, in a sentence for a person.
    pub fn invalid(why: impl Into<String>) -> Error {
        Error::Invalid(why.into())
    }

    /// A failure, in a sentence for a person.
    pub fn failed(why: impl Into<String>) -> Error {
        Error::Failed(why.into())
    }
}

/// Hidden folder beside a video that holds the originals kept (LIB2-110).
pub const ORIGINALS_FOLDER: &str = ".wittymedia-originals";
/// Hidden folder beside a video that holds a conversion's work.
pub const WORK_FOLDER: &str = ".wittymedia-work";
/// Between a name and its extension for a copy written beside the original.
pub const CONVERTED_INFIX: &str = ".wms-converted.";
