// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages and the menu administrators saved, each version kept: the one the apps are shown, a draft nobody sees
//! yet, and the history to go back to. What a page holds is the page renderer's business, as JSON it checked.

use wms_db::rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::{Core, Error, Viewer, events::Change, looks::admin, now};

/// The longest page kept, in bytes of JSON.
pub const MOST_PAGE: usize = 256 << 10;
/// The most versions kept of one page. The oldest go first, never the published one or the draft.
const KEEP: i64 = 50;
/// The most pages the store keeps.
const MOST_PAGES: i64 = 500;

/// Which versions of a stored page are in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageHead {
    /// The page's ID.
    pub page: String,
    /// The version the apps are shown, when it isn't the built-in page.
    pub published: Option<i64>,
    /// The version being worked on.
    pub draft: Option<i64>,
    /// When the newest version was saved.
    pub saved_at: i64,
}

/// One saved version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageVersion {
    /// Its number, across every page.
    pub id: i64,
    /// When it was saved.
    pub saved_at: i64,
    /// Who saved it.
    pub saved_by: String,
    /// What they said about it.
    pub note: String,
}

impl Core {
    /// The documents the apps are shown in place of the built-in ones, as (page, JSON): the page with this ID, and
    /// every page of this kind (none for ""). Read for every person.
    pub async fn published_pages(&self, page: &str, kind: &str) -> Result<Vec<(String, String)>, Error> {
        let (page, kind) = (page.to_owned(), kind.to_owned());
        self.inner
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT h.page, v.document FROM page_heads h JOIN page_versions v ON v.id = h.published
                     WHERE h.page = ?1 OR (?2 <> '' AND v.kind = ?2) ORDER BY h.page",
                )?;
                let rows = q.query_map(params![page, kind], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// The documents the apps are shown in place of the built-in ones, for these page IDs, as (page, JSON).
    pub async fn published_named(&self, pages: Vec<String>) -> Result<Vec<(String, String)>, Error> {
        let pages = serde_json::to_string(&pages).map_err(|e| Error::Kept(e.to_string()))?;
        self.inner
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT h.page, v.document FROM page_heads h JOIN page_versions v ON v.id = h.published
                     WHERE h.page IN (SELECT value FROM json_each(?1)) ORDER BY h.page",
                )?;
                let rows = q.query_map([pages], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// Every stored page and which versions are in use. Takes an administrator.
    pub async fn stored_pages(&self, viewer: &Viewer) -> Result<Vec<PageHead>, Error> {
        admin(viewer)?;
        self.inner
            .db
            .read(|c| {
                let mut q = c.prepare_cached(
                    "SELECT h.page, h.published, h.draft, (SELECT max(saved_at) FROM page_versions v WHERE v.page = h.page)
                     FROM page_heads h ORDER BY h.page",
                )?;
                let rows = q.query_map([], |r| {
                    Ok(PageHead {
                        page: r.get(0)?,
                        published: r.get(1)?,
                        draft: r.get(2)?,
                        saved_at: r.get::<_, Option<i64>>(3)?.unwrap_or_default(),
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// Which versions of a page are in use, when it was ever saved. Takes an administrator.
    pub async fn page_head(&self, viewer: &Viewer, page: &str) -> Result<Option<PageHead>, Error> {
        admin(viewer)?;
        let page = page.to_owned();
        self.inner.db.read(move |c| head(c, &page)).await
    }

    /// One version of a page, as JSON. Takes an administrator.
    pub async fn page_version(&self, viewer: &Viewer, page: &str, version: i64) -> Result<String, Error> {
        admin(viewer)?;
        let page = page.to_owned();
        self.inner
            .db
            .read(move |c| {
                c.query_row(
                    "SELECT document FROM page_versions WHERE page = ?1 AND id = ?2",
                    params![page, version],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(Error::NotFound)
            })
            .await
    }

    /// The versions of a page, newest first. Takes an administrator.
    pub async fn page_history(&self, viewer: &Viewer, page: &str) -> Result<Vec<PageVersion>, Error> {
        admin(viewer)?;
        let page = page.to_owned();
        self.inner
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT id, saved_at, saved_by, note FROM page_versions WHERE page = ?1 ORDER BY id DESC",
                )?;
                let rows = q.query_map([page], |r| {
                    Ok(PageVersion { id: r.get(0)?, saved_at: r.get(1)?, saved_by: r.get(2)?, note: r.get(3)? })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
            })
            .await
    }

    /// Saves a version of a page the caller checked, as the draft or (with `publish`) for everyone to see, which
    /// drops the draft. Takes an administrator. Gives the version's number.
    pub async fn save_page(
        &self,
        viewer: &Viewer,
        page: &str,
        kind: &str,
        document: String,
        note: &str,
        publish: bool,
    ) -> Result<i64, Error> {
        admin(viewer)?;
        if document.len() > MOST_PAGE {
            return Err(Error::invalid("/document", "is too long"));
        }
        let (page, kind, note, by) = (page.to_owned(), kind.to_owned(), note.to_owned(), viewer.account.name.clone());
        let id = self
            .inner
            .db
            .write(move |tx| {
                let id = add_version(tx, &page, &kind, &document, &by, &note)?;
                let sql = if publish {
                    "INSERT INTO page_heads (page, published) VALUES (?1, ?2)
                     ON CONFLICT (page) DO UPDATE SET published = ?2, draft = NULL"
                } else {
                    "INSERT INTO page_heads (page, draft) VALUES (?1, ?2) ON CONFLICT (page) DO UPDATE SET draft = ?2"
                };
                tx.execute(sql, params![page, id])?;
                prune(tx, &page)?;
                Ok::<_, Error>(id)
            })
            .await?;
        if publish {
            self.tell(Change::Server);
        }
        Ok(id)
    }

    /// Shows everyone the draft. Takes an administrator. Gives the version's number.
    pub async fn publish_draft(&self, viewer: &Viewer, page: &str) -> Result<i64, Error> {
        admin(viewer)?;
        let page = page.to_owned();
        let id = self
            .inner
            .db
            .write(move |tx| {
                let draft = head(tx, &page)?.and_then(|h| h.draft).ok_or(Error::NotFound)?;
                tx.execute("UPDATE page_heads SET published = draft, draft = NULL WHERE page = ?1", [&page])?;
                Ok::<_, Error>(draft)
            })
            .await?;
        self.tell(Change::Server);
        Ok(id)
    }

    /// Throws the draft away. It stays in the history. Takes an administrator.
    pub async fn drop_draft(&self, viewer: &Viewer, page: &str) -> Result<(), Error> {
        admin(viewer)?;
        let page = page.to_owned();
        self.inner
            .db
            .write(move |tx| {
                let changed =
                    tx.execute("UPDATE page_heads SET draft = NULL WHERE page = ?1 AND draft IS NOT NULL", [&page])?;
                if changed == 0 { Err(Error::NotFound) } else { Ok(()) }
            })
            .await
    }

    /// Shows everyone the built-in page again. The history stays. Takes an administrator.
    pub async fn unpublish_page(&self, viewer: &Viewer, page: &str) -> Result<(), Error> {
        admin(viewer)?;
        let page = page.to_owned();
        self.inner
            .db
            .write(move |tx| {
                tx.execute("UPDATE page_heads SET published = NULL WHERE page = ?1", [&page])?;
                Ok::<_, Error>(())
            })
            .await?;
        self.tell(Change::Server);
        Ok(())
    }

    /// Shows everyone an earlier version again, as a new version that copies it. Takes an administrator.
    pub async fn roll_back_page(&self, viewer: &Viewer, page: &str, version: i64) -> Result<i64, Error> {
        admin(viewer)?;
        let (page, by) = (page.to_owned(), viewer.account.name.clone());
        let id = self
            .inner
            .db
            .write(move |tx| {
                let (kind, document): (String, String) = tx
                    .query_row(
                        "SELECT kind, document FROM page_versions WHERE page = ?1 AND id = ?2",
                        params![page, version],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .ok_or(Error::NotFound)?;
                let id = add_version(tx, &page, &kind, &document, &by, &format!("Back to version {version}"))?;
                tx.execute("UPDATE page_heads SET published = ?2 WHERE page = ?1", params![page, id])?;
                prune(tx, &page)?;
                Ok::<_, Error>(id)
            })
            .await?;
        self.tell(Change::Server);
        Ok(id)
    }
}

fn head(c: &Connection, page: &str) -> Result<Option<PageHead>, Error> {
    let sql = "SELECT published, draft, (SELECT max(saved_at) FROM page_versions WHERE page = ?1)
               FROM page_heads WHERE page = ?1";
    let found = c.query_row(sql, [page], |r| {
        Ok(PageHead {
            page: page.to_owned(),
            published: r.get(0)?,
            draft: r.get(1)?,
            saved_at: r.get::<_, Option<i64>>(2)?.unwrap_or_default(),
        })
    });
    Ok(found.optional()?)
}

fn add_version(
    tx: &Transaction<'_>,
    page: &str,
    kind: &str,
    document: &str,
    by: &str,
    note: &str,
) -> Result<i64, Error> {
    let known: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM page_heads WHERE page = ?1)", [page], |r| r.get(0))?;
    if !known {
        let pages: i64 = tx.query_row("SELECT count(*) FROM page_heads", [], |r| r.get(0))?;
        if pages >= MOST_PAGES {
            return Err(Error::Conflict("The server keeps as many pages as it can. Delete one first."));
        }
    }
    tx.execute(
        "INSERT INTO page_versions (page, kind, document, saved_by, saved_at, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![page, kind, document, by, now(), note],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Forgets the oldest versions past [`KEEP`], but never one in use.
fn prune(tx: &Transaction<'_>, page: &str) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM page_versions WHERE page = ?1
           AND id NOT IN (SELECT id FROM page_versions WHERE page = ?1 ORDER BY id DESC LIMIT ?2)
           AND id NOT IN (SELECT ifnull(published, 0) FROM page_heads WHERE page = ?1)
           AND id NOT IN (SELECT ifnull(draft, 0) FROM page_heads WHERE page = ?1)",
        params![page, KEEP],
    )?;
    Ok(())
}
