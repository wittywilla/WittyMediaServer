// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which channel a module's versions come from, and what choosing another one does.
//!
//! Modules follow one channel, unless an administrator gave them one of their own. Until someone chooses, that one is
//! the server's own. On its channel a module only ever gets newer versions. When its channel changes it goes to the
//! newest build that channel offers for this server, whichever number that has, as long as the build can open the data
//! the module has. Otherwise it stays as it is and says why, and moves by itself once it can.
//!
//! Builds of work in progress are named by their date, so what they fit is told by their release line, `X.Y`.

use std::{cmp::Ordering, collections::BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use witty_hostkit::catalog;
use witty_manifest::{Manifest, release::fits};
use wms_update::version::{self, Channel, channel_named, channel_of, shown, takes};

use crate::{
    Error, Modules, Row,
    manage::{Actor, Kept, Offered, Report, Risk, Wanted, data_format, kept, note},
    rows,
    stores::Store,
};

/// Whether a version is in a range. A build named by its date is by its release line `line`: the range has to have room
/// for some version of that line.
pub(crate) fn range_fits(range: &str, version: &str, line: Option<&str>) -> bool {
    fits(range, version, line) == Some(true)
}

/// Whether a server of version `server` is in a range. One named by its date is by its release line.
pub(crate) fn server_fits(range: &str, server: &str) -> bool {
    range_fits(range, server, Some(version::LINE))
}

/// The shape of the data a build works with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shape {
    /// The one it keeps.
    pub format: u32,
    /// The oldest it can bring along, when it says so.
    pub migrates_from: Option<u32>,
}

impl Shape {
    /// What a catalogue says of a version. Nothing when it doesn't.
    pub(crate) fn listed(v: &catalog::Version) -> Option<Shape> {
        v.data.map(|d| Shape { format: d.format, migrates_from: Some(d.migrates_from) })
    }

    /// What a version itself says.
    pub(crate) fn of(m: &Manifest) -> Shape {
        Shape { format: data_format(m), migrates_from: m.keeps().map(|d| d.migrates_from) }
    }

    /// Why a build of this shape can't open data of another, when it can't.
    pub(crate) fn refuses(self, has: u32) -> Option<WaitReason> {
        if has > self.format {
            Some(WaitReason::NewerData)
        } else if self.migrates_from.is_some_and(|from| has < from) {
            Some(WaitReason::OlderData)
        } else {
            None
        }
    }
}

/// Why a module hasn't moved to the channel chosen for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// The channel offers no build at all.
    NothingPublished,
    /// A newer build kept the data, and this one can't open it.
    NewerData,
    /// The data is too old for this build to bring along.
    OlderData,
    /// An administrator has to accept something first.
    NeedsAccepting,
    /// Its builds are for another server.
    NotForServer,
}

/// Why a module hasn't moved, and which build it's about. Also how a build that was tried is remembered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// The build that couldn't be installed.
    pub version: Option<String>,
    /// Why.
    pub why: WaitReason,
    /// The same, in a sentence to show.
    pub words: String,
}

impl Wait {
    /// A build that can't open the data.
    pub(crate) fn data(version: &str, why: WaitReason) -> Wait {
        let name = shown(version);
        let words = match why {
            WaitReason::OlderData => format!("The module's data is too old for {name} to bring along."),
            _ => format!("A newer version kept the module's data, and {name} can't open it."),
        };
        Wait { version: Some(version.to_owned()), why, words }
    }
}

/// What a build would be installed over.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct There<'a> {
    /// The version installed. Empty when there is none.
    pub version: &'a str,
    /// The shape of the data there is.
    pub format: Option<u32>,
    /// A version whose files are here, that waits for someone to agree to what it asks for.
    pub pending: Option<&'a str>,
    /// The build that was tried last and couldn't be installed.
    pub held_back: Option<&'a Wait>,
}

/// What choosing a channel does to a module.
#[derive(Debug)]
pub(crate) enum Move<'a> {
    /// Nothing: it has what the channel offers.
    Stay,
    /// It gets this build.
    To(&'a Offered),
    /// It stays as it is for now.
    Wait(Wait),
}

