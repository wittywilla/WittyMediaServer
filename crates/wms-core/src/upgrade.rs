// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an earlier (Go) server's data is written into here, while there is no account yet.
//!
//! Taking it over is everything or nothing. First the settings and libraries are written, with a note of what they were
//! ([`Core::upgrade_begin`]), so that the libraries can be scanned. The accounts and all that hangs on the titles come
//! afterwards in one transaction, which also removes the note ([`upgrade_finish`]). While the note is there no account
//! can have been made, so taking back ([`Core::upgrade_undo`]) is removing those libraries and putting the settings
//! back. It runs after a failure, and at the next start if the server stopped half way.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Core, Error, LibraryDraft, LibraryKind, Limits, MAX_NAME, Mark, Role, Span, Turn, accounts, libraries, limits,
    settings,
};

/// The note of an import that is under way.
const NOTE: &str = "goImport";

/// A password hash that nothing typed matches: for an account whose password can't be brought over. An administrator
/// gives it a password before it can be used.
const LOCKED: &str = "$argon2id$v=19$m=19456,t=2,p=1$bm9ib2R5IGF0IGFsbA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// The settings an import may write, by the names they have in the database.
pub const UPGRADE_SETTINGS: &[&str] = &[
    "server-name",
    "name-colouring",
    "name-spans",
    "name-mark",
    "adults-manage-kids",
    "rating-country",
    "sign-in-screen",
    "profiles-away",
    "pairing-pin",
    "uiLanguage",
    "timeZone",
    "legalOwnerNotice",
    "legalOwnerContact",
    "saveMetadata",
    "saveWittyinfo",
    "noPoster",
    "libraryGrouping",
    "updateCheck",
    "uploads",
    "uploadMaxMb",
    "uploadAccountMb",
    "shareLinks",
    "lanDiscovery",
];

/// The old settings that have a match here, as they are written here. What can't be used is left out.
pub fn upgrade_settings(old: &BTreeMap<String, String>) -> Vec<(&'static str, String)> {
    let get = |key: &str| old.get(key).map(|v| v.trim()).filter(|v| !v.is_empty());
    let mut new: Vec<(&'static str, String)> = Vec::new();
    let name = get("brandName").or_else(|| get("serverName"));
    let name = name.and_then(|n| crate::clean_name(n, "/serverName").ok()).filter(|n| n.chars().count() <= MAX_NAME);
    if let Some(name) = &name {
        new.push(("server-name", name.clone()));
        if let Some(c) = get("brandColouring").filter(|c| crate::name::valid_colouring(c)) {
            new.push(("name-colouring", c.to_owned()));
        }
        let spans = get("brandSpans").and_then(|v| serde_json::from_str::<Vec<Span>>(v).ok());
        if let Some(spans) = spans.filter(|s| crate::name::check_spans(s, name, "").is_ok()) {
            new.extend(serde_json::to_string(&spans).ok().map(|v| ("name-spans", v)));
        }
    }
    let mark = get("brandMark").and_then(|v| serde_json::from_str::<Mark>(v).ok());
    new.extend(mark.and_then(|m| serde_json::to_string(&m).ok()).map(|v| ("name-mark", v)));
    let mut word = |from: &str, to: &'static str, fits: &dyn Fn(&str) -> bool| {
        if let Some(v) = get(from).filter(|v| fits(v)) {
            new.push((to, v.to_owned()));
        }
    };
    let on_off = |v: &str| v == "0" || v == "1";
    for key in ["saveMetadata", "saveWittyinfo", "updateCheck", "uploads", "shareLinks", "lanDiscovery"] {
        word(key, key, &on_off);
    }
    word("ratingCountry", "rating-country", &|v| crate::ratings::rating_country(Some(v)) == v);
    word("uiLanguage", "uiLanguage", &|v| wms_words::LANGUAGES.iter().any(|(code, _)| *code == v));
    word("timeZone", "timeZone", &|v| jiff::tz::TimeZone::get(v).is_ok());
    word("noPoster", "noPoster", &|v| ["frame", "title", "none"].contains(&v));
    word("libraryGrouping", "libraryGrouping", &|v| ["combine", "separate"].contains(&v));
    word("uploadMaxMb", "uploadMaxMb", &|v| v.parse::<u32>().is_ok_and(|n| (1..=65_536).contains(&n)));
    word("uploadAccountMb", "uploadAccountMb", &|v| v.parse::<u32>().is_ok_and(|n| n <= 1 << 30));
    word("loginStyle", "sign-in-screen", &|v| v == "names" || v == "profiles");
    word("legalOwnerNotice", "legalOwnerNotice", &|v| v.chars().count() <= crate::settings::MAX_OWNER_NOTICE);
    word("legalOwnerContact", "legalOwnerContact", &|v| v.chars().count() <= crate::settings::MAX_OWNER_CONTACT);
    let yes = |on: bool| if on { "true" } else { "false" }.to_owned();
    new.extend(get("kidsManagedBy").map(|v| ("adults-manage-kids", yes(v == "adults"))));
    new.extend(get("profilesRemote").map(|v| ("profiles-away", yes(v == "1"))));
    new.extend(get("pairRequirePin").map(|v| ("pairing-pin", yes(v == "1"))));
    new
}

