// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::io;

/// Why a request failed. The messages are plain words a person can act on.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The address is not one this client can use (no scheme or host).
    #[error("The address isn't usable: {0}")]
    BadAddress(String),
    /// The other side didn't answer in time.
    #[error("The other side took too long to answer.")]
    Timeout,
    /// The body is larger than the caller allowed.
    #[error("The answer is larger than allowed.")]
    TooLarge,
    /// A redirect was refused: the caller's rule said no, or there were too many.
    #[error("A redirect was refused.")]
    RedirectRefused,
    /// The certificate setup could not be made.
    #[error("The certificates could not be set up: {0}")]
    Tls(String),
    /// Anything else on the way: connecting, the secure handshake, reading.
    #[error("The connection failed: {0}")]
    Network(String),
}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Error {
        match e {
            ureq::Error::Timeout(_) => Error::Timeout,
            ureq::Error::BadUri(u) => Error::BadAddress(u),
            ureq::Error::Io(e) if e.kind() == io::ErrorKind::TimedOut => Error::Timeout,
            other => Error::Network(other.to_string()),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        if e.get_ref().is_some_and(|inner| inner.is::<LimitReached>()) {
            Error::TooLarge
        } else if e.kind() == io::ErrorKind::TimedOut {
            Error::Timeout
        } else {
            Error::Network(e.to_string())
        }
    }
}

/// The marker inside the I/O error a limited body raises past its limit.
#[derive(Debug)]
pub(crate) struct LimitReached;

impl std::fmt::Display for LimitReached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the body is larger than allowed")
    }
}

impl std::error::Error for LimitReached {}
