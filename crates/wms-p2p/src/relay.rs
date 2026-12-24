// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The relay this server is for its owner's friends: the codes that let their servers in, kept here, and what the
//! helper says of its use.

use std::net::IpAddr;

use wittyrelay_code::{Place, RelayCode, key_of, key_text, relay_of};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Error, Service, Settings, clean_name,
    control::{RelayCodeGiven, RelaySettings, RelayUse, State},
    now,
};

/// The most codes at once.
pub const MOST_CODES: usize = 50;
/// The most servers one code lets in.
pub const MOST_SERVERS: u32 = 20;
/// How many servers the relay holds a place for, and how many connections each has through it. A home connection carries
/// a few films at once at the best of times.
const SERVERS: u32 = 32;
const CIRCUITS: u32 = 8;
/// A code names no more places than this.
const PLACES: usize = 4;

/// Whether servers elsewhere can use the relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reached {
    /// Another computer reached this server from outside.
    Yes,
    /// Others tried and couldn't, so a code would lead nowhere.
    No,
    /// Nobody has tried yet.
    NotKnown,
    /// Private connections are off, or the relay is.
    Off,
}

/// A code, as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeView {
    /// Its ID.
    pub id: String,
    /// What the owner called it: whose it is.
    pub name: String,
    /// How many servers it lets in.
    pub most: u32,
    /// The IDs of those that came in with it.
    pub servers: Vec<String>,
    /// When it was made, in Unix seconds.
    pub made_at: i64,
}

/// The relay as its page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayPage {
    /// The owner's switch.
    pub on: bool,
    /// Whether it can be reached.
    pub reached: Reached,
    /// How it is used now.
    pub used: RelayUse,
    /// The codes, the oldest first.
    pub codes: Vec<CodeView>,
}

