// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The contract's limits on values, checked the same way by the server and by apps.

/// A value the contract doesn't allow.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{pointer} {message}")]
pub struct Invalid {
    /// Which value, as a JSON Pointer.
    pub pointer: String,
    /// What's wrong with it, to follow its name: "must be at least 8 characters".
    pub message: String,
}

impl Invalid {
    /// A value at `pointer` that's wrong.
    pub fn new(pointer: &str, message: impl Into<String>) -> Self {
        Invalid { pointer: pointer.into(), message: message.into() }
    }
}

/// A value with limits from the contract.
pub trait Validate {
    /// Checks the value, which is at the JSON Pointer `at`.
    fn validate(&self, at: &str) -> Result<(), Invalid>;
}

/// Text of a length, counted in characters.
pub fn length(value: &str, min: Option<u64>, max: Option<u64>, at: &str) -> Result<(), Invalid> {
    bounds(value.chars().count() as u64, min, max, "characters", at)
}

/// A list of a length.
pub fn count(len: usize, min: Option<u64>, max: Option<u64>, at: &str) -> Result<(), Invalid> {
    bounds(len as u64, min, max, "entries", at)
}

/// A number in a range.
pub fn range(value: i64, min: Option<i64>, max: Option<i64>, at: &str) -> Result<(), Invalid> {
    match (min, max) {
        (Some(min), _) if value < min => Err(Invalid::new(at, format!("must be at least {min}"))),
        (_, Some(max)) if value > max => Err(Invalid::new(at, format!("must be at most {max}"))),
        _ => Ok(()),
    }
}

fn bounds(len: u64, min: Option<u64>, max: Option<u64>, unit: &str, at: &str) -> Result<(), Invalid> {
    match (min, max) {
        (Some(1), _) if len == 0 => Err(Invalid::new(at, "can't be empty")),
        (Some(min), _) if len < min => Err(Invalid::new(at, format!("must be at least {min} {unit}"))),
        (_, Some(max)) if len > max => Err(Invalid::new(at, format!("must be at most {max} {unit}"))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use crate::{Validate, types::*};

    #[test]
    fn limits_name_the_value() {
        let library =
            LibraryInput { name: "Films".into(), kind: LibraryKind::Movies, folders: vec!["/a".into(), String::new()] };
        let wrong = library.validate("").expect_err("an empty folder");
        assert_eq!((wrong.pointer.as_str(), wrong.message.as_str()), ("/folders/1", "can't be empty"));
    }

    #[test]
    fn values_from_a_newer_server_are_read_but_never_sent() {
        let kind: LibraryKind = serde_json::from_str("\"holograms\"").expect("read");
        assert_eq!(kind, LibraryKind::Unknown);
        assert!(kind.validate("/kind").is_err());
    }
}
