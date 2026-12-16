// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::fmt;

use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Core, Error, Settings, Viewer, clean_name, events::Change, now};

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
    /// What to call them, when it isn't that.
    pub display_name: Option<String>,
    /// What it is.
    pub role: Role,
    /// When it was made, in seconds since 1970.
    pub created_at: i64,
}

impl Account {
    /// The columns [`Account::read`] takes.
    pub(crate) const COLUMNS: &str = "a.id, a.name, a.role, a.created_at, a.display_name";

    /// How many columns that is.
    pub(crate) const WIDTH: usize = 5;

    pub(crate) fn read(row: &Row<'_>) -> wms_db::rusqlite::Result<Account> {
        let word: String = row.get(2)?;
        // The table allows only known words. If it ever held another, the least allowed is the safe reading.
        let role = Role::ALL.into_iter().find(|r| r.word() == word).unwrap_or(Role::Guest);
        Ok(Account { id: row.get(0)?, name: row.get(1)?, role, created_at: row.get(3)?, display_name: row.get(4)? })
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
        Ok(Account { id: c.last_insert_rowid(), name: self.name, display_name: None, role: self.role, created_at })
    }
}

/// Whether this person looks after accounts with this role. An administrator looks after all of them. An adult looks
/// after kids' accounts, unless the settings say otherwise, or they have limits of their own: they could get around
/// those in an account they control.
fn looks_after(c: &Connection, viewer: &Viewer, role: Role) -> Result<bool, Error> {
    Ok(match viewer.account.role {
        Role::Admin => true,
        Role::Adult => role == Role::Kids && viewer.limits.is_none() && Settings::read(c)?.adults_manage_kids,
        Role::Kids | Role::Guest => false,
    })
}

/// An account this person looks after. Any other answers "not found".
pub(crate) fn looked_after(c: &Connection, viewer: &Viewer, id: i64) -> Result<Account, Error> {
    let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
    let account = c.query_row(&sql, [id], Account::read).optional()?.ok_or(Error::NotFound)?;
    if looks_after(c, viewer, account.role)? { Ok(account) } else { Err(Error::NotFound) }
}

impl Core {
    /// The accounts this person looks after, and their own, by name.
    pub async fn accounts(&self, viewer: &Viewer) -> Result<Vec<Account>, Error> {
        let viewer = viewer.clone();
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {} FROM accounts a ORDER BY a.name_key", Account::COLUMNS);
            let mut accounts: Vec<Account> =
                c.prepare_cached(&sql)?.query_map([], Account::read)?.collect::<Result<_, _>>()?;
            let kids = looks_after(c, &viewer, Role::Kids)?;
            accounts.retain(|a| viewer.is_admin() || a.id == viewer.account.id || (kids && a.role == Role::Kids));
            Ok::<_, Error>(accounts)
        });
        read.await
    }

    /// Adds an account, of a kind this person looks after.
    pub async fn create_account(
        &self,
        viewer: &Viewer,
        name: &str,
        role: Role,
        password: String,
    ) -> Result<Account, Error> {
        let asking = viewer.clone();
        let allowed = self.inner.db.read(move |c| looks_after(c, &asking, role));
        if !allowed.await? {
            return Err(Error::NotAllowed("You can't add an account of this kind."));
        }
        let new = New::check(name, role, self.inner.passwords.hash(password).await?)?;
        let account = self.inner.db.write(move |tx| new.insert(tx)).await?;
        tracing::info!(account = account.id, role = %account.role, by = viewer.account.id, "an account was added");
        self.tell(Change::Accounts);
        Ok(account)
    }

    /// Changes an account's names: one this person looks after, or an adult's own.
    pub async fn update_account(
        &self,
        viewer: &Viewer,
        id: i64,
        name: &str,
        display_name: Option<String>,
    ) -> Result<Account, Error> {
        let name = clean_name(name, "/name")?;
        // An empty one is the same as none.
        let display_name = display_name.filter(|n| !n.trim().is_empty());
        let display_name = display_name.map(|n| clean_name(&n, "/displayName")).transpose()?;
        let viewer = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            let account = if id == viewer.account.id && viewer.account.role.is_adult() {
                viewer.account
            } else {
                looked_after(tx, &viewer, id)?
            };
            let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE name_key = ?1 AND id <> ?2)";
            if tx.query_row(sql, params![name_key(&name), id], |r| r.get(0))? {
                return Err(Error::Conflict("There's already an account with that name."));
            }
            tx.execute(
                "UPDATE accounts SET name = ?1, name_key = ?2, display_name = ?3 WHERE id = ?4",
                params![name, name_key(&name), display_name, id],
            )?;
            Ok(Account { name, display_name, ..account })
        });
        let account = write.await?;
        self.account_changed(id);
        self.tell(Change::Accounts);
        Ok(account)
    }

    /// Deletes an account this person looks after, and everything kept for it. The last administrator stays.
    pub async fn delete_account(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let (asking, by) = (viewer.clone(), viewer.account.id);
        let write = self.inner.db.write(move |tx| {
            let account = looked_after(tx, &asking, id)?;
            let admins: i64 = tx.query_row("SELECT count(*) FROM accounts WHERE role = 'admin'", [], |r| r.get(0))?;
            if account.role == Role::Admin && admins == 1 {
                return Err(Error::Conflict("This is the only administrator, so it can't be deleted."));
            }
            tx.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
            Ok(())
        });
        write.await?;
        tracing::info!(account = id, by, "an account was deleted");
        self.account_changed(id);
        self.tell(Change::Accounts);
        Ok(())
    }
}
