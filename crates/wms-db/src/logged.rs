// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is logged when the database refuses something (LIB2-150). Never what was asked: SQLite's own message names the
//! table and the column, not the values, and nothing here adds the arguments of a statement.

use rusqlite::ffi;
use tracing::Level;

/// How serious a failure is. Debug is for what isn't a fault: the caller gave up, a row wasn't there, or a unique key
/// the caller checks for on purpose. Warn is for what passes: busy, and constraints no caller expects (usually a row
/// deleted meanwhile). Anything else is an error.
pub fn failure_level(error: &rusqlite::Error) -> Level {
    match error {
        rusqlite::Error::QueryReturnedNoRows | rusqlite::Error::InvalidQuery => Level::DEBUG,
        rusqlite::Error::SqliteFailure(e, _) => match e.code {
            ffi::ErrorCode::OperationInterrupted => Level::DEBUG,
            ffi::ErrorCode::DatabaseBusy | ffi::ErrorCode::DatabaseLocked => Level::WARN,
            ffi::ErrorCode::ConstraintViolation => match e.extended_code.get() {
                ffi::SQLITE_CONSTRAINT_UNIQUE | ffi::SQLITE_CONSTRAINT_PRIMARYKEY => Level::DEBUG,
                _ => Level::WARN,
            },
            _ => Level::ERROR,
        },
        _ => Level::ERROR,
    }
}

/// Logs a failure at the level it deserves, with SQLite's message and nothing else.
pub fn report(error: &rusqlite::Error) {
    let text = error.to_string();
    match failure_level(error) {
        Level::DEBUG => tracing::debug!(target: "database", cat = "server", error = %text, "database error"),
        Level::WARN => tracing::warn!(target: "database", cat = "server", error = %text, "database error"),
        _ => tracing::error!(target: "database", cat = "server", error = %text, "database error"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rusqlite::{Connection, params};

    fn failure(sql: &str, secret: &str) -> rusqlite::Error {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t (a TEXT PRIMARY KEY, b TEXT NOT NULL, c TEXT UNIQUE)").unwrap();
        c.execute("INSERT INTO t VALUES ('first', 'x', 'taken')", []).unwrap();
        c.execute(sql, params![secret]).unwrap_err()
    }

    #[test]
    fn what_was_asked_is_never_in_the_message() {
        let secret = "correct-horse-battery-staple";
        for sql in ["INSERT INTO t VALUES ('first', ?1, 'other')", "INSERT INTO t VALUES ('second', NULL, ?1)"] {
            let error = failure(sql, secret);
            assert!(!error.to_string().contains(secret), "{error}");
        }
    }

    #[test]
    fn levels_by_what_failed() {
        // A key that is already there: a caller checks for it on purpose.
        assert_eq!(failure_level(&failure("INSERT INTO t VALUES ('first', ?1, 'other')", "first")), Level::DEBUG);
        assert_eq!(failure_level(&failure("INSERT INTO t VALUES (?1, 'x', 'taken')", "new")), Level::DEBUG);
        // Nobody expects a NOT NULL to fail.
        assert_eq!(failure_level(&failure("INSERT INTO t VALUES (?1, NULL, 'o')", "new")), Level::WARN);
        assert_eq!(failure_level(&rusqlite::Error::QueryReturnedNoRows), Level::DEBUG);
        let busy = rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_BUSY), None);
        assert_eq!(failure_level(&busy), Level::WARN);
        let interrupted = rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_INTERRUPT), None);
        assert_eq!(failure_level(&interrupted), Level::DEBUG);
        let broken = rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_CORRUPT), None);
        assert_eq!(failure_level(&broken), Level::ERROR);
    }
}
