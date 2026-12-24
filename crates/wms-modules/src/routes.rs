// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Two ways into a module's own routes beside a person's request: a ticket for a prefix of them (`createTicket`), which
//! a player or a television can use without signing in, and a socket from one of the module's processes to another
//! (`openSocket`).

use crate::{Inner, ROUTE_TIME, Want, guard, host::Call, server_calls::account};
use axum::{extract::ws::WebSocketUpgrade, response::Response};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use witty_api::{
    Problem,
    host::{RouteTicket, TicketRequest},
    module::Person,
};
use witty_hostkit::{
    routes,
    socket::{Sockets, Wanted, hold, is_socket, open},
    token::Claims,
};

/// What a ticket's one capability starts with, before the prefix it is good for.
pub(crate) const TICKET: &str = "ticket:";

/// What the second capability of a player's ticket starts with, before the play it ends with.
pub(crate) const PLAY: &str = "play:";

/// The longest a ticket lasts, in seconds: 6 hours.
const LONGEST_TICKET: i64 = 21_600;

/// Whether a path has a step up in it, plain or escaped however often, which could lead out of a prefix once the module
/// reads it.
pub(crate) fn climbs(path: &str) -> bool {
    let plain = once_escaped(path).replace("%2e", ".").replace("%2f", "/").replace("%5c", "/");
    plain.split(['/', '\\']).any(|p| matches!(p, "." | ".."))
}

/// Whether a path would have other parts once its escapes are read: it [`climbs`], or a slash of either kind is
/// escaped in it, however often.
pub(crate) fn hides_parts(path: &str) -> bool {
    let plain = once_escaped(path);
    climbs(path) || plain.contains("%2f") || plain.contains("%5c")
}

/// A path in lower case, with what was escaped more than once escaped only once.
fn once_escaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let lower = path.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        out.push('%');
        rest = after;
        while let Some(more) = rest.strip_prefix("25") {
            rest = more;
        }
    }
    out + rest
}

/// Waits until a part of a module is off for the person a socket is for, or it can't be told any more. Never, for a
/// socket that is for nobody.
pub(crate) async fn turned_off(inner: Weak<Inner>, person: Option<Person>, part: crate::Part) {
    let Some(person) = person else { return std::future::pending().await };
    let Ok(id) = account(&person.id) else { return };
    let Some(mut changed) = inner.upgrade().map(|i| i.people.subscribe()) else { return };
    loop {
        // Asked at the start too: something may have changed while it was opened.
        let Some(i) = inner.upgrade() else { return };
        let now = match i.server().await {
            Ok(server) => server.person(id).await.ok(),
            Err(_) => None,
        };
        if !now.is_some_and(|p| i.part_allowed(&part, &p)) {
            return;
        }
        drop(i);
        if changed.changed().await.is_err() {
            return;
        }
    }
}

impl Inner {
    /// `createTicket`.
    pub(crate) async fn create_ticket(&self, c: &Call, b: TicketRequest) -> Result<RouteTicket, Problem> {
        if b.path.len() > 512 || !b.path.starts_with('/') || b.path.contains(['?', '#', '\\', '\0']) || climbs(&b.path)
        {
            let why = "path is a prefix of a route's path: it starts with /, and has no ?, # or .. in it";
            return Err(Problem::mismatch(why));
        }
        let ttl = u64::try_from(b.ttl).ok().filter(|_| (1..=LONGEST_TICKET).contains(&b.ttl));
        let ttl = ttl.ok_or_else(|| Problem::mismatch("ttl is 1 to 21600 seconds (6 hours)"))?;
        let person = match &b.person {
            Some(p) => Some(self.acting_for(c, p).await?),
            None => c.person.clone(),
        };
        let claims = Claims {
            module: c.module.clone(),
            process: String::new(),
            person,
            capabilities: vec![format!("{TICKET}{}", b.path)],
        };
        let ticket = self.signer.mint(claims, Duration::from_secs(ttl)).0;
        Ok(RouteTicket { query: format!("ticket={ticket}"), ticket })
    }

    /// What a ticket says, when it is good for a path of the module: whom the route then acts for, if anyone.
    pub(crate) fn ticket(&self, module: &str, ticket: &str, path: &str) -> Option<Option<Person>> {
        let c = self.signer.verify(ticket).ok().filter(|c| c.module == module)?;
        let prefix = c.capabilities.first()?.strip_prefix(TICKET)?;
        let rest = path.strip_prefix(prefix)?;
        // A player's ends with what it plays: once the person's time is up, nothing more is read of it.
        let over = |s: &str| !self.play_there(s);
        if c.capabilities.iter().filter_map(|x| x.strip_prefix(PLAY)).any(over) {
            return None;
        }
        let under = rest.is_empty() || prefix.ends_with('/') || rest.starts_with('/');
        (under && !climbs(path)).then_some(c.person)
    }