fn kept(c: &Connection) -> Result<Vec<(CodeView, String)>, Error> {
    let mut servers = c.prepare("SELECT server FROM p2p_relay_servers WHERE code = ?1 ORDER BY joined_at")?;
    let mut codes = c.prepare("SELECT id, name, most, made_at, key FROM p2p_relay_codes ORDER BY made_at, id")?;
    let rows = codes.query_map([], |r| {
        let most = u32::try_from(r.get::<_, i64>(2)?).unwrap_or(1);
        let code = CodeView { id: r.get(0)?, name: r.get(1)?, most, servers: Vec::new(), made_at: r.get(3)? };
        Ok((code, r.get::<_, String>(4)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (mut code, key) = row?;
        code.servers = servers.query_map([&code.id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        out.push((code, key));
    }
    Ok(out)
}

/// What the helper is told of it: nothing while it is off.
pub(crate) fn told(c: &Connection, s: &Settings) -> Result<Option<RelaySettings>, Error> {
    if !s.relay_on {
        return Ok(None);
    }
    let codes = kept(c)?
        .into_iter()
        .map(|(code, key)| RelayCodeGiven { id: code.id, key, most: code.most, servers: code.servers })
        .collect();
    Ok(Some(RelaySettings {
        kbps: s.share_kbps,
        total_kbps: s.share_kbps,
        max_height: s.share_max_height,
        servers: SERVERS,
        circuits: CIRCUITS,
        codes,
    }))
}

/// Where servers elsewhere find this one: its port, and its addresses on the internet at that port. The ones another
/// computer reached come first.
fn found_at(state: &State, addrs: &[String]) -> Option<(u16, Vec<Place>)> {
    let read = |addr: &String| -> Option<(IpAddr, u16)> {
        let mut parts = addr.strip_prefix('/')?.split('/');
        let (kind, ip, transport, port) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let usable = matches!(kind, "ip4" | "ip6") && matches!(transport, "udp" | "tcp");
        let away = addr.contains("/p2p-circuit") || !crate::describe::is_public(addr);
        (usable && !away).then_some((ip.parse().ok()?, port.parse().ok()?))
    };
    let known: Vec<(IpAddr, u16)> =
        state.reachable.iter().chain(addrs).filter(|a| !state.unreachable.contains(a)).filter_map(read).collect();
    let (_, port) = *known.first()?;
    let mut places: Vec<Place> = Vec::new();
    for (ip, at) in known {
        let place = Place::Ip(ip);
        if at == port && !places.contains(&place) && places.len() < PLACES {
            places.push(place);
        }
    }
    Some((port, places))
}

impl Service {
    /// The relay, its codes and its use.
    pub async fn relay_page(&self) -> Result<RelayPage, Error> {
        let settings = self.settings().await?;
        let codes = self.db().read(kept).await?.into_iter().map(|(code, _)| code).collect();
        let (running, state) = self.reported();
        let reached = match state.reachability.as_str() {
            _ if !running || !settings.relay_on => Reached::Off,
            "public" => Reached::Yes,
            "private" => Reached::No,
            _ => Reached::NotKnown,
        };
        Ok(RelayPage { on: settings.relay_on, reached, used: state.relay, codes })
    }

    /// Makes a code that lets `most` servers use this one as their relay. `name` says whose it is.
    pub async fn make_relay_code(&self, name: &str, most: u32) -> Result<CodeView, Error> {
        self.relay_can_be_used().await?;
        let name = clean_name(name, 60);
        if name.is_empty() {
            return Err(Error::invalid("/name", "Say whose server this code is for."));
        }
        if !(1..=MOST_SERVERS).contains(&most) {
            return Err(Error::invalid("/servers", "A code lets in between 1 and 20 servers."));
        }
        let (mut key, mut id) = ([0; 16], [0; 6]);
        for random in [&mut key[..], &mut id[..]] {
            getrandom::fill(random).map_err(|e| Error::Crypto(e.to_string()))?;
        }
        let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
        let made = CodeView { id, name, most, servers: Vec::new(), made_at: now() };
        let row = made.clone();
        self.db()
            .write(move |tx| {
                let there: i64 = tx.query_row("SELECT count(*) FROM p2p_relay_codes", [], |r| r.get(0))?;
                if usize::try_from(there).unwrap_or(MOST_CODES) >= MOST_CODES {
                    return Err(Error::Conflict("There are 50 codes already. Take back one that isn't used.".into()));
                }
                tx.execute(
                    "INSERT INTO p2p_relay_codes (id, name, key, most, made_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![row.id, row.name, key_text(&key), row.most, row.made_at],
                )?;
                Ok(())
            })
            .await?;
        self.refresh().await;
        Ok(made)
    }

    /// The text of a code, with where this server is found now. Secret.
    pub async fn relay_code(&self, id: &str) -> Result<String, Error> {
        self.relay_can_be_used().await?;
        let wanted = id.to_owned();
        let key: Option<String> = self
            .db()
            .read(move |c| {
                let sql = "SELECT key FROM p2p_relay_codes WHERE id = ?1";
                Ok::<_, Error>(c.query_row(sql, [wanted], |r| r.get(0)).optional()?)
            })
            .await?;
        let key = key_of(&key.ok_or(Error::NotFound)?).ok_or_else(|| Error::Kept("a relay code".into()))?;
        let me = self.server_id().await?.and_then(|id| relay_of(&id)).ok_or(Error::Off)?;
        let (_, state) = self.reported();
        let (port, places) = found_at(&state, &self.addrs()).ok_or_else(nowhere)?;
        Ok(RelayCode { relay: me, key, port, places }.text())
    }

    /// Takes a code back. The servers that came in with it are cut off now.
    pub async fn take_back_relay_code(&self, id: &str) -> Result<(), Error> {
        let id = id.to_owned();
        let gone = self
            .db()
            .write(move |tx| Ok::<_, Error>(tx.execute("DELETE FROM p2p_relay_codes WHERE id = ?1", [id])?))
            .await?;
        if gone == 0 {
            return Err(Error::NotFound);
        }
        self.refresh().await;
        Ok(())
    }

    async fn relay_can_be_used(&self) -> Result<(), Error> {
        if !self.running() {
            return Err(Error::Off);
        }
        if !self.settings().await?.relay_on {
            return Err(Error::Conflict("This server's relay is off. Turn it on first.".into()));
        }
        let (_, state) = self.reported();
        found_at(&state, &self.addrs()).map(|_| ()).ok_or_else(nowhere)
    }

    /// The helper let a server in with this code.
    pub(crate) async fn relay_joined(&self, code: String, server: String) {
        let written = self
            .db()
            .write(move |tx| {
                // A code that was taken back meanwhile lets nobody in, and the row would have nothing to belong to.
                tx.execute(
                    "INSERT OR IGNORE INTO p2p_relay_servers (code, server, joined_at) \
                     SELECT id, ?2, ?3 FROM p2p_relay_codes WHERE id = ?1",
                    params![code, server, now()],
                )?;
                Ok::<_, Error>(())
            })
            .await;
        if let Err(error) = written {
            tracing::warn!(target: "p2p", %error, "a server that uses the relay couldn't be noted");
        }
    }
}

fn nowhere() -> Error {
    Error::Conflict(
        "Nothing has shown yet that this server can be reached from outside, so a code would lead nowhere. Give it a \
         few minutes, or open its port on your router."
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_names_the_addresses_others_reached_first() {
        let state = State {
            reachable: vec!["/ip4/81.21.7.9/udp/24000/quic-v1".into()],
            unreachable: vec!["/ip4/81.21.7.10/tcp/24000".into()],
            ..State::default()
        };
        let addrs: Vec<String> = [
            "/ip4/192.168.1.5/udp/24000/quic-v1",
            "/ip4/81.21.7.10/tcp/24000",
            "/ip4/81.21.7.9/tcp/24000",
            "/ip4/45.10.0.10/udp/443/quic-v1/p2p/x/p2p-circuit/p2p/y",
            "/ip6/2a0a:4580:1::10/udp/24000/quic-v1",
            "/ip4/81.21.7.9/udp/61000/quic-v1",
        ]
        .map(String::from)
        .into();
        let (port, places) = found_at(&state, &addrs).expect("somewhere");
        let places: Vec<String> = places.iter().map(ToString::to_string).collect();
        assert_eq!((port, places.join(" ").as_str()), (24000, "81.21.7.9 2a0a:4580:1::10"));
        assert!(found_at(&State::default(), &addrs[..1]).is_none());
    }
}
