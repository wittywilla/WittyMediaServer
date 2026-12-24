// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::Error;

/// Slows down guessing. Tries are counted for each address and for each name, and past a few, each wrong one doubles
/// the wait.
///
/// A name's wait is short, because anyone can make it grow: it must not lock the owner out of their own account.
#[derive(Debug, Default)]
pub(crate) struct Guessing {
    tries: Mutex<HashMap<Who, Tries>>,
    /// When the last sign-ins were refused, the oldest first.
    refused: Mutex<VecDeque<Instant>>,
}

/// Someone who has to wait before signing in again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lockout {
    /// The address that waits. An IPv6 one stands for the whole home it's in.
    pub address: Option<IpAddr>,
    /// The name that waits, from every address.
    pub name: Option<String>,
    /// How many wrong tries it has made.
    pub tries: u32,
    /// How much longer it waits.
    pub wait: Duration,
    /// How long ago its wrong tries first made it wait.
    pub since: Duration,
}

/// How far back refused sign-ins are counted.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The most refused sign-ins remembered.
const REFUSED: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Who {
    Address(IpAddr),
    Name(String),
    /// Whoever is signed in to this account, from any address.
    Account(i64),
}

#[derive(Debug, Clone, Copy)]
struct Tries {
    count: u32,
    last: Instant,
    /// When it first had to wait, while its tries are still enough for that.
    since: Option<Instant>,
}

/// Forgotten after this long without a try.
const MEMORY: Duration = Duration::from_secs(60 * 60);

/// The most callers remembered at once.
const ROOM: usize = 10_000;

impl Who {
    fn wait(&self, count: u32) -> Duration {
        let (free, longest) = match self {
            // Only someone signed in to an account makes its own wait grow, so it may be long.
            Who::Address(_) | Who::Account(_) => (5, 15 * 60),
            Who::Name(_) => (10, 30),
        };
        match count.checked_sub(free) {
            None => Duration::ZERO,
            Some(over) => Duration::from_secs(1_u64.checked_shl(over).unwrap_or(longest).min(longest)),
        }
    }
}

impl Guessing {
    /// Counts a try before it's checked, so that many at once can't all get in before the first is counted. Refuses
    /// it if it came too soon.
    pub(crate) fn begin(&self, address: IpAddr, name: Option<&str>) -> Result<(), Error> {
        self.count(callers(address, name))
    }

    /// Counts a try of whoever is signed in to `account` before it's checked, whatever address it comes from. Refuses
    /// it if it came too soon.
    pub(crate) fn begin_account(&self, account: i64) -> Result<(), Error> {
        self.count(vec![Who::Account(account)])
    }

    /// Whoever is signed in to `account` got it right: their tries are forgotten.
    pub(crate) fn right_account(&self, account: i64) {
        self.tries.lock().unwrap_or_else(PoisonError::into_inner).remove(&Who::Account(account));
    }

    fn count(&self, who: Vec<Who>) -> Result<(), Error> {
        let now = Instant::now();
        let mut tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
        for who in &who {
            if let Some(t) = tries.get(who) {
                let left = who.wait(t.count).saturating_sub(now.duration_since(t.last));
                if !left.is_zero() {
                    return Err(Error::TooManyTries { wait: left });
                }
            }
        }
        if tries.len() >= ROOM {
            tries.retain(|_, t| now.duration_since(t.last) < MEMORY);
        }
        if tries.len() >= ROOM {
            // Full of recent tries: make room by forgetting the oldest, never by letting everyone in.
            let oldest = tries.iter().min_by_key(|(_, t)| t.last).map(|(who, _)| who.clone());
            oldest.map(|who| tries.remove(&who));
        }
        for who in who {
            let waits = |count| !who.wait(count).is_zero();
            let was = tries.get(&who).copied();
            let mut t = was.unwrap_or(Tries { count: 0, last: now, since: None });
            if now.duration_since(t.last) >= MEMORY {
                t.count = 0;
            }
            let count = t.count.saturating_add(1);
            let since = if waits(count) { t.since.filter(|_| waits(t.count)).or(Some(now)) } else { None };
            tries.insert(who, Tries { count, last: now, since });
        }
        Ok(())
    }

