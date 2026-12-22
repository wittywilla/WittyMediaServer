// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How pages and the menu are arranged: a profile's own, and what an administrator set for everyone, each for one kind
//! of device or for any. What an arrangement holds is the page renderer's business; the core keeps it and says who may
//! change which.

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Core, Error, Viewer, events::Change, limits::Feature};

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

/// The kinds of device an arrangement can be for, in WittyScreens' words.
pub const FORM_FACTORS: [&str; 6] = ["tv", "phone", "tablet", "desktop", "web", "headset"];

impl Core {
    /// The arrangement kept for `page` on `form_factor` ("" for any device), as JSON, or `None` when nothing is
    /// changed.
    pub async fn arrangement(
        &self,
        viewer: &Viewer,
        page: &str,
        whose: ArrangedFor,
        form_factor: &str,
    ) -> Result<Option<String>, Error> {
        // Everyone's is read only where it can be changed: by an administrator. A person sees it on the page itself.
        if whose == ArrangedFor::Everyone {
            allowed(viewer, whose)?;
        }
        let device = device(form_factor)?;
        let (owner, page) = (owner(viewer, whose), page.to_owned());
        let read = self.inner.db.read(move |c| {
            c.query_row(
                "SELECT personal FROM arrangements
                 WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND page = ?2 AND form_factor = ?3",
                params![owner, page, device],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(Error::from)
        });
        read.await
    }

    /// The arrangement a page is drawn with for this person on this kind of device: their own for it, else their own
    /// for any, else everyone's for it, else everyone's for any. Without `own`, only everyone's.
    pub async fn arrangement_in_use(
        &self,
        viewer: &Viewer,
        page: &str,
        form_factor: &str,
        own: bool,
    ) -> Result<Option<String>, Error> {
        let (account, page, device) = (own.then_some(viewer.account.id), page.to_owned(), form_factor.to_owned());
        let read = self.inner.db.read(move |c| {
            c.query_row(
                "SELECT personal FROM arrangements
                 WHERE (account_id = ?1 OR account_id IS NULL) AND page = ?2 AND form_factor IN (?3, '')
                 ORDER BY account_id IS NULL, form_factor = '' LIMIT 1",
                params![account, page, device],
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
        form_factor: &str,
        personal: String,
    ) -> Result<(), Error> {
        allowed_to_rearrange(viewer, whose)?;
        if personal.len() > MOST {
            return Err(Error::Invalid { field: "/personal".into(), message: "is too long".into() });
        }
        let device = device(form_factor)?;
        let (owner, page) = (owner(viewer, whose), page.to_owned());
        let write = self.inner.db.write(move |tx| {
            tx.execute(
                "DELETE FROM arrangements WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND page = ?2 AND form_factor = ?3",
                params![owner, page, device],
            )?;
            tx.execute(
                "INSERT INTO arrangements (account_id, page, form_factor, personal) VALUES (?1, ?2, ?3, ?4)",
                params![owner, page, device, personal],
            )?;
            Ok::<_, Error>(())
        });
        write.await?;
        self.told(viewer, whose);
        Ok(())
    }

    /// Puts a page back as it was on `form_factor` ("" for any), for the person or (an administrator) for everyone.
    pub async fn put_back(
        &self,
        viewer: &Viewer,
        page: &str,
        whose: ArrangedFor,
        form_factor: &str,
    ) -> Result<(), Error> {
        allowed_to_rearrange(viewer, whose)?;
        let device = device(form_factor)?;
        let (owner, page) = (owner(viewer, whose), page.to_owned());
        let write = self.inner.db.write(move |tx| {
            tx.execute(
                "DELETE FROM arrangements WHERE ifnull(account_id, 0) = ifnull(?1, 0) AND page = ?2 AND form_factor = ?3",
                params![owner, page, device],
            )?;
            Ok::<_, Error>(())
        });
        write.await?;
        self.told(viewer, whose);
        Ok(())
    }

    pub(crate) fn told(&self, viewer: &Viewer, whose: ArrangedFor) {
        self.tell(match whose {
            ArrangedFor::Me => Change::Me(viewer.account.id),
            ArrangedFor::Everyone => Change::Server,
        });
    }
}

/// A form factor as it's kept: one of [`FORM_FACTORS`], or "" for any.
pub(crate) fn device(form_factor: &str) -> Result<String, Error> {
    if form_factor.is_empty() || FORM_FACTORS.contains(&form_factor) {
        Ok(form_factor.to_owned())
    } else {
        Err(Error::invalid("/formFactor", "isn't a kind of device"))
    }
}

pub(crate) fn owner(viewer: &Viewer, whose: ArrangedFor) -> Option<i64> {
    (whose == ArrangedFor::Me).then_some(viewer.account.id)
}

pub(crate) fn allowed(viewer: &Viewer, whose: ArrangedFor) -> Result<(), Error> {
    if !may_arrange(viewer) {
        return Err(Error::NotAllowed("A guest can't arrange pages."));
    }
    if whose == ArrangedFor::Everyone && !viewer.is_admin() {
        return Err(Error::NotAllowed("Arranging a page for everyone takes an administrator."));
    }
    Ok(())
}

/// [`allowed`] for where things go on a page: their own arrangement is also kept from a profile whose limits turn
/// rearranging off. What an administrator arranges for everyone is not.
pub(crate) fn allowed_to_rearrange(viewer: &Viewer, whose: ArrangedFor) -> Result<(), Error> {
    allowed(viewer, whose)?;
    if whose == ArrangedFor::Me && !viewer.limits.can(Feature::EditLayout) {
        return Err(Error::FeatureOff(Feature::EditLayout));
    }
    Ok(())
}

/// Whether this person may rearrange pages for themselves: what [`may_arrange`] says, unless their limits turn it off.
/// While it is off what they had arranged is kept and not used.
pub fn may_rearrange(viewer: &Viewer) -> bool {
    may_arrange(viewer) && viewer.limits.can(Feature::EditLayout)
}

/// Whether this person may keep choices about how pages look for themselves: everyone but a guest.
pub fn may_arrange(viewer: &Viewer) -> bool {
    viewer.account.role != crate::Role::Guest
}
