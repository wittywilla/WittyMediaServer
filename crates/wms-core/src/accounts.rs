// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::fmt;

use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Core, Error, clean_name, now};

/// What an account is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Runs the server.
    Admin,
    /// No limits of its own.
    Adult,
    /// A limited profile for children.
    Kids,
    /// A limited profile for visitors.
    Guest,
}

impl Role {
    const ALL: [Role; 4] = [Role::Admin, Role::Adult, Role::Kids, Role::Guest];

    fn word(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Adult => "adult",
            Role::Kids => "kids",
            Role::Guest => "guest",
        }
    }

    /// Whether this is an adult or an administrator.
    pub fn is_adult(self) -> bool {
        matches!(self, Role::Admin | Role::Adult)
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// Someone who can sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Its number, never given to another account.
    pub id: i64,
    /// The name it signs in with.
    pub name: String,
    /// What it is.
    pub role: Role,
    /// When it was made, in seconds since 1970.
    pub created_at: i64,
}

impl Account {
    /// The columns [`Account::read`] takes.
    pub(crate) const COLUMNS: &str = "a.id, a.name, a.role, a.created_at";

    pub(crate) fn read(row: &Row<'_>) -> wms_db::rusqlite::Result<Account> {
        let word: String = row.get(2)?;
        // The table allows only known words. If it ever held another, the least allowed is the safe reading.
        let role = Role::ALL.into_iter().find(|r| r.word() == word).unwrap_or(Role::Guest);
        Ok(Account { id: row.get(0)?, name: row.get(1)?, role, created_at: row.get(3)? })
    }
}

/// What makes two names the same.
pub(crate) fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Whether there are no accounts.
pub(crate) fn none(c: &Connection) -> wms_db::rusqlite::Result<bool> {
    c.query_row("SELECT NOT EXISTS (SELECT 1 FROM accounts)", [], |r| r.get(0))
}

/// An account that's ready to be added.
pub(crate) struct New {
    name: String,
    role: Role,
    hash: String,
}

impl New {
    pub(crate) fn check(name: &str, role: Role, hash: String) -> Result<New, Error> {
        Ok(New { name: clean_name(name, "/name")?, role, hash })
    }

    pub(crate) fn insert(self, c: &Connection) -> Result<Account, Error> {
        let created_at = now();
        let added = c.execute(
            "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (name_key) DO NOTHING",
            params![self.name, name_key(&self.name), self.role.word(), self.hash, created_at],
        )?;
        if added == 0 {
            return Err(Error::Conflict("There's already an account with that name."));
        }
        Ok(Account { id: c.last_insert_rowid(), name: self.name, role: self.role, created_at })
    }
}

impl Core {
    /// Every account, by name.
    pub async fn accounts(&self) -> Result<Vec<Account>, Error> {
        let read = self.inner.db.read(|c| {
            let mut query =
                c.prepare_cached(&format!("SELECT {} FROM accounts a ORDER BY a.name_key", Account::COLUMNS))?;
            let rows = query.query_map([], Account::read)?;
            Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
        });
        read.await
    }

    /// Adds an account.
    pub async fn create_account(&self, name: &str, role: Role, password: String) -> Result<Account, Error> {
        let new = New::check(name, role, self.inner.passwords.hash(password).await?)?;
        let account = self.inner.db.write(move |tx| new.insert(tx)).await?;
        tracing::info!(account = account.id, role = %account.role, "an account was added");
        Ok(account)
    }

    /// Deletes an account and everything kept for it. The last administrator stays.
    pub async fn delete_account(&self, id: i64) -> Result<(), Error> {
        let write = self.inner.db.write(move |tx| {
            let role: Option<String> =
                tx.query_row("SELECT role FROM accounts WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            let role = role.ok_or(Error::NotFound)?;
            let admins: i64 = tx.query_row("SELECT count(*) FROM accounts WHERE role = 'admin'", [], |r| r.get(0))?;
            if role == Role::Admin.word() && admins == 1 {
                return Err(Error::Conflict("This is the only administrator, so it can't be deleted."));
            }
            tx.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
            Ok(())
        });
        write.await?;
        tracing::info!(account = id, "an account was deleted");
        Ok(())
    }
}
