// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a child can change on their own device once a parent says so: their time rules and age limits, and more screen
//! time for today. The parent says so with the parents' PIN, or with the name and password of someone who looks after
//! the account. Wrong tries are counted like wrong sign-ins, so neither can be guessed.

use std::net::IpAddr;

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{
    Account, AgeLimit, Core, Error, KindAges, Limits, MediaKind, Role, TimeRules, Turn, Verdict, Viewer, accounts,
    accounts::name_key, events::Change, limits, settings, two_factor,
};

/// The most extra time a parent gives at a child's device in one go, in minutes.
pub const MAX_ASKED_MINUTES: u16 = 240;
/// The highest age a limit can name.
const MAX_AGE: u8 = 21;
/// What someone is told who sent neither a PIN nor a name and password.
const ASK_A_PARENT: &str = "It takes the parents' PIN, or the name and password of someone who manages this profile.";

/// What shows a parent is there.
#[derive(Clone)]
pub enum Consent {
    /// The parents' PIN.
    Pin(String),
    /// The name and password of someone who looks after the account.
    Password {
        /// Their name.
        name: String,
        /// Their password.
        password: String,
        /// Their two-factor code, when they have that on.
        code: Option<String>,
    },
}

impl std::fmt::Debug for Consent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Consent::Pin(_) => "Consent::Pin",
            Consent::Password { .. } => "Consent::Password",
        })
    }
}

/// What a child's own limits are changed to. What's `None` or missing stays.
#[derive(Debug, Clone, Default)]
pub struct OwnLimitsChange {
    /// The new time rules. Ones that limit nothing take the rules away.
    pub time: Option<TimeRules>,
    /// The highest age rating for every kind of title, or -1 for no limit.
    pub max_age: Option<i16>,
    /// The same for single kinds of title; -1 is no limit for that kind.
    pub kinds: Vec<(MediaKind, i16)>,
}

impl OwnLimitsChange {
    fn check(&self) -> Result<(), Error> {
        let ages = |age: i16| (-1..=i16::from(MAX_AGE)).contains(&age);
        let wrong = |field: String| Error::invalid(field, "The age limit is 0 to 21, or -1 for none.");
        if self.max_age.is_some_and(|a| !ages(a)) {
            return Err(wrong("/maxAge".into()));
        }
        for (kind, age) in &self.kinds {
            if !ages(*age) || *kind == MediaKind::Other {
                return Err(wrong(format!("/kinds/{}", kind.as_str())));
            }
        }
        match &self.time {
            Some(time) => time.check("/time"),
            None => Ok(()),
        }
    }

    fn apply(self, limits: &mut Limits) {
        if let Some(time) = self.time {
            limits.time = Some(time).filter(|t| !t.is_empty());
        }
        // Whether titles with no rating are allowed isn't a child's to change: it stays, and a new limit starts strict.
        let unrated = limits.ages.is_some_and(|a| a.unrated);
        if let Some(age) = self.max_age {
            limits.ages = u8::try_from(age).ok().map(|age| AgeLimit { age, unrated });
        }
        for (kind, age) in self.kinds {
            let unrated = limits.kinds.of(kind).map_or(unrated, |a| a.unrated);
            // A kind with no limit of its own follows the general one, so "none" is written as the widest limit.
            let limit =
                u8::try_from(age).map_or(AgeLimit { age: MAX_AGE, unrated: true }, |age| AgeLimit { age, unrated });
            set_kind(&mut limits.kinds, kind, limit);
        }
    }
}

fn set_kind(kinds: &mut KindAges, kind: MediaKind, limit: AgeLimit) {
    let slot = match kind {
        MediaKind::Film => &mut kinds.film,
        MediaKind::Tv => &mut kinds.tv,
        MediaKind::Game => &mut kinds.game,
        MediaKind::Music => &mut kinds.music,
        MediaKind::Book => &mut kinds.book,
        MediaKind::Other => return,
    };
    *slot = Some(limit);
}

impl Core {
    /// Checks that a parent agrees to what `child` asks, and says who it was.
    async fn parents_consent(
        &self,
        child: &Viewer,
        consent: Option<Consent>,
        address: IpAddr,
    ) -> Result<String, Error> {
        match consent.ok_or(Error::NotAllowed(ASK_A_PARENT))? {
            Consent::Pin(pin) => {
                self.check_parents_pin(child, pin, address).await?;
                Ok("the parents' PIN".into())
            }
            Consent::Password { name, password, code } => {
                self.check_manager(child, &name, password, code, address).await
            }
        }
    }

