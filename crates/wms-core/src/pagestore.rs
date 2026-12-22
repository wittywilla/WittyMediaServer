// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages and the menu administrators saved, each version kept: the one the apps are shown, a draft nobody sees
//! yet, and the history to go back to. What a page holds is the page renderer's business, as JSON it checked.

use sha2::{Digest, Sha256};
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

/// The revision of a page nobody ever saved.
pub const NEVER_SAVED: &str = "0.0.0";

/// Why a save is refused when the page was changed after it was opened.
const STALE: &str = "Someone else saved in the meantime. Open it again and make your changes on what's there now.";

/// One page to keep: its ID, its kind and its JSON.
#[derive(Debug, Clone)]
pub struct PageToSave {
    /// The page's ID.
    pub page: String,
    /// Its kind; "" for the menu.
    pub kind: String,
    /// Its JSON.
    pub document: String,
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

    /// What names the state a page is in: its newest version, the one in use and the draft. A save says which state
    /// it was made from. Takes an administrator.
    pub async fn page_revision(&self, viewer: &Viewer, page: &str) -> Result<String, Error> {
        admin(viewer)?;
        let page = page.to_owned();
        self.inner.db.read(move |c| revision(c, &page)).await
    }

    /// The same for the whole store: it changes when any page does. Takes an administrator.
    pub async fn pages_revision(&self, viewer: &Viewer) -> Result<String, Error> {
        admin(viewer)?;
        self.inner.db.read(store_revision).await
    }

    /// Saves a version of a page the caller checked, as the draft or (with `publish`) for everyone to see, which
    /// drops the draft. With `from`, the page's revision, it's refused when the page changed since. Takes an
    /// administrator. Gives the version's number.
    pub async fn save_page(
        &self,
        viewer: &Viewer,
        page: PageToSave,
        note: &str,
        publish: bool,
        from: Option<String>,
    ) -> Result<i64, Error> {
        admin(viewer)?;
        fits(&page)?;
        let (note, by) = (note.to_owned(), viewer.account.name.clone());
        let id = self
            .inner
            .db
            .write(move |tx| {
                if from.is_some_and(|from| revision(tx, &page.page).is_ok_and(|now| now != from)) {
                    return Err(Error::Conflict(STALE));
                }
                keep(tx, &page, &by, &note, publish)
            })
            .await?;
        if publish {
            self.tell(Change::Server);
        }
        Ok(id)
    }

    /// Saves several pages at once, all or none. With `replacing`, the store's revision, they take the place of
    /// everything stored: it's refused when anything changed since, and every page not among them goes back to the
    /// built-in one (`publish`) or loses its draft. Takes an administrator.
    pub async fn save_pages(
        &self,
        viewer: &Viewer,
        pages: Vec<PageToSave>,
        note: &str,
        publish: bool,
        replacing: Option<String>,
    ) -> Result<(), Error> {
        admin(viewer)?;
        pages.iter().try_for_each(fits)?;
        let (note, by) = (note.to_owned(), viewer.account.name.clone());
        self.inner
            .db
            .write(move |tx| {
                if let Some(from) = replacing {
                    if store_revision(tx)? != from {
                        return Err(Error::Conflict(STALE));
                    }
                    let named: Vec<&str> = pages.iter().map(|p| p.page.as_str()).collect();
                    let named = serde_json::to_string(&named).map_err(|e| Error::Kept(e.to_string()))?;
                    let set = if publish { "published = NULL, draft = NULL" } else { "draft = NULL" };
                    let sql =
                        format!("UPDATE page_heads SET {set} WHERE page NOT IN (SELECT value FROM json_each(?1))");
                    tx.execute(&sql, [named])?;
                }
                for page in &pages {
                    keep(tx, page, &by, &note, publish)?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        self.tell(Change::Server);
        Ok(())
    }

    /// Shows everyone the draft. Without `over`, it's refused when the page was published again since the draft was
    /// begun. Takes an administrator. Gives the version's number.
    pub async fn publish_draft(&self, viewer: &Viewer, page: &str, over: bool) -> Result<i64, Error> {
        admin(viewer)?;
        let page = page.to_owned();
        let id = self
            .inner
            .db
            .write(move |tx| {
                let head = head(tx, &page)?.ok_or(Error::NotFound)?;
                let draft = head.draft.ok_or(Error::NotFound)?;
                let base: i64 =
                    tx.query_row("SELECT draft_base FROM page_heads WHERE page = ?1", [&page], |r| r.get(0))?;
                if !over && base != head.published.unwrap_or_default() {
                    return Err(Error::Conflict(
                        "This was published again since the draft was begun. Compare them, then publish over it or drop the draft.",
                    ));
                }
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

fn fits(page: &PageToSave) -> Result<(), Error> {
    if page.document.len() > MOST_PAGE {
        return Err(Error::invalid("/document", "is too long"));
    }
    Ok(())
}

fn keep(tx: &Transaction<'_>, page: &PageToSave, by: &str, note: &str, publish: bool) -> Result<i64, Error> {
    let id = add_version(tx, &page.page, &page.kind, &page.document, by, note)?;
    let sql = if publish {
        "INSERT INTO page_heads (page, published) VALUES (?1, ?2)
         ON CONFLICT (page) DO UPDATE SET published = ?2, draft = NULL"
    } else {
        "INSERT INTO page_heads (page, draft) VALUES (?1, ?2) ON CONFLICT (page) DO UPDATE SET
         draft_base = CASE WHEN draft IS NULL THEN ifnull(published, 0) ELSE draft_base END, draft = ?2"
    };
    tx.execute(sql, params![page.page, id])?;
    prune(tx, &page.page)?;
    Ok(id)
}

fn revision(c: &Connection, page: &str) -> Result<String, Error> {
    let found = head(c, page)?;
    let newest: i64 =
        c.query_row("SELECT ifnull(max(id), 0) FROM page_versions WHERE page = ?1", [page], |r| r.get(0))?;
    let (published, draft) = found.map_or((None, None), |h| (h.published, h.draft));
    Ok(format!("{newest}.{}.{}", published.unwrap_or_default(), draft.unwrap_or_default()))
}

fn store_revision(c: &Connection) -> Result<String, Error> {
    let mut q =
        c.prepare_cached("SELECT page, ifnull(published, 0), ifnull(draft, 0) FROM page_heads ORDER BY page")?;
    let rows = q.query_map([], |r| {
        Ok(format!("{}:{}:{};", r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
    })?;
    let mut all = Sha256::new();
    for row in rows {
        all.update(row?.as_bytes());
    }
    Ok(all.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect())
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