fn newest<'a>(builds: impl Iterator<Item = &'a Offered>) -> Option<&'a Offered> {
    // Of equal ones the first counts, as the stores have an order.
    builds.reduce(|a, b| if version::compare(&b.version, &a.version) == Ordering::Greater { b } else { a })
}

/// Whether a build is for this server, and wasn't taken back.
fn for_here(o: &Offered) -> bool {
    let bad = |r: Risk| matches!(r, Risk::Server | Risk::Broken | Risk::Key);
    o.refused.is_none() && !o.warnings.iter().any(|w| bad(w.risk))
}

/// Whether a build can open the data there is, as far as its store says.
fn opens(o: &Offered, format: Option<u32>) -> bool {
    o.data.zip(format).is_none_or(|(shape, has)| shape.refuses(has).is_none())
}

/// The newest build a channel offers that can be installed when the risks in `accept` are.
pub(crate) fn free<'a>(
    builds: &'a [Offered],
    channel: Channel,
    format: Option<u32>,
    accept: &BTreeSet<Risk>,
) -> Option<&'a Offered> {
    newest(builds.iter().filter(|o| {
        takes(channel, o.channel)
            && o.refused.is_none()
            && o.warnings.iter().all(|w| accept.contains(&w.risk))
            && opens(o, format)
    }))
}

/// What going to the channel `to` does: an older number is fine, and data the build can't open isn't.
pub(crate) fn change<'a>(builds: &'a [Offered], there: There<'_>, to: Channel) -> Move<'a> {
    // Without a build to go to, one that belongs on the channel anyway can stay for good.
    let at_home = !there.version.is_empty() && takes(to, channel_of(there.version));
    let nothing = |why, words| if at_home { Move::Stay } else { Move::Wait(Wait { version: None, why, words }) };
    let word = to.as_str();
    if !builds.iter().any(|o| takes(to, o.channel)) {
        return nothing(WaitReason::NothingPublished, format!("Nothing is published on the {word} channel yet."));
    }
    let fit = || builds.iter().filter(|o| takes(to, o.channel) && for_here(o));
    let failed = |o: &Offered| o.warnings.iter().any(|w| w.risk == Risk::Failed);
    let Some(o) = newest(fit().filter(|o| !failed(o))).or_else(|| newest(fit())) else {
        let words = format!("The {word} channel has no build for this server.");
        return nothing(WaitReason::NotForServer, words);
    };
    if o.version == there.version {
        return Move::Stay;
    }
    if there.pending == Some(o.version.as_str()) {
        let words = format!("{} asks for more than was agreed to.", o.shown);
        return Move::Wait(Wait { version: Some(o.version.clone()), why: WaitReason::NeedsAccepting, words });
    }
    if let Some(held) = there.held_back.filter(|h| h.version.as_deref() == Some(&o.version)) {
        return Move::Wait(held.clone());
    }
    if let Some(why) = o.data.zip(there.format).and_then(|(shape, has)| shape.refuses(has)) {
        return Move::Wait(Wait::data(&o.version, why));
    }
    // Choosing the channel said yes to an older number, and to nothing else.
    let left: Vec<_> = o.warnings.iter().filter(|w| w.risk != Risk::Older).map(|w| w.words.as_str()).collect();
    if !left.is_empty() {
        let (version, words) = (Some(o.version.clone()), left.join(" "));
        return Move::Wait(Wait { version, why: WaitReason::NeedsAccepting, words });
    }
    Move::To(o)
}

/// The build choosing a channel installs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installs {
    /// The build's own channel, which may be a steadier one.
    pub channel: Channel,
    /// Its version.
    pub version: String,
    /// The version as people read it.
    pub shown: String,
    /// Whether it's older than the one installed, when there is one that can be compared.
    pub older: Option<bool>,
}

/// What a channel has of a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newest {
    /// The channel.
    pub channel: Channel,
    /// The newest build of exactly this channel for this server: its version, and when it was published.
    pub build: Option<(String, String)>,
    /// What choosing the channel installs now. Nothing when that changes nothing now.
    pub installs: Option<Installs>,
}

