// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A parent on a child's own device: with the parents' PIN, or with the name and password of someone who looks after
//! that child, the child gets more time or other limits without the device signing in to another account.

use wms_db::rusqlite::OptionalExtension;

use crate::accounts::{self, Account, name_key};
use crate::limits::{AgeLimit, KindAges};
use crate::{Core, Error, Limits, Origin, TimeRules, Verdict, Viewer};

/// The most time a parent gives at once on a child's device.
pub const MOST_MINUTES: u16 = 240;

/// How a parent shows that they're there.
#[derive(Clone)]
pub enum Consent {
    /// The parents' PIN.
    Pin(String),
    /// Someone who looks after the child, by the name and password they sign in with.
    Parent {
        /// Their name.
        name: String,
        /// Their password.
        password: String,
    },
}

impl std::fmt::Debug for Consent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Consent::Pin(_) => "Pin",
            Consent::Parent { .. } => "Parent",
        })
    }
}

/// What a parent may set on the child's own device. Each part takes the place of what was set, and `None` is no limit.
/// Everything else is for the profile's page.
#[derive(Debug, Clone, Default)]
pub struct OwnLimits {
    /// By age rating.
    pub ages: Option<AgeLimit>,
    /// By age rating, for one kind of title.
    pub kinds: KindAges,
    /// When, and how long each day.
    pub time: Option<TimeRules>,
}

impl Core {
    /// Gives the account of this device `minutes` more today, because a parent who is there says so.
    pub async fn ask_for_time(
        &self,
        viewer: &Viewer,
        consent: Consent,
        minutes: u16,
        origin: Origin,
    ) -> Result<Verdict, Error> {
        if !(1..=MOST_MINUTES).contains(&minutes) {
            return Err(Error::invalid("/minutes", "Give between 1 and 240 minutes."));
        }
        self.agreed(viewer, consent, origin).await?;
        self.add_time(viewer.account.id, minutes).await?;
        self.screen_time(viewer, viewer.account.id).await
    }

    /// Changes the ages and the times of this device's own child, because a parent who is there says so.
    pub async fn change_own_limits(
        &self,
        viewer: &Viewer,
        consent: Consent,
        change: OwnLimits,
        origin: Origin,
    ) -> Result<Limits, Error> {
        if viewer.account.role.is_adult() {
            return Err(Error::NotAllowed("This profile's limits are changed on its page, by the administrator."));
        }
        if let Some(time) = &change.time {
            time.check("/time")?;
        }
        self.agreed(viewer, consent, origin).await?;
        let id = viewer.account.id;
        // As they are now: they may have changed since this request began.
        let limits = self.limits(viewer, id).await?;
        let limits = Limits { ages: change.ages, kinds: change.kinds, time: change.time, ..limits };
        self.keep_limits(id, limits, move |c| accounts::by_id(c, id)).await
    }

    /// Checks that a parent agrees. Wrong tries count like wrong passwords, for the address and for the PIN or name.
    async fn agreed(&self, viewer: &Viewer, consent: Consent, origin: Origin) -> Result<(), Error> {
        let (child, role) = (viewer.account.id, viewer.account.role);
        if role == crate::Role::Admin {
            return Err(Error::NotAllowed("An administrator has no limits."));
        }
        let (name, password) = match consent {
            Consent::Pin(pin) => {
                self.check_parents_pin(viewer, pin, origin.address).await?;
                tracing::info!(account = child, "a parent agreed on a child's device, with the PIN");
                return Ok(());
            }
            Consent::Parent { name, password } => (name, password),
        };
        let key = name_key(&name);
        self.inner.guessing.begin(origin.address, Some(&key))?;
        let lookup = key.clone();
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {}, a.password_hash FROM accounts a WHERE a.name_key = ?1", Account::COLUMNS);
            let found = c.query_row(&sql, [lookup], |r| Ok((Account::read(r)?, r.get::<_, String>(Account::WIDTH)?)));
            let Some((parent, stored)) = found.optional()? else { return Ok(None) };
            let unlimited = crate::limits::read(c, &parent)?.is_none();
            let may = parent.id != child && accounts::may_look_after(c, parent.role, unlimited, role)?;
            Ok::<_, Error>((may && !stored.is_empty()).then_some((parent.id, stored)))
        });
        let (parent, stored) = read.await?.unzip();
        // Without a parent of that name it takes as long as a real check, so names can't be told apart.
        let right = self.inner.passwords.check(password, stored).await?;
        let (Some(parent), true) = (parent, right) else {
            tracing::warn!(account = child, address = %origin.address, "a child's device was given a wrong parent's password");
            return Err(Error::NotAParent);
        };
        self.inner.guessing.right(origin.address, Some(&key));
        tracing::info!(account = child, parent, "a parent agreed on a child's device");
        Ok(())
    }
}