    /// Whoever a call acts for, as the server tells of them now, to go on to another module or another process: what
    /// the calling module was told leaves out the other modules' switches, and may be from before a change. When the
    /// server can't tell, neither is the other one asked.
    pub(crate) async fn person_now(&self, c: &Call) -> Result<Option<Person>, Problem> {
        match &c.person {
            Some(p) => Ok(Some(self.server().await?.person(account(&p.id)?).await?)),
            None => Ok(None),
        }
    }

    /// The person a call is made for: the one it acts for, or, when it acts for nobody, anyone with an account.
    pub(crate) async fn acting_for(&self, c: &Call, person: &str) -> Result<Person, Problem> {
        match &c.person {
            Some(p) if p.id == person => Ok(p.clone()),
            Some(_) => {
                let why = "the call acts for another person, and can't name someone else";
                Err(Problem::new(403, "WM2003", "Not for this person", why))
            }
            None => self.server().await?.person(account(person)?).await,
        }
    }

    /// `openSocket`: joins a socket of the calling process to a socket route another process of the module answers.
    pub(crate) async fn open_socket(
        self: &Arc<Self>,
        c: &Call,
        operation: &str,
        target: Option<&str>,
        upgrade: WebSocketUpgrade,
    ) -> Result<Response, Problem> {
        let gone = |what: &str| Problem::new(404, "WM3007", "There is no such operation", what.to_owned());
        let m = self.module_of(c)?;
        let op = m.routes.as_ref().and_then(|r| r.named(operation)).ok_or_else(|| gone(operation))?;
        if !is_socket(op) {
            let why = format!("{} isn't a socket: its route doesn't say x-witty-socket, or isn't GET", op.id);
            return Err(Problem::mismatch(why));
        }
        // No person is asked for their password here.
        routes::confirmed(routes::confirms(op), None)?;
        let name = match routes::process(op) {
            "" => m.manifest.main().unwrap_or("main"),
            n => n,
        };
        if name == c.process {
            let why = format!("{} is answered by {name}, which is the process that asks: a socket joins two", op.id);
            return Err(Problem::mismatch(why));
        }
        let target = match target {
            None => witty_api::wire::Opened::default(),
            Some(t) => witty_api::wire::Opened::parse(t).ok_or_else(|| {
                Problem::mismatch("the witty-socket header isn't base64url JSON of the route's path and query")
            })?,
        };
        let w = Wanted { view: String::new(), operation: op.id.clone(), path: target.path, query: target.query };
        Sockets::address(op, &w)?;
        let person = self.person_now(c).await?;
        let want = Want::Operation(&op.id);
        if person.as_ref().is_some_and(|p| !m.guards.allow(&guard::parts_off(p), want)) {
            return Err(guard::refused(want));
        }
        let slot = m.sockets.slot()?;
        let lease = m.processes.get(name).ok_or_else(|| gone(name))?.acquire().await?;
        let mut asked = crate::asked(self, &c.module, &m, person.clone(), c.came(), name, ROUTE_TIME);
        self.made_for(&asked, &m.guards, want);
        // It lasts for as long as the module keeps it open.
        asked.context.deadline = None;
        let opened = open(lease, slot, &asked, op, &w, m.sockets.limits()).await?;
        let (inner, part) = (Arc::downgrade(self), m.guards.keep(want));
        let opened = opened.until(Box::pin(turned_off(inner, person, part)));
        Ok(hold(upgrade, m.sockets.limits()).on_upgrade(|other| opened.relay(other)))
    }
}

#[cfg(test)]
mod tests {
    use super::{climbs, hides_parts};

    #[test]
    fn a_step_up_is_seen_however_it_is_written() {
        for bad in [
            "/a/../b",
            "/a/%2e%2E/b",
            "/a/.%2e",
            "/..",
            "/a/./b",
            "/%2e",
            "/a%2F..%2fb",
            "/a%5c..",
            "/a/%252e%252E/b",
            "/%25252e./b",
        ] {
            assert!(climbs(bad) && hides_parts(bad), "{bad}");
        }
        for fine in ["/a/b", "/a..b/c", "/...", "/", "/a/b.m3u8"] {
            assert!(!climbs(fine) && !hides_parts(fine), "{fine}");
        }
    }

    #[test]
    fn an_escaped_slash_is_seen_however_often_it_is_escaped() {
        for bad in ["/a%2Fb", "/a%2fb", "/a%5Cb", "/a%252fb", "/a%25255cb"] {
            assert!(hides_parts(bad) && !climbs(bad), "{bad}");
        }
        for fine in ["/a%20b", "/100%25", "/100%25/b", "/a%252b", "/caf%C3%A9", "/a%"] {
            assert!(!hides_parts(fine), "{fine}");
        }
    }
}