/// What each channel has. `follows` is the channel the module is on already; nothing for one that isn't installed, or
/// that has still to move.
pub(crate) fn newest_of(builds: &[Offered], there: There<'_>, follows: Option<Channel>) -> Vec<Newest> {
    let look = |channel: Channel| {
        let own = newest(builds.iter().filter(|o| o.channel == channel && for_here(o)));
        let to = if there.version.is_empty() {
            // Who made it is asked when it is installed.
            free(builds, channel, there.format, &BTreeSet::from([Risk::Publisher]))
        } else if follows == Some(channel) {
            None
        } else {
            match change(builds, there, channel) {
                Move::To(o) => Some(o),
                Move::Stay | Move::Wait(_) => None,
            }
        };
        Newest {
            channel,
            build: own.map(|o| (o.version.clone(), o.published.clone())),
            installs: to.map(|o| Installs {
                channel: o.channel,
                version: o.version.clone(),
                shown: o.shown.clone(),
                older: version::newer(there.version, &o.version),
            }),
        }
    };
    Channel::ALL.into_iter().map(look).collect()
}

/// The default channel an administrator chose.
fn chosen_default(c: &Connection) -> Result<Option<Channel>, Error> {
    let chosen = c.query_row("SELECT channel FROM module_default_channel", [], |r| r.get::<_, String>(0)).optional()?;
    Ok(chosen.and_then(|w| channel_named(&w)))
}

/// The channel modules without one of their own follow. `own` is the server's, until an administrator chooses.
pub(crate) fn default_channel(c: &Connection, own: Channel) -> Result<Channel, Error> {
    Ok(chosen_default(c)?.unwrap_or(own))
}

/// The setting that keeps the server's own channel as of its last run.
const SERVER_CHANNEL: &str = "modulesServerChannel";

/// An installed module, and the channel it follows.
#[derive(Debug, Clone)]
pub struct Followed {
    /// The module.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The version installed.
    pub version: String,
    /// The channel of its own. Nothing when it follows the default.
    pub channel: Option<Channel>,
    /// The channel it follows, its own or the default.
    pub follows: Channel,
    /// It's kept at its version, and only moves when a channel of its own is chosen.
    pub pinned: bool,
    /// What every channel has.
    pub newest: Vec<Newest>,
    /// The channel it hasn't moved to yet, and why.
    pub waiting: Option<(Channel, Wait)>,
}

/// The channels modules follow.
#[derive(Debug, Clone)]
pub struct Channels {
    /// The one for modules without their own.
    pub default: Channel,
    /// Whether an administrator chose it. Until then it's the server's own, and changes with that.
    pub chosen: bool,
    /// Every installed module.
    pub modules: Vec<Followed>,
}

/// A module that moves to a build of the channel chosen for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    /// The module.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The store the build is from.
    pub store: String,
    /// The version it goes to.
    pub to: String,
}

/// How moving modules to their channels went. Each has the module's name.
#[derive(Debug, Clone, Default)]
pub struct Moved {
    /// Those that moved, and the version they have now, as people read it.
    pub done: Vec<(String, String)>,
    /// Those that wait after all: for an administrator, or as the build can't open their data.
    pub waiting: Vec<String>,
    /// Those that couldn't move, and why.
    pub failed: Vec<(String, String)>,
}

impl Modules {
    /// The channel this server's own versions come on.
    pub(crate) fn own_channel(&self) -> Channel {
        channel_of(&self.0.version)
    }

    /// Every installed module, with what is kept about it, and the default channel.
    async fn followers(&self) -> Result<(Channel, Vec<(Row, Kept)>), Error> {
        let own = self.own_channel();
        let read = self.0.db.read(move |c| {
            let mut all = Vec::new();
            for r in rows(c, None)? {
                if let Some(k) = kept(c, &r.id, own)? {
                    all.push((r, k));
                }
            }
            Ok::<_, Error>((default_channel(c, own)?, all))
        });
        read.await
    }

    /// The builds of an installed module its own maker offers where it comes from, and the store of each.
    pub(crate) fn builds(
        &self,
        id: &str,
        version: &str,
        k: &Kept,
        catalogs: &[(Store, catalog::Catalog)],
    ) -> (Vec<Offered>, Vec<String>) {
        let from = catalogs.iter().filter(|(s, _)| k.store.as_ref().is_none_or(|want| *want == s.id));
        let theirs = from.flat_map(|(s, c)| c.modules.iter().map(move |m| (s, m)));
        let theirs = theirs.filter(|(_, m)| m.id == id && m.publisher == k.signed_by);
        let there = Some((version, k.signed_by.as_str()));
        let all = theirs
            .flat_map(|(s, m)| m.versions.iter().map(move |v| (self.offered(s, m, v, there, &k.failed), s.id.clone())));
        all.unzip()
    }

