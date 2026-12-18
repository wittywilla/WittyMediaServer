// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Errors of the metadata sources.

/// What can go wrong when asking a metadata service. No message here ever holds a key or the
/// address a request went to: addresses carry keys, and errors end up in logs.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The service has no such title (or the id isn't one).
    #[error("not found")]
    NotFound,
    /// A key or setting the source needs is missing.
    #[error("{0} isn't available here: add its key or turn it on in Settings, Metadata agents")]
    NotAvailable(String),
    /// The service answered with a status that isn't success.
    #[error("{source_name}: answered {status}{detail}")]
    Status {
        /// Which service.
        source_name: &'static str,
        /// The HTTP status.
        status: u16,
        /// A short, cleaned piece of what it said, with a leading ": " or nothing.
        detail: String,
    },
    /// The request could not be made (network, refused address, timeout, too big).
    #[error("{0}")]
    Fetch(#[from] crate::fetch::FetchError),
    /// The answer was not what the service documents.
    #[error("{source_name}: the answer could not be read")]
    Parse {
        /// Which service.
        source_name: &'static str,
    },
    /// Something asked for isn't allowed (consent not given, bad input).
    #[error("{0}")]
    Refused(String),
}

/// A result of this crate.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Whether this is only "no such title", which is an answer, not a failure.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Error::NotFound)
    }
}
