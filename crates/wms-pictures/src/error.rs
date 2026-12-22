// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::io;

/// Why a picture could not be read, made, or kept.
#[derive(Debug, thiserror::Error)]
pub enum PictureError {
    /// The bytes are not a picture this server reads (a JPEG, PNG, WebP or GIF).
    #[error("not a picture")]
    NotAPicture,
    /// The picture is bigger than a picture may be.
    #[error("the picture is too big: at most {0} megapixels")]
    TooManyPixels(u64),
    /// The file or download is larger than the byte limit.
    #[error("the picture is too large")]
    TooLarge,
    /// The decoder could not read it.
    #[error("this picture couldn't be read: {0}")]
    Decode(String),
    /// The encoder could not write it.
    #[error("this picture couldn't be written: {0}")]
    Encode(String),
    /// A name in the cache that is not a plain file name.
    #[error("not an artwork name")]
    BadName,
    /// A web address that may not be fetched.
    #[error("not a web address that may be fetched")]
    BadAddress,
    /// Words for a title poster that are empty or too long.
    #[error("{0}")]
    BadPoster(String),
    /// A file that kept failing and is not tried again for now; holds the last reason.
    #[error("given up for now: {0}")]
    GivenUp(String),
    /// The work failed (FFmpeg, a decoder, the disk); holds the reason, kept so that everyone who waited gets it.
    #[error("{0}")]
    Failed(String),
    /// The disk.
    #[error(transparent)]
    Io(#[from] io::Error),
}