    /// The channels modules follow, and what each channel has for them, as the stores said last.
    pub async fn channels(&self) -> Result<Channels, Error> {
        let catalogs = self.catalogs().await?;
        let (default, all) = self.followers().await?;
        let chosen = self.0.db.read(chosen_default).await?.is_some();
        let names = self.list().await?;
        let mut modules = Vec::new();
        for (r, k) in all {
            let Some(name) = names.iter().find(|n| n.id == r.id).map(|n| n.name.clone()) else { continue };
            let (builds, _) = self.builds(&r.id, &r.version, &k, &catalogs);
            let there = k.there(&r.version);
            // One that is kept at its version isn't waiting for anything.
            let waiting = k.moving_to.filter(|_| !k.pinned).and_then(|to| match change(&builds, there, to) {
                Move::Wait(why) => Some((to, why)),
                Move::Stay | Move::To(_) => None,
            });
            modules.push(Followed {
                newest: newest_of(&builds, there, k.settled()),
                name,
                channel: k.channel,
                follows: k.follows,
                pinned: k.pinned,
                waiting,
                id: r.id,
                version: r.version,
            });
        }
        Ok(Channels { default, chosen, modules })
    }

    /// Chooses the channel for modules without one of their own, and says which modules move now. One that is kept at
    /// its version stays there until it's let go.
    pub async fn set_default_channel(&self, to: Channel, by: &Actor) -> Result<Vec<Due>, Error> {
        let (own, by) = (self.own_channel(), by.clone());
        let write = self.0.db.write(move |tx| {
            let was = default_channel(tx, own)?;
            tx.execute(
                "INSERT INTO module_default_channel VALUES (1, ?1) ON CONFLICT (one) DO UPDATE SET channel = ?1",
                [to.as_str()],
            )?;
            if was == to {
                return Ok(());
            }
            tx.execute(
                "UPDATE modules SET moving_to = ?1, moving_asked = 1, held_back = NULL WHERE channel IS NULL AND removed = 0",
                [to.as_str()],
            )?;
            note(tx, "", "default-channel", None, &by, Some(to.as_str()))
        });
        write.await?;
        tracing::info!(channel = to.as_str(), "modules without a channel of their own follow another one");
        self.due(false).await
    }

    /// Gives a module a channel of its own, or none to follow the default, and says which modules move now. A module
    /// that was kept at its version is let go when this takes it to another channel.
    pub async fn set_channel(&self, id: &str, to: Option<Channel>, by: &Actor) -> Result<Vec<Due>, Error> {
        let version = self.get(id).await?.version;
        let (own, row, by) = (self.own_channel(), id.to_owned(), by.clone());
        let write = self.0.db.write(move |tx| {
            let k = kept(tx, &row, own)?.ok_or_else(|| Error::NotFound(row.clone()))?;
            let follows = match to {
                Some(to) => to,
                None => default_channel(tx, own)?,
            };
            if k.channel != to {
                tx.execute("UPDATE modules SET channel = ?2 WHERE id = ?1", params![row, to.map(Channel::as_str)])?;
                note(tx, &row, "channel", None, &by, Some(to.map_or("default", Channel::as_str)))?;
            }
            if k.follows != follows {
                let sql =
                    "UPDATE modules SET moving_to = ?2, moving_asked = 1, held_back = NULL, pinned = 0 WHERE id = ?1";
                tx.execute(sql, params![row, follows.as_str()])?;
                if k.pinned {
                    note(tx, &row, "unpinned", Some(&version), &by, None)?;
                }
            }
            Ok::<_, Error>(())
        });
        write.await?;
        tracing::info!(module = id, channel = to.map_or("default", Channel::as_str), "a module's channel was chosen");
        self.due(false).await
    }

