// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an administrator decides about signing in for the whole server: who has to use two-factor sign-in. And what
//! they should know: what is open that needn't be, and who waits after wrong passwords.
//!
//! The rules are read from the database whenever someone's sign-in is looked at, never from memory. So they hold from
//! the next request on, and `wittymediaserver reset-2fa-rule` lifts them beside a running server.

use std::net::IpAddr;

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Account, Core, Error, Lockout, Origin, Role, Settings, Viewer, accounts::name_key, events::Change, settings,
    two_factor,
};

const ADMINS: &str = "two-factor-admins";
const AWAY: &str = "two-factor-away";

/// Who has to sign in with a code as well as a password.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TwoFactorRules {
    /// Every administrator, wherever they are.
    pub admins: bool,
    /// Everyone who is away from home. Kids and guests can't have two-factor sign-in, so they can't use the server
    /// away from home while this is on.
    pub away: bool,
}

/// Rules to change. What's `None` stays.
#[derive(Debug, Clone, Copy, Default)]
pub struct TwoFactorRulesChange {
    /// See [`TwoFactorRules::admins`].
    pub admins: Option<bool>,
    /// See [`TwoFactorRules::away`].
    pub away: Option<bool>,
}

impl TwoFactorRules {
    pub(crate) fn read(c: &Connection) -> Result<TwoFactorRules, Error> {
        // A value that can't be understood counts as on: a broken rule never lets anyone in.
        let on = |key| Ok::<_, Error>(settings::get(c, key)?.is_some_and(|v| v != "false"));
        Ok(TwoFactorRules { admins: on(ADMINS)?, away: on(AWAY)? })
    }

    /// Whether an account needs two-factor sign-in, at home or away from it.
    fn asks(self, account: &Account, home: bool) -> bool {
        (self.admins && account.role == Role::Admin) || (self.away && !home)
    }

    /// Fails when an account needs two-factor sign-in here and doesn't have it on.
    pub(crate) fn check(self, account: &Account, home: bool) -> Result<(), Error> {
        match (self.asks(account, home) && !account.two_factor, account.role.is_adult()) {
            (false, _) => Ok(()),
            (true, true) => Err(Error::TwoFactorSetup),
            (true, false) => Err(Error::TwoFactorAway),
        }
    }
}

fn keep(c: &Connection, key: &str, on: bool) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, if on { "true" } else { "false" }])?;
    Ok(())
}

/// Lifts both rules. For `wittymediaserver reset-2fa-rule`, on the server's own computer: the way back for an
/// administrator who can't get in to lift them. No request can reach this.
pub fn lift_two_factor_rules(c: &Connection) -> Result<(), Error> {
    keep(c, ADMINS, false)?;
    keep(c, AWAY, false)
}

/// Something an administrator should do something about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// An account anyone at home can sign in to, that isn't a child's.
    NoPassword {
        /// Its number.
        id: i64,
        /// The name it signs in with.
        name: String,
    },
    /// An administrator who signs in with a password only.
    AdminWithoutTwoFactor {
        /// Its number.
        id: i64,
        /// The name it signs in with.
        name: String,
    },
    /// The server can be reached from away while there are accounts like those.
    OpenAway,
    /// There are kids' accounts, and no parents' PIN.
    NoParentsPin,
}

/// Who to let try again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// An address. An IPv6 one stands for the whole home it's in.
    Address(IpAddr),
    /// An account, by the name it signs in with.
    Name(String),
}

/// The names an account's wrong tries are counted under: its own at sign-in, and one each for the parents' PIN and
/// for the code that turns two-factor sign-in on.
fn counted_as(id: i64, name: &str) -> [String; 3] {
    [name_key(name), format!("pin:{id}"), format!("code:{id}")]
}

/// Those waiting, with accounts' names in place of what was typed. People type passwords where the name goes, so a name
/// that is no account's is left out. An account that waits for more than one thing is there once, with its longest wait.
pub(crate) fn known_names(c: &Connection, waiting: Vec<Lockout>) -> Result<Vec<Lockout>, Error> {
    let mut query = c.prepare("SELECT id, name FROM accounts")?;
    let accounts: Vec<(i64, String)> =
        query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let mut shown: Vec<Lockout> = Vec::with_capacity(waiting.len());
    // The longest wait comes first.
    for one in waiting {
        let typed = one.name.as_deref();
        let whose = typed.and_then(|t| accounts.iter().find(|(id, name)| counted_as(*id, name).iter().any(|k| k == t)));
        let name = whose.map(|(_, name)| name.clone());
        if name.is_some() && shown.iter().any(|s| s.name == name) {
            continue;
        }
        shown.push(Lockout { name, ..one });
    }
    Ok(shown)
}

fn admins_only(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotAllowed("Only an administrator can do this.")) }
}

impl Viewer {
    /// Fails when the server's rules ask this person for two-factor sign-in where they are, and they don't have it on.
    /// Then they may only set it up.
    pub fn two_factor_met(&self, origin: &Origin) -> Result<(), Error> {
        self.rules.check(&self.account, origin.home)
    }

