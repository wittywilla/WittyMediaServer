// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::fmt;

use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Core, Error, Limits, Settings, Viewer, clean_name, events::Change, happened::end_sessions, limits, now};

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

    /// Its word, as the contract and the database say it.
    pub fn word(self) -> &'static str {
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
    /// Its picture, as "shape:colour". Without one it shows its first letter.
    pub picture: Option<String>,
    /// Whether it has a password. A kids' or guest account without one signs in with a tap at home.
    pub has_password: bool,
    /// Whether it signs in with a code from an authenticator app as well.
    pub two_factor: bool,
    /// When it was made, in seconds since 1970.
    pub created_at: i64,
}

/// The shapes a picture can have. The apps draw them; no picture is ever uploaded.
pub const SHAPES: [&str; 15] = [
    "star", "heart", "moon", "sun", "bolt", "diamond", "crown", "flower", "music", "planet", "paw", "tree", "rocket",
    "gamepad", "book",
];

/// The colours behind them.
pub const COLOURS: [&str; 8] = ["red", "orange", "yellow", "green", "teal", "blue", "purple", "pink"];

/// Checks a picture: "shape:colour", from the lists.
pub(crate) fn check_picture(picture: Option<String>, field: &str) -> Result<Option<String>, Error> {
    let Some(picture) = picture else { return Ok(None) };
    match picture.split_once(':') {
        Some((shape, colour)) if SHAPES.contains(&shape) && COLOURS.contains(&colour) => Ok(Some(picture)),
        _ => Err(Error::invalid(field, "That isn't one of the pictures an account can have.")),
    }
}

impl Account {
    /// What to call them.
    pub fn shown_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    /// The columns [`Account::read`] takes.
    pub(crate) const COLUMNS: &str =
        "a.id, a.name, a.role, a.created_at, a.display_name, a.picture, a.password_hash <> '', a.totp_on <> 0";

    /// How many columns that is.
    pub(crate) const WIDTH: usize = 8;

    pub(crate) fn read(row: &Row<'_>) -> wms_db::rusqlite::Result<Account> {
        let word: String = row.get(2)?;
        // The table allows only known words. If it ever held another, the least allowed is the safe reading.
        let role = Role::ALL.into_iter().find(|r| r.word() == word).unwrap_or(Role::Guest);
        Ok(Account {
            id: row.get(0)?,
            name: row.get(1)?,
            role,
            created_at: row.get(3)?,
            display_name: row.get(4)?,
            picture: row.get(5)?,
            has_password: row.get(6)?,
            two_factor: row.get(7)?,
        })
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
    /// Empty for none.
    hash: String,
    picture: Option<String>,
}

impl New {
    pub(crate) fn check(name: &str, role: Role, hash: Option<String>, picture: Option<String>) -> Result<New, Error> {
        if hash.is_none() && role.is_adult() {
            return Err(Error::invalid("/password", "An adult's account needs a password."));
        }
        let picture = check_picture(picture, "/picture")?;
        Ok(New { name: clean_name(name, "/name")?, role, hash: hash.unwrap_or_default(), picture })
    }

