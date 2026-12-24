// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files beside media: NFO files (read and written, LIB-054 to LIB-056), `.wittyinfo` files (LIB-057), sidecar JSON
//! (LIB-058), pictures found by name (LIB-059) and the limits all of it is read within (LIB-060). Also what the
//! library needs to read people from NFO files and file tags (LIB-122), the pure checks of library health (LIB-125)
//! and the rule for forgetting what was downloaded (LIB-126). Nothing here has a database: readers and writers over
//! files and bytes, and the types a library stores.

pub mod clean;
pub mod forget;
pub mod grid;
pub mod health;
pub mod json;
pub mod loudness;
pub mod nfo;
pub mod nfo_write;
pub mod people;
pub mod pictures;
pub mod wittyinfo;
pub mod wittyinfo_check;
pub mod wittyinfo_edit;
pub mod xml;

use std::fmt;

use serde::{Deserialize, Serialize};

/// How bad a problem is. An error means the file is skipped; a warning means something in it was left out or changed,
/// and the rest is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The file is skipped. Sorts first.
    Error,
    /// Something was left out.
    Warning,
}

/// Something wrong with a file, in words, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// The file, from the folder it was found in.
    pub file: String,
    /// The line, from 1; 0 when it is about the whole file.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub line: usize,
    /// The field it is about.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub field: String,
    /// What is wrong.
    pub msg: String,
    /// How bad.
    pub severity: Severity,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Problem {
    /// A problem that stops a file being used.
    pub fn error(file: &str, line: usize, field: &str, msg: impl Into<String>) -> Problem {
        Problem { file: file.into(), line, field: field.into(), msg: msg.into(), severity: Severity::Error }
    }
    /// A problem that only leaves something out.
    pub fn warning(file: &str, line: usize, field: &str, msg: impl Into<String>) -> Problem {
        Problem { file: file.into(), line, field: field.into(), msg: msg.into(), severity: Severity::Warning }
    }
}

impl fmt::Display for Problem {
    /// How the command line shows it: file:line: what.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "{}:{}: {}", self.file, self.line, self.msg)
        } else {
            write!(f, "{}: {}", self.file, self.msg)
        }
    }
}

/// Whether any of these stops a file being used.
pub fn has_errors(ps: &[Problem]) -> bool {
    ps.iter().any(|p| p.severity == Severity::Error)
}

/// Puts the worst first, then by file and line.
pub fn sort_problems(ps: &mut [Problem]) {
    ps.sort_by(|a, b| (a.severity, &a.file, a.line).cmp(&(b.severity, &b.file, b.line)));
}

/// The largest NFO read.
pub const MAX_NFO: u64 = 1 << 20;
/// The largest JSON file beside a title read (a title's own details).
pub const MAX_JSON: u64 = 256 << 10;
/// The largest picture read.
pub const MAX_PICTURE: u64 = 20 << 20;

/// Why a file beside the media couldn't be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// It isn't there.
    #[error("it isn't there")]
    Missing,
    /// A folder, device or other thing that isn't a file.
    #[error("not a file")]
    NotAFile,
    /// Over the limit.
    #[error("it's too big: the limit is {0}")]
    TooBig(String),
    /// Any other failure.
    #[error("{0}")]
    Io(String),
}

/// A size in the words a person uses.
pub fn size_words(n: u64) -> String {
    if n >= 1 << 20 { format!("{} MB", n >> 20) } else { format!("{} KB", n >> 10) }
}

/// Reads a file that sits beside media, where a link may be an ordinary part of someone's folders: size limited, and
/// only an ordinary file in the end. Never reads more than `max` bytes.
pub fn read_sidecar(path: &std::path::Path, max: u64) -> Result<Vec<u8>, ReadError> {
    use std::io::Read;
    let st = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => ReadError::Missing,
        _ => ReadError::Io(e.to_string()),
    })?;
    if !st.is_file() {
        return Err(ReadError::NotAFile);
    }
    if st.len() > max {
        return Err(ReadError::TooBig(size_words(max)));
    }
    let f = std::fs::File::open(path).map_err(|e| ReadError::Io(e.to_string()))?;
    let mut b = Vec::new();
    f.take(max + 1).read_to_end(&mut b).map_err(|e| ReadError::Io(e.to_string()))?;
    if b.len() as u64 > max {
        return Err(ReadError::TooBig(size_words(max)));
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_sort_and_print() {
        let mut ps = vec![
            Problem::warning("b.json", 3, "", "w"),
            Problem::error("z.json", 9, "", "e"),
            Problem::error("a.json", 2, "", "e"),
        ];
        sort_problems(&mut ps);
        assert_eq!(ps[0].to_string(), "a.json:2: e");
        assert_eq!(ps[2].severity, Severity::Warning);
        assert!(has_errors(&ps));
        assert_eq!(Problem::error("x", 0, "", "m").to_string(), "x: m");
    }

    #[test]
    fn sidecars_are_size_limited() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.nfo");
        std::fs::write(&p, vec![b'x'; 2000]).unwrap();
        assert!(matches!(read_sidecar(&p, 1000), Err(ReadError::TooBig(_))));
        assert_eq!(read_sidecar(&p, 2000).unwrap().len(), 2000);
        assert!(matches!(read_sidecar(&d.path().join("none"), 10), Err(ReadError::Missing)));
        assert!(matches!(read_sidecar(d.path(), 10), Err(ReadError::NotAFile)));
    }
}
