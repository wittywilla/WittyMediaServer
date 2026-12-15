// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{
    collections::HashMap,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Who {
    Address(IpAddr),
    Name(String),
}

#[derive(Debug, Clone, Copy)]
struct Tries {
    count: u32,
    last: Instant,
}

/// Forgotten after this long without a try.
const MEMORY: Duration = Duration::from_secs(60 * 60);

/// The most callers remembered at once.
const ROOM: usize = 10_000;

impl Who {
    fn wait(&self, count: u32) -> Duration {
        let (free, longest) = match self {
            Who::Address(_) => (5, 15 * 60),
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
        let now = Instant::now();
        let mut tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
        let who = callers(address, name);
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
            let t = tries.entry(who).or_insert(Tries { count: 0, last: now });
            if now.duration_since(t.last) >= MEMORY {
                t.count = 0;
            }
            *t = Tries { count: t.count.saturating_add(1), last: now };
        }
        Ok(())
    }

    /// Forgets the tries of someone who got it right.
    pub(crate) fn right(&self, address: IpAddr, name: Option<&str>) {
        let mut tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
        for who in callers(address, name) {
            tries.remove(&who);
        }
    }
}

fn callers(address: IpAddr, name: Option<&str>) -> Vec<Who> {
    // One home has a whole IPv6 /64, so every address in it is one caller.
    let address = match address.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & !u128::from(u64::MAX)).into()),
        v4 => v4,
    };
    std::iter::once(Who::Address(address)).chain(name.map(|n| Who::Name(n.into()))).collect()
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
        guessing.right(home, Some("ada"));
        guessing.begin(home, Some("ada")).expect("forgotten");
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
    fn waits_stop_growing() {
        let name = Who::Name("ada".into());
        assert_eq!(name.wait(u32::MAX), Duration::from_secs(30));
        assert_eq!(name.wait(10), Duration::from_secs(1));
        assert_eq!(name.wait(9), Duration::ZERO);
    }
}
