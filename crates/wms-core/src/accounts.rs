// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::fmt;

use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    Core, Error, Limits, Settings, Turn, Viewer, clean_name_within, events::Change, happened::end_sessions, limits, now,
};

/// The longest name an account signs in with, in characters.
pub const MAX_ACCOUNT_NAME: usize = 40;

/// The longest display name, in characters.
pub const MAX_DISPLAY_NAME: usize = 60;

/// The most the apps may keep of an account's interface choices, in bytes.
const MAX_UI: usize = 16 * 1024;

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

    /// The role a word in the database means. The table allows only known words. If it ever held another, the least
    /// allowed is the safe reading.
    pub(crate) fn kept(word: &str) -> Role {
        Role::ALL.into_iter().find(|r| r.word() == word).unwrap_or(Role::Guest)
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
    /// Whether the corner of the screen shows the name it signs in with, and not its display name.
    pub show_username: bool,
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
    pub(crate) const COLUMNS: &str = "a.id, a.name, a.role, a.created_at, a.display_name, a.picture, a.password_hash <> '', a.totp_on <> 0, a.show_username <> 0";

    /// How many columns that is.
    pub(crate) const WIDTH: usize = 9;

    pub(crate) fn read(row: &Row<'_>) -> wms_db::rusqlite::Result<Account> {
        let word: String = row.get(2)?;
        let role = Role::kept(&word);
        Ok(Account {
            id: row.get(0)?,
            name: row.get(1)?,
            role,
            created_at: row.get(3)?,
            display_name: row.get(4)?,
            picture: row.get(5)?,
            has_password: row.get(6)?,
            two_factor: row.get(7)?,
            show_username: row.get(8)?,
        })
    }
}

/// The fewest characters a password may have: an adult's protects everything, a child's or a guest's is a PIN that keeps
/// siblings apart.
pub fn minimum_password(role: Role) -> usize {
    if role.is_adult() { 8 } else { 4 }
}

/// Checks a new password against the least its account may have. `field` says where it was given.
pub(crate) fn check_password(role: Role, password: &str, field: &str) -> Result<(), Error> {
    if password.chars().count() >= minimum_password(role) {
        return Ok(());
    }
    let words = if role.is_adult() {
        "The password needs at least 8 characters."
    } else {
        "The password or PIN needs at least 4 characters."
    };
    Err(Error::invalid(field, words))
}

/// Passwords that are long enough and still first on every guessing list.
const COMMON: &[&str] = &[
    "password",
    "password1",
    "password12",
    "password123",
    "passw0rd",
    "1234567890",
    "0123456789",
    "0987654321",
    "12345678910",
    "123456789012",
    "1q2w3e4r5t",
    "qwertyuiop",
    "qwerty12345",
    "qwerty123456",
    "letmein123",
    "administrator",
    "admin12345",
    "admin123456",
    "iloveyou12",
    "welcome123",
    "welcome1234",
    "changeme12",
    "changeme123",
    "football12",
    "baseball12",
    "superman12",
    "dragon1234",
    "sunshine12",
    "trustno123",
    "starwars12",
    "mediaserver",
    "wittymedia",
    "wittymediaserver",
];

/// Whether a password would fall quickly to guessing over the internet. Deliberately simple: short, a common one, one
/// built on the account's name, all digits, or nearly the same character over and over.
pub fn is_weak_password(name: &str, password: &str) -> bool {
    if password.chars().count() < 10 {
        return true;
    }
    let p = password.to_lowercase();
    if COMMON.contains(&p.as_str()) {
        return true;
    }
    let n = name.trim().to_lowercase();
    if !n.is_empty() && p.contains(&n) && p.len().saturating_sub(n.len()) < 6 {
        return true;
    }
    let distinct: std::collections::BTreeSet<char> = p.chars().collect();
    p.chars().all(|c| c.is_ascii_digit()) || distinct.len() <= 3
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
    /// Whether the password is weak, when there is one.
    weak: Option<bool>,
}

