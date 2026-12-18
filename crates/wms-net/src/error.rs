// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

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
    /// The address is one this client was told not to connect to.
    #[error("Refusing to connect: not an address this client may reach.")]
    AddressRefused,
    /// The certificate setup could not be made.
    #[error("The certificates could not be set up: {0}")]
    Tls(String),
    /// The proxy refused or failed.
    #[error("The proxy said no: {0}")]
    Proxy(String),
    /// Anything else on the way: connecting, the secure handshake, reading.
    #[error("The connection failed: {0}")]
    Network(String),
}