    pub(crate) fn insert(self, c: &Connection) -> Result<Account, Error> {
        let created_at = now();
        let added = c.execute(
            "INSERT INTO accounts (name, name_key, role, password_hash, picture, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (name_key) DO NOTHING",
            params![self.name, name_key(&self.name), self.role.word(), self.hash, self.picture, created_at],
        )?;
        if added == 0 {
            return Err(Error::Conflict("There's already an account with that name."));
        }
        Ok(Account {
            id: c.last_insert_rowid(),
            name: self.name,
            display_name: None,
            role: self.role,
            picture: self.picture,
            has_password: !self.hash.is_empty(),
            two_factor: false,
            created_at,
        })
    }
}

/// Whether this person looks after accounts with this role. An administrator looks after all of them. An adult looks
/// after kids' accounts, unless the settings say otherwise, or they have limits of their own: they could get around
/// those in an account they control.
fn looks_after(c: &Connection, viewer: &Viewer, role: Role) -> Result<bool, Error> {
    manages(c, viewer.account.role, &viewer.limits, role)
}

/// The same, for an account that isn't signed in here: one with `mine` as its role and `limits` as its limits.
pub(crate) fn manages(c: &Connection, mine: Role, limits: &Limits, role: Role) -> Result<bool, Error> {
    Ok(match mine {
        Role::Admin => true,
        Role::Adult => role == Role::Kids && limits.is_none() && Settings::read(c)?.adults_manage_kids,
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

    /// Every account, by name, for the server's own work, such as answering a module that may know who is here. Never
    /// answer a person with it: what a person asks goes through [`Core::accounts`].
    pub async fn accounts_for_server(&self) -> Result<Vec<Account>, Error> {
        let read = self.inner.db.read(|c| {
            let sql = format!("SELECT {} FROM accounts a ORDER BY a.name_key", Account::COLUMNS);
            let accounts = c.prepare_cached(&sql)?.query_map([], Account::read)?.collect::<Result<_, _>>()?;
            Ok::<_, Error>(accounts)
        });
        read.await
    }

    /// One account and its limits, as they are now, for the server's own work on that person's behalf.
    pub async fn account_for_server(&self, id: i64) -> Result<(Account, Limits), Error> {
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
            let account = c.query_row(&sql, [id], Account::read).optional()?.ok_or(Error::NotFound)?;
            let limits = limits::read(c, &account)?;
            Ok::<_, Error>((account, limits))
        });
        read.await
    }

    /// Adds an account, of a kind this person looks after. Kids and guests may have no password: they sign in with a
    /// tap at home.
    pub async fn create_account(
        &self,
        viewer: &Viewer,
        name: &str,
        role: Role,
        password: Option<String>,
        picture: Option<String>,
    ) -> Result<Account, Error> {
        let asking = viewer.clone();
        let allowed = self.inner.db.read(move |c| looks_after(c, &asking, role));
        if !allowed.await? {
            return Err(Error::NotAllowed("You can't add an account of this kind."));
        }
        if role == Role::Admin {
            viewer.confirmed()?;
        }
        let hash = match password {
            Some(password) => Some(self.inner.passwords.hash(password).await?),
            None => None,
        };
        let new = New::check(name, role, hash, picture)?;
        let account = self.inner.db.write(move |tx| new.insert(tx)).await?;
        tracing::info!(account = account.id, role = %account.role, by = viewer.account.id, "an account was added");
        self.tell(Change::Accounts);
        Ok(account)
    }

    /// Changes an account's names and picture: one this person looks after, or an adult's own.
    pub async fn update_account(
        &self,
        viewer: &Viewer,
        id: i64,
        name: &str,
        display_name: Option<String>,
        picture: Option<String>,
    ) -> Result<Account, Error> {
        let name = clean_name(name, "/name")?;
        let picture = check_picture(picture, "/picture")?;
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
                "UPDATE accounts SET name = ?1, name_key = ?2, display_name = ?3, picture = ?4 WHERE id = ?5",
                params![name, name_key(&name), display_name, picture, id],
            )?;
            Ok(Account { name, display_name, picture, ..account })
        });
        let account = write.await?;
        self.account_changed(id);
        self.tell(Change::Accounts);
        Ok(account)
    }

    /// Chooses the picture of the account that's signed in. Anyone may choose their own, kids too.
    pub async fn set_my_picture(&self, viewer: &Viewer, picture: Option<String>) -> Result<Account, Error> {
        let picture = check_picture(picture, "/picture")?;
        let account = viewer.account.clone();
        let id = account.id;
        let write = self.inner.db.write(move |tx| {
            tx.execute("UPDATE accounts SET picture = ?1 WHERE id = ?2", params![picture, id])?;
            Ok::<_, Error>(Account { picture, ..account })
        });
        let account = write.await?;
        self.account_changed(id);
        self.tell(Change::Accounts);
        Ok(account)
    }

    /// Takes the password away from a kids' or guest account this person looks after, so that it signs in with a tap
    /// at home and not at all away from it. Its devices stay signed in.
    pub async fn remove_password(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let asking = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            let account = looked_after(tx, &asking, id)?;
            if account.role.is_adult() {
                return Err(Error::Conflict("An adult's account needs a password."));
            }
            tx.execute("UPDATE accounts SET password_hash = '' WHERE id = ?1", [id])?;
            Ok(())
        });
        write.await?;
        tracing::info!(account = id, by = viewer.account.id, "a password was taken away");
        self.account_changed(id);
        self.tell(Change::Accounts);
        Ok(())
    }

    /// Deletes an account this person looks after, and everything kept for it. The last administrator stays. Deleting
    /// an administrator takes a confirmed session.
    pub async fn delete_account(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let (asking, by) = (viewer.clone(), viewer.account.id);
        let write = self.inner.db.write(move |tx| {
            let account = looked_after(tx, &asking, id)?;
            let admins: i64 = tx.query_row("SELECT count(*) FROM accounts WHERE role = 'admin'", [], |r| r.get(0))?;
            if account.role == Role::Admin && admins == 1 {
                return Err(Error::Conflict("This is the only administrator, so it can't be deleted."));
            }
            if account.role == Role::Admin {
                asking.confirmed()?;
            }
            let ended = end_sessions(tx, "account_id = ?1", [id])?;
            tx.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
            crate::prefs::forget(tx, id)?;
            Ok(ended)
        });
        let ended = write.await?;
        tracing::info!(account = id, by, "an account was deleted");
        self.account_changed(id);
        self.sessions_ended(&ended);
        self.tell(Change::Accounts);
        self.happened(crate::Happened::AccountDeleted(id));
        Ok(())
    }
}