    /// Takes the modules that follow the server's own channel along when the server comes on another one than it had,
    /// as long as no administrator chose a default. They move at the next look for updates. `last` is the version that
    /// ran last, for a server that hasn't kept its channel yet.
    pub(crate) async fn follow_server(&self, last: Option<&str>) -> Result<(), Error> {
        let now = self.own_channel();
        let last = last.filter(|v| version::valid(v)).map(channel_of);
        let write = self.0.db.write(move |tx| {
            let sql = "SELECT value FROM settings WHERE key = ?1";
            let kept: Option<String> = tx.query_row(sql, [SERVER_CHANNEL], |r| r.get(0)).optional()?;
            let kept = kept.and_then(|w| channel_named(&w));
            if kept == Some(now) {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                [SERVER_CHANNEL, now.as_str()],
            )?;
            if kept.or(last).is_none_or(|was| was == now) || chosen_default(tx)?.is_some() {
                return Ok(false);
            }
            // One an administrator sent somewhere and that hasn't got there is still asked for.
            let moved = tx.execute(
                "UPDATE modules SET moving_to = ?1, moving_asked = moving_asked AND moving_to IS NOT NULL,
                 held_back = NULL WHERE channel IS NULL AND removed = 0",
                [now.as_str()],
            )?;
            if moved > 0 {
                note(tx, "", "default-channel", None, &Actor::default(), Some(now.as_str()))?;
            }
            Ok::<_, Error>(moved > 0)
        });
        if write.await? {
            tracing::info!(channel = now.as_str(), "modules go along to the server's own channel");
        }
        Ok(())
    }