#[derive(Serialize, Deserialize)]
struct Note {
    libraries: Vec<i64>,
    was: BTreeMap<String, Option<String>>,
}

/// Someone to bring over.
#[derive(Debug, Clone)]
pub struct UpgradePerson {
    /// The name they sign in with.
    pub name: String,
    /// What to call them, if not that.
    pub display_name: Option<String>,
    /// What they are.
    pub role: Role,
    /// Whether the corner shows the name they sign in with.
    pub show_username: bool,
    /// A new password's hash, from [`Core::upgrade_password`]. `None`: locked until an administrator gives one.
    pub password_hash: Option<String>,
    /// Their limits. `None`: what a new account of their kind has.
    pub limits: Option<Limits>,
}

fn note(c: &Connection) -> Result<Option<Note>, Error> {
    let found: Option<String> =
        c.query_row("SELECT value FROM settings WHERE key = ?1", [NOTE], |r| r.get(0)).optional()?;
    Ok(found.map(|n| serde_json::from_str(&n).map_err(|e| Error::Kept(e.to_string()))).transpose()?)
}

/// Whether an import is under way, so that no first account is made beside it.
pub(crate) fn under_way(c: &Connection) -> Result<bool, Error> {
    Ok(c.query_row("SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1)", [NOTE], |r| r.get(0))?)
}

fn put_setting(c: &Connection, key: &str, value: Option<&str>) -> Result<(), Error> {
    match value {
        Some(value) => settings::set(c, key, value)?,
        None => {
            c.execute("DELETE FROM settings WHERE key = ?1", [key])?;
        }
    }
    Ok(())
}

/// Adds the people, in the import's last transaction. Their numbers come back in the same order.
pub fn upgrade_people(tx: &Connection, people: &[UpgradePerson]) -> Result<Vec<i64>, Error> {
    if !accounts::none(tx)? {
        return Err(Error::Conflict("This server has an account already."));
    }
    let mut ids = Vec::new();
    for person in people {
        let hash = person.password_hash.clone().unwrap_or_else(|| LOCKED.to_owned());
        let account = accounts::New::check(&person.name, person.role, Some(hash), None)?.insert(tx)?;
        let display = person.display_name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let display = display.map(|n| n.chars().take(crate::MAX_DISPLAY_NAME).collect::<String>());
        tx.execute(
            "UPDATE accounts SET display_name = ?1, show_username = ?2 WHERE id = ?3",
            params![display, person.show_username, account.id],
        )?;
        let own = person.limits.clone().unwrap_or_else(|| Limits::of_role(person.role));
        if person.role != Role::Admin && !own.is_none() {
            limits::keep(tx, &account, &own)?;
        }
        ids.push(account.id);
    }
    Ok(ids)
}

/// Writes the last settings, ends the import and leaves first-run setup to be carried on with by an administrator.
pub fn upgrade_finish(tx: &Connection, last: &[(&str, String)]) -> Result<(), Error> {
    for (key, value) in last {
        put_setting(tx, key, Some(value))?;
    }
    tx.execute("DELETE FROM settings WHERE key = ?1", [NOTE])?;
    crate::first_run::begun(tx)
}

