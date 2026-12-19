// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files sent for a page's upload action, kept until the action's command takes them, or for an hour.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tempfile::{NamedTempFile, TempDir};

/// How long a file waits for its command.
pub(crate) const KEPT: Duration = Duration::from_secs(3600);
/// How many files one account can have waiting.
const PER_ACCOUNT: usize = 4;
/// How many files can wait in all.
const IN_ALL: usize = 64;

/// The files waiting, each under a ticket that only its account can take it with.
#[derive(Debug, Clone, Default)]
pub(crate) struct Uploads(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    /// Made when the first file comes, in the system's place for temporary files, and gone with the server.
    dir: Option<TempDir>,
    waiting: HashMap<String, Waiting>,
}

#[derive(Debug)]
struct Waiting {
    account: i64,
    op: String,
    file: NamedTempFile,
    until: Instant,
}

/// A file a command took: it's deleted when this is dropped.
#[derive(Debug)]
pub(crate) struct Taken {
    file: NamedTempFile,
    pub size: u64,
}

impl Taken {
    pub fn path(&self) -> &Path {
        self.file.path()
    }
}

/// Why a file can't be kept.
#[derive(Debug)]
pub(crate) enum Refused {
    /// This account already has as many waiting as it may.
    TooMany,
    Io(std::io::Error),
}

impl Uploads {
    /// A new empty file to write an upload into, in the uploads folder. Old files go first, and an account with
    /// too many waiting is refused.
    pub fn file(&self, account: i64) -> Result<NamedTempFile, Refused> {
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        s.waiting.retain(|_, w| w.until > now);
        if s.waiting.values().filter(|w| w.account == account).count() >= PER_ACCOUNT || s.waiting.len() >= IN_ALL {
            return Err(Refused::TooMany);
        }
        if s.dir.is_none() {
            s.dir = Some(tempfile::Builder::new().prefix("wms-uploads-").tempdir().map_err(Refused::Io)?);
        }
        let dir: PathBuf = s.dir.as_ref().map(|d| d.path().to_owned()).unwrap_or_default();
        drop(s);
        NamedTempFile::new_in(dir).map_err(Refused::Io)
    }

    /// Keeps a written file for its command, and answers its ticket.
    pub fn keep(&self, account: i64, op: &str, file: NamedTempFile) -> Result<String, Refused> {
        let ticket = wms_core::random_token(24).map_err(|e| Refused::Io(std::io::Error::other(e.to_string())))?;
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if s.waiting.values().filter(|w| w.account == account).count() >= PER_ACCOUNT {
            return Err(Refused::TooMany);
        }
        let waiting = Waiting { account, op: op.to_owned(), file, until: Instant::now() + KEPT };
        s.waiting.insert(ticket.clone(), waiting);
        Ok(ticket)
    }

    /// Takes a waiting file, once: only for the account that sent it, and only for the command it was sent for.
    pub fn take(&self, account: i64, op: &str, ticket: &str) -> Option<Taken> {
        let mut s = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let fits =
            s.waiting.get(ticket).is_some_and(|w| w.account == account && w.op == op && w.until > Instant::now());
        if !fits {
            return None;
        }
        let w = s.waiting.remove(ticket)?;
        let size = w.file.as_file().metadata().map_or(0, |m| m.len());
        Some(Taken { file: w.file, size })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_file_is_taken_once_by_its_account_for_its_command() {
        let uploads = Uploads::default();
        let mut file = uploads.file(1).unwrap();
        file.write_all(b"hello").unwrap();
        let path = file.path().to_owned();
        let ticket = uploads.keep(1, "backup.restore", file).unwrap();
        assert!(uploads.take(2, "backup.restore", &ticket).is_none(), "another account can't");
        assert!(uploads.take(1, "other.op", &ticket).is_none(), "another command can't");
        let taken = uploads.take(1, "backup.restore", &ticket).unwrap();
        assert_eq!(taken.size, 5);
        assert!(uploads.take(1, "backup.restore", &ticket).is_none(), "only once");
        drop(taken);
        assert!(!path.exists(), "the file goes when its command is done with it");
    }

    #[test]
    fn an_account_has_only_a_few_waiting() {
        let uploads = Uploads::default();
        for _ in 0..PER_ACCOUNT {
            let file = uploads.file(1).unwrap();
            uploads.keep(1, "x", file).unwrap();
        }
        assert!(matches!(uploads.file(1), Err(Refused::TooMany)));
        assert!(uploads.file(2).is_ok());
    }
}
