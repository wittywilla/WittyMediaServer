// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Turns OpenAPI 3.1 documents into Rust: types with validation, server traits with a router, and a typed client.
//!
//! It reads only the part of OpenAPI our contracts use, and refuses anything else by name, so nothing in a
//! contract is ever silently left out of the code.

mod emit;
mod load;
mod model;

pub use emit::{client, server, types};
pub use load::load;
pub use model::{Api, Auth, Constraints, Enum, Field, Object, Operation, Schema, Type};

/// Why a contract can't be turned into code.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A file couldn't be read.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// What went wrong.
        source: std::io::Error,
    },
    /// A file isn't YAML.
    #[error("{path}: {message}")]
    Yaml {
        /// The file.
        path: String,
        /// What the parser said.
        message: String,
    },
    /// The contract is wrong, or uses something the generator doesn't know.
    #[error("{at}: {message}")]
    Contract {
        /// Where in the document.
        at: String,
        /// What's wrong.
        message: String,
    },
    /// rustfmt is missing or refused the code.
    #[error("rustfmt: {0}")]
    Format(String),
}

impl Error {
    pub(crate) fn at(at: impl Into<String>, message: impl Into<String>) -> Self {
        Error::Contract { at: at.into(), message: message.into() }
    }
}
