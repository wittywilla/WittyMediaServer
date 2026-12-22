// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the apps look: the look and theme each profile (and the server) chose, colour overrides, where the frame's
//! regions go, the themes an administrator imported and the server's logo. What each choice holds is the page
//! renderer's business, as JSON it checked; the core keeps it and says who may change which.

use sha2::{Digest, Sha256};
use wms_db::rusqlite::{OptionalExtension, params};

use crate::{
    Core, Error, Viewer,
    arrangements::{ArrangedFor, allowed, owner},
    events::Change,
    now,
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

/// The longest choice kept, in bytes of JSON.
const MOST_CHOICE: usize = 16 << 10;
/// The most choices of one kind a profile or the server keeps.
const MOST_KEYS: i64 = 64;
/// The longest theme kept, in bytes of JSON.
pub const MOST_THEME: usize = 64 << 10;
/// The most themes the server keeps.
const MOST_THEMES: i64 = 200;
/// The largest logo, in bytes.
pub const MOST_LOGO: usize = 2 << 20;

/// Where the administrator's look policy is kept in the settings table.
const LOOK_POLICY: &str = "look-policy";

/// The server's logo.
#[derive(Debug, Clone)]
pub struct Logo {
    /// Its content type.
    pub kind: String,
    /// The picture.
    pub picture: Vec<u8>,
    /// Its entity tag.
    pub etag: String,
}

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
        allowed(viewer, whose)?;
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

    /// The themes an administrator imported, as (ID, JSON), by ID.
    pub async fn imported_themes(&self) -> Result<Vec<(String, String)>, Error> {
        self.inner
            .db
            .read(|c| {
                let mut q = c.prepare_cached("SELECT id, document FROM themes ORDER BY id")?;
                let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// Keeps a theme the caller checked, in place of an imported one with the same ID. Takes an administrator.
    pub async fn import_theme(&self, viewer: &Viewer, id: &str, document: String) -> Result<(), Error> {
        admin(viewer)?;
        if document.len() > MOST_THEME {
            return Err(Error::invalid("/theme", "is too long"));
        }
        let id = id.to_owned();
        self.inner
            .db
            .write(move |tx| {
                let kept: i64 = tx.query_row("SELECT count(*) FROM themes WHERE id <> ?1", [&id], |r| r.get(0))?;
                if kept >= MOST_THEMES {
                    return Err(Error::Conflict("The server has as many themes as it keeps. Delete one first."));
                }
                tx.execute(
                    "INSERT INTO themes (id, document, imported_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (id) DO UPDATE SET document = ?2, imported_at = ?3",
                    params![id, document, now()],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        self.tell(Change::Server);
        Ok(())
    }

    /// Deletes an imported theme. Takes an administrator.
    pub async fn delete_theme(&self, viewer: &Viewer, id: &str) -> Result<(), Error> {
        admin(viewer)?;
        let id = id.to_owned();
        let gone = self.inner.db.write(move |tx| Ok::<_, Error>(tx.execute("DELETE FROM themes WHERE id = ?1", [id])?));
        if gone.await? == 0 {
            return Err(Error::NotFound);
        }
        self.tell(Change::Server);
        Ok(())
    }

    /// The logo's entity tag, without reading the picture.
    pub async fn logo_tag(&self) -> Result<Option<String>, Error> {
        self.inner
            .db
            .read(|c| {
                c.query_row("SELECT etag FROM server_logo WHERE id = 1", [], |r| r.get(0))
                    .optional()
                    .map_err(Error::from)
            })
            .await
    }

    /// The server's logo, when it has one.
    pub async fn logo(&self) -> Result<Option<Logo>, Error> {
        self.inner
            .db
            .read(|c| {
                c.query_row("SELECT kind, picture, etag FROM server_logo WHERE id = 1", [], |r| {
                    Ok(Logo { kind: r.get(0)?, picture: r.get(1)?, etag: r.get(2)? })
                })
                .optional()
                .map_err(Error::from)
            })
            .await
    }

    /// Keeps a logo the caller checked, in place of the one kept. Takes an administrator.
    pub async fn set_logo(&self, viewer: &Viewer, kind: &str, picture: Vec<u8>) -> Result<String, Error> {
        admin(viewer)?;
        if picture.len() > MOST_LOGO {
            return Err(Error::invalid("", "is larger than 2 MiB"));
        }
        let sum = Sha256::new().chain_update(kind.as_bytes()).chain_update(&picture).finalize();
        let etag = format!("\"logo-{}\"", sum.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>());
        let (kind, tag) = (kind.to_owned(), etag.clone());
        self.inner
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO server_logo (id, kind, picture, etag, set_at) VALUES (1, ?1, ?2, ?3, ?4)
                     ON CONFLICT (id) DO UPDATE SET kind = ?1, picture = ?2, etag = ?3, set_at = ?4",
                    params![kind, picture, tag, now()],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        self.tell(Change::Server);
        Ok(etag)
    }

    /// Takes the logo away. Takes an administrator.
    pub async fn remove_logo(&self, viewer: &Viewer) -> Result<(), Error> {
        admin(viewer)?;
        self.inner.db.write(|tx| Ok::<_, Error>(tx.execute("DELETE FROM server_logo", [])?)).await?;
        self.tell(Change::Server);
        Ok(())
    }
}

pub(crate) fn admin(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotAllowed("That takes an administrator.")) }
}
