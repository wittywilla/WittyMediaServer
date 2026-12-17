// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What can go wrong while looking for, downloading and installing an update.

use std::time::{Duration, SystemTime};

/// GitHub asked this network to wait. Asking again before then only makes the wait longer, so callers hold off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    /// When asking is allowed again.
    pub until: SystemTime,
}

impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.until.duration_since(SystemTime::now()) {
            Ok(wait) => {
                let minutes = wait.as_secs().div_ceil(60).max(1);
                write!(f, "GitHub is limiting requests from this network. Try again in about {minutes} min.")
            }
            Err(_) => write!(f, "GitHub is limiting requests from this network. Try again in a little while."),
        }
    }
}

/// An update step that didn't work.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// GitHub has no such repository or file.
    #[error("GitHub answered 404 Not Found.")]
    NotFound,
    /// GitHub wants this network to wait.
    #[error("{0}")]
    RateLimited(RateLimited),
    /// The address isn't one of the project's GitHub release files.
    #[error("Refusing to download from {0}: only the project's GitHub release files are allowed.")]
    Refused(String),
    /// GitHub answered something else.
    #[error("GitHub answered {0}.")]
    Status(u16),
    /// The network didn't carry it.
    #[error("The network failed: {0}")]
    Network(String),
    /// A file is bigger than its limit.
    #[error("{0} is larger than expected.")]
    TooLarge(String),
    /// A list or file from GitHub that makes no sense.
    #[error("{0}")]
    Unreadable(String),
    /// The checksum list isn't signed by a trusted key.
    #[error("The release's signature does not match a trusted key. It was not installed.")]
    BadSignature,
    /// A downloaded file isn't the one the signed list names.
    #[error("The download of {0} does not match its signed checksum. It was not installed.")]
    ChecksumMismatch(String),
    /// Something the person can act on, in plain words.
    #[error("{0}")]
    Message(String),
    /// The computer's files said no.
    #[error("A file couldn't be read or written: {0}")]
    Io(#[from] std::io::Error),
}

impl Error {
    /// A plain message error.
    pub fn say(text: impl Into<String>) -> Error {
        Error::Message(text.into())
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Error {
        Error::Network(e.without_url().to_string())
    }
}

/// How long a rate limit is respected at most, so a strange answer can't stop checks for long.
pub(crate) const LONGEST_WAIT: Duration = Duration::from_secs(2 * 60 * 60);