    /// Whether a module waits to go to a channel an administrator chose.
    pub(crate) async fn asked_to_move(&self) -> Result<bool, Error> {
        let sql = "SELECT EXISTS (SELECT 1 FROM modules WHERE moving_to IS NOT NULL AND moving_asked AND NOT pinned
                   AND NOT removed)";
        self.0.db.read(move |c| Ok::<_, Error>(c.query_row(sql, [], |r| r.get(0))?)).await
    }

    /// The modules that can move to the channel chosen for them now, or only those an administrator `asked` it for. One
    /// that turns out to be there already is done.
    pub(crate) async fn due(&self, asked: bool) -> Result<Vec<Due>, Error> {
        let (_, mut all) = self.followers().await?;
        all.retain(|(_, k)| k.moving_asked || !asked);
        if all.iter().all(|(_, k)| k.moving_to.is_none()) {
            return Ok(Vec::new());
        }
        let catalogs = self.catalogs().await?;
        let names = self.list().await?;
        let (mut due, mut there) = (Vec::new(), Vec::new());
        for (r, k) in all {
            let Some(to) = k.moving_to.filter(|_| !k.pinned) else { continue };
            let (builds, stores) = self.builds(&r.id, &r.version, &k, &catalogs);
            match change(&builds, k.there(&r.version), to) {
                Move::Wait(_) => {}
                Move::Stay => there.push((r.id, r.version, to)),
                Move::To(o) => {
                    let from = builds.iter().position(|b| std::ptr::eq(b, o)).and_then(|i| stores.get(i));
                    let name = names.iter().find(|n| n.id == r.id).map(|n| n.name.clone());
                    if let Some((store, name)) = from.cloned().zip(name) {
                        due.push(Due { id: r.id, name, store, to: o.version.clone() });
                    }
                }
            }
        }
        if !there.is_empty() {
            let write = self.0.db.write(move |tx| {
                for (id, version, to) in there {
                    // Unless something changed since it was read.
                    let sql = "UPDATE modules SET moving_to = NULL, held_back = NULL
                               WHERE id = ?1 AND version = ?2 AND moving_to = ?3";
                    tx.execute(sql, params![id, version, to.as_str()])?;
                }
                Ok::<_, Error>(())
            });
            write.await?;
        }
        Ok(due)
    }

    /// Moves every module that can to the channel chosen for it, one after another. What is chosen meanwhile counts too.
    pub async fn move_due(&self, by: &Actor, report: &Report<'_>) -> Result<Moved, Error> {
        self.move_those(false, by, report).await
    }

    /// The same, for every one or only for those an administrator `asked` it for.
    pub(crate) async fn move_those(&self, asked: bool, by: &Actor, report: &Report<'_>) -> Result<Moved, Error> {
        let (mut tried, mut moved) = (BTreeSet::new(), Moved::default());
        while let Some(d) = self.due(asked).await?.into_iter().find(|d| !tried.contains(&(d.id.clone(), d.to.clone())))
        {
            tried.insert((d.id.clone(), d.to.clone()));
            let wanted = Wanted {
                module: d.id.clone(),
                store: Some(d.store),
                version: Some(d.to.clone()),
                with_needed: true,
                ..Wanted::default()
            };
            let done = match self.plan_as(wanted, true).await {
                Ok(plan) => self.carry_out(plan, by, report).await,
                Err(e) => Err(e),
            };
            match done {
                Ok(now) if now.version == d.to => moved.done.push((d.name, shown(&d.to))),
                Ok(_) => moved.waiting.push(d.name),
                Err(error) => {
                    let held = self.kept(&d.id).await?.and_then(|k| k.held_back);
                    if held.is_some_and(|h| h.version.as_ref() == Some(&d.to)) {
                        moved.waiting.push(d.name);
                    } else {
                        tracing::warn!(module = d.id, version = d.to, %error, "a module couldn't move to its channel");
                        moved
                            .failed
                            .push((d.name, error.told().unwrap_or_else(|| "The server's log says why.".into())));
                    }
                }
            }
        }
        Ok(moved)
    }

    /// Remembers why a build that was downloaded couldn't be installed, so that it isn't downloaded again.
    pub(crate) async fn hold_back(&self, id: &str, wait: &Wait) -> Result<(), Error> {
        let (id, text) = (id.to_owned(), serde_json::to_string(wait).map_err(|e| Error::Invalid(e.to_string()))?);
        let write = self.0.db.write(move |tx| {
            tx.execute("UPDATE modules SET held_back = ?2 WHERE id = ?1", [id, text])?;
            Ok::<_, Error>(())
        });
        write.await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::manage::{Refusal, Warning};

    fn build(version: &str) -> Offered {
        Offered {
            version: version.into(),
            channel: channel_of(version),
            shown: shown(version),
            data: None,
            status: "stable".into(),
            published: "2026-12-01T10:00:00Z".into(),
            changelog: None,
            size: None,
            capabilities: vec![],
            refused: None,
            warnings: vec![],
        }
    }

    fn all(versions: &[&str]) -> Vec<Offered> {
        versions.iter().map(|v| build(v)).collect()
    }

    fn risky(version: &str, risk: Risk) -> Offered {
        Offered { warnings: vec![Warning { risk, words: format!("It's {}.", risk.word()) }], ..build(version) }
    }

    fn keeps(version: &str, format: u32, migrates_from: Option<u32>) -> Offered {
        Offered { data: Some(Shape { format, migrates_from }), ..build(version) }
    }

    fn on(version: &str) -> There<'_> {
        There { version, ..There::default() }
    }

    fn goes(builds: &[Offered], there: There<'_>, to: Channel) -> String {
        match change(builds, there, to) {
            Move::To(o) => o.version.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn waits(builds: &[Offered], there: There<'_>, to: Channel) -> (WaitReason, Option<String>) {
        match change(builds, there, to) {
            Move::Wait(w) => (w.why, w.version),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_dated_build_fits_by_its_line() {
        for (range, fits) in [
            (">0.10.0", true),
            ("<0.10.3", true),
            (">=0.10.3", true),
            ("^0.10.2", true),
            ("~0.10.2", true),
            (">=0.9.0 <0.11.0", true),
            (">0.10.2 <0.10.3-beta", true),
            ("0.10.4", true),
            (">=0.11.0", false),
            ("<0.10.0", false),
            ("<0.10.0-alpha", false),
            (">=0.10.5 <0.10.3", false),
            ("^0.9.0", false),
            ("whatever", false),
        ] {
            assert_eq!(range_fits(range, "2026.12.22-testing.1", Some("0.10")), fits, "{range}");
        }
        // What modules for this server declare.
        for server in ["2026.12.31-testing.1", "2026.12.31-nightly.1", "0.10.0-alpha"] {
            assert!(server_fits(">=0.10.0-alpha", server) && server_fits(">=0.10.0-alpha <0.11.0", server), "{server}");
            assert!(!server_fits("<0.10.0-alpha", server) && !server_fits(">=0.11.0-alpha", server), "{server}");
        }
        assert!(!range_fits(">=0.1.0", "2026.12.22-testing.1", None), "one that doesn't say its line fits nothing");
        assert!(range_fits(">=0.10.3", "0.10.4", None) && !range_fits(">=0.10.3", "0.10.0", Some("0.10")));
    }

    #[test]
    fn the_newest_the_channel_offers_is_installed_whatever_its_number() {
        let builds = all(&["1.3.0-alpha", "1.2.0-beta", "1.1.0", "2026.12.22-testing.2", "2026.12.21-testing.9"]);
        assert_eq!(goes(&builds, on("1.3.0-alpha"), Channel::Beta), "1.2.0-beta");
        assert_eq!(goes(&builds, on("1.3.0-alpha"), Channel::Stable), "1.1.0");
        assert_eq!(goes(&builds, on("1.1.0"), Channel::Alpha), "1.3.0-alpha");
        assert_eq!(goes(&builds, on("1.1.0"), Channel::Testing), "2026.12.22-testing.2");
        assert_eq!(goes(&builds, on("2026.12.22-testing.2"), Channel::Stable), "1.1.0");
        assert!(matches!(change(&builds, on("1.1.0"), Channel::Stable), Move::Stay));
        // Beta with nothing on beta gives what is steadier.
        assert_eq!(goes(&all(&["1.3.0-alpha", "1.1.0"]), on("1.3.0-alpha"), Channel::Beta), "1.1.0");
        // Being older is what was chosen, and nothing to accept.
        assert_eq!(goes(&[risky("1.1.0", Risk::Older)], on("1.3.0-alpha"), Channel::Stable), "1.1.0");
    }

    #[test]
    fn a_module_stays_when_the_channel_has_nothing_for_it() {
        let builds = all(&["1.3.0-alpha", "1.1.0"]);
        assert_eq!(waits(&builds, on("1.1.0"), Channel::Nightly), (WaitReason::NothingPublished, None));
        let other = [risky("2.0.0", Risk::Server), Offered { refused: Some(Refusal::NewerServer), ..build("2.1.0") }];
        assert_eq!(waits(&other, on("1.3.0-alpha"), Channel::Stable), (WaitReason::NotForServer, None));
        // What it has belongs there anyway.
        assert!(matches!(change(&[], on("1.1.0"), Channel::Beta), Move::Stay));
        assert!(matches!(change(&other, on("1.1.0"), Channel::Stable), Move::Stay));
        // An older build for this server comes before a newer one that isn't.
        let mixed = [risky("2.0.0", Risk::Server), risky("1.2.0", Risk::Broken), build("1.0.0")];
        assert_eq!(goes(&mixed, on("1.3.0-alpha"), Channel::Stable), "1.0.0");
    }

    #[test]
    fn data_that_cant_be_opened_keeps_a_module_where_it_is() {
        let builds = [keeps("1.0.0", 2, None), keeps("2.0.0-beta", 5, Some(4))];
        let there = |format| There { format, ..on("1.5.0-alpha") };
        assert_eq!(waits(&builds, there(Some(3)), Channel::Stable), (WaitReason::NewerData, Some("1.0.0".into())));
        assert_eq!(waits(&builds, there(Some(3)), Channel::Beta), (WaitReason::OlderData, Some("2.0.0-beta".into())));
        assert_eq!(goes(&builds, there(Some(2)), Channel::Stable), "1.0.0");
        assert_eq!(goes(&builds, there(Some(4)), Channel::Beta), "2.0.0-beta");
        assert_eq!(goes(&builds, there(None), Channel::Stable), "1.0.0", "there is no data");

        // A store that doesn't say is believed once, and the build that was tried isn't tried again.
        let silent = all(&["1.0.0"]);
        assert_eq!(goes(&silent, there(Some(3)), Channel::Stable), "1.0.0");
        let held = Wait::data("1.0.0", WaitReason::NewerData);
        let there = There { held_back: Some(&held), ..there(Some(3)) };
        assert_eq!(waits(&silent, there, Channel::Stable), (WaitReason::NewerData, Some("1.0.0".into())));
        assert_eq!(goes(&all(&["1.0.1", "1.0.0"]), there, Channel::Stable), "1.0.1");
    }

    #[test]
    fn what_has_to_be_accepted_waits_for_an_administrator() {
        let builds = [risky("1.1.0", Risk::Unfinished), build("1.0.0")];
        let accepting = |v: &str| (WaitReason::NeedsAccepting, Some(v.to_owned()));
        assert_eq!(waits(&builds, on("1.2.0-alpha"), Channel::Stable), accepting("1.1.0"));
        let pending = There { pending: Some("1.0.0"), ..on("1.2.0-alpha") };
        assert_eq!(waits(&all(&["1.0.0"]), pending, Channel::Stable), accepting("1.0.0"));
        // One that kept failing here is only chosen when there's nothing else.
        let failing = [risky("1.1.0", Risk::Failed), build("1.0.0")];
        assert_eq!(goes(&failing, on("1.2.0-alpha"), Channel::Stable), "1.0.0");
        assert_eq!(waits(&failing[..1], on("1.2.0-alpha"), Channel::Stable), accepting("1.1.0"));
    }

    #[test]
    fn every_channel_says_what_it_has() {
        let builds = all(&["1.3.0-alpha", "1.1.0", "2026.12.22-testing.2"]);
        let found = newest_of(&builds, on("1.3.0-alpha"), Some(Channel::Alpha));
        assert_eq!(found.iter().map(|n| n.channel).collect::<Vec<_>>(), Channel::ALL);
        let [nightly, testing, alpha, beta, stable] = &found[..] else { panic!("{found:?}") };
        assert_eq!((&nightly.build, &nightly.installs), (&None, &None));
        assert_eq!(testing.build.as_ref().map(|b| b.0.as_str()), Some("2026.12.22-testing.2"));
        let to = testing.installs.as_ref().expect("it goes there");
        assert_eq!((to.shown.as_str(), to.older), ("Testing 2026.12.22.2", None), "a date and a number don't compare");
        assert!(alpha.build.is_some() && alpha.installs.is_none(), "it's there already");
        // Nothing of its own, and still something to install.
        assert!(beta.build.is_none());
        let to = beta.installs.as_ref().expect("it goes there");
        assert_eq!((to.channel, to.version.as_str(), to.older), (Channel::Stable, "1.1.0", Some(true)));
        assert_eq!(stable.installs, beta.installs);

        let new = newest_of(&builds, There::default(), None);
        let to = new[2].installs.as_ref().expect("it can be installed");
        assert_eq!((to.version.as_str(), to.older), ("1.3.0-alpha", None));
    }

    #[test]
    fn the_newest_without_a_question_is_found_on_the_channel() {
        let builds = [risky("1.2.0", Risk::Unfinished), build("1.0.0"), build("1.1.0"), build("2026.12.22-nightly.1")];
        let found = |channel, accept: &[Risk]| {
            free(&builds, channel, None, &accept.iter().copied().collect()).map(|o| o.version.as_str())
        };
        assert_eq!(found(Channel::Alpha, &[]), Some("1.1.0"));
        assert_eq!(found(Channel::Stable, &[Risk::Unfinished]), Some("1.2.0"));
        assert_eq!(found(Channel::Nightly, &[]), Some("2026.12.22-nightly.1"));
        assert_eq!(found(Channel::Testing, &[]), None);
    }

    #[test]
    fn a_catalogue_says_the_shape_of_the_data() {
        let version = |more: Value| {
            let mut v = serde_json::json!({"version": "1.0.0", "channel": "stable", "api": "7", "server": ">=0.10.0-alpha",
                "status": "stable", "capabilities": [], "published": "2026-12-01T10:00:00Z", "packages": []});
            v["data"] = more;
            serde_json::from_value::<catalog::Version>(v).expect("it is one")
        };
        let said = Shape::listed(&version(serde_json::json!({"format": 3, "migratesFrom": 2})));
        assert_eq!(said, Some(Shape { format: 3, migrates_from: Some(2) }));
        assert_eq!(Shape::listed(&version(Value::Null)), None);
    }
}
