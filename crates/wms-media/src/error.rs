// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What can go wrong running FFmpeg and ffprobe.

use std::path::PathBuf;

/// Why a probe or a child process failed.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// FFmpeg or ffprobe isn't where it was told to be, beside the program or on the PATH.
    #[error("{0}")]
    NotFound(String),
    /// The program couldn't be started or read from.
    #[error("{program}: {source}")]
    Io {
        /// The program's name.
        program: String,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
    /// The program ran and said no. `stderr` is what it said (the start and the end of it).
    #[error("{program}: {status}: {stderr}")]
    Failed {
        /// The program's name.
        program: String,
        /// How it ended, "exit code 1" or "killed by signal 9".
        status: String,
        /// What it said, with the list of formats taken out.
        stderr: String,
    },
    /// The program ran longer than it was given.
    #[error("{program} took longer than {seconds} s")]
    TimedOut {
        /// The program's name.
        program: String,
        /// The limit.
        seconds: u64,
    },
    /// The program wrote more than it was allowed to.
    #[error("{program} wrote more than {limit} bytes")]
    TooMuchOutput {
        /// The program's name.
        program: String,
        /// The limit.
        limit: usize,
    },
    /// ffprobe's answer wasn't what it should be.
    #[error("ffprobe's answer can't be read: {0}")]
    BadOutput(String),
    /// A file couldn't be read.
    #[error("{path}: {source}")]
    File {
        /// The file.
        path: PathBuf,
        /// What the system said.
        #[source]
        source: std::io::Error,
    },
}

/// Results in this crate.
pub type Result<T> = std::result::Result<T, MediaError>;
