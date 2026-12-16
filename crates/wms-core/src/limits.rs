// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Account, Core, Error, Role, Viewer, accounts, events::Change};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

/// What an account may see. What's `None` isn't limited.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// By age rating.
    pub ages: Option<AgeLimit>,
    /// By age rating, for music, in place of `ages`. Most songs have no rating.
    pub music_ages: Option<AgeLimit>,
    /// Only these libraries. Empty means none.
    pub libraries: Option<BTreeSet<i64>>,
    /// Only titles with one of these genres.
    pub only_genres: Option<Vec<String>>,
    /// No titles with any of these genres.
    #[serde(default)]
    pub blocked_genres: Vec<String>,
    /// Whether leaving the account on a device takes the parents' PIN, once there is one.
    #[serde(default)]
    pub kept_on_device: bool,
}

/// An age limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeLimit {
    /// The highest age rating allowed.
    pub age: u8,
    /// Whether titles with no rating are allowed.
    pub unrated: bool,
}

/// What limits look at in a title.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// The library it's in.
    pub library: i64,
    /// Whether it's music.
    pub music: bool,
    /// The age it's fit for, when it has a rating.
    pub age: Option<u8>,
    /// Its genres.
    pub genres: &'a [&'a str],
}

impl Limits {
    /// What an account starts with. A child's is safe before anyone has looked at it.
    pub fn of_role(role: Role) -> Limits {
        let ages = |age, unrated| Some(AgeLimit { age, unrated });
        match role {
            Role::Admin | Role::Adult => Limits::default(),
            Role::Kids => Limits { ages: ages(7, false), music_ages: ages(16, true), ..Limits::default() },
            Role::Guest => Limits { ages: ages(13, false), ..Limits::default() },
        }
    }

    /// Reads what's kept for an account. What can't be read is an error, never "no limits".
    pub(crate) fn kept(role: Role, kept: Option<&str>) -> Result<Limits, serde_json::Error> {
        match kept {
            // Whatever the table says, nobody can keep an administrator out.
            _ if role == Role::Admin => Ok(Limits::default()),
            None => Ok(Limits::of_role(role)),
            Some(json) => serde_json::from_str(json),
        }
    }

    /// Whether there's no limit at all.
    pub fn is_none(&self) -> bool {
        *self == Limits::default()
    }

    /// Whether a library may be opened.
    pub fn allows_library(&self, library: i64) -> bool {
        self.libraries.as_ref().is_none_or(|only| only.contains(&library))
    }

    /// Whether a title may be seen. Lists do the same in SQL, and are tested against this.
    pub fn allows(&self, title: &Facts<'_>) -> bool {
        let ages = if title.music { self.music_ages.or(self.ages) } else { self.ages };
        let old_enough = match (ages, title.age) {
            (None, _) => true,
            (Some(limit), None) => limit.unrated,
            (Some(limit), Some(age)) => age <= limit.age,
        };
        let any_of =
            |list: &[String]| list.iter().any(|g| title.genres.iter().any(|t| t.to_lowercase() == g.to_lowercase()));
        old_enough
            && self.allows_library(title.library)
            && self.only_genres.as_deref().is_none_or(any_of)
            && !any_of(&self.blocked_genres)
    }
}

/// An account's limits, without libraries that are gone.
fn read(c: &Connection, account: &Account) -> Result<Limits, Error> {
    let sql = "SELECT limits FROM accounts WHERE id = ?1";
    let kept: Option<String> = c.query_row(sql, [account.id], |r| r.get(0)).optional()?.ok_or(Error::NotFound)?;
    let mut limits = Limits::kept(account.role, kept.as_deref()).map_err(|e| Error::Kept(e.to_string()))?;
    if let Some(libraries) = &mut limits.libraries {
        let there: BTreeSet<i64> =
            c.prepare_cached("SELECT id FROM libraries")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        libraries.retain(|id| there.contains(id));
    }
    Ok(limits)
}

impl Core {
    /// The limits of an account this person looks after, or their own.
    pub async fn limits(&self, viewer: &Viewer, account: i64) -> Result<Limits, Error> {
        let viewer = viewer.clone();
        let find = self.inner.db.read(move |c| {
            let account = if account == viewer.account.id {
                viewer.account
            } else {
                accounts::looked_after(c, &viewer, account)?
            };
            read(c, &account)
        });
        find.await
    }

    /// Sets the limits of an account this person looks after. It applies to the account's next request.
    pub async fn set_limits(&self, viewer: &Viewer, account: i64, limits: Limits) -> Result<Limits, Error> {
        let viewer = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            let account = accounts::looked_after(tx, &viewer, account)?;
            if account.role == Role::Admin {
                return Err(Error::Conflict("An administrator can't have limits."));
            }
            for (i, library) in limits.libraries.iter().flatten().enumerate() {
                let sql = "SELECT EXISTS (SELECT 1 FROM libraries WHERE id = ?1)";
                if !tx.query_row(sql, [library], |r| r.get::<_, bool>(0))? {
                    return Err(Error::invalid(format!("/libraryIds/{i}"), "There's no such library."));
                }
            }
            let json = serde_json::to_string(&limits).map_err(|e| Error::Kept(e.to_string()))?;
            tx.execute("UPDATE accounts SET limits = ?1 WHERE id = ?2", params![json, account.id])?;
            read(tx, &account)
        });
        let limits = write.await?;
        tracing::info!(account, "an account's limits were changed");
        self.account_changed(account);
        self.tell(Change::Accounts);
        Ok(limits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: Facts<'_> = Facts { library: 1, music: false, age: Some(7), genres: &["Comedy", "Family"] };

    #[test]
    fn a_child_starts_safe() {
        let kids = Limits::of_role(Role::Kids);
        assert!(kids.allows(&FILM));
        assert!(!kids.allows(&Facts { age: Some(8), ..FILM }));
        assert!(!kids.allows(&Facts { age: None, ..FILM }), "a film with no rating");
        assert!(kids.allows(&Facts { age: None, music: true, ..FILM }), "a song with no rating");
        assert!(!kids.allows(&Facts { age: Some(17), music: true, ..FILM }), "an explicit song");
        assert!(!Limits::of_role(Role::Guest).allows(&Facts { age: Some(16), ..FILM }));
        assert!(Limits::of_role(Role::Adult).is_none());
    }

    #[test]
    fn every_limit_has_to_agree() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let only = |l: Limits| l.allows(&FILM);
        assert!(!only(Limits { libraries: Some(BTreeSet::from([2])), ..Limits::default() }));
        assert!(!only(Limits { libraries: Some(BTreeSet::new()), ..Limits::default() }), "no libraries is none");
        assert!(only(Limits { only_genres: Some(words(&["comedy"])), ..Limits::default() }));
        assert!(!only(Limits { only_genres: Some(words(&["Drama"])), ..Limits::default() }));
        let both =
            Limits { only_genres: Some(words(&["Comedy"])), blocked_genres: words(&["FAMILY"]), ..Limits::default() };
        assert!(!only(both), "blocked wins");
    }

    #[test]
    fn what_cannot_be_read_is_never_no_limits() {
        assert!(Limits::kept(Role::Kids, Some("{")).is_err());
        assert!(Limits::kept(Role::Kids, Some(r#"{"a_newer_limit":1}"#)).is_err());
        assert_eq!(Limits::kept(Role::Kids, None).expect("limits"), Limits::of_role(Role::Kids));
    }
}