impl New {
    pub(crate) fn check(name: &str, role: Role, hash: Option<String>, picture: Option<String>) -> Result<New, Error> {
        if hash.is_none() && role.is_adult() {
            return Err(Error::invalid("/password", "An adult's account needs a password."));
        }
        let picture = check_picture(picture, "/picture")?;
        let name = clean_name_within(name, "/name", MAX_ACCOUNT_NAME)?;
        Ok(New { name, role, hash: hash.unwrap_or_default(), picture, weak: None })
    }

    /// Notes how strong the password is, as judged while it was in hand.
    pub(crate) fn weak(self, weak: Option<bool>) -> New {
        New { weak, ..self }
    }

    pub(crate) fn insert(self, c: &Connection) -> Result<Account, Error> {
        let created_at = now();
        let added = c.execute(
            "INSERT INTO accounts (name, name_key, role, password_hash, picture, created_at, password_weak)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (name_key) DO NOTHING",
            params![self.name, name_key(&self.name), self.role.word(), self.hash, self.picture, created_at, self.weak],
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
            show_username: false,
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

/// An account, whoever asks.
fn by_id(c: &Connection, id: i64) -> Result<Account, Error> {
    let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
    c.query_row(&sql, [id], Account::read).optional()?.ok_or(Error::NotFound)
}

/// An account this person looks after. Any other answers "not found".
pub(crate) fn looked_after(c: &Connection, viewer: &Viewer, id: i64) -> Result<Account, Error> {
    let account = by_id(c, id)?;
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

    /// Whether this person may add accounts of a kind.
    pub async fn may_add(&self, viewer: &Viewer, role: Role) -> Result<bool, Error> {
        let asking = viewer.clone();
        self.inner.db.read(move |c| looks_after(c, &asking, role)).await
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
        if !self.may_add(viewer, role).await? {
            return Err(Error::NotAllowed("You can't add an account of this kind."));
        }
        if role == Role::Admin {
            viewer.confirmed()?;
        }
        let mut weak = None;
        let hash = match password {
            Some(password) => {
                check_password(role, &password, "/password")?;
                weak = Some(is_weak_password(name, &password));
                Some(self.inner.passwords.hash(Turn::SignedIn, password).await?)
            }
            None => None,
        };
        let new = New::check(name, role, hash, picture)?.weak(weak);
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
        show_username: Option<bool>,
    ) -> Result<Account, Error> {
        let name = clean_name_within(name, "/name", MAX_ACCOUNT_NAME)?;
        let picture = check_picture(picture, "/picture")?;
        // An empty one is the same as none.
        let display_name = display_name.filter(|n| !n.trim().is_empty());
        let display_name = display_name.map(|n| clean_name_within(&n, "/displayName", MAX_DISPLAY_NAME)).transpose()?;
        let viewer = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            // Whoever looks after the account may change anything. Anyone else changes only their own look, when their
            // limits allow it, and the name they sign in with only when they're grown up: kids and guests keep the
            // name they were given.
            let account = match looked_after(tx, &viewer, id) {
                Ok(account) => account,
                Err(Error::NotFound) if id == viewer.account.id => {
                    let mine = viewer.account.clone();
                    if !viewer.limits.can(crate::Feature::EditProfile) {
                        return Err(Error::NotAllowed("Your limits don't let you change your own name or picture."));
                    }
                    if !mine.role.is_adult() && mine.name != name {
                        return Err(Error::NotAllowed(
                            "The names of this profile are looked after by the adults of this server.",
                        ));
                    }
                    mine
                }
                Err(other) => return Err(other),
            };
            let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE name_key = ?1 AND id <> ?2)";
            if tx.query_row(sql, params![name_key(&name), id], |r| r.get(0))? {
                return Err(Error::Conflict("There's already an account with that name."));
            }
            tx.execute(
                "UPDATE accounts SET name = ?1, name_key = ?2, display_name = ?3, picture = ?4,
                    show_username = coalesce(?5, show_username) WHERE id = ?6",
                params![name, name_key(&name), display_name, picture, show_username, id],
            )?;
            let show_username = show_username.unwrap_or(account.show_username);
            Ok(Account { name, display_name, picture, show_username, ..account })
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

    /// Chooses what the corner of the screen shows for the account that's signed in: its display name, or the name it
    /// signs in with. Anyone may choose for themselves, kids too.
    pub async fn set_my_corner(&self, viewer: &Viewer, show_username: bool) -> Result<Account, Error> {
        let account = viewer.account.clone();
        let id = account.id;
        let write = self.inner.db.write(move |tx| {
            tx.execute("UPDATE accounts SET show_username = ?1 WHERE id = ?2", params![show_username, id])?;
            Ok::<_, Error>(Account { show_username, ..account })
        });
        let account = write.await?;
        self.account_changed(id);
        self.tell(Change::Accounts);
        Ok(account)
    }

    /// What the apps keep of the signed-in account's interface choices: one JSON object, empty until they keep
    /// something.
    pub async fn my_ui(&self, viewer: &Viewer) -> Result<serde_json::Map<String, serde_json::Value>, Error> {
        let id = viewer.account.id;
        let read = self.inner.db.read(move |c| {
            Ok::<String, Error>(c.query_row("SELECT ui FROM accounts WHERE id = ?1", [id], |r| r.get(0))?)
        });
        Ok(serde_json::from_str(&read.await?).unwrap_or_default())
    }

    /// Keeps the apps' interface choices for the signed-in account in place of what was kept. The server doesn't read
    /// them, except that the keys it writes through operations of their own (`sdui`, `modules`, `themePersonal` and `preferences`)
    /// are left as they are, so an app writing back what it read a moment ago can't undo what another device just
    /// saved there, or set them unchecked. Says what is kept now.
    pub async fn set_my_ui(
        &self,
        viewer: &Viewer,
        mut ui: serde_json::Map<String, serde_json::Value>,
    ) -> Result<serde_json::Map<String, serde_json::Value>, Error> {
        const OWNED: [&str; 4] = ["sdui", "modules", "themePersonal", crate::preferences::KEY];
        let too_big = || Error::invalid("/document", "That is more than 16 KB.");
        for key in OWNED {
            ui.remove(key);
        }
        if serde_json::to_string(&ui).map_err(|_| too_big())?.len() > MAX_UI {
            return Err(too_big());
        }
        let id = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            let kept: String = tx.query_row("SELECT ui FROM accounts WHERE id = ?1", [id], |r| r.get(0))?;
            let mut kept: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&kept).unwrap_or_default();
            for key in OWNED {
                if let Some(own) = kept.remove(key) {
                    ui.insert(key.into(), own);
                }
            }
            let text = serde_json::to_string(&ui).map_err(|e| Error::Kept(e.to_string()))?;
            tx.execute("UPDATE accounts SET ui = ?1 WHERE id = ?2", params![text, id])?;
            Ok::<_, Error>(ui)
        });
        let ui = write.await?;
        self.account_changed(id);
        Ok(ui)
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
            tx.execute("UPDATE accounts SET password_hash = '', password_weak = NULL WHERE id = ?1", [id])?;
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

/// An account as the command line lists it, for someone who can't sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recoverable {
    /// The name it signs in with.
    pub name: String,
    /// What it is.
    pub role: Role,
    /// Whether it signs in with a code as well.
    pub two_factor: bool,
}

/// Every account, administrators first. For `reset-password --list`, on the server's own computer. It works on the
/// database alone, so it never starts anything a running server would notice.
pub async fn recoverable_accounts(db: &wms_db::Db) -> Result<Vec<Recoverable>, Error> {
    let read = db.read(|c| {
        let sql = format!("SELECT {} FROM accounts a ORDER BY a.role <> 'admin', a.name_key", Account::COLUMNS);
        let accounts: Vec<Account> = c.prepare(&sql)?.query_map([], Account::read)?.collect::<Result<_, _>>()?;
        Ok::<_, Error>(accounts)
    });
    let accounts = read.await?;
    Ok(accounts.into_iter().map(|a| Recoverable { name: a.name, role: a.role, two_factor: a.two_factor }).collect())
}

/// Gives an account a new password and signs it out everywhere, in one step, so that whoever had the old password or
/// a device loses it too. Its two-factor sign-in stays as it was. For `reset-password`, on the server's own computer:
/// no request can reach this. Says whether the new password would be easy to guess.
pub async fn recover_password(db: &wms_db::Db, name: &str, password: String) -> Result<(Recoverable, bool), Error> {
    let key = name_key(name);
    let read = db.read(move |c| {
        let sql = format!("SELECT {} FROM accounts a WHERE a.name_key = ?1", Account::COLUMNS);
        Ok::<_, Error>(c.query_row(&sql, [key], Account::read).optional()?)
    });
    let account = read.await?.ok_or(Error::NotFound)?;
    check_password(account.role, &password, "/password")?;
    let weak = is_weak_password(&account.name, &password);
    let hash = crate::password::Passwords::new().hash(Turn::SignedIn, password).await?;
    let id = account.id;
    let write = db.write(move |tx| {
        let sql = "UPDATE accounts SET password_hash = ?1, password_weak = ?2 WHERE id = ?3";
        if tx.execute(sql, params![hash, weak, id])? == 0 {
            return Err(Error::NotFound);
        }
        tx.execute("DELETE FROM sessions WHERE account_id = ?1", [id])?;
        Ok(())
    });
    write.await?;
    tracing::warn!(account = id, "a password was reset on the server's computer");
    Ok((Recoverable { name: account.name, role: account.role, two_factor: account.two_factor }, weak))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_judged_weak_by_length_list_name_and_pattern() {
        assert!(is_weak_password("ada", "short"));
        assert!(is_weak_password("ada", "1234567890123"), "all digits");
        assert!(is_weak_password("ada", "Password123"), "on every list");
        assert!(is_weak_password("ada", "aaabbbaaabbb"), "three characters over and over");
        assert!(is_weak_password("ada", "ada-ada-ada"), "built on the name");
        assert!(is_weak_password("ada", "1234"), "a PIN");
        assert!(!is_weak_password("ada", "a long phrase, not a guessable one"));
        assert!(!is_weak_password("ada", "correct-horse-battery"));
    }

    #[test]
    fn the_least_a_password_may_have_depends_on_the_kind() {
        assert_eq!(minimum_password(Role::Admin), 8);
        assert_eq!(minimum_password(Role::Adult), 8);
        assert_eq!(minimum_password(Role::Kids), 4);
        assert_eq!(minimum_password(Role::Guest), 4);
        assert!(check_password(Role::Adult, "1234567", "/p").is_err());
        assert!(check_password(Role::Adult, "12345678", "/p").is_ok());
        assert!(check_password(Role::Kids, "123", "/p").is_err());
        assert!(check_password(Role::Guest, "1234", "/p").is_ok());
        // Characters, not bytes: four letters with accents are four.
        assert!(check_password(Role::Kids, "\u{e9}\u{e9}\u{e9}\u{e9}", "/p").is_ok());
    }

    #[tokio::test]
    async fn a_password_is_recovered_from_the_database_alone() {
        let folder = tempfile::tempdir().unwrap();
        let db = wms_db::Db::open(folder.path()).unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let origin = crate::Origin {
            address: "127.0.0.1".parse().unwrap(),
            here: true,
            home: true,
            secure: false,
            proxied: false,
        };
        let first = core.create_first_account("Ada", "old password!".into(), "d".into(), None, origin);
        let signed = first.await.unwrap();
        let listed = recoverable_accounts(&db).await.unwrap();
        assert_eq!(listed, [Recoverable { name: "Ada".into(), role: Role::Admin, two_factor: false }]);
        assert!(matches!(recover_password(&db, "nobody", "whatever it is".into()).await, Err(Error::NotFound)));
        assert!(matches!(recover_password(&db, "ada", "short".into()).await, Err(Error::Invalid { .. })));
        let (found, weak) = recover_password(&db, " ADA ", "a new password, a good one".into()).await.unwrap();
        assert_eq!((found.name.as_str(), weak), ("Ada", false));
        assert!(core.viewer(&signed.token).await.unwrap().is_none(), "signed out everywhere");
        let again = core.sign_in("ada", Some("a new password, a good one".into()), None, "d".into(), origin).await;
        assert!(again.is_ok());
        let old = core.sign_in("ada", Some("old password!".into()), None, "d".into(), origin).await;
        assert!(matches!(old, Err(Error::WrongPassword)));
    }
}