    /// Remembers that a sign-in was refused, for an administrator to see.
    pub(crate) fn refused(&self) {
        let mut refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        if refused.len() >= REFUSED {
            refused.pop_front();
        }
        refused.push_back(Instant::now());
    }

    /// Who has to wait now, the longest first, and how many sign-ins were refused in the last day.
    pub(crate) fn standing(&self) -> (Vec<Lockout>, u32) {
        let mut waiting: Vec<Lockout> = {
            let tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
            let left = |who: &Who, t: &Tries| who.wait(t.count).saturating_sub(t.last.elapsed());
            let waiting = tries.iter().map(|(who, t)| (who, *t, left(who, t))).filter(|(.., wait)| !wait.is_zero());
            let lockout = |(who, t, wait): (&Who, Tries, Duration)| {
                let (address, name) = match who {
                    Who::Address(a) => (Some(*a), None),
                    Who::Name(n) => (None, Some(n.clone())),
                    Who::Account(_) => (None, None),
                };
                Lockout { address, name, tries: t.count, wait, since: t.since.unwrap_or(t.last).elapsed() }
            };
            waiting.map(lockout).collect()
        };
        waiting.sort_by_key(|lockout| std::cmp::Reverse(lockout.wait));
        waiting.truncate(100);
        let refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        let lately = refused.iter().filter(|at| at.elapsed() < DAY).count();
        (waiting, u32::try_from(lately).unwrap_or(u32::MAX))
    }

    /// Forgets every try, so that everyone may try again at once.
    pub(crate) fn clear(&self) {
        self.tries.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Forgets the tries of one address, and those counted under these names. Says whether any of them had to wait.
    pub(crate) fn let_go(&self, address: Option<IpAddr>, names: &[String]) -> bool {
        let mut tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
        let address = address.map(|a| Who::Address(one_caller(a)));
        let mut waited = false;
        for who in address.into_iter().chain(names.iter().cloned().map(Who::Name)) {
            let left = |t: &Tries| who.wait(t.count).saturating_sub(t.last.elapsed());
            waited |= tries.remove(&who).is_some_and(|t| !left(&t).is_zero());
        }
        waited
    }

    /// Refuses an address that has to wait, without counting a try.
    pub(crate) fn waiting(&self, address: IpAddr) -> Result<(), Error> {
        let who = Who::Address(one_caller(address));
        let tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
        let left = tries.get(&who).map_or(Duration::ZERO, |t| who.wait(t.count).saturating_sub(t.last.elapsed()));
        if left.is_zero() { Ok(()) } else { Err(Error::TooManyTries { wait: left }) }
    }

    /// Someone got it right: the name's tries are forgotten, and this try no longer counts against the address.
    ///
    /// The address's other tries stay. Forgetting them would let someone with an account of their own sign in to it
    /// between guesses at another one, and never have to wait.
    pub(crate) fn right(&self, address: IpAddr, name: Option<&str>) {
        let mut tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
        for who in callers(address, name) {
            match (&who, tries.get_mut(&who)) {
                (Who::Address(_), Some(t)) if t.count > 1 => t.count -= 1,
                _ => {
                    tries.remove(&who);
                }
            }
        }
    }
}

/// One home has a whole IPv6 /64, so every address in it is one caller.
pub(crate) fn one_caller(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & !u128::from(u64::MAX)).into()),
        v4 => v4,
    }
}

