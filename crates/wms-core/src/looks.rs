// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the apps look: the look and theme each profile (and the server) chose, colour overrides, where the frame's
//! regions go, and the themes people added. What each choice holds is the page renderer's business, as JSON it
//! checked; the core keeps it and says who may change which.

use std::{collections::BTreeMap, time::SystemTime};

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{
    Core, Error, Viewer,
    arrangements::{ArrangedFor, allowed, allowed_to_rearrange, owner},
    events::Change,
};

/// What kind of choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The look and theme, keyed by form factor ("" for any).
    Look,
    /// Colour overrides, keyed by "" for the whole theme or a module's ID.
    Colours,
    /// Where the frame's regions go, keyed by form factor for a profile and by look for the server.
    Placements,
}

impl Choice {
    fn word(self) -> &'static str {
        match self {
            Choice::Look => "look",
            Choice::Colours => "colours",
            Choice::Placements => "placements",
        }
    }
}

/// One choice kept: whose (`None` is the server's), its key and its JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The profile's, or `None` for the server's.
    pub account: Option<i64>,
    /// Its key.
    pub key: String,
    /// Its value, as JSON.
    pub value: String,
}

/// A theme someone added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeKept {
    /// Its ID.
    pub id: String,
    /// Whether it is one person's own; else it's for everyone.
    pub own: bool,
    /// The size of its package, in bytes.
    pub size: u64,
    /// When it was kept, in milliseconds since 1970: another each time.
    pub stamp: i64,
}

/// The longest choice kept, in bytes of JSON.
const MOST_CHOICE: usize = 16 << 10;
/// The most choices of one kind a profile or the server keeps.
const MOST_KEYS: i64 = 64;
/// The most themes for everyone the server keeps.
pub const MOST_THEMES: usize = 200;
/// The most all the themes' packages take, in bytes: they're in the database, and in every backup of it.
const MOST_THEME_BYTES: i64 = 256 << 20;

/// Where the administrator's look policy is kept in the settings table.
const LOOK_POLICY: &str = "look-policy";