impl Core {
    /// Writes the settings and libraries of an import, all or none, and notes what was there. Returns the libraries'
    /// numbers. Only on a server with no account, and with no other import under way.
    pub async fn upgrade_begin(
        &self,
        set: Vec<(&'static str, String)>,
        add: Vec<(String, LibraryKind, Vec<String>)>,
    ) -> Result<Vec<i64>, Error> {
        let write = self.inner.db.write(move |tx| {
            if !accounts::none(tx)? || under_way(tx)? {
                return Err(Error::Conflict("This server is being set up already."));
            }
            let mut noted = Note { libraries: Vec::new(), was: BTreeMap::new() };
            for (key, value) in &set {
                if !UPGRADE_SETTINGS.contains(key) {
                    return Err(Error::Kept(format!("{key} is not a setting an import writes")));
                }
                let was: Option<String> =
                    tx.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?;
                noted.was.entry((*key).to_owned()).or_insert(was);
                settings::set(tx, key, value)?;
            }
            for (name, kind, folders) in add {
                let draft = LibraryDraft { name, kind, folders };
                noted.libraries.push(libraries::insert(tx, draft.check(false)?)?.id);
            }
            let text = serde_json::to_string(&noted).map_err(|e| Error::Kept(e.to_string()))?;
            settings::set(tx, NOTE, &text)?;
            Ok(noted.libraries)
        });
        write.await
    }

    /// Takes back an import that didn't finish. `false` when there was none.
    pub async fn upgrade_undo(&self) -> Result<bool, Error> {
        let write = self.inner.db.write(|tx| {
            let Some(noted) = note(tx)? else { return Ok(false) };
            for library in &noted.libraries {
                tx.execute("DELETE FROM libraries WHERE id = ?1", [library])?;
            }
            for (key, was) in &noted.was {
                put_setting(tx, key, was.as_deref())?;
            }
            tx.execute("DELETE FROM settings WHERE key = ?1", [NOTE])?;
            Ok::<_, Error>(true)
        });
        write.await
    }

    /// The hash of a new password for an administrator who is brought over, checked as for a first account.
    pub async fn upgrade_password(&self, password: String) -> Result<String, Error> {
        accounts::check_password(Role::Admin, &password, "/password")?;
        self.inner.passwords.hash(Turn::SignedIn, password).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_old_settings_that_can_be_used_are_taken() {
        let old: BTreeMap<String, String> = [
            ("serverName", "Attic"),
            ("saveMetadata", "0"),
            ("ratingCountry", "nowhere"),
            ("uiLanguage", "x-made-up"),
            ("tmdbKey", "not asked for"),
            ("profilesRemote", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let new = upgrade_settings(&old);
        assert_eq!(
            new,
            [
                ("server-name", "Attic".to_owned()),
                ("saveMetadata", "0".to_owned()),
                ("profiles-away", "true".to_owned())
            ]
        );
        assert!(new.iter().all(|(key, _)| UPGRADE_SETTINGS.contains(key)));
    }

    async fn server() -> (tempfile::TempDir, Core) {
        let folder = tempfile::tempdir().unwrap();
        let core = Core::new(wms_db::Db::open(folder.path()).unwrap()).await.unwrap();
        (folder, core)
    }

    fn origin() -> crate::Origin {
        let address = "127.0.0.1".parse().unwrap();
        crate::Origin { address, here: true, home: true, secure: false, proxied: false }
    }

    async fn count(core: &Core, sql: &'static str) -> i64 {
        core.inner.db.read(move |c| Ok::<i64, Error>(c.query_row(sql, [], |r| r.get(0))?)).await.unwrap()
    }

    #[tokio::test]
    async fn an_import_that_stops_leaves_the_server_as_it_was() {
        let (folder, core) = server().await;
        let films = folder.path().join("films");
        std::fs::create_dir(&films).unwrap();
        let before = count(&core, "SELECT count(*) FROM settings").await;
        let films = vec![("Films".to_owned(), LibraryKind::Movies, vec![films.display().to_string()])];
        core.upgrade_begin(vec![("server-name", "Attic".into()), ("saveMetadata", "0".into())], films.clone())
            .await
            .unwrap();
        // No second one, and no account beside it.
        assert!(core.upgrade_begin(Vec::new(), Vec::new()).await.is_err());
        let first = core.create_first_account("Ada", "a good password".into(), "d".into(), None, origin()).await;
        assert!(matches!(first, Err(Error::Conflict(_))), "{first:?}");
        assert!(core.upgrade_undo().await.unwrap());
        assert!(!core.upgrade_undo().await.unwrap());
        assert_eq!(count(&core, "SELECT count(*) FROM libraries").await, 0);
        assert_eq!(count(&core, "SELECT count(*) FROM settings").await, before);
        // A folder that isn't there stops the whole step.
        let gone = vec![("Gone".to_owned(), LibraryKind::Movies, vec!["/no/such/folder".to_owned()])];
        let mut both = films;
        both.extend(gone);
        assert!(core.upgrade_begin(vec![("server-name", "Attic".into())], both).await.is_err());
        assert_eq!(count(&core, "SELECT count(*) FROM libraries").await, 0);
        assert_eq!(count(&core, "SELECT count(*) FROM settings").await, before);
    }

    #[tokio::test]
    async fn a_person_without_a_new_password_cannot_sign_in() {
        let (_folder, core) = server().await;
        let hash = core.upgrade_password("a good password".into()).await.unwrap();
        assert!(core.upgrade_password("short".into()).await.is_err());
        let person = |name: &str, role, password_hash| UpgradePerson {
            name: name.into(),
            display_name: None,
            role,
            show_username: false,
            password_hash,
            limits: None,
        };
        let people = vec![person("Ada", Role::Admin, Some(hash)), person("Kit", Role::Kids, None)];
        core.inner.db.write(move |tx| upgrade_people(tx, &people)).await.unwrap();
        let stored = count(&core, "SELECT count(*) FROM accounts WHERE name = 'Kit' AND limits IS NOT NULL").await;
        assert_eq!(stored, 1);
        for typed in ["", "a good password", "password"] {
            let check = core.inner.passwords.check(Turn::Home, typed.into(), Some(LOCKED.into())).await;
            assert!(!check.unwrap(), "{typed}");
        }
    }
}