fn callers(address: IpAddr, name: Option<&str>) -> Vec<Who> {
    std::iter::once(Who::Address(one_caller(address))).chain(name.map(|n| Who::Name(n.into()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_begin_after_a_few_tries_and_end_when_right() {
        let guessing = Guessing::default();
        let home: IpAddr = "192.0.2.1".parse().expect("address");
        for _ in 0..5 {
            guessing.begin(home, Some("ada")).expect("a free try");
        }
        assert!(matches!(guessing.begin(home, Some("ada")), Err(Error::TooManyTries { .. })));
        // Another address may still try the same name.
        guessing.begin("192.0.2.2".parse().expect("address"), Some("ada")).expect("someone else");
    }

    #[test]
    fn who_waits_can_be_seen_and_let_go() {
        let guessing = Guessing::default();
        assert_eq!(guessing.standing(), (vec![], 0));
        let home: IpAddr = "192.0.2.1".parse().expect("address");
        for _ in 0..7 {
            let _ = guessing.begin(home, Some("ada"));
            guessing.refused();
        }
        let (waiting, refused) = guessing.standing();
        assert_eq!((waiting.len(), refused), (1, 7), "{waiting:?}");
        assert_eq!((waiting[0].address, &waiting[0].name, waiting[0].tries), (Some(home), &None, 5));
        guessing.clear();
        assert_eq!(guessing.standing(), (vec![], 7), "what happened stays known");
        for _ in 0..REFUSED {
            guessing.refused();
        }
        assert_eq!(guessing.standing().1, 500);
    }

    #[test]
    fn one_of_those_waiting_can_be_let_go() {
        let guessing = Guessing::default();
        let (one, other): (IpAddr, IpAddr) = ("192.0.2.1".parse().expect("a"), "2001:db8::1".parse().expect("a"));
        for _ in 0..5 {
            guessing.begin(one, None).expect("a free try");
            guessing.begin(other, None).expect("a free try");
        }
        assert!(!guessing.let_go(None, &["ada".into()]), "nobody by that name waits");
        assert!(guessing.let_go(Some("2001:db8::99".parse().expect("a")), &[]), "the same home");
        guessing.begin(other, None).expect("free again");
        assert!(guessing.begin(one, None).is_err(), "the other one still waits");
        assert_eq!(guessing.standing().0.len(), 1);
    }

    #[test]
    fn an_account_of_ones_own_does_not_buy_more_guesses() {
        let guessing = Guessing::default();
        let home: IpAddr = "192.0.2.1".parse().expect("address");
        let refused = (0..20).any(|_| {
            guessing.begin(home, Some("victim")).is_err()
                || guessing.begin(home, Some("mine")).map(|()| guessing.right(home, Some("mine"))).is_err()
        });
        assert!(refused);
    }

    #[test]
    fn getting_it_right_every_time_never_waits() {
        let guessing = Guessing::default();
        let home: IpAddr = "192.0.2.1".parse().expect("address");
        for _ in 0..100 {
            guessing.begin(home, Some("ada")).expect("no wait");
            guessing.right(home, Some("ada"));
        }
    }

    #[test]
    fn one_ipv6_home_is_one_caller() {
        let guessing = Guessing::default();
        for n in 1..=5 {
            guessing.begin(format!("2001:db8::{n}").parse().expect("address"), None).expect("a free try");
        }
        assert!(guessing.begin("2001:db8::99".parse().expect("address"), None).is_err());
        guessing.begin("2001:db8:0:1::1".parse().expect("address"), None).expect("another home");
    }

    #[test]
    fn an_account_waits_alone_until_it_is_right() {
        let guessing = Guessing::default();
        for _ in 0..5 {
            guessing.begin_account(1).expect("a free try");
        }
        assert!(matches!(guessing.begin_account(1), Err(Error::TooManyTries { .. })));
        guessing.begin_account(2).expect("another account");
        guessing.begin("192.0.2.1".parse().expect("address"), Some("1")).expect("not an address's or a name's");
        guessing.right_account(2);
        assert!(guessing.begin_account(1).is_err(), "another account's right one changes nothing");
        guessing.right_account(1);
        guessing.begin_account(1).expect("forgotten");
    }

    #[test]
    fn waits_stop_growing() {
        let name = Who::Name("ada".into());
        assert_eq!(name.wait(u32::MAX), Duration::from_secs(30));
        assert_eq!(name.wait(10), Duration::from_secs(1));
        assert_eq!(name.wait(9), Duration::ZERO);
    }
}