impl Core {
    /// Every choice of a kind this person's pages are drawn with: their own and the server's.
    pub async fn choices_in_use(&self, viewer: &Viewer, kind: Choice) -> Result<Vec<Chosen>, Error> {
        let account = viewer.account.id;
        self.inner
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT account_id, key, value FROM screen_choices
                     WHERE (account_id = ?1 OR account_id IS NULL) AND kind = ?2",
                )?;
                let rows = q.query_map(params![account, kind.word()], |r| {
                    Ok(Chosen { account: r.get(0)?, key: r.get(1)?, value: r.get(2)? })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// The server's choices of a kind, whoever asks: what a page drawn before anyone signs in uses.
    pub async fn server_choices(&self, kind: Choice) -> Result<Vec<Chosen>, Error> {
        self.inner
            .db
            .read(move |c| {
                let mut q =
                    c.prepare_cached("SELECT key, value FROM screen_choices WHERE account_id IS NULL AND kind = ?1")?;
                let rows = q.query_map(params![kind.word()], |r| {
                    Ok(Chosen { account: None, key: r.get(0)?, value: r.get(1)? })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// One choice, the person's own or (an administrator) the server's.
    pub async fn choice(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        kind: Choice,
        key: &str,
    ) -> Result<Option<String>, Error> {
        if whose == ArrangedFor::Everyone {
            allowed(viewer, whose)?;
        }
        let (owner, key) = (owner(viewer, whose), key.to_owned());
        self.inner
            .db
            .read(move |c| {
                c.query_row(
                    "SELECT value FROM screen_choices WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND kind = ?2 AND key = ?3",
                    params![owner, kind.word(), key],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(Error::from)
            })
            .await
    }

    /// Keeps a choice the caller checked, or with `None` takes it away. Tells the person's devices, or everyone's.
    pub async fn choose(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        kind: Choice,
        key: &str,
        value: Option<String>,
    ) -> Result<(), Error> {
        match kind {
            Choice::Placements => allowed_to_rearrange(viewer, whose)?,
            Choice::Look | Choice::Colours => allowed(viewer, whose)?,
        }
        if value.as_ref().is_some_and(|v| v.len() > MOST_CHOICE) {
            return Err(Error::invalid("", "is too long"));
        }
        let (owner, key) = (owner(viewer, whose), key.to_owned());
        self.inner
            .db
            .write(move |tx| {
                tx.execute(
                    "DELETE FROM screen_choices WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND kind = ?2 AND key = ?3",
                    params![owner, kind.word(), key],
                )?;
                let Some(value) = value else { return Ok(()) };
                let kept: i64 = tx.query_row(
                    "SELECT count(*) FROM screen_choices WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND kind = ?2",
                    params![owner, kind.word()],
                    |r| r.get(0),
                )?;
                if kept >= MOST_KEYS {
                    return Err(Error::Conflict("There are too many of these kept already. Put some back first."));
                }
                tx.execute(
                    "INSERT INTO screen_choices (account_id, kind, key, value) VALUES (?1, ?2, ?3, ?4)",
                    params![owner, kind.word(), key, value],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        self.told(viewer, whose);
        Ok(())
    }

    /// What an administrator allows and requires of looks, as JSON the caller checked. Read for every page.
    pub async fn look_policy(&self) -> Result<Option<String>, Error> {
        self.inner
            .db
            .read(|c| {
                c.query_row("SELECT value FROM settings WHERE key = ?1", [LOOK_POLICY], |r| r.get(0))
                    .optional()
                    .map_err(Error::from)
            })
            .await
    }

    /// Keeps the look policy and, in place of the server's look for each kind of device, `defaults` (form factor and
    /// JSON). The server's look for any device stays. Takes an administrator.
    pub async fn set_look_policy(
        &self,
        viewer: &Viewer,
        document: String,
        defaults: Vec<(String, String)>,
    ) -> Result<(), Error> {
        admin(viewer)?;
        if document.len() > MOST_CHOICE {
            return Err(Error::invalid("", "is too long"));
        }
        self.inner
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                    params![LOOK_POLICY, document],
                )?;
                tx.execute(
                    "DELETE FROM screen_choices WHERE account_id IS NULL AND kind = ?1 AND key <> ''",
                    [Choice::Look.word()],
                )?;
                for (key, value) in defaults {
                    tx.execute(
                        "INSERT INTO screen_choices (account_id, kind, key, value) VALUES (NULL, ?1, ?2, ?3)",
                        params![Choice::Look.word(), key, value],
                    )?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        self.tell(Change::Server);
        Ok(())
    }

    /// The themes people added that this person can see (without one, those for everyone), by ID.
    pub async fn themes(&self, viewer: Option<&Viewer>) -> Result<Vec<ThemeKept>, Error> {
        let account = viewer.map(|v| v.account.id);
        self.inner
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT id, account_id, length(package), stamp FROM themes
                     WHERE account_id IS NULL OR account_id = ?1 ORDER BY id",
                )?;
                let rows = q.query_map([account], |r| {
                    let own: Option<i64> = r.get(1)?;
                    Ok(ThemeKept {
                        id: r.get(0)?,
                        own: own.is_some(),
                        size: r.get::<_, i64>(2)?.unsigned_abs(),
                        stamp: r.get(3)?,
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// A theme's package, if this person can see it.
    pub async fn theme_package(&self, viewer: Option<&Viewer>, id: &str) -> Result<Option<Vec<u8>>, Error> {
        let (account, id) = (viewer.map(|v| v.account.id), id.to_owned());
        self.inner
            .db
            .read(move |c| {
                let sql = "SELECT package FROM themes WHERE id = ?1 AND (account_id IS NULL OR account_id = ?2)";
                c.query_row(sql, params![id, account], |r| r.get(0)).optional().map_err(Error::from)
            })
            .await
    }

    /// Keeps a theme package the caller checked, for the person or by an administrator for everyone, in place of the
    /// one with its ID. At most `most` for whoever it's for.
    pub async fn keep_theme(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        id: &str,
        package: Vec<u8>,
        most: usize,
    ) -> Result<ThemeKept, Error> {
        allowed(viewer, whose)?;
        let account = owner(viewer, whose);
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let kept = ThemeKept { id: id.to_owned(), own: account.is_some(), size: package.len() as u64, stamp };
        let id = id.to_owned();
        self.inner
            .db
            .write(move |tx| {
                let others: i64 = tx.query_row(
                    "SELECT count(*) FROM themes WHERE id <> ?1 AND ifnull(account_id, 0) = ifnull(?2, 0)",
                    params![id, account],
                    |r| r.get(0),
                )?;
                if others >= most as i64 {
                    return Err(Error::Conflict("There are as many themes as are kept. Delete one first."));
                }
                let bytes: i64 =
                    tx.query_row("SELECT ifnull(sum(length(package)), 0) FROM themes WHERE id <> ?1", [&id], |r| {
                        r.get(0)
                    })?;
                if bytes + package.len() as i64 > MOST_THEME_BYTES {
                    return Err(Error::Conflict(
                        "The server's themes take as much room as they may. Delete one first.",
                    ));
                }
                tx.execute(
                    "INSERT INTO themes (id, account_id, package, stamp) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (id) DO UPDATE SET account_id = ?2, package = ?3, stamp = max(?4, stamp + 1), scale = 1",
                    params![id, account, package, stamp],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        self.told(viewer, whose);
        Ok(kept)
    }

    /// How big each theme's writing is, for those not at the usual size, of the themes this person can see.
    pub async fn theme_scales(&self, viewer: Option<&Viewer>) -> Result<BTreeMap<String, f64>, Error> {
        let account = viewer.map(|v| v.account.id);
        self.inner
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT id, scale FROM themes WHERE (account_id IS NULL OR account_id = ?1) AND scale <> 1",
                )?;
                let rows = q.query_map([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?;
                rows.collect::<Result<BTreeMap<_, _>, _>>().map_err(Error::from)
            })
            .await
    }

    /// Whose a theme is, of any account: `Some(None)` is everyone's, `None` that there is none.
    pub async fn theme_owner(&self, id: &str) -> Result<Option<Option<i64>>, Error> {
        let id = id.to_owned();
        self.inner
            .db
            .read(move |c| {
                c.query_row("SELECT account_id FROM themes WHERE id = ?1", [id], |r| r.get::<_, Option<i64>>(0))
                    .optional()
                    .map_err(Error::from)
            })
            .await
    }

    /// Puts another package, and the size of its writing, in place of a theme's, keeping whose it is: for its maker or
    /// an administrator.
    pub async fn replace_theme(
        &self,
        viewer: &Viewer,
        id: &str,
        package: Vec<u8>,
        scale: f64,
    ) -> Result<ThemeKept, Error> {
        let scale = theme_scale(Some(scale))?;
        let owned = self.theme_owner(id).await?.ok_or(Error::NotFound)?;
        may_change_theme(viewer, owned)?;
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let kept =
            ThemeKept { id: id.to_owned(), own: owned == Some(viewer.account.id), size: package.len() as u64, stamp };
        let id = id.to_owned();
        self.inner
            .db
            .write(move |tx| {
                let bytes: i64 =
                    tx.query_row("SELECT ifnull(sum(length(package)), 0) FROM themes WHERE id <> ?1", [&id], |r| {
                        r.get(0)
                    })?;
                if bytes + package.len() as i64 > MOST_THEME_BYTES {
                    return Err(Error::Conflict(
                        "The server's themes take as much room as they may. Delete one first.",
                    ));
                }
                tx.execute(
                    "UPDATE themes SET package = ?2, stamp = max(?3, stamp + 1), scale = ?4 WHERE id = ?1",
                    params![id, package, stamp, scale],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        self.tell(match owned {
            Some(account) => Change::Me(account),
            None => Change::Server,
        });
        Ok(kept)
    }

    /// Sets how big the writing of a theme just kept is.
    pub async fn set_theme_scale(&self, viewer: &Viewer, id: &str, scale: f64) -> Result<(), Error> {
        let scale = theme_scale(Some(scale))?;
        let owned = self.theme_owner(id).await?.ok_or(Error::NotFound)?;
        may_change_theme(viewer, owned)?;
        let id = id.to_owned();
        self.inner
            .db
            .write(move |tx| {
                Ok::<_, Error>(tx.execute(
                    "UPDATE themes SET scale = ?2, stamp = stamp + 1 WHERE id = ?1",
                    params![id, scale],
                )?)
            })
            .await?;
        self.tell(match owned {
            Some(account) => Change::Me(account),
            None => Change::Server,
        });
        Ok(())
    }

    /// Deletes a theme someone added: the person's own, or by an administrator one for everyone.
    pub async fn delete_theme(&self, viewer: &Viewer, id: &str) -> Result<(), Error> {
        let kept = self.themes(Some(viewer)).await?.into_iter().find(|t| t.id == id).ok_or(Error::NotFound)?;
        let whose = if kept.own { ArrangedFor::Me } else { ArrangedFor::Everyone };
        allowed(viewer, whose)?;
        self.inner
            .db
            .write(move |tx| Ok::<_, Error>(tx.execute("DELETE FROM themes WHERE id = ?1", [kept.id])?))
            .await?;
        self.told(viewer, whose);
        Ok(())
    }
}

/// A theme's writing size as it may be kept: 0.8 to 1.5 of the usual, which is what leaving it out means.
pub fn theme_scale(scale: Option<f64>) -> Result<f64, Error> {
    let scale = scale.unwrap_or(1.0);
    if (0.8..=1.5).contains(&scale) { Ok(scale) } else { Err(Error::invalid("/scale", "is from 0.8 to 1.5")) }
}

/// Whether this person may change a theme of `owner`'s (`None`: everyone's): their own, or any as an administrator.
fn may_change_theme(viewer: &Viewer, owner: Option<i64>) -> Result<(), Error> {
    match owner {
        _ if viewer.is_admin() => Ok(()),
        Some(account) if account == viewer.account.id => allowed(viewer, ArrangedFor::Me),
        Some(_) => Err(Error::NotFound),
        None => Err(Error::NotAllowed("That takes an administrator.")),
    }
}

pub(crate) fn admin(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotAllowed("That takes an administrator.")) }
}