    /// Whether the server's rules ask this person for two-factor sign-in where they are, on or not.
    pub fn two_factor_asked(&self, origin: &Origin) -> bool {
        self.rules.asks(&self.account, origin.home)
    }
}

impl Core {
    /// Who has to use two-factor sign-in. For administrators.
    pub async fn two_factor_rules(&self, viewer: &Viewer) -> Result<TwoFactorRules, Error> {
        admins_only(viewer)?;
        self.inner.db.read(TwoFactorRules::read).await
    }

    /// Changes who has to use two-factor sign-in. It takes a confirmed session: a stolen one could otherwise lift the
    /// rules, or shut others out. Whoever turns a rule on has two-factor sign-in on themselves, so that there is
    /// always someone who gets in afterwards.
    pub async fn change_two_factor_rules(
        &self,
        viewer: &Viewer,
        change: TwoFactorRulesChange,
    ) -> Result<TwoFactorRules, Error> {
        admins_only(viewer)?;
        viewer.confirmed()?;
        let by = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            let was = TwoFactorRules::read(tx)?;
            let now =
                TwoFactorRules { admins: change.admins.unwrap_or(was.admins), away: change.away.unwrap_or(was.away) };
            let stricter = (now.admins && !was.admins) || (now.away && !was.away);
            if stricter && !two_factor::is_on(tx, by)? {
                return Err(Error::Conflict("Turn on two-factor sign-in for your own account first."));
            }
            keep(tx, ADMINS, now.admins)?;
            keep(tx, AWAY, now.away)?;
            let mut query = tx.prepare("SELECT id FROM accounts WHERE totp_on = 0")?;
            let without: Vec<i64> = query.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok((now, without))
        });
        let (now, without) = write.await?;
        tracing::warn!(audit = true, by, admins = now.admins, away = now.away, "who needs two-factor sign-in changed");
        // What they have open is looked at again now, not at its next turn.
        for account in without {
            self.account_changed(account);
        }
        self.tell(Change::Server);
        Ok(now)
    }

    /// What an administrator should do something about. `open` says whether the server can be reached from away, which
    /// the core doesn't know.
    pub async fn security_findings(&self, viewer: &Viewer, open: bool) -> Result<Vec<Finding>, Error> {
        admins_only(viewer)?;
        let read = self.inner.db.read(move |c| {
            let named = |sql: &str| -> Result<Vec<(i64, String)>, Error> {
                let mut query = c.prepare(sql)?;
                Ok(query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
            };
            let bare =
                named("SELECT id, name FROM accounts WHERE password_hash = '' AND role <> 'kids' ORDER BY name_key")?;
            let admins = named("SELECT id, name FROM accounts WHERE role = 'admin' AND totp_on = 0 ORDER BY name_key")?;
            let kids = "SELECT EXISTS (SELECT 1 FROM accounts WHERE role = 'kids')";
            let kids: bool = c.query_row(kids, [], |r| r.get(0))?;
            let mut found = Vec::new();
            if open && !(bare.is_empty() && admins.is_empty()) {
                found.push(Finding::OpenAway);
            }
            found.extend(admins.into_iter().map(|(id, name)| Finding::AdminWithoutTwoFactor { id, name }));
            found.extend(bare.into_iter().map(|(id, name)| Finding::NoPassword { id, name }));
            if kids && !Settings::read(c)?.parents_pin_set {
                found.push(Finding::NoParentsPin);
            }
            Ok::<_, Error>(found)
        });
        read.await
    }

    /// Lets one address or account try signing in again at once. "Not found" when it isn't waiting.
    pub async fn let_try_again(&self, viewer: &Viewer, who: Waiting) -> Result<(), Error> {
        admins_only(viewer)?;
        let freed = match who {
            Waiting::Address(address) => self.inner.guessing.let_go(Some(address), &[]),
            Waiting::Name(name) => {
                let key = name_key(&name);
                let read = self.inner.db.read(move |c| {
                    let sql = "SELECT id, name FROM accounts WHERE name_key = ?1";
                    Ok::<_, Error>(c.query_row(sql, [key], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
                });
                let (id, name): (i64, String) = read.await?.ok_or(Error::NotFound)?;
                self.inner.guessing.let_go(None, &counted_as(id, &name))
            }
        };
        if !freed {
            return Err(Error::NotFound);
        }
        tracing::info!(audit = true, by = viewer.account.id, "someone who waited after wrong passwords may try again");
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use super::*;

    const HOME: Origin = Origin {
        address: IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 9)),
        here: false,
        home: true,
        secure: false,
        proxied: false,
    };
    const OUT: Origin = Origin {
        address: IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 9)),
        here: false,
        home: false,
        secure: true,
        proxied: false,
    };

    fn account(role: Role, two_factor: bool) -> Account {
        Account {
            id: 1,
            name: "Ada".into(),
            display_name: None,
            role,
            picture: None,
            has_password: true,
            two_factor,
            show_username: false,
            created_at: 0,
        }
    }

    #[test]
    fn who_a_rule_asks() {
        let setup = |r| matches!(r, Err(Error::TwoFactorSetup));
        let away = |r| matches!(r, Err(Error::TwoFactorAway));
        let none = TwoFactorRules::default();
        let admins = TwoFactorRules { admins: true, away: false };
        let out = TwoFactorRules { admins: false, away: true };
        for role in [Role::Admin, Role::Adult, Role::Kids, Role::Guest] {
            assert!(none.check(&account(role, false), false).is_ok(), "{role}: no rule");
            assert!(out.check(&account(role, false), true).is_ok(), "{role}: at home");
            assert_eq!(admins.check(&account(role, false), true).is_err(), role == Role::Admin, "{role}");
        }
        assert!(setup(admins.check(&account(Role::Admin, false), true)));
        assert!(admins.check(&account(Role::Admin, true), false).is_ok(), "they have it");
        assert!(setup(out.check(&account(Role::Adult, false), false)));
        assert!(out.check(&account(Role::Adult, true), false).is_ok());
        // They can't set it up, so they aren't told to.
        assert!(away(out.check(&account(Role::Kids, false), false)));
        assert!(away(out.check(&account(Role::Guest, false), false)));
    }

    /// A server with its first account, and that account's sign-in, confirmed.
    async fn server() -> (tempfile::TempDir, wms_db::Db, Core, String) {
        let folder = tempfile::tempdir().unwrap();
        let db = wms_db::Db::open(folder.path()).unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let here = Origin { here: true, ..HOME };
        let first = core.create_first_account("Ada", "a long password".into(), "d".into(), None, here).await.unwrap();
        let viewer = core.viewer(&first.token).await.unwrap().unwrap();
        core.confirm(&viewer, "a long password".into(), None, HOME.address).await.unwrap();
        (folder, db, core, first.token)
    }

    async fn rule(db: &wms_db::Db, key: &'static str, value: &'static str) {
        let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
        db.write(move |tx| Ok::<_, Error>(tx.execute(sql, [key, value])?)).await.unwrap();
    }

    #[tokio::test]
    async fn a_rule_that_cant_be_read_is_on_and_the_command_lifts_it() {
        let (_folder, db, core, token) = server().await;
        assert!(core.viewer(&token).await.unwrap().unwrap().two_factor_met(&HOME).is_ok());
        rule(&db, ADMINS, "gibberish").await;
        let viewer = core.viewer(&token).await.unwrap().unwrap();
        assert!(matches!(viewer.two_factor_met(&HOME), Err(Error::TwoFactorSetup)));
        assert!(!core.session_alive(viewer.session).await.unwrap(), "what was playing ends");
        assert!(core.viewer_of(viewer.session).await.unwrap().is_none(), "and what was open");
        // As `reset-2fa-rule` does it, beside the running server.
        db.write(|tx| lift_two_factor_rules(tx)).await.unwrap();
        let viewer = core.viewer(&token).await.unwrap().unwrap();
        assert!(viewer.two_factor_met(&HOME).is_ok() && viewer.two_factor_met(&OUT).is_ok());
        assert!(core.session_alive(viewer.session).await.unwrap());
    }

    #[tokio::test]
    async fn a_rule_is_turned_on_only_by_an_administrator_who_keeps_it() {
        let (_folder, _db, core, token) = server().await;
        let on = TwoFactorRulesChange { admins: Some(true), away: None };
        let viewer = core.viewer(&token).await.unwrap().unwrap();
        assert!(matches!(core.change_two_factor_rules(&viewer, on).await, Err(Error::Conflict(_))));
        assert_eq!(core.two_factor_rules(&viewer).await.unwrap(), TwoFactorRules::default(), "nothing changed");
        let setup = core.start_two_factor(&viewer).await.unwrap();
        core.turn_on_two_factor(&viewer, &two_factor::current_code(&setup.secret), HOME.address).await.unwrap();
        let viewer = core.viewer(&token).await.unwrap().unwrap();
        let now = core.change_two_factor_rules(&viewer, on).await.unwrap();
        assert_eq!(now, TwoFactorRules { admins: true, away: false });
        // Turning their own off again leaves them with setting it up, not outside.
        core.turn_off_two_factor(&viewer).await.unwrap();
        let viewer = core.viewer(&token).await.unwrap().unwrap();
        assert!(matches!(viewer.two_factor_met(&HOME), Err(Error::TwoFactorSetup)));
    }

    #[test]
    fn only_accounts_names_are_shown() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE accounts (id INTEGER, name TEXT); INSERT INTO accounts VALUES (7, 'Ada')")
            .unwrap();
        let one = |name: &str, secs| Lockout {
            address: None,
            name: Some(name.into()),
            tries: 11,
            wait: Duration::from_secs(secs),
            since: Duration::ZERO,
        };
        let shown = known_names(&c, vec![one("pin:7", 20), one("hunter two", 9), one("ada", 3)]).unwrap();
        let names: Vec<_> = shown.iter().map(|l| (l.name.as_deref(), l.wait.as_secs())).collect();
        assert_eq!(names, [(Some("Ada"), 20), (None, 9)], "a password typed as a name isn't shown to anyone");
    }
}