    /// Checks the name and password of someone who looks after `child`. Tries count for that name and the address, as
    /// signing in does. A wrong password, and a right one from someone who doesn't look after the child, are refused
    /// alike, and both stay counted.
    async fn check_manager(
        &self,
        child: &Viewer,
        name: &str,
        password: String,
        code: Option<String>,
        address: IpAddr,
    ) -> Result<String, Error> {
        let key = name_key(name);
        self.inner.guessing.begin(address, Some(&key))?;
        let lookup = key.clone();
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {}, a.password_hash FROM accounts a WHERE a.name_key = ?1", Account::COLUMNS);
            let row = c.query_row(&sql, [lookup], |r| Ok((Account::read(r)?, r.get::<_, String>(Account::WIDTH)?)));
            Ok::<_, Error>(row.optional()?)
        });
        let (account, stored) = read.await?.unzip();
        let right = self.inner.passwords.check(Turn::SignedIn, password, stored.filter(|s| !s.is_empty())).await?;
        let (Some(parent), true) = (account, right) else {
            tracing::warn!(target: "auth", account = child.account.id, %address, "a parent's consent was refused");
            return Err(Error::WrongPassword);
        };
        let (child_id, role) = (child.account.id, child.account.role);
        let write = self.inner.db.write(move |tx| {
            let theirs = limits::read(tx, &parent)?;
            if parent.id == child_id || !accounts::manages(tx, parent.role, &theirs, role)? {
                return Err(Error::WrongPassword);
            }
            if two_factor::is_on(tx, parent.id)? {
                let code = code.ok_or(Error::CodeNeeded)?;
                if !two_factor::use_code(tx, parent.id, &code)? {
                    return Err(Error::CodeWrong);
                }
            }
            Ok(parent.name)
        });
        let by = write.await?;
        self.inner.guessing.right(address, Some(&key));
        Ok(by)
    }

    /// Changes a kids' or guest account's own time rules and age limits, with a parent's consent. Nothing else of its
    /// limits can be changed this way.
    pub async fn change_own_limits(
        &self,
        viewer: &Viewer,
        change: OwnLimitsChange,
        consent: Option<Consent>,
        address: IpAddr,
    ) -> Result<(), Error> {
        if viewer.account.role.is_adult() {
            return Err(Error::NotAllowed("This profile's limits are changed in Settings."));
        }
        change.check()?;
        let by = self.parents_consent(viewer, consent, address).await?;
        let account = viewer.account.clone();
        let id = account.id;
        let write = self.inner.db.write(move |tx| {
            let mut limits = limits::read(tx, &account)?;
            change.apply(&mut limits);
            let json = serde_json::to_string(&limits).map_err(|e| Error::Kept(e.to_string()))?;
            tx.execute("UPDATE accounts SET limits = ?1 WHERE id = ?2", params![json, account.id])?;
            Ok::<_, Error>(())
        });
        write.await?;
        tracing::info!(target: "auth", audit = true, account = id, %by, "limits were changed on the profile's own device");
        self.account_changed(id);
        self.tell(Change::Accounts);
        Ok(())
    }

    /// Gives the account asking more time today, with a parent's consent.
    pub async fn ask_for_time(
        &self,
        viewer: &Viewer,
        minutes: u16,
        consent: Option<Consent>,
        address: IpAddr,
    ) -> Result<Verdict, Error> {
        if viewer.account.role == Role::Admin {
            return Err(Error::NotAllowed("An administrator has no screen time to add to."));
        }
        if !(1..=MAX_ASKED_MINUTES).contains(&minutes) {
            return Err(Error::invalid("/minutes", "Ask for 1 to 240 minutes."));
        }
        let by = self.parents_consent(viewer, consent, address).await?;
        let account = viewer.account.id;
        self.add_time(account, minutes).await?;
        tracing::info!(target: "auth", audit = true, account, minutes, %by, "extra screen time was given");
        self.screen_time(viewer, account).await
    }

    /// Whether there's a parents' PIN, and whether leaving this account on its device takes it.
    pub async fn parents_pin_state(&self, viewer: &Viewer) -> Result<(bool, bool), Error> {
        let set = self.inner.db.read(settings::parents_pin).await?.is_some();
        Ok((set, self.kept(viewer).await?))
    }
}
