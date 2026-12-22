// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How pages and the menu are arranged: a profile's own, and what an administrator set for everyone. What an
//! arrangement holds is the page renderer's business; the core keeps it and says who may change which.

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Core, Error, Viewer, events::Change};

/// Whose arrangement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrangedFor {
    /// The person's own.
    Me,
    /// What every profile starts from. Changing it takes an administrator.
    Everyone,
}

/// The longest arrangement kept, in bytes of JSON.
const MOST: usize = 16 << 10;

impl Core {
    /// The arrangement kept for `page`, as JSON, or `None` when nothing is changed.
    pub async fn arrangement(&self, viewer: &Viewer, page: &str, whose: ArrangedFor) -> Result<Option<String>, Error> {
        // Everyone's is read only where it can be changed: by an administrator. A person sees it on the page itself.
        if whose == ArrangedFor::Everyone {
            allowed(viewer, whose)?;
        }
        let (owner, page) = (owner(viewer, whose), page.to_owned());
        let read = self.inner.db.read(move |c| {
            c.query_row(
                "SELECT personal FROM arrangements WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND page = ?2",
                params![owner, page],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(Error::from)
        });
        read.await
    }

    /// The arrangement a page is drawn with for this person: their own, or else everyone's.
    pub async fn arrangement_in_use(&self, viewer: &Viewer, page: &str) -> Result<Option<String>, Error> {
        let (account, page) = (viewer.account.id, page.to_owned());
        let read = self.inner.db.read(move |c| {
            c.query_row(
                "SELECT personal FROM arrangements WHERE (account_id = ?1 OR account_id IS NULL) AND page = ?2
                 ORDER BY account_id IS NULL LIMIT 1",
                params![account, page],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(Error::from)
        });
        read.await
    }

    /// Keeps an arrangement the caller checked, in place of what was kept. Tells the person's devices, or everyone's.
    pub async fn arrange(
        &self,
        viewer: &Viewer,
        page: &str,
        whose: ArrangedFor,
        personal: String,
    ) -> Result<(), Error> {
        allowed(viewer, whose)?;
        if personal.len() > MOST {
            return Err(Error::Invalid { field: "/personal".into(), message: "is too long".into() });
        }
        let (owner, page) = (owner(viewer, whose), page.to_owned());
        let write = self.inner.db.write(move |tx| {
            tx.execute(
                "DELETE FROM arrangements WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND page = ?2",
                params![owner, page],
            )?;
            tx.execute(
                "INSERT INTO arrangements (account_id, page, personal) VALUES (?1, ?2, ?3)",
                params![owner, page, personal],
            )?;
            Ok::<_, Error>(())
        });
        write.await?;
        self.told(viewer, whose);
        Ok(())
    }

    /// Puts a page back as it was, for the person or (an administrator) for everyone.
    pub async fn put_back(&self, viewer: &Viewer, page: &str, whose: ArrangedFor) -> Result<(), Error> {
        allowed(viewer, whose)?;
        let (owner, page) = (owner(viewer, whose), page.to_owned());
        let write = self.inner.db.write(move |tx| {
            tx.execute(
                "DELETE FROM arrangements WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND page = ?2",
                params![owner, page],
            )?;
            Ok::<_, Error>(())
        });
        write.await?;
        self.told(viewer, whose);
        Ok(())
    }

    fn told(&self, viewer: &Viewer, whose: ArrangedFor) {
        self.tell(match whose {
            ArrangedFor::Me => Change::Me(viewer.account.id),
            ArrangedFor::Everyone => Change::Server,
        });
    }
}

fn owner(viewer: &Viewer, whose: ArrangedFor) -> Option<i64> {
    (whose == ArrangedFor::Me).then_some(viewer.account.id)
}

fn allowed(viewer: &Viewer, whose: ArrangedFor) -> Result<(), Error> {
    if !may_arrange(viewer) {
        return Err(Error::NotAllowed("A guest can't arrange pages."));
    }
    if whose == ArrangedFor::Everyone && !viewer.is_admin() {
        return Err(Error::NotAllowed("Arranging a page for everyone takes an administrator."));
    }
    Ok(())
}

/// Whether this person may arrange pages for themselves: everyone but a guest.
pub fn may_arrange(viewer: &Viewer) -> bool {
    viewer.account.role != crate::Role::Guest
}
