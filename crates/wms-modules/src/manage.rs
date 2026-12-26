// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module manager: installing from stores and files, updating, going back, and saying who did what.
//!
//! A package is always unpacked and checked in a folder of its own first. Only then does it take the installed
//! version's place, in one step, and the version before it stays on disk to go back to. An update that asks for more
//! than an administrator agreed to waits for them, while the version they agreed to keeps running. A version that
//! keeps failing makes way for the one before it, and isn't chosen again by itself.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{PoisonError, Weak},
    time::{Duration, Instant},
};

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use tempfile::{NamedTempFile, TempDir};
use witty_hostkit::{
    catalog::{self, ANY},
    package::{self, SIGNATURE},
    withdrawals::{Severity, withdrawn},
};
use witty_manifest::{Manifest, Permission, release::Server};
use wms_update::version::{self, Channel, channel_named, channel_of, shown, takes};
use wms_words::{counted, isolate};

use crate::{
    Error, Inner, Installed, Modules, Row,
    channels::{self, Newest, Shape, There, Wait, range_fits, server_fits},
    platform, rows, said,
    stores::{Store, cleared, fingerprint, gone, label},
};

/// How many lines of what happened are kept.
const KEPT_LINES: i64 = 5000;
/// The largest package a store may offer.
const LARGEST: u64 = 2 << 30;
/// The largest icon that is served.
const LARGEST_ICON: u64 = 1 << 20;
/// The biggest picture of a module's package that is sent.
const LARGEST_PICTURE: u64 = 16 << 20;
/// How many files sent for review wait at once, and for how long.
const MOST_UPLOADS: usize = 4;
const UPLOAD_WAIT: Duration = Duration::from_secs(3600);
/// A look at the stores is used again for this long, so that a button can't flood them.
const LOOK_AGAIN: Duration = Duration::from_secs(60);
/// When the server first looks for updates after it starts, and how often after that.
const FIRST_LOOK: Duration = Duration::from_secs(3 * 60);
const EVERY: Duration = Duration::from_secs(12 * 3600);
/// The looks before that, in minutes, while a module that is on waits for a version made for this server.
const SOON: [u64; 5] = [15, 15, 30, 60, 120];
/// How many times administrators' browsers may say a version fails, within a day, before it makes way.
const REPORTS: usize = 3;
const REPORTS_WITHIN: Duration = Duration::from_secs(24 * 3600);
/// A module's reports count this often at most, so that one page loading again doesn't count three times.
const REPORT_EVERY: Duration = Duration::from_secs(60);
/// How long a module may take to move its data to a new shape.
const MOVE_TIME: Duration = Duration::from_secs(30 * 60);
/// What the key of every notice about modules' updates starts with.
const UPDATES: &str = "module-updates:";

/// Who asked for something: an account's name, or nobody when the server did it by itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Actor(pub Option<String>);

/// Something about a version that an administrator has to accept before it's installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Risk {
    /// Its makers say it isn't finished.
    Unfinished,
    /// Its makers took it back because it doesn't work.
    Broken,
    /// It kept failing on this server.
    Failed,
    /// It's older than the version installed.
    Older,
    /// It isn't made for this version of the server.
    Server,
    /// It's signed with another key than the version installed.
    Key,
    /// It's new here, and signed with a key this server hasn't seen before.
    Publisher,
}

impl Risk {
    /// Every one of them.
    pub const ALL: [Risk; 7] =
        [Risk::Unfinished, Risk::Broken, Risk::Failed, Risk::Older, Risk::Server, Risk::Key, Risk::Publisher];

    /// Its name, for programs.
    pub fn word(self) -> &'static str {
        match self {
            Risk::Unfinished => "unfinished",
            Risk::Broken => "broken",
            Risk::Failed => "failed",
            Risk::Older => "older",
            Risk::Server => "server",
            Risk::Key => "key",
            Risk::Publisher => "publisher",
        }
    }

    /// Whether accepting it takes the administrator's password: it may let in code nobody vouched for, or bring back
    /// a hole that was closed.
    pub fn serious(self) -> bool {
        matches!(self, Risk::Older | Risk::Server | Risk::Key | Risk::Publisher)
    }
}

/// A risk, and what it is about this version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// Which one.
    pub risk: Risk,
    /// What it is, in plain words.
    pub words: String,
}

impl Warning {
    /// A module signed by `key`, which this server doesn't know.
    fn publisher(name: &str, key: &str) -> Warning {
        let words = format!(
            "This server doesn't know the publisher of {} yet. Compare the key it's signed with to the one they \
             publish: {}",
            isolate(name),
            fingerprint(key)
        );
        Warning { risk: Risk::Publisher, words }
    }
}

/// Why a version can't be installed here at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// It has no package for this system.
    NoBuild,
    /// It needs a newer server's module API.
    NewerServer,
    /// It uses a module API this server no longer has.
    OlderServer,
    /// Its makers took it back because it isn't safe.
    Withdrawn,
    /// It's by someone else than the maker this server knows, and whoever runs this computer allows no forks.
    Fork,
}

impl Refusal {
    fn words(self) -> &'static str {
        match self {
            Refusal::NoBuild => "It has no build for this system.",
            Refusal::NewerServer => "It needs a newer version of the server.",
            Refusal::OlderServer => "It was made for an older server, and doesn't run on this one.",
            Refusal::Withdrawn => "Its makers took it back because it isn't safe.",
            Refusal::Fork => {
                "It's by someone else than the maker this server knows, and whoever runs this computer allows no such modules."
            }
        }
    }
}

/// A version a store offers, and whether it can be used here.
#[derive(Debug, Clone)]
pub struct Offered {
    /// The version.
    pub version: String,
    /// The channel it's on.
    pub channel: Channel,
    /// The version as people read it.
    pub shown: String,
    /// The shape of the data it works with, when its store says so.
    pub(crate) data: Option<Shape>,
    /// `stable`, `beta`, `experimental` or `incomplete`.
    pub status: String,
    /// When it was published, as RFC 3339.
    pub published: String,
    /// What changed, as Markdown.
    pub changelog: Option<String>,
    /// The size of its package for this system.
    pub size: Option<u64>,
    /// What it asks for.
    pub capabilities: Vec<String>,
    /// Why it can't be installed, when it can't.
    pub refused: Option<Refusal>,
    /// What an administrator has to accept first.
    pub warnings: Vec<Warning>,
}

/// A module as one store offers it.
#[derive(Debug, Clone)]
pub struct Offer {
    /// The store.
    pub store: String,
    /// The module's id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// What it does, in a line.
    pub summary: String,
    /// Where to look for it in a list.
    pub categories: Vec<String>,
    /// Where its releases are, as `owner/name`.
    pub repo: String,
    /// The key that signs it, to compare by eye.
    pub fingerprint: String,
    /// The version installed, whoever made it.
    pub installed: Option<String>,
    /// Whether what is installed is signed by someone else: this is another maker's version of it.
    pub other_maker: bool,
    /// Its versions, the newest first.
    pub versions: Vec<Offered>,
    /// What each channel has, and what choosing it installs.
    pub newest: Vec<Newest>,
}

/// What to install.
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    /// The module.
    pub module: String,
    /// From this store. Without it, from the one it came from, or the first that offers it.
    pub store: Option<String>,
    /// This version. Without it, the newest its channel offers that can be used.
    pub version: Option<String>,
    /// Give it this channel of its own. Without it, it keeps the one it follows.
    pub channel: Option<Channel>,
    /// The risks accepted.
    pub accept: BTreeSet<Risk>,
    /// Whether to install the modules it needs too.
    pub with_needed: bool,
}

/// A version chosen from a store, ready to download.
#[derive(Debug, Clone)]
pub struct Plan {
    store: Store,
    module: catalog::Module,
    version: String,
    /// The release line of a version named by its date.
    line: Option<String>,
    package: catalog::Package,
    accept: BTreeSet<Risk>,
    with_needed: bool,
    /// The channel it gets as its own.
    channel: Option<Channel>,
    /// Whether it goes to another channel, where its data has to be one the version can open.
    moving: bool,
}

impl Plan {
    /// What will be installed, as `WittyDVD 1.2.0`.
    pub fn title(&self) -> String {
        format!("{} {}", self.module.name, shown(&self.version))
    }
}

/// A module installed again, or updated, at the server's own computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renewed {
    /// The version there is now.
    pub version: String,
    /// Whether it was on and is off now, as it can't do without more than was agreed to.
    pub off: bool,
}

/// What a module's update brings that wasn't agreed to.
#[derive(Debug, Clone)]
pub struct Pending {
    /// The version that waits.
    pub version: String,
    /// Everything it asks for.
    pub asks: Vec<crate::Ask>,
    /// Which of those are new, or reach further than before.
    pub new: Vec<String>,
}

/// How the manager looks after an installed module.
#[derive(Debug, Clone, Default)]
pub struct Managed {
    /// The version to go back to.
    pub previous: Option<String>,
    /// An update that waits for an administrator.
    pub pending: Option<Pending>,
    /// A newer version that can be installed.
    pub latest: Option<String>,
    /// Whether it stays at its version.
    pub pinned: bool,
    /// Whether it updates itself.
    pub auto_update: bool,
    /// The store it came from.
    pub store: Option<String>,
    /// The risks accepted to have this version.
    pub accepted: Vec<Risk>,
    /// Whether it was made for another version of the server, so it stays off until it's updated.
    pub needs_update: bool,
    /// Whether its version was taken back, and why.
    pub withdrawn: Option<String>,
    /// Versions that kept failing here, and why.
    pub failed: Vec<(String, String)>,
    /// What is wrong with its files, when they aren't the ones that were installed. Installing it again repairs it.
    pub damaged: Option<String>,
}

/// A package someone sent, held until they decide.
#[derive(Debug, Clone)]
pub struct Upload {
    /// Names it for the hour it's held.
    pub token: String,
    /// The module.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The version.
    pub version: String,
    /// What it does, in a line.
    pub summary: String,
    /// The key it's signed with, to compare by eye.
    pub fingerprint: String,
    /// What it asks for.
    pub asks: Vec<crate::Ask>,
    /// What has to be accepted first.
    pub warnings: Vec<Warning>,
}

pub(crate) struct Held {
    file: NamedTempFile,
    at: Instant,
    upload: Upload,
}

/// Something that happened to a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Its number. Later is higher.
    pub id: i64,
    /// When.
    pub at: i64,
    /// The module. Empty when it's about a store.
    pub module: String,
    /// What happened, such as `installed`.
    pub what: String,
    /// The version.
    pub version: Option<String>,
    /// Who did it. Nobody when the server did.
    pub actor: Option<String>,
    /// More about it.
    pub detail: Option<String>,
}

/// How a module did when every module was updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepState {
    /// Its turn hasn't come.
    Queued,
    /// It's being updated.
    Working,
    /// It runs the new version.
    Done,
    /// The new version is here, and waits for an administrator to agree to what it asks for.
    Waiting,
    /// It couldn't be updated, and runs what it ran.
    Failed,
    /// It was taken back.
    Undone,
}

/// One module's part in updating every module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// The module.
    pub module: String,
    /// Its name.
    pub name: String,
    /// The version it had.
    pub from: String,
    /// The version it gets.
    pub to: String,
    /// How it is.
    pub state: StepState,
    /// Why it failed.
    pub detail: Option<String>,
}

/// Every module's update, now or the last time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// When it began.
    pub started_at: i64,
    /// When it ended.
    pub ended_at: Option<i64>,
    /// Each module.
    pub steps: Vec<Step>,
}

/// A kind of library that a module adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    /// Its id.
    pub id: String,
    /// What it's called: an administrator's name for it, or the module's.
    pub label: String,
    /// What the module calls it.
    pub module_label: String,
    /// The module.
    pub module: String,
    /// Whether the module is on.
    pub enabled: bool,
}

/// Where a version came from.
struct Origin {
    store: Option<String>,
    accepted: BTreeSet<Risk>,
    /// The channel the module gets as its own.
    channel: Option<Channel>,
}

/// Hears how far something is: a part of a hundred when that's known, and what's going on.
pub type Report<'a> = dyn Fn(Option<u8>, String) + Send + Sync + 'a;

/// Writes down what happened, and lets the oldest lines go.
pub(crate) fn note(
    tx: &Transaction<'_>,
    module: &str,
    what: &str,
    version: Option<&str>,
    by: &Actor,
    detail: Option<&str>,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO module_audit (at, module, what, version, actor, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![Timestamp::now().as_second(), module, what, version, by.0, detail],
    )?;
    tx.execute("DELETE FROM module_audit WHERE id <= (SELECT max(id) FROM module_audit) - ?1", [KEPT_LINES])?;
    Ok(())
}

/// What the manager keeps about a module, as it's in the database.
pub(crate) struct Kept {
    pub signed_by: String,
    pub previous: Option<String>,
    pub pending: Option<String>,
    pub pinned: bool,
    pub auto_update: bool,
    pub store: Option<String>,
    pub accepted: BTreeSet<Risk>,
    pub failed: Vec<(String, String)>,
    /// The channel of its own.
    pub channel: Option<Channel>,
    /// The channel it follows: its own, or the default.
    pub follows: Channel,
    /// The channel it has still to move to.
    pub moving_to: Option<Channel>,
    /// Whether an administrator asked for that move, and not only the server's own change of channel.
    pub moving_asked: bool,
    /// The build that was tried and couldn't be installed.
    pub held_back: Option<Wait>,
    /// The shape of the data it has.
    pub format: Option<u32>,
    /// What is wrong with its files.
    pub damaged: Option<String>,
}

impl Kept {
    /// What a build would be installed over, when `version` is installed.
    pub(crate) fn there<'a>(&'a self, version: &'a str) -> There<'a> {
        let (pending, held_back) = (self.pending.as_deref(), self.held_back.as_ref());
        There { version, format: self.format, pending, held_back }
    }

    /// The channel it's on, unless it has still to move there.
    pub(crate) fn settled(&self) -> Option<Channel> {
        Some(self.follows).filter(|_| self.moving_to.is_none())
    }
}

/// What is kept about a module. `own` is the server's own channel.
pub(crate) fn kept(c: &Connection, id: &str, own: Channel) -> Result<Option<Kept>, Error> {
    let default = channels::default_channel(c, own)?;
    let sql =
        "SELECT signed_by, previous, pending, pinned, auto_update, store, accepted, channel, moving_to, held_back,
               (SELECT format FROM module_data_format WHERE module = id), moving_asked, damaged FROM modules WHERE id = ?1";
    let found = c.query_row(sql, [id], |r| {
        let accepted: String = r.get(6)?;
        let channel = |at| Ok::<_, rusqlite::Error>(r.get::<_, Option<String>>(at)?.and_then(|w| channel_named(&w)));
        let own = channel(7)?;
        let held_back: Option<String> = r.get(9)?;
        Ok(Kept {
            signed_by: r.get(0)?,
            previous: r.get(1)?,
            pending: r.get(2)?,
            pinned: r.get(3)?,
            auto_update: r.get(4)?,
            store: r.get(5)?,
            accepted: serde_json::from_str(&accepted).unwrap_or_default(),
            failed: Vec::new(),
            channel: own,
            follows: own.unwrap_or(default),
            moving_to: channel(8)?,
            held_back: held_back.and_then(|h| serde_json::from_str(&h).ok()),
            format: r.get(10)?,
            moving_asked: r.get(11)?,
            damaged: r.get(12)?,
        })
    });
    let Some(mut found) = found.optional()? else { return Ok(None) };
    found.failed = failed(c, id)?;
    Ok(Some(found))
}

fn failed(c: &Connection, id: &str) -> Result<Vec<(String, String)>, Error> {
    let mut q = c.prepare("SELECT version, why FROM module_failed WHERE module = ?1 ORDER BY at DESC")?;
    let all = q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(all.collect::<Result<_, _>>()?)
}

/// Whether `a` is newer than `b`. Versions that can't be compared aren't.
fn newer(a: &str, b: &str) -> bool {
    version::newer(a, b) == Some(true)
}

/// Every module of every catalogue, with its store.
fn listed(catalogs: &[(Store, catalog::Catalog)]) -> Vec<(&Store, &catalog::Module)> {
    let mut all = Vec::new();
    for (s, c) in catalogs {
        all.extend(c.modules.iter().map(|m| (s, m)));
    }
    all
}

/// Whether a module API this server has is one a module can use.
fn api_refusal(needs: &str) -> Option<Refusal> {
    let number = |s: &str| -> Option<(u64, u64)> {
        let (a, b) = s.split_once('.').unwrap_or((s, "0"));
        Some((a.parse().ok()?, b.parse().ok()?))
    };
    let (has, needs) = (number(witty_schemas::API)?, number(needs)?);
    match needs.0.cmp(&has.0) {
        std::cmp::Ordering::Less => Some(Refusal::OlderServer),
        std::cmp::Ordering::Greater => Some(Refusal::NewerServer),
        std::cmp::Ordering::Equal => (needs.1 > has.1).then_some(Refusal::NewerServer),
    }
}

/// A server version in a range, to install a version an administrator accepted although it's for another server.
fn a_server_in(range: &str) -> Option<String> {
    let ends = range.split(' ').map(|p| p.trim_start_matches(['^', '~', '<', '>', '=']));
    let ends = ends.filter_map(|p| semver::Version::parse(p).ok());
    let near = ends.flat_map(|v| {
        let after = semver::Version::new(v.major, v.minor, v.patch + 1);
        let before = match (v.minor.checked_sub(1), v.patch.checked_sub(1)) {
            (_, Some(patch)) => Some(semver::Version::new(v.major, v.minor, patch)),
            (Some(minor), None) => Some(semver::Version::new(v.major, minor, 0)),
            (None, None) => None,
        };
        [Some(v), Some(after), before].into_iter().flatten()
    });
    near.map(|v| v.to_string()).find(|v| range_fits(range, v, None))
}

/// Whether a permission reaches further than the one agreed to: more hosts, ports, programs or images.
fn wider(old: &Permission, new: &Permission) -> bool {
    fn more<T: PartialEq>(old: &[T], new: &[T]) -> bool {
        new.iter().any(|n| !old.contains(n))
    }
    let ports = |p: &Permission| p.ports.iter().map(|r| (r.protocol.clone(), r.from, r.to)).collect::<Vec<_>>();
    (!old.any && (new.any || more(&old.hosts, &new.hosts)))
        || more(&old.programs, &new.programs)
        || more(&old.devices, &new.devices)
        || more(&old.images, &new.images)
        || more(&old.features, &new.features)
        || more(&ports(old), &ports(new))
}

/// What a new version needs that wasn't agreed to: capabilities it can't do without, and agreed ones that reach
/// further now.
fn unagreed(old: &Manifest, new: &Manifest, grants: &[String]) -> Vec<String> {
    let asks = new.permissions.iter().filter(|p| {
        if grants.contains(&p.capability) {
            old.permission(&p.capability).is_none_or(|o| wider(o, p))
        } else {
            !p.optional
        }
    });
    asks.map(|p| p.capability.clone()).collect()
}

/// The shape a version's data has. The first one needs no number.
pub(crate) fn data_format(m: &Manifest) -> u32 {
    m.data.as_ref().and_then(|d| d.format).unwrap_or(1)
}

/// The key that signed the version in a folder.
fn signer_of(dir: &Path) -> String {
    let line = std::fs::read_to_string(dir.join(SIGNATURE)).unwrap_or_default();
    line.split_whitespace().next().unwrap_or_default().to_owned()
}

/// Copies a folder's files and folders. Links are left out: they could lead anywhere. No folder is copied as an empty
/// one.
fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    if !from.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, to) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy_folder(&entry.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

/// Runs work on files where it doesn't hold anything else up.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work).await.map_err(|e| Error::Invalid(format!("it broke off: {e}")))?
}

impl Modules {
    // What there is.

    /// What a store says about a version, for this server.
    pub(crate) fn offered(
        &self,
        store: &Store,
        module: &catalog::Module,
        v: &catalog::Version,
        installed: Option<(&str, &str)>,
        failed: &[(String, String)],
    ) -> Offered {
        let here = platform();
        let package = v.packages.iter().find(|p| p.platform == here || p.platform == ANY);
        let taken_back = self.withdrawn(&store.id, module).and_then(|w| withdrawn(&w, &v.version).cloned());
        let unsafe_now = taken_back.as_ref().is_some_and(|e| e.severity == Severity::Security);
        let refused = if unsafe_now {
            Some(Refusal::Withdrawn)
        } else if self.0.no_forks && !store.official() && installed.is_some_and(|(_, by)| by != module.publisher) {
            Some(Refusal::Fork)
        } else {
            api_refusal(&v.api).or_else(|| package.is_none().then_some(Refusal::NoBuild))
        };
        let mut warnings = Vec::new();
        let mut warn = |risk, words| warnings.push(Warning { risk, words });
        if v.status == "incomplete" {
            let note = v.status_note.as_deref().unwrap_or("Parts of it are missing.");
            warn(Risk::Unfinished, format!("Its makers say it isn't finished: {note}"));
        }
        if let Some(e) = taken_back.filter(|_| !unsafe_now) {
            warn(Risk::Broken, format!("Its makers took it back: {}", e.reason));
        }
        if let Some((_, why)) = failed.iter().find(|(f, _)| *f == v.version) {
            warn(Risk::Failed, format!("It kept failing on this server: {why}"));
        }
        if let Some((is, by)) = installed {
            if newer(is, &v.version) {
                warn(Risk::Older, format!("It's older than {is}, which is installed."));
            }
            if by != module.publisher {
                warn(
                    Risk::Key,
                    "It's signed by someone else than the one this server has, or had, and gets its data.".into(),
                );
            }
        }
        if !server_fits(&v.server, &self.0.version) {
            warn(Risk::Server, format!("It's made for servers {}, and this one is {}.", v.server, self.0.version));
        }
        Offered {
            version: v.version.clone(),
            channel: channel_of(&v.version),
            shown: shown(&v.version),
            data: Shape::listed(v),
            status: v.status.clone(),
            published: v.published.clone(),
            changelog: v.changelog.clone(),
            size: package.map(|p| p.size),
            capabilities: v.capabilities.clone(),
            refused,
            warnings,
        }
    }

    /// Each installed module's version and key.
    async fn installed_versions(&self) -> Result<Vec<(String, String, String)>, Error> {
        let read = self.0.db.read(|c| {
            let mut q = c.prepare("SELECT id, iif(removed, '', version), signed_by FROM modules")?;
            let all = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok::<Vec<_>, Error>(all.collect::<Result<_, _>>()?)
        });
        read.await
    }

    /// Every module every store in use offers, with its versions.
    pub async fn offers(&self) -> Result<Vec<Offer>, Error> {
        let installed = self.installed_versions().await?;
        let own = self.own_channel();
        let ids: Vec<String> = installed.iter().map(|(id, ..)| id.clone()).collect();
        let read = self.0.db.read(move |c| {
            let mut all = BTreeMap::new();
            for id in ids {
                if let Some(k) = kept(c, &id, own)? {
                    all.insert(id, k);
                }
            }
            Ok::<_, Error>(all)
        });
        let all_kept = read.await?;
        let publishers = self.known_publishers().await?;
        let mut offers = Vec::new();
        for (store, catalog) in self.catalogs().await? {
            for m in &catalog.modules {
                // For one that is here already, its maker is what counts.
                let known = installed.iter().any(|(id, ..)| *id == m.id) || publishers.has(&m.id, &m.publisher);
                let there = installed.iter().find(|(id, ..)| *id == m.id).map(|(_, v, by)| (v.as_str(), by.as_str()));
                let k = all_kept.get(&m.id);
                let failed = k.map(|k| k.failed.as_slice()).unwrap_or_default();
                let mut versions: Vec<_> =
                    m.versions.iter().map(|v| self.offered(&store, m, v, there, failed)).collect();
                if !known {
                    versions.iter_mut().for_each(|v| v.warnings.push(Warning::publisher(&m.name, &m.publisher)));
                }
                let over = k.zip(there).map(|(k, (v, _))| k.there(v)).unwrap_or_default();
                let mut newest = channels::newest_of(&versions, over, k.and_then(Kept::settled));
                // Choosing a channel for one that is installed goes to its own store.
                if !over.version.is_empty() && k.is_some_and(|k| k.store.as_ref().is_some_and(|s| *s != store.id)) {
                    newest.iter_mut().for_each(|n| n.installs = None);
                }
                offers.push(Offer {
                    store: store.id.clone(),
                    id: m.id.clone(),
                    name: m.name.clone(),
                    summary: m.summary.clone(),
                    categories: m.categories.clone(),
                    repo: m.repo.clone(),
                    fingerprint: fingerprint(&m.publisher),
                    installed: there.map(|(v, _)| v.to_owned()).filter(|v| !v.is_empty()),
                    other_maker: there.is_some_and(|(v, by)| !v.is_empty() && by != m.publisher),
                    versions,
                    newest,
                });
            }
        }
        Ok(offers)
    }

    /// The newest version of an installed module that its channel offers and that can be installed without asking
    /// anything, from its own maker.
    fn latest(&self, id: &str, version: &str, kept: &Kept, catalogs: &[(Store, catalog::Catalog)]) -> Option<String> {
        let (builds, _) = self.builds(id, version, kept, catalogs);
        let newest = channels::free(&builds, kept.follows, kept.format, &BTreeSet::new());
        // One that turned out not to open the data isn't tried again.
        let tried = kept.held_back.as_ref().and_then(|h| h.version.as_deref());
        newest.filter(|o| newer(&o.version, version) && tried != Some(&o.version)).map(|o| o.version.clone())
    }

    /// How the manager looks after each installed module, by id.
    pub async fn managed(&self) -> Result<Vec<(String, Managed)>, Error> {
        let (catalogs, own) = (self.catalogs().await?, self.own_channel());
        let read = self.0.db.read(move |c| {
            let all = rows(c, None)?.into_iter();
            all.map(|r| Ok((kept(c, &r.id, own)?.ok_or_else(|| Error::NotFound(r.id.clone()))?, r)))
                .collect::<Result<_, Error>>()
        });
        let all: Vec<(Kept, Row)> = read.await?;
        let look = |(k, r): (Kept, Row)| {
            let manifest = self.manifest(&r.id, &r.version).ok();
            let pending = k.pending.as_deref().and_then(|v| {
                let new = self.manifest(&r.id, v).ok()?;
                let unagreed = unagreed(manifest.as_ref()?, &new, &r.grants);
                Some(Pending { version: v.into(), asks: crate::asks(&new), new: unagreed })
            });
            let theirs = listed(&catalogs).into_iter();
            let mut theirs = theirs.filter(|(_, m)| m.id == r.id && m.publisher == k.signed_by);
            let taken_back =
                theirs.find_map(|(s, m)| Some(withdrawn(&self.withdrawn(&s.id, m)?, &r.version)?.reason.clone()));
            let managed = Managed {
                latest: self.latest(&r.id, &r.version, &k, &catalogs),
                pending,
                needs_update: manifest.is_some_and(|m| !self.runs_here(&m, &k.accepted)),
                withdrawn: taken_back,
                previous: k.previous,
                pinned: k.pinned,
                auto_update: k.auto_update,
                store: k.store,
                accepted: k.accepted.into_iter().collect(),
                failed: k.failed,
                damaged: k.damaged,
            };
            (r.id, managed)
        };
        Ok(all.into_iter().map(look).collect())
    }

    /// Whether a version is made for this server, or an administrator accepted that it isn't.
    pub(crate) fn runs_here(&self, m: &Manifest, accepted: &BTreeSet<Risk>) -> bool {
        api_refusal(&m.api).is_none() && (server_fits(&m.server, &self.0.version) || accepted.contains(&Risk::Server))
    }

    /// The modules that are on and that a server of version `next` would leave off: id, name, version, and the newest
    /// version made for that server, when a store has one.
    pub async fn turned_off_by(&self, next: &str) -> Result<Vec<(String, String, String, Option<String>)>, Error> {
        let catalogs = self.catalogs().await?;
        let mut off = Vec::new();
        for m in self.list().await?.into_iter().filter(|m| m.enabled) {
            if server_fits(&self.manifest(&m.id, &m.version)?.server, next) {
                continue;
            }
            let Some(follows) = self.kept(&m.id).await?.map(|k| k.follows) else { continue };
            let theirs = listed(&catalogs).into_iter();
            let ready = theirs.filter(|(_, o)| o.id == m.id).flat_map(|(s, o)| {
                let bad = self.withdrawn(&s.id, o);
                let good = move |v: &&catalog::Version| bad.as_ref().is_none_or(|w| withdrawn(w, &v.version).is_none());
                o.versions.iter().filter(good).filter(|v| server_fits(&v.server, next))
            });
            let ready = ready.filter(|v| takes(follows, channel_of(&v.version)));
            let ready = ready.max_by(|a, b| version::compare(&a.version, &b.version)).map(|v| v.version.clone());
            off.push((m.id, m.name, m.version, ready));
        }
        Ok(off)
    }

    /// What happened, the latest first: to one module, or to all of them, before the line `before`.
    pub async fn audit(&self, module: Option<String>, before: Option<i64>, most: u32) -> Result<Vec<Line>, Error> {
        let read = self.0.db.read(move |c| {
            let mut q = c.prepare(
                "SELECT id, at, module, what, version, actor, detail FROM module_audit
                 WHERE (?1 IS NULL OR module = ?1) AND (?2 IS NULL OR id < ?2) ORDER BY id DESC LIMIT ?3",
            )?;
            let all = q.query_map(params![module, before, most], |r| {
                Ok(Line {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    module: r.get(2)?,
                    what: r.get(3)?,
                    version: r.get(4)?,
                    actor: r.get(5)?,
                    detail: r.get(6)?,
                })
            })?;
            Ok::<Vec<_>, Error>(all.collect::<Result<_, _>>()?)
        });
        read.await
    }

    /// The kinds of library installed modules add.
    pub async fn kinds(&self) -> Result<Vec<Kind>, Error> {
        let mut kinds = Vec::new();
        for m in self.list().await? {
            for k in self.manifest(&m.id, &m.version)?.declares.library_kinds {
                let kind = Kind {
                    id: k.id,
                    label: String::new(),
                    module_label: k.label,
                    module: m.id.clone(),
                    enabled: m.enabled,
                };
                kinds.push(kind);
            }
        }
        let name = self.0.db.read(move |c| {
            for k in &mut kinds {
                k.label = label(c, &k.id)?.unwrap_or_else(|| k.module_label.clone());
            }
            Ok::<_, Error>(kinds)
        });
        name.await
    }

    /// Calls a kind of library something else, or what its module calls it again.
    pub async fn name_kind(&self, kind: &str, name: Option<String>) -> Result<(), Error> {
        let kinds = self.kinds().await?;
        if !kinds.iter().any(|k| k.id == kind) {
            return Err(Error::NotFound(kind.into()));
        }
        let name = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        if let Some(n) = &name {
            if n.chars().count() > 60 {
                return Err(Error::Invalid("A name has at most 60 characters.".into()));
            }
            if kinds.iter().any(|k| k.id != kind && k.label.to_lowercase() == n.to_lowercase()) {
                return Err(Error::Invalid(format!("Another kind of library is called {n} already.")));
            }
        }
        let kind = kind.to_owned();
        let write = self.0.db.write(move |tx| {
            match name {
                Some(n) => tx.execute(
                    "INSERT INTO module_kind_labels VALUES (?1, ?2) ON CONFLICT (kind) DO UPDATE SET label = ?2",
                    [kind, n],
                )?,
                None => tx.execute("DELETE FROM module_kind_labels WHERE kind = ?1", [kind])?,
            };
            Ok::<_, Error>(())
        });
        write.await
    }

    /// A module's icon: its media type and bytes. Nothing when it has none.
    pub async fn icon(&self, id: &str) -> Result<Option<(&'static str, Vec<u8>)>, Error> {
        let m = self.get(id).await?;
        let icon = self.manifest(id, &m.version)?.icon;
        let kind = match Path::new(&icon).extension().and_then(|e| e.to_str()) {
            Some("png") => "image/png",
            Some("svg") => "image/svg+xml",
            Some("webp") => "image/webp",
            Some("jpg" | "jpeg") => "image/jpeg",
            _ => return Ok(None),
        };
        Ok(self.file(id, &m.version, &icon, LARGEST_ICON)?.map(|b| (kind, b)))
    }

    /// A picture of a module's package, by the name of its file. Nothing for a file that is no picture by its ending.
    pub async fn picture(&self, id: &str, file: &str) -> Result<Option<(&'static str, Vec<u8>)>, Error> {
        let m = self.get(id).await?;
        let kind = match Path::new(file).extension().and_then(|e| e.to_str()) {
            Some("png") => "image/png",
            Some("webp") => "image/webp",
            Some("avif") => "image/avif",
            Some("jpg" | "jpeg") => "image/jpeg",
            _ => return Ok(None),
        };
        Ok(self.file(id, &m.version, file, LARGEST_PICTURE)?.map(|b| (kind, b)))
    }

    /// The licences of what a module is made of, as text. Nothing when it has none.
    pub async fn notices(&self, id: &str) -> Result<Option<String>, Error> {
        let m = self.get(id).await?;
        let mut parts = Vec::new();
        for name in ["LICENSE", "THIRD-PARTY-NOTICES.txt"] {
            if let Some(b) = self.file(id, &m.version, name, 8 << 20)? {
                parts.push(String::from_utf8_lossy(&b).trim_end().to_owned());
            }
        }
        Ok((!parts.is_empty()).then(|| parts.join("\n\n")))
    }

    /// A file of an installed version. Its name comes from the module, so it can't lead out of the version's folder.
    fn file(&self, id: &str, version: &str, name: &str, most: u64) -> Result<Option<Vec<u8>>, Error> {
        let plain = Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if name.is_empty() || !plain {
            return Ok(None);
        }
        let path = self.folder(id, version).join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= most => Ok(Some(std::fs::read(&path)?)),
            _ => Ok(None),
        }
    }

    fn folder(&self, id: &str, version: &str) -> PathBuf {
        self.0.root.join(id).join(version)
    }

    /// Refuses an installed module whose maker isn't allowed here any more.
    pub(crate) async fn may_stay(&self, id: &str) -> Result<(), Error> {
        match self.kept(id).await? {
            Some(k) => self.vouched(id, &k.signed_by).await,
            None => Ok(()),
        }
    }

    pub(crate) async fn kept(&self, id: &str) -> Result<Option<Kept>, Error> {
        let (id, own) = (id.to_owned(), self.own_channel());
        self.0.db.read(move |c| kept(c, &id, own)).await
    }

    // Installing.

    /// Chooses what to install, from what the stores said last. Fails with [`Error::Risky`] when something about it
    /// has to be accepted first.
    pub async fn plan(&self, wanted: Wanted) -> Result<Plan, Error> {
        self.plan_as(wanted, false).await
    }

    /// The same. `moving` says the version is what another channel chosen for the module has: then it may be older than
    /// the one installed.
    pub(crate) async fn plan_as(&self, wanted: Wanted, moving: bool) -> Result<Plan, Error> {
        let Wanted { module: id, store, version, channel, accept, with_needed } = wanted;
        let row = self.kept(&id).await?;
        let follows = match (channel, &row) {
            (Some(own), _) => own,
            (None, Some(k)) => k.follows,
            (None, None) => {
                let own = self.own_channel();
                self.0.db.read(move |c| channels::default_channel(c, own)).await?
            }
        };
        // A module that was removed left its data, which is its maker's: an empty version says there's no older one.
        let there = match &row {
            Some(k) => Some((self.get(&id).await.map(|m| m.version).unwrap_or_default(), k.signed_by.clone())),
            None => None,
        };
        let is_here = there.as_ref().is_some_and(|(v, _)| !v.is_empty());
        let moving = moving || (is_here && channel.is_some() && row.as_ref().is_some_and(|k| k.follows != follows));
        let failed = {
            let id = id.clone();
            self.0.db.read(move |c| failed(c, &id)).await?
        };
        let format = row.as_ref().and_then(|k| k.format);
        let store = store.or_else(|| row.and_then(|k| k.store));
        let catalogs = self.catalogs().await?;
        let found = catalogs.into_iter().filter(|(s, _)| store.as_ref().is_none_or(|want| *want == s.id));
        let mut found = found.filter_map(|(s, c)| Some((s, c.modules.into_iter().find(|m| m.id == id)?)));
        let (store, module) = found
            .next()
            .ok_or_else(|| Error::Invalid(format!("No store in use offers {id}. Look at the stores again.")))?;
        // As fresh as can be: a version taken back a minute ago isn't installed.
        if let Err(error) = self.look_withdrawn(&store, &module).await {
            tracing::warn!(module = id, %error, "a module's list of withdrawn versions couldn't be read");
        }
        let there = there.as_ref().map(|(v, by)| (v.as_str(), by.as_str()));
        // For one that is here already, its maker is what counts.
        let known = there.is_some() || self.known_publishers().await?.has(&id, &module.publisher);
        let offered = |v: &catalog::Version| {
            let mut o = self.offered(&store, &module, v, there, &failed);
            if !known {
                o.warnings.push(Warning::publisher(&module.name, &module.publisher));
            }
            // Choosing another channel said yes to an older number.
            o.warnings.retain(|w| !(moving && w.risk == Risk::Older));
            o
        };
        let chosen = match &version {
            Some(want) => {
                let v = module.versions.iter().find(|v| v.version == *want);
                let v =
                    v.ok_or_else(|| Error::Invalid(format!("{} doesn't offer {} {want}.", store.name, module.name)))?;
                let o = offered(v);
                if channel.is_some() && !takes(follows, o.channel) {
                    return Err(Error::Invalid(format!(
                        "{} {} isn't on the {} channel.",
                        module.name,
                        o.shown,
                        follows.as_str()
                    )));
                }
                if let Some(why) = o.data.zip(format).filter(|_| moving).and_then(|(shape, has)| shape.refuses(has)) {
                    return Err(Error::Invalid(Wait::data(&o.version, why).words));
                }
                if let Some(r) = o.refused {
                    return Err(Error::Invalid(format!("{} {want} can't be installed. {}", module.name, r.words())));
                }
                let left: Vec<_> = o.warnings.into_iter().filter(|w| !accept.contains(&w.risk)).collect();
                if !left.is_empty() {
                    return Err(Error::Risky(left));
                }
                v
            }
            None => {
                let all: Vec<_> = module.versions.iter().map(&offered).collect();
                // The publisher is asked about for the version that would be installed, not for a newer one that has
                // more to accept.
                let mut whoever = accept.clone();
                whoever.insert(Risk::Publisher);
                let good = channels::free(&all, follows, format, &whoever);
                if let Some(o) = good.filter(|o| o.warnings.iter().any(|w| !accept.contains(&w.risk))) {
                    let left = o.warnings.iter().filter(|w| !accept.contains(&w.risk));
                    return Err(Error::Risky(left.cloned().collect()));
                }
                let good = good.and_then(|o| module.versions.iter().find(|v| v.version == o.version));
                // Nothing can be had without asking: the newest that could run here says why, or the newest of all.
                let theirs = all.iter().filter(|o| takes(follows, o.channel));
                good.ok_or_else(|| {
                    match theirs.max_by(|a, b| {
                        let could = |o: &Offered| o.refused.is_none();
                        could(a).cmp(&could(b)).then_with(|| version::compare(&a.version, &b.version))
                    }) {
                        Some(Offered { refused: Some(r), .. }) => Error::Invalid(format!(
                            "There's no version of {} for this server. {}",
                            module.name,
                            r.words()
                        )),
                        Some(o) => {
                            let left = o.warnings.iter().filter(|w| !accept.contains(&w.risk));
                            let left: Vec<_> = left.cloned().collect();
                            let data = o.data.zip(format).and_then(|(shape, has)| shape.refuses(has));
                            match data {
                                Some(why) => Error::Invalid(Wait::data(&o.version, why).words),
                                None => Error::Risky(left),
                            }
                        }
                        None if all.is_empty() => Error::Invalid(format!("{} has no versions yet.", module.name)),
                        None => Error::Invalid(format!(
                            "{} has nothing on the {} channel yet. Choose another channel for it.",
                            module.name,
                            follows.as_str()
                        )),
                    }
                })?
            }
        };
        let here = platform();
        let package = chosen.packages.iter().find(|p| p.platform == here || p.platform == ANY).cloned();
        let package = package.ok_or_else(|| Error::Invalid(Refusal::NoBuild.words().into()))?;
        if package.size > LARGEST {
            return Err(Error::Invalid(format!("{} {} is larger than a module may be.", module.name, chosen.version)));
        }
        let line = chosen.line.clone();
        let version = chosen.version.clone();
        Ok(Plan { version, line, store, module, package, accept, with_needed, channel, moving })
    }

    /// Downloads and installs what was planned. A new module is installed off: an administrator turns it on, agreeing
    /// to what it asks for. An update keeps running as it was, unless it asks for more.
    pub async fn carry_out(&self, plan: Plan, by: &Actor, report: &Report<'_>) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        self.carry_out_now(plan, by, report, &mut Vec::new()).await
    }

    /// The same, once nothing else is being changed. `coming` are the modules being installed because of one another.
    async fn carry_out_now(
        &self,
        plan: Plan,
        by: &Actor,
        report: &Report<'_>,
        coming: &mut Vec<String>,
    ) -> Result<Installed, Error> {
        let (title, id) = (plan.title(), plan.module.id.clone());
        coming.push(id.clone());
        report(Some(0), format!("Downloading {title}"));
        let file = NamedTempFile::new_in(&self.0.root)?;
        let size = plan.package.size.max(1);
        let told = |done: u64| report(u8::try_from(done * 90 / size).ok(), format!("Downloading {title}"));
        let want = (plan.package.size, plan.package.sha256.as_str());
        self.package_from(&plan.store, &plan.package.url, want, file.path(), &told).await?;
        report(Some(90), format!("Checking {title}"));
        let withdrawals = self.withdrawn(&plan.store.id, &plan.module);
        let (path, key) = (file.path().to_owned(), Some(plan.module.publisher.clone()));
        let staged = self.stage(path, key, &plan.accept, withdrawals).await?;
        let m = &staged.0.manifest;
        if m.id != id || m.version != plan.version {
            return Err(Error::Package(format!(
                "the store said {id} {}, and it is {} {}",
                plan.version, m.id, m.version
            )));
        }
        // A store needn't say what the data has to be, and the package always does.
        let format = if plan.moving { self.kept(&id).await?.and_then(|k| k.format) } else { None };
        if let Some(why) = format.and_then(|has| Shape::of(m).refuses(has)) {
            let wait = Wait::data(&plan.version, why);
            self.hold_back(&id, &wait).await?;
            return Err(Error::Invalid(wait.words));
        }
        self.bring_needed(m, &plan, by, report, coming).await?;
        report(Some(95), format!("Installing {title}"));
        let accepted = plan.accept.clone();
        self.bring(staged, Origin { store: Some(plan.store.id), accepted, channel: plan.channel }, by).await
    }

    /// Installs the newest version for this server of a module that is, or was, installed, from its own maker, with what
    /// it needs. For someone at the server's own computer: there is nobody to ask, so a version that can't do without
    /// more than was agreed to is off until an administrator turns it on.
    pub async fn renew(&self, id: &str, by: &Actor) -> Result<Renewed, Error> {
        self.check().await?;
        let on = self.get(id).await.is_ok_and(|m| m.enabled);
        let plan = self.plan(Wanted { module: id.into(), with_needed: true, ..Wanted::default() }).await?;
        let to = plan.version.clone();
        let mut now = self.carry_out(plan, by, &|_, _| {}).await?;
        if now.version != to {
            let _one = self.0.changing.lock().await;
            if self.kept(id).await?.is_some_and(|k| k.pending.as_deref() == Some(&to)) {
                // Only what was agreed to goes along.
                self.run_version(id, &to, Some(now.version)).await?;
                let (row, by, version) = (id.to_owned(), by.clone(), to.clone());
                let write = self.0.db.write(move |tx| note(tx, &row, "updated", Some(&version), &by, None));
                write.await?;
                self.start_if_on(id).await?;
            }
            now = self.get(id).await?;
        }
        Ok(Renewed { version: now.version, off: on && !now.enabled })
    }

    /// Installs the modules a module needs, or says which they are.
    async fn bring_needed(
        &self,
        m: &Manifest,
        plan: &Plan,
        by: &Actor,
        report: &Report<'_>,
        coming: &mut Vec<String>,
    ) -> Result<(), Error> {
        let there = self.list().await?;
        let have = |id: &str, range: &str| {
            let fit = |t: &Installed| {
                let m = self.manifest(id, &t.version);
                m.is_ok_and(|m| range_fits(range, &t.version, m.said_line()))
            };
            there.iter().any(|t| t.id == id && fit(t))
        };
        let missing: Vec<_> =
            m.requires.iter().filter(|(id, range)| !have(id, range) && !coming.contains(id)).collect();
        if missing.is_empty() {
            return Ok(());
        }
        if !plan.with_needed {
            let words: Vec<_> = missing.iter().map(|(id, range)| format!("{id} {range}")).collect();
            return Err(Error::Needs { module: m.name.clone(), needs: words.join(", ") });
        }
        let catalogs = self.catalogs().await?;
        for (id, range) in missing {
            // Whoever was accepted for the module is accepted for what it needs, and nobody else.
            let ours = |(_, theirs): &(&Store, &catalog::Module)| {
                theirs.id == *id && theirs.publisher == plan.module.publisher
            };
            let same = plan.accept.contains(&Risk::Publisher) && listed(&catalogs).iter().any(ours);
            let accept = same.then_some(Risk::Publisher).into_iter().collect();
            let store = same.then(|| {
                let first = listed(&catalogs).into_iter().find(ours);
                first.map(|(s, _)| s.id.clone())
            });
            let wanted =
                Wanted { module: id.clone(), store: store.flatten(), accept, with_needed: true, ..Wanted::default() };
            let needed = self.plan(wanted).await?;
            if !range_fits(range, &needed.version, needed.line.as_deref()) {
                return Err(Error::Invalid(format!(
                    "{} needs {id} {range}, and there is only {}.",
                    m.name, needed.version
                )));
            }
            Box::pin(self.carry_out_now(needed, by, report, coming)).await?;
        }
        Ok(())
    }

    /// Unpacks a package into a folder of its own, checking all of it.
    async fn stage(
        &self,
        file: PathBuf,
        key: Option<String>,
        accept: &BTreeSet<Risk>,
        withdrawals: Option<witty_hostkit::withdrawals::Withdrawals>,
    ) -> Result<(package::Installed, TempDir), Error> {
        let (root, mut version, platform) = (self.0.root.clone(), self.0.version.clone(), platform());
        let another_server = accept.contains(&Risk::Server);
        let work = move || {
            let m = package::Package::open(&file).and_then(|mut p| p.manifest()).map_err(said)?;
            // An administrator accepted that it's for another server: then it's checked against one of those.
            if another_server && !server_fits(&m.server, &version) {
                let bad = || Error::Package(format!("the servers it's for can't be read: {}", m.server));
                version = a_server_in(&m.server).ok_or_else(bad)?;
            }
            let line = Some(version::LINE).filter(|_| channel_of(&version).in_progress());
            let scratch = tempfile::Builder::new().prefix(".in-").tempdir_in(&root)?;
            let server = Server { version: &version, line, api: witty_schemas::API };
            let host = package::Host { server, platform: &platform };
            // Its channel, its number and the data that is there were looked at when it was chosen, and are again
            // before it's used. Here it's only taken for what it is.
            let channel = channel_of(&m.version);
            let choice = package::Choice { channel, installed: None, data: None };
            let done = package::install(&file, key.as_deref(), &host, scratch.path(), &choice, withdrawals.as_ref());
            Ok((done.map_err(said)?, scratch))
        };
        blocking(work).await
    }

    /// Puts an unpacked version in its place, and runs it when it may.
    async fn bring(
        &self,
        (staged, scratch): (package::Installed, TempDir),
        origin: Origin,
        by: &Actor,
    ) -> Result<Installed, Error> {
        let m = staged.manifest;
        let (id, version) = (m.id.clone(), m.version.clone());
        let (kept, before) = (self.kept(&id).await?, self.get(&id).await.ok());
        let target = self.folder(&id, &version);
        let same = before.as_ref().is_some_and(|b| b.version == version);
        if same {
            // The same version again, for a file that was damaged or is being worked on. Its files are in use.
            self.quiesce(&id).await;
            self.halt(&id).await;
        }
        std::fs::create_dir_all(self.0.root.join(&id))?;
        cleared(target.clone()).await?;
        std::fs::rename(&staged.dir, &target)?;
        drop(scratch);
        let store = origin.store.clone();
        let channel = origin.channel.map(Channel::as_str);
        // The publisher is known from here on, so there is nothing to take back or to stay at a version for.
        let of_version: BTreeSet<Risk> = origin.accepted.iter().copied().filter(|r| *r != Risk::Publisher).collect();
        let accepted = serde_json::to_string(&of_version).unwrap_or_else(|_| "[]".into());
        // What an administrator accepted a risk for stays as it is until they say otherwise.
        let pinned = of_version.iter().any(|r| *r != Risk::Unfinished);
        let detail = (!origin.accepted.is_empty())
            .then(|| origin.accepted.iter().map(|r| r.word()).collect::<Vec<_>>().join(", "));
        let Some((kept, before)) = kept.zip(before) else {
            let (row, actor, signed) = (id.clone(), by.clone(), staged.by);
            let write = self.0.db.write(move |tx| {
                // A row whose files are gone, as after a backup came back, is this module's too: it keeps its grants.
                tx.execute(
                    "INSERT INTO modules (id, version, signed_by, installed_at, store, accepted, pinned, channel)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT (id) DO UPDATE SET version = ?2,
                     enabled = enabled AND signed_by = ?3, signed_by = ?3, installed_at = ?4, store = ?5, accepted = ?6,
                     previous = NULL, pending = NULL, removed = 0, damaged = NULL, channel = coalesce(?8, channel)",
                    params![row, version, signed, Timestamp::now().as_second(), store, accepted, pinned, channel],
                )?;
                if let Some(word) = channel {
                    note(tx, &row, "channel", None, &actor, Some(word))?;
                }
                note(tx, &row, "installed", Some(&version), &actor, detail.as_deref())
            });
            write.await?;
            let now = self.get(&id).await?;
            if now.enabled && crate::may_run(&id, &now.asks, &now.grants).is_err() {
                return self.set_now(&id, false, now.grants, by).await;
            }
            self.start_if_on(&id).await?;
            return Ok(now);
        };
        if let Some(to) = origin.channel.filter(|c| kept.channel != Some(*c)) {
            let (row, by, moves) = (id.clone(), by.clone(), kept.follows != to);
            let write = self.0.db.write(move |tx| {
                tx.execute("UPDATE modules SET channel = ?2 WHERE id = ?1", params![row, to.as_str()])?;
                if moves {
                    // Until the version runs: it may have to wait for an administrator first.
                    let sql = "UPDATE modules SET moving_to = ?2, moving_asked = 1, held_back = NULL WHERE id = ?1";
                    tx.execute(sql, params![row, to.as_str()])?;
                }
                note(tx, &row, "channel", None, &by, Some(to.as_str()))
            });
            write.await?;
        }
        let old = self.manifest(&id, &before.version)?;
        let other_maker = kept.signed_by != staged.by;
        // What was agreed to was agreed with its maker.
        let asks = before.enabled && !other_maker && !unagreed(&old, &m, &before.grants).is_empty();
        if asks && !same {
            let (row, by) = (id.clone(), by.clone());
            let write = self.0.db.write(move |tx| {
                tx.execute("UPDATE modules SET pending = ?2 WHERE id = ?1", params![row, version])?;
                note(tx, &row, "waiting", Some(&version), &by, Some("It asks for more than was agreed to."))
            });
            write.await?;
            let (now, waits) = (&before.version, &m.version);
            tracing::info!(
                module = id,
                now,
                waits,
                "an update asks for more than was agreed to, and waits for an administrator"
            );
            self.tidy(&id).await?;
            return self.get(&id).await;
        }
        let (row, by, was) = (id.clone(), by.clone(), before.version.clone());
        let write = self.0.db.write(move |tx| {
            tx.execute(
                "UPDATE modules SET store = ?2, accepted = ?3, pinned = pinned OR ?4, damaged = NULL WHERE id = ?1",
                params![row, store, accepted, pinned],
            )?;
            if other_maker || asks {
                tx.execute("UPDATE modules SET enabled = 0, grants = '[]', auto_update = 0 WHERE id = ?1", [&row])?;
            }
            tx.execute("DELETE FROM module_failed WHERE module = ?1 AND version = ?2", params![row, version])?;
            note(
                tx,
                &row,
                if same { "reinstalled" } else { "updated" },
                Some(&version),
                &by,
                detail.as_deref().or(Some(&was)),
            )
        });
        write.await?;
        if same {
            self.sweep_native(&m, &target).await?;
            self.start_if_on(&id).await?;
            return self.get(&id).await;
        }
        let came = m.version.clone();
        self.run_version(&id, &came, Some(before.version.clone())).await?;
        self.start_or_back(&before, &came).await
    }

    /// Runs the version `came` that just took over, or the one from before when it can't start or set itself up.
    async fn start_or_back(&self, before: &Installed, came: &str) -> Result<Installed, Error> {
        let Err(error) = self.start_if_on(&before.id).await else { return self.get(&before.id).await };
        // The version itself is no worse for that, and the one before wouldn't start either.
        if matches!(error, Error::Unboxed(_)) {
            return self.get(&before.id).await;
        }
        self.make_way(&before.id, came, &error.to_string()).await?;
        let (name, was) = (&before.name, &before.version);
        Err(Error::Invalid(format!("{name} {came} couldn't start, so {was} runs again: {error}")))
    }

    /// Stops a module, and makes another version, whose files are here, the one that runs next. Its data is kept with
    /// the version it belongs to when the new one keeps it another way, and comes back when that version does.
    async fn run_version(&self, id: &str, to: &str, previous: Option<String>) -> Result<(), Error> {
        let from = self.get(id).await?.version;
        let (old, new) = (self.manifest(id, &from)?, self.manifest(id, to)?);
        self.quiesce(id).await;
        self.halt(id).await;
        let (data, copies) = (self.0.data.join(id), self.0.before.join(id));
        let (format, moving) = self.shape(id).await?.unwrap_or((data_format(&old), false));
        let (mine, theirs, wants) = (copies.join(&from), copies.join(to), data_format(&new));
        let files = move || {
            if theirs.is_dir() && (moving || wants < format) {
                gone(&data)?;
                std::fs::rename(&theirs, &data)?;
                return Ok(true);
            }
            if wants > format {
                gone(&mine)?;
                copy_folder(&data, &mine)?;
            }
            Ok(false)
        };
        if blocking(files).await? {
            self.set_shape(id, wants, false).await?;
        }
        self.sweep_native(&new, &self.folder(id, to)).await?;
        let signed = signer_of(&self.folder(id, to));
        let grants: Vec<String> = new.permissions.iter().map(|p| p.capability.clone()).collect();
        let needed: Vec<String> =
            new.permissions.iter().filter(|p| !p.optional).map(|p| p.capability.clone()).collect();
        let (row, to, own) = (id.to_owned(), to.to_owned(), self.own_channel());
        let write = self.0.db.write(move |tx| {
            let agreed = rows(tx, Some(&row))?.pop().map(|r| r.grants).unwrap_or_default();
            let agreed: Vec<_> = agreed.into_iter().filter(|g| grants.contains(g)).collect();
            let may = needed.iter().all(|n| agreed.contains(n));
            let agreed = serde_json::to_string(&agreed).unwrap_or_else(|_| "[]".into());
            tx.execute(
                "UPDATE modules SET version = ?2, previous = ?3, signed_by = ?4, grants = ?5, enabled = enabled AND ?6,
                 pending = NULL, damaged = NULL, installed_at = ?7 WHERE id = ?1",
                params![row, to, previous, signed, agreed, may, Timestamp::now().as_second()],
            )?;
            if let Some(follows) = kept(tx, &row, own)?.map(|k| k.follows) {
                if takes(follows, channel_of(&to)) {
                    tx.execute("UPDATE modules SET moving_to = NULL, held_back = NULL WHERE id = ?1", [&row])?;
                } else if previous.is_none() {
                    // Back on a version of another channel: the choice stays, and is tried again.
                    tx.execute("UPDATE modules SET moving_to = ?2 WHERE id = ?1", params![row, follows.as_str()])?;
                }
            }
            Ok::<_, Error>(())
        });
        write.await?;
        self.tidy(id).await?;
        self.updates_changed().await;
        Ok(())
    }

    /// The shape a module's data has, and whether a move to another one was cut off.
    async fn shape(&self, id: &str) -> Result<Option<(u32, bool)>, Error> {
        let id = id.to_owned();
        let read = self.0.db.read(move |c| {
            let sql = "SELECT format, moving FROM module_data_format WHERE module = ?1";
            Ok::<_, Error>(c.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
        });
        read.await
    }

    async fn set_shape(&self, id: &str, format: u32, moving: bool) -> Result<(), Error> {
        let id = id.to_owned();
        let write = self.0.db.write(move |tx| {
            tx.execute(
                "INSERT INTO module_data_format VALUES (?1, ?2, ?3) ON CONFLICT (module) DO UPDATE SET format = ?2, moving = ?3",
                params![id, format, moving],
            )?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// Makes a module's data what the version about to run expects, before anything else of it runs. The module does
    /// it itself; what was there is put back first when an earlier try was cut off.
    async fn move_data(&self, row: &Row, now: &crate::Running) -> Result<(), Error> {
        let (id, wants) = (row.id.as_str(), data_format(&now.manifest));
        let Some((format, moving)) = self.shape(id).await? else { return self.set_shape(id, wants, false).await };
        if format == wants && !moving {
            return Ok(());
        }
        if wants < format {
            return Err(Error::Invalid(format!("the data of {id} was kept by a newer version of it")));
        }
        let before = self.kept(id).await?.and_then(|k| k.previous).map(|v| self.0.before.join(id).join(v));
        if let Some(from) = before.filter(|b| moving && b.is_dir()) {
            let data = self.0.data.join(id);
            let again = move || {
                gone(&data)?;
                Ok(copy_folder(&from, &data)?)
            };
            blocking(again).await?;
            // The folder is another one now, and its program has to be let into it again.
            #[cfg(windows)]
            self.give(id, now).await?;
        }
        let name = now.manifest.data.as_ref().map(|d| d.migrations.as_str()).unwrap_or_default();
        let process = now.processes.get(name).ok_or_else(|| Error::Invalid(format!("{id} has no process {name}")))?;
        let asked = crate::asked(&self.0, id, now, None, None, name, MOVE_TIME);
        self.set_shape(id, format, true).await?;
        tracing::info!(module = id, from = format, to = wants, "moving a module's data");
        let body = witty_api::module::Migrate { from: format.into(), to: wants.into() };
        let moved = async {
            let lease = process.acquire().await?;
            let client = witty_api::module::ModuleClient(lease.client(&asked)?.0.within(MOVE_TIME));
            client.lifecycle_migrate(&body).await
        };
        moved
            .await
            .map_err(|p| Error::Invalid(format!("its data couldn't be moved to the new version: {}", p.detail)))?;
        self.set_shape(id, wants, false).await
    }

    /// Whether a module's data isn't what its version expects yet.
    pub(crate) async fn has_to_move(&self, row: &Row) -> bool {
        let wants = self.manifest(&row.id, &row.version).map(|m| data_format(&m));
        let has = self.shape(&row.id).await.ok().flatten();
        wants.ok().zip(has).is_some_and(|(wants, (format, moving))| moving || wants > format)
    }

    /// Runs a module: its data first, then every process.
    pub(crate) async fn launch(&self, row: &Row) -> Result<(), Error> {
        if self.0.still {
            return Ok(());
        }
        let signed_by = self.kept(&row.id).await?.map(|k| k.signed_by).unwrap_or_default();
        if self.is_kept_out(&row.id, &signed_by).await? {
            return Err(Error::Invalid(Refusal::Fork.words().into()));
        }
        let waived = self.may_start(row, &self.manifest(&row.id, &row.version)?).await?;
        // Known before anything of it can be asked, so that a child's profile has none of them on by itself.
        self.know_switches(row.id.clone(), &self.manifest(&row.id, &row.version)?).await?;
        let mut folders = self.picked(row).await?;
        if row.grants.iter().any(|g| g == crate::DIRECT) && self.0.server.get().is_some() {
            match self.0.opened_libraries(&row.id, &self.manifest(&row.id, &row.version)?).await {
                Ok(found) => folders.libraries = found,
                Err(error) => tracing::warn!(module = row.id, %error, "the libraries' folders couldn't be read"),
            }
        }
        let engine = self.engine_for(row).await;
        let now = match self.build(row, &folders, engine, &waived, &signed_by) {
            Err(Error::Damaged(why)) => {
                self.mark_damaged(&row.id, &row.version, &why).await?;
                return Err(Error::Damaged(why));
            }
            now => now?,
        };
        #[cfg(windows)]
        self.give(&row.id, &now).await?;
        if let Err(e) = self.move_data(row, &now).await {
            now.stop().await;
            self.0.signer.revoke(&row.id);
            return Err(e);
        }
        self.go(row, now);
        Ok(())
    }

    /// Removes the files of versions that no longer matter, and the data kept for them.
    async fn tidy(&self, id: &str) -> Result<(), Error> {
        let Some(k) = self.kept(id).await? else { return Ok(()) };
        let now = self.get(id).await?.version;
        let keep = [Some(now), k.previous, k.pending];
        for folder in [self.0.root.join(id), self.0.before.join(id)] {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let name = entry.file_name();
                if !keep.iter().flatten().any(|v| name.to_str() == Some(v)) {
                    // The change itself is made by now, and the next one tidies again.
                    if let Err(error) = cleared(entry.path()).await {
                        tracing::warn!(module = id, %error, "files of an older version couldn't be removed");
                    }
                }
            }
        }
        Ok(())
    }

    /// Stops a module, and takes back what its processes could do.
    pub(crate) async fn halt(&self, id: &str) {
        let before = self.0.running.write().unwrap_or_else(PoisonError::into_inner).remove(id);
        self.0.generation.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        if let Some(r) = before {
            self.0.turned.send_replace(());
            self.0.halt(id, &r).await;
            self.0.say(crate::Changed::Module(id.to_owned()));
        }
        self.0.signer.revoke(id);
    }

    /// Runs a module that was stopped for a change, if it's still on, and whatever else can run or no longer can
    /// after that change. An error is why this one couldn't start.
    pub(crate) async fn start_if_on(&self, id: &str) -> Result<(), Error> {
        let asked = id.to_owned();
        let row = self.0.db.read(move |c| rows(c, Some(&asked))).await?.pop();
        if row.is_some_and(|r| !r.enabled) {
            // The change turned it off. It doesn't run, so this only keeps that for when it's on again.
            self.turning_off(id).await?;
        }
        self.settle().await?.remove(id).map_or(Ok(()), Err)
    }

    /// Whether a package signed by `by` is a fork that is kept out: the maker this project's own store names comes
    /// first, and then whoever made what this server has, or had.
    async fn is_fork(&self, id: &str, by: &str) -> Result<bool, Error> {
        if !self.0.no_forks || self.is_kept_out(id, by).await? {
            return Ok(self.0.no_forks);
        }
        let ours = |c: &(Store, catalog::Catalog)| c.0.official() && c.1.modules.iter().any(|m| m.id == id);
        Ok(!self.catalogs().await?.iter().any(ours) && self.kept(id).await?.is_some_and(|k| k.signed_by != by))
    }

    // Files an administrator sends.

    /// Checks a package someone sent, and holds it for an hour while they decide.
    pub async fn hold(&self, file: NamedTempFile) -> Result<Upload, Error> {
        let work = move || {
            let checked = package::verify(file.path(), None).map_err(said)?;
            let mut p = package::Package::open(file.path()).map_err(said)?;
            let platforms = p.platforms();
            p.signed(None).map_err(said)?;
            Ok((checked, platforms, file))
        };
        let ((m, by), platforms, file) = blocking(work).await?;
        self.vouched(&m.id, &by).await?;
        if let Some(r) = api_refusal(&m.api)
            .or((!platforms.is_empty() && !platforms.contains(&platform())).then_some(Refusal::NoBuild))
        {
            return Err(Error::Package(format!("{} {} can't be installed. {}", m.name, m.version, r.words())));
        }
        if self.is_fork(&m.id, &by).await? {
            return Err(Error::Package(format!(
                "{} {} can't be installed. {}",
                m.name,
                m.version,
                Refusal::Fork.words()
            )));
        }
        let mut warnings = Vec::new();
        let mut warn = |risk, words| warnings.push(Warning { risk, words });
        for (store, catalog) in self.catalogs().await? {
            let Some(theirs) = catalog.modules.iter().find(|t| t.id == m.id && t.publisher == by) else { continue };
            let Some(e) = self.withdrawn(&store.id, theirs).and_then(|w| withdrawn(&w, &m.version).cloned()) else {
                continue;
            };
            if e.severity == Severity::Security {
                return Err(Error::Package(format!(
                    "{} {} can't be installed. {}",
                    m.name,
                    m.version,
                    Refusal::Withdrawn.words()
                )));
            }
            warn(Risk::Broken, format!("Its makers took it back: {}", e.reason));
        }
        if m.status == "incomplete" {
            let missing = if m.status_note.is_empty() { "Parts of it are missing." } else { &m.status_note };
            warn(Risk::Unfinished, format!("Its makers say it isn't finished: {missing}"));
        }
        if let Some(k) = self.kept(&m.id).await? {
            let there = self.get(&m.id).await.map(|t| t.version).unwrap_or_default();
            if newer(&there, &m.version) {
                warn(Risk::Older, format!("It's older than {there}, which is installed."));
            }
            if k.signed_by != by {
                let words = "It's signed by someone else than the one this server has, or had, and gets its data.";
                warn(Risk::Key, words.into());
            }
        } else if !self.known_publishers().await?.has(&m.id, &by) {
            warnings.push(Warning::publisher(&m.name, &by));
        }
        let mut warn = |risk, words| warnings.push(Warning { risk, words });
        if !server_fits(&m.server, &self.0.version) {
            warn(Risk::Server, format!("It's made for servers {}, and this one is {}.", m.server, self.0.version));
        }
        let upload = Upload {
            token: witty_hostkit::secret(),
            fingerprint: fingerprint(&by),
            asks: crate::asks(&m),
            id: m.id,
            name: m.name,
            version: m.version,
            summary: m.summary,
            warnings,
        };
        let mut held = self.0.sent.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|h| h.at.elapsed() < UPLOAD_WAIT);
        if held.len() >= MOST_UPLOADS {
            held.remove(0);
        }
        held.push(Held { file, at: Instant::now(), upload: upload.clone() });
        Ok(upload)
    }

    fn take(&self, token: &str) -> Result<Held, Error> {
        let mut held = self.0.sent.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|h| h.at.elapsed() < UPLOAD_WAIT);
        let at = held.iter().position(|h| h.upload.token == token);
        at.map(|i| held.remove(i)).ok_or_else(|| Error::NotFound("an upload with that token".into()))
    }

    /// Lets a package someone sent go.
    pub fn discard(&self, token: &str) -> Result<(), Error> {
        self.take(token).map(drop)
    }

    /// Installs a package someone sent, once what there is to accept about it was accepted.
    pub async fn install_held(&self, token: &str, accept: BTreeSet<Risk>, by: &Actor) -> Result<Installed, Error> {
        let held = self.take(token)?;
        let left: Vec<_> = held.upload.warnings.iter().filter(|w| !accept.contains(&w.risk)).cloned().collect();
        if !left.is_empty() {
            // Still there for the next try.
            self.0.sent.lock().unwrap_or_else(PoisonError::into_inner).push(held);
            return Err(Error::Risky(left));
        }
        let accepted: BTreeSet<Risk> = held.upload.warnings.iter().map(|w| w.risk).collect();
        self.install_file(held.file.path(), accepted, by).await
    }

    /// Installs a package from a file. Without a risk accepted, it has to be by whoever made the version installed.
    pub(crate) async fn install_file(
        &self,
        file: &Path,
        accepted: BTreeSet<Risk>,
        by: &Actor,
    ) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        let staged = self.stage(file.to_owned(), None, &accepted, None).await?;
        let (id, version) = (&staged.0.manifest.id, &staged.0.manifest.version);
        self.vouched(id, &staged.0.by).await?;
        if let Some(k) = self.kept(id).await? {
            if k.signed_by != staged.0.by && !accepted.contains(&Risk::Key) {
                return Err(Error::Package("it's signed by someone else than the one this server has, or had".into()));
            }
            if self.is_fork(id, &staged.0.by).await? {
                return Err(Error::Package(Refusal::Fork.words().into()));
            }
            let there = self.get(id).await.map(|t| t.version).unwrap_or_default();
            if newer(&there, version) && !accepted.contains(&Risk::Older) {
                return Err(Error::Package(format!("it's {version}, and {there} is installed")));
            }
        } else if !accepted.contains(&Risk::Publisher) && !self.known_publishers().await?.has(id, &staged.0.by) {
            return Err(Error::Risky(vec![Warning::publisher(&staged.0.manifest.name, &staged.0.by)]));
        }
        self.bring(staged, Origin { store: None, accepted, channel: None }, by).await
    }

    // Looking after what is installed.

    /// Goes back to the version before, and stays there until the module is unpinned.
    pub async fn go_back(&self, id: &str, by: &Actor) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        let was = self.get(id).await?;
        let to = self.previous(id).await?.ok_or_else(|| {
            Error::Invalid(format!("There is no earlier version of {} on this server to go back to.", was.name))
        })?;
        self.run_version(id, &to, None).await?;
        let (row, by) = (id.to_owned(), by.clone());
        let write = self.0.db.write(move |tx| {
            tx.execute("UPDATE modules SET pinned = 1, accepted = '[]' WHERE id = ?1", [&row])?;
            note(tx, &row, "went-back", Some(&to), &by, Some(&was.version))
        });
        write.await?;
        self.start_if_on(id).await?;
        self.get(id).await
    }

    /// The version to go back to, when its files are still here.
    async fn previous(&self, id: &str) -> Result<Option<String>, Error> {
        let previous = self.kept(id).await?.and_then(|k| k.previous);
        Ok(previous.filter(|v| self.manifest(id, v).is_ok()))
    }

    /// Takes back what was accepted to have a version: the version before runs again, or the module is turned off
    /// when there is none.
    pub async fn take_back(&self, id: &str, by: &Actor) -> Result<Installed, Error> {
        self.get(id).await?;
        if self.kept(id).await?.is_none_or(|k| k.accepted.is_empty()) {
            return Err(Error::Invalid("Nothing was accepted for this version.".into()));
        }
        if self.previous(id).await?.is_some() {
            return self.go_back(id, by).await;
        }
        let _one = self.0.changing.lock().await;
        self.turning_off(id).await?;
        self.halt(id).await;
        let (row, by) = (id.to_owned(), by.clone());
        let write = self.0.db.write(move |tx| {
            tx.execute("UPDATE modules SET enabled = 0, accepted = '[]' WHERE id = ?1", [&row])?;
            note(tx, &row, "taken-back", None, &by, None)
        });
        write.await?;
        self.settle().await?;
        self.get(id).await
    }

    /// Keeps a module at its version or lets it be updated, and lets it update itself or not.
    pub async fn set_updates(
        &self,
        id: &str,
        pinned: Option<bool>,
        auto: Option<bool>,
        by: &Actor,
    ) -> Result<(), Error> {
        let version = self.get(id).await?.version;
        let (row, by) = (id.to_owned(), by.clone());
        let write = self.0.db.write(move |tx| {
            if let Some(on) = pinned {
                tx.execute("UPDATE modules SET pinned = ?2 WHERE id = ?1", params![row, on])?;
                note(tx, &row, if on { "pinned" } else { "unpinned" }, Some(&version), &by, None)?;
            }
            if let Some(on) = auto {
                tx.execute("UPDATE modules SET auto_update = ?2 WHERE id = ?1", params![row, on])?;
                note(tx, &row, if on { "auto-update-on" } else { "auto-update-off" }, None, &by, None)?;
            }
            Ok::<_, Error>(())
        });
        write.await
    }

    /// Agrees to what a waiting update asks for, and runs it.
    pub async fn agree(&self, id: &str, grants: Vec<String>, by: &Actor) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        self.agree_now(id, grants, by).await
    }

    /// The same, when `seen` is still the version that waits: what was shown is what is agreed to.
    pub async fn agree_seen(&self, id: &str, grants: Vec<String>, seen: &str, by: &Actor) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        if let Some(waiting) = self.kept(id).await?.and_then(|k| k.pending)
            && waiting != seen
        {
            return Err(Error::Changed(format!("Version {waiting} is waiting by now. Look at what it asks for.")));
        }
        self.agree_now(id, grants, by).await
    }

    async fn agree_now(&self, id: &str, grants: Vec<String>, by: &Actor) -> Result<Installed, Error> {
        let was = self.get(id).await?;
        let waiting = self.kept(id).await?.and_then(|k| k.pending);
        let to = waiting.ok_or_else(|| Error::Invalid(format!("No update of {} is waiting.", was.name)))?;
        crate::may_run(id, &crate::asks(&self.manifest(id, &to)?), &grants)?;
        let (row, saved) = (id.to_owned(), serde_json::to_string(&grants).unwrap_or_else(|_| "[]".into()));
        let (by, came) = (by.clone(), to.clone());
        // Stopped first, so that the version from before never runs with what was agreed to for this one.
        self.quiesce(id).await;
        self.halt(id).await;
        let write = self.0.db.write(move |tx| {
            tx.execute("UPDATE modules SET grants = ?2 WHERE id = ?1", params![row, saved])?;
            note(tx, &row, "agreed", Some(&came), &by, Some(&grants.join(", ")))
        });
        write.await?;
        self.run_version(id, &to, Some(was.version.clone())).await?;
        self.start_or_back(&was, &to).await
    }

    /// The version of a module that waits for an administrator to agree to what it asks for.
    pub async fn waiting(&self, id: &str) -> Result<Option<String>, Error> {
        Ok(self.kept(id).await?.and_then(|k| k.pending))
    }

    /// Lets a waiting update go. It's offered again when the module is updated.
    pub async fn drop_pending(&self, id: &str, by: &Actor) -> Result<(), Error> {
        let _one = self.0.changing.lock().await;
        self.get(id).await?;
        let Some(version) = self.kept(id).await?.and_then(|k| k.pending) else { return Ok(()) };
        let (row, by) = (id.to_owned(), by.clone());
        let write = self.0.db.write(move |tx| {
            tx.execute("UPDATE modules SET pending = NULL WHERE id = ?1", [&row])?;
            note(tx, &row, "declined", Some(&version), &by, None)
        });
        write.await?;
        self.tidy(id).await
    }

    /// The risks accepted for the version of a module.
    pub(crate) async fn accepted(&self, id: &str) -> Result<BTreeSet<Risk>, Error> {
        Ok(self.kept(id).await?.map(|k| k.accepted).unwrap_or_default())
    }

    /// Fails when libraries, or modules that are on, can't do without this one.
    pub(crate) async fn not_needed(&self, id: &str) -> Result<(), Error> {
        let mine = self.get(id).await?;
        for other in self.list().await?.into_iter().filter(|o| o.enabled && o.id != id) {
            if self.manifest(&other.id, &other.version)?.requires.contains_key(id) {
                return Err(Error::Needed(format!(
                    "{} needs {}. Turn it off or remove it first.",
                    other.name, mine.name
                )));
            }
        }
        let libraries = self.libraries_of(id).await?;
        if libraries.is_empty() {
            return Ok(());
        }
        Err(Error::Needed(format!(
            "{} looks after these libraries: {}. Remove them first.",
            mine.name,
            libraries.join(", ")
        )))
    }

    /// The libraries nothing else that is on can look after.
    async fn libraries_of(&self, id: &str) -> Result<Vec<String>, Error> {
        let mut kinds = Vec::new();
        for k in self.kinds().await? {
            if k.module == id {
                kinds.push(k.id);
            }
        }
        for other in self.list().await?.into_iter().filter(|o| o.enabled && o.id != id) {
            let m = self.manifest(&other.id, &other.version)?;
            // Another module looks after that kind too.
            kinds.retain(|k| !m.declares.library_kinds.iter().any(|t| t.id == *k));
        }
        if kinds.is_empty() {
            return Ok(kinds);
        }
        let read = self.0.db.read(move |c| {
            let mut q = c.prepare("SELECT name, kind FROM libraries ORDER BY name")?;
            let all = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let all: Vec<_> = all.collect::<Result<_, _>>()?;
            Ok::<_, Error>(all.into_iter().filter(|(_, k)| kinds.contains(k)).map(|(n, _)| n).collect::<Vec<_>>())
        });
        read.await
    }

    /// Takes a module off the server. Its data stays for when it comes back, unless `keep_data` is off.
    pub async fn remove(&self, id: &str, keep_data: bool, by: &Actor) -> Result<(), Error> {
        let _one = self.0.changing.lock().await;
        self.not_needed(id).await?;
        self.remove_now(id, keep_data, by).await
    }

    /// Takes a module off the server whatever needs it, and keeps its data. Answers the libraries that wait for it.
    pub(crate) async fn remove_needed(&self, id: &str, by: &Actor) -> Result<Vec<String>, Error> {
        let _one = self.0.changing.lock().await;
        let waiting = self.libraries_of(id).await?;
        self.remove_now(id, true, by).await?;
        Ok(waiting)
    }

    async fn remove_now(&self, id: &str, keep_data: bool, by: &Actor) -> Result<(), Error> {
        let was = self.get(id).await?;
        self.being_removed(id, !keep_data).await?;
        self.halt(id).await;
        if !keep_data {
            self.drop_libraries(id).await?;
        }
        let (row, by) = (id.to_owned(), by.clone());
        let write = self.0.db.write(move |tx| {
            if keep_data {
                // Its settings, its secrets and what it stored stay with its data, for whoever made it.
                tx.execute(
                    "UPDATE modules SET removed = 1, enabled = 0, grants = '[]', previous = NULL, pending = NULL,
                     pinned = 0, auto_update = 0, accepted = '[]', channel = NULL, moving_to = NULL, held_back = NULL
                     WHERE id = ?1",
                    [&row],
                )?;
                tx.execute("DELETE FROM module_wakes WHERE module = ?1", [&row])?;
            } else {
                // What it kept through the Host API goes with it (ON DELETE CASCADE).
                tx.execute("DELETE FROM modules WHERE id = ?1", [&row])?;
            }
            tx.execute("DELETE FROM module_failed WHERE module = ?1", [&row])?;
            note(tx, &row, "removed", Some(&was.version), &by, (!keep_data).then_some("Its data went too."))
        });
        write.await?;
        #[cfg(windows)]
        self.close_boxes(id).await?;
        cleared(self.0.root.join(id)).await?;
        cleared(self.0.before.join(id)).await?;
        cleared(self.0.events.join(id)).await?;
        cleared(self.0.native.join(id)).await?;
        cleared(self.0.cache.join(id)).await?;
        // Those that needed what it offered are held back now.
        self.settle().await?;
        self.updates_changed().await;
        if keep_data {
            return Ok(());
        }
        cleared(self.0.data.join(id)).await?;
        let row = id.to_owned();
        let forget = |tx: &Transaction<'_>| {
            tx.execute("DELETE FROM module_data_format WHERE module = ?1", [row])?;
            Ok::<_, Error>(())
        };
        self.0.db.write(forget).await
    }

    // Versions that fail.

    /// Hears from a process that crashed too often. Called where nothing may wait, so the rest goes on its own.
    pub(crate) fn gave_up(inner: &Weak<Inner>, id: String, version: String, why: String) {
        let Some(inner) = inner.upgrade() else { return };
        tokio::spawn(async move {
            let m = Modules(inner);
            let _one = m.0.changing.lock().await;
            // Something else may have changed it while this waited.
            if m.get(&id).await.is_ok_and(|now| now.enabled && now.version == version)
                && let Err(error) = m.make_way(&id, &version, &why).await
            {
                tracing::error!(module = id, %error, "a module that keeps failing couldn't go back a version");
            }
        });
    }

    /// Tells the administrators something about modules, once for each `about`. Names in it are [`isolate`]d.
    pub(crate) async fn tell(&self, title: String, body: String, about: &str) {
        let admins = match self.0.db.read(|c| Ok::<_, Error>(crate::administrators(c)?)).await {
            Ok(admins) => admins,
            Err(error) => {
                tracing::warn!(target: "modules", %error, "administrators couldn't be told about modules");
                return;
            }
        };
        let mut note = wms_notify::Note::new(wms_notify::Kind::Modules, title);
        note.body = body;
        note.link = "/page/admin%2Fsettings%2Fmodules".into();
        if let Err(error) = self.0.notes.send(&admins, note, about).await {
            tracing::warn!(target: "modules", %error, "administrators couldn't be told about modules");
        }
    }

    /// What is said of the modules with an update that waits for an administrator, and the key of exactly these versions.
    async fn waiting_updates(&self) -> Result<(String, Option<(String, String)>), Error> {
        let names = self.list().await?;
        let mut waiting: Vec<(String, String)> = Vec::new();
        for (id, m) in self.managed().await? {
            let Some(to) = m.latest.filter(|_| !m.pinned) else { continue };
            let Some(now) = names.iter().find(|n| n.id == id) else { continue };
            waiting.push((isolate(&format!("{} {to}", now.name)), format!("{id}@{to}")));
        }
        waiting.sort();
        let title = match waiting.as_slice() {
            [] => return Ok((String::new(), None)),
            [one] => format!("An update for a module: {}", one.0),
            all => counted("An update for {count} module", "Updates for {count} modules", all.len() as u64),
        };
        let body = waiting.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(", ");
        let which = waiting.iter().map(|w| w.1.as_str()).collect::<Vec<_>>().join(",");
        let which: String = <sha2::Sha256 as sha2::Digest>::digest(which).iter().map(|b| format!("{b:02x}")).collect();
        Ok((format!("{UPDATES}{which}"), Some((title, body))))
    }

    /// Tells the administrators which modules have an update that waits for them, once for each set of versions. It takes
    /// the place of what was said before.
    async fn tell_of_updates(&self) -> Result<(), Error> {
        let (about, said) = self.waiting_updates().await?;
        if let Err(error) = self.0.notes.restate(UPDATES, &about, None).await {
            tracing::warn!(target: "modules", %error, "an old notice about updates couldn't be taken away");
        }
        if let Some((title, body)) = said {
            self.tell(title, body, &about).await;
        }
        Ok(())
    }

    /// A module was updated, taken off or put on: a notice about updates that nobody read yet says what still waits, or
    /// goes away.
    async fn updates_changed(&self) {
        let (about, said) = match self.waiting_updates().await {
            Ok(waiting) => waiting,
            Err(error) => {
                tracing::warn!(target: "modules", %error, "the updates that wait couldn't be seen");
                return;
            }
        };
        if let Err(error) = self.0.notes.restate(UPDATES, &about, said).await {
            tracing::warn!(target: "modules", %error, "a notice about updates couldn't be changed");
        }
    }

    /// Puts the version before in place of one that keeps failing, when there is one, and remembers that it failed.
    async fn make_way(&self, id: &str, version: &str, why: &str) -> Result<(), Error> {
        let to = self.previous(id).await?;
        let (row, bad, why, back) = (id.to_owned(), version.to_owned(), why.to_owned(), to.clone());
        tracing::warn!(module = id, version, why, back = to, "a module's version keeps failing");
        let write = self.0.db.write(move |tx| {
            tx.execute(
                "INSERT INTO module_failed (module, version, at, why) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (module, version) DO UPDATE SET at = ?3, why = ?4",
                params![row, bad, Timestamp::now().as_second(), why],
            )?;
            note(tx, &row, "failed", Some(&bad), &Actor::default(), Some(&why))?;
            if let Some(back) = &back {
                note(tx, &row, "went-back", Some(back), &Actor::default(), Some(&bad))?;
            }
            Ok::<_, Error>(())
        });
        write.await?;
        let name = self.get(id).await?.name;
        let body = match &to {
            Some(back) => format!("Version {version} kept failing here, so version {back} is back in its place."),
            None => format!("Version {version} kept failing here, so it was stopped."),
        };
        let about = format!("module-failed:{id}@{version}:{}", Timestamp::now().as_second());
        self.tell(format!("{} stopped working", isolate(&name)), body, &about).await;
        // With nothing to go back to it stays as it is: stopped, until someone turns it on again.
        let Some(to) = to else { return Ok(()) };
        self.run_version(id, &to, None).await?;
        self.start_if_on(id).await
    }

    /// Hears from someone's browser that a module's page failed. An administrator's counts: after three in a day the
    /// version makes way. Anyone else's is only written down, so that nobody can take a version away from everyone.
    pub async fn page_failed(&self, id: &str, version: &str, why: &str, admin: bool, by: &Actor) -> Result<(), Error> {
        // A page from before an update says nothing about what runs now.
        if self.get(id).await?.version != version {
            return Ok(());
        }
        let why: String = why.chars().filter(|c| !c.is_control()).take(500).collect();
        let enough = {
            let mut all = self.0.reports.lock().unwrap_or_else(PoisonError::into_inner);
            let mine = all.entry((id.to_owned(), admin)).or_default();
            mine.retain(|t| t.elapsed() < REPORTS_WITHIN);
            if mine.last().is_some_and(|t| t.elapsed() < REPORT_EVERY && !self.0.eager) {
                return Ok(());
            }
            mine.push(Instant::now());
            let enough = admin && mine.len() >= REPORTS;
            if enough {
                mine.clear();
            }
            enough
        };
        let (row, v, by, words) = (id.to_owned(), version.to_owned(), by.clone(), why.clone());
        self.0.db.write(move |tx| note(tx, &row, "page-failed", Some(&v), &by, Some(&words))).await?;
        if enough {
            let _one = self.0.changing.lock().await;
            if self.get(id).await?.version == version {
                self.make_way(id, version, &why).await?;
            }
        }
        Ok(())
    }

    // Updates.

    /// Looks at every store in use, unless that was done a moment ago, and turns off what was taken back as unsafe.
    pub async fn check(&self) -> Result<Vec<Store>, Error> {
        let mut looked = self.0.looked.lock().await;
        if looked.is_none_or(|t| t.elapsed() >= LOOK_AGAIN) || self.0.eager {
            for s in self.stores().await?.into_iter().filter(|s| s.enabled) {
                self.check_store(&s.id).await?;
            }
            *looked = Some(Instant::now());
            self.turn_off_unsafe().await?;
        }
        drop(looked);
        self.stores().await
    }

    async fn turn_off_unsafe(&self) -> Result<(), Error> {
        let _one = self.0.changing.lock().await;
        let catalogs = self.catalogs().await?;
        for m in self.list().await?.into_iter().filter(|m| m.enabled) {
            let Some(k) = self.kept(&m.id).await? else { continue };
            let bad = {
                let theirs = listed(&catalogs).into_iter();
                let mut theirs = theirs.filter(|(_, t)| t.id == m.id && t.publisher == k.signed_by);
                theirs.find_map(|(s, t)| withdrawn(&self.withdrawn(&s.id, t)?, &m.version).cloned())
            };
            let Some(e) = bad.filter(|e| e.severity == Severity::Security) else { continue };
            tracing::warn!(
                module = m.id,
                version = m.version,
                why = e.reason,
                "a module was taken back as unsafe, and is off now"
            );
            // It isn't told first, as nothing of it may run any more.
            self.halt(&m.id).await;
            self.turning_off(&m.id).await?;
            let name = isolate(&m.name);
            let body = format!("Version {} was taken back as unsafe: {}", m.version, isolate(&e.reason));
            let about = format!("module-unsafe:{}@{}", m.id, m.version);
            let write = self.0.db.write(move |tx| {
                tx.execute("UPDATE modules SET enabled = 0 WHERE id = ?1", [&m.id])?;
                note(tx, &m.id, "unsafe", Some(&m.version), &Actor::default(), Some(&e.reason))
            });
            write.await?;
            self.tell(format!("{name} was turned off"), body, &about).await;
            self.settle().await?;
        }
        Ok(())
    }

    /// Updates every module that has a newer version and isn't pinned: all of them, or those that update themselves.
    pub async fn update_all(&self, only_auto: bool, by: &Actor, report: &Report<'_>) -> Result<Run, Error> {
        let names = self.list().await?;
        let all = only_auto && self.setting("moduleAutoInstall").await?.as_deref() == Some("1");
        let due = self.managed().await?.into_iter();
        let due = due
            .filter(|(_, m)| !m.pinned && (m.auto_update || !only_auto || (all && !m.accepted.contains(&Risk::Key))));
        let steps = due.filter_map(|(id, m)| {
            let to = m.latest?;
            // It waits for an administrator already.
            if m.pending.is_some_and(|p| p.version == to) {
                return None;
            }
            let now = names.iter().find(|n| n.id == id)?;
            let (name, from) = (now.name.clone(), now.version.clone());
            Some(Step { module: id, name, from, to, state: StepState::Queued, detail: None })
        });
        let mut run = Run { started_at: Timestamp::now().as_second(), ended_at: None, steps: steps.collect() };
        if run.steps.is_empty() {
            run.ended_at = Some(run.started_at);
            return Ok(run);
        }
        let all = run.steps.len();
        for i in 0..all {
            run.steps[i].state = StepState::Working;
            self.keep_run(&run).await?;
            let (id, to) = (run.steps[i].module.clone(), run.steps[i].to.clone());
            let part = |p: Option<u8>, words: String| {
                report(p.and_then(|p| u8::try_from((i * 100 + usize::from(p)) / all).ok()), words);
            };
            let wanted = Wanted { module: id, version: Some(to.clone()), with_needed: true, ..Wanted::default() };
            let done = match self.plan(wanted).await {
                Ok(plan) => self.carry_out(plan, by, &part).await,
                Err(e) => Err(e),
            };
            (run.steps[i].state, run.steps[i].detail) = match done {
                Ok(now) if now.version == to => (StepState::Done, None),
                Ok(_) => (StepState::Waiting, None),
                Err(e) => (StepState::Failed, Some(e.to_string())),
            };
        }
        run.ended_at = Some(Timestamp::now().as_second());
        self.keep_run(&run).await?;
        Ok(run)
    }

    async fn keep_run(&self, run: &Run) -> Result<(), Error> {
        let text = serde_json::to_string(run).map_err(|e| Error::Invalid(e.to_string()))?;
        let write = self.0.db.write(move |tx| {
            tx.execute("INSERT INTO module_last_run VALUES (1, ?1) ON CONFLICT (one) DO UPDATE SET run = ?1", [text])?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// The last time every module was updated, or that going on now.
    pub async fn last_run(&self) -> Result<Option<Run>, Error> {
        let read = |c: &Connection| {
            let text: Option<String> = c.query_row("SELECT run FROM module_last_run", [], |r| r.get(0)).optional()?;
            Ok::<_, Error>(text.and_then(|t| serde_json::from_str(&t).ok()))
        };
        self.0.db.read(read).await
    }

    /// Ends a run the server stopped in the middle of, so it can be read, taken back and dismissed: a module that has
    /// its new version was done, and one that hasn't wasn't.
    pub(crate) async fn end_cut_off_run(&self) -> Result<(), Error> {
        let Some(mut run) = self.last_run().await?.filter(|r| r.ended_at.is_none()) else { return Ok(()) };
        let read = self.0.db.read(|c| {
            let mut q = c.prepare("SELECT id, version, pending FROM modules WHERE removed = 0")?;
            let all = q.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
            Ok::<BTreeMap<String, (String, Option<String>)>, Error>(all.collect::<Result<_, _>>()?)
        });
        let now = read.await?;
        for step in &mut run.steps {
            if !matches!(step.state, StepState::Queued | StepState::Working) {
                continue;
            }
            (step.state, step.detail) = match now.get(&step.module) {
                Some((version, _)) if *version == step.to => (StepState::Done, None),
                Some((_, Some(pending))) if *pending == step.to => (StepState::Waiting, None),
                _ => (StepState::Failed, Some("The server stopped before this was done.".into())),
            };
        }
        run.ended_at = Some(Timestamp::now().as_second());
        self.keep_run(&run).await
    }

    /// Forgets the last time every module was updated. What it did stays.
    pub async fn forget_run(&self) -> Result<(), Error> {
        let write = self.0.db.write(|tx| {
            tx.execute("DELETE FROM module_last_run", [])?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// Takes the last time every module was updated back: each goes back to the version it had, unless it changed
    /// since.
    pub async fn undo_run(&self, by: &Actor) -> Result<Run, Error> {
        let run = self.last_run().await?.filter(|r| r.ended_at.is_some());
        let mut run = run.ok_or_else(|| Error::Invalid("There are no updates to take back.".into()))?;
        for step in run.steps.iter_mut().filter(|s| s.state == StepState::Done) {
            if self.get(&step.module).await.is_ok_and(|now| now.version == step.to)
                && self.previous(&step.module).await?.as_ref() == Some(&step.from)
            {
                match self.go_back(&step.module, by).await {
                    Ok(_) => step.state = StepState::Undone,
                    Err(e) => step.detail = Some(e.to_string()),
                }
            }
        }
        self.keep_run(&run).await?;
        Ok(run)
    }

    /// Installs again the modules whose files aren't here, as after a backup came back on another computer.
    async fn bring_back(&self) -> Result<(), Error> {
        let read = self.0.db.read(|c| {
            let mut q = c.prepare("SELECT id, version, store FROM modules WHERE store IS NOT NULL AND removed = 0")?;
            let all = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok::<Vec<(String, String, String)>, Error>(all.collect::<Result<_, _>>()?)
        });
        for (id, version, store) in read.await? {
            if self.folder(&id, &version).is_dir() {
                continue;
            }
            let wanted = |version| Wanted {
                module: id.clone(),
                store: Some(store.clone()),
                version,
                with_needed: true,
                ..Wanted::default()
            };
            let plan = match self.plan(wanted(Some(version))).await {
                Ok(p) => Ok(p),
                Err(_) => self.plan(wanted(None)).await,
            };
            let done = match plan {
                Ok(p) => self.carry_out(p, &Actor::default(), &|_, _| {}).await,
                Err(e) => Err(e),
            };
            if let Err(error) = done {
                tracing::warn!(module = id, %error, "a module whose files are gone couldn't be installed again");
            }
        }
        Ok(())
    }

    pub(crate) async fn setting(&self, key: &'static str) -> Result<Option<String>, Error> {
        let sql = "SELECT value FROM settings WHERE key = ?1";
        let read = self.0.db.read(move |c| Ok::<_, Error>(c.query_row(sql, [key], |r| r.get(0)).optional()?));
        read.await
    }

    /// Whether the server looks for modules' updates by itself: `server` is what it does for its own, which counts
    /// until modules have a choice of their own.
    pub async fn looks(&self, server: bool) -> Result<bool, Error> {
        Ok(match self.setting("moduleUpdateCheck").await?.as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => server,
        })
    }

    /// Whether a module that is on doesn't run on this server, and no version that does is known.
    pub async fn waits_for_a_version(&self) -> Result<bool, Error> {
        let managed = self.managed().await?;
        for m in self.list().await?.into_iter().filter(|m| m.enabled) {
            let there = managed.iter().find(|(id, _)| *id == m.id);
            if there.is_some_and(|(_, k)| k.latest.is_none())
                && !self.runs_here(&self.manifest(&m.id, &m.version)?, &self.accepted(&m.id).await?)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Looks for updates a few minutes after the server starts and twice a day after that, and installs those of
    /// modules that update themselves. It looks more often at first while a module waits for a version made for this
    /// server, and sleeps in between. `server` says whether the server looks for its own updates.
    ///
    /// With looking off, the stores are still asked while a module waits to go to a channel an administrator chose.
    /// Moves that only follow the server's own change of channel stay, as nobody asked for a download.
    pub async fn look_after(&self, server: impl Fn() -> bool) {
        let mut wait = FIRST_LOOK;
        let mut soon = SOON.into_iter();
        loop {
            tokio::time::sleep(wait).await;
            wait = EVERY;
            let look = async {
                if !self.looks(server()).await? {
                    self.move_asked().await?;
                    return Ok(false);
                }
                self.look_once().await?;
                self.waits_for_a_version().await
            };
            match look.await {
                Ok(true) => wait = soon.next().map_or(EVERY, |m| Duration::from_secs(m * 60)),
                Ok(false) => soon = SOON.into_iter(),
                Err(error) => tracing::warn!(%error, "looking for modules' updates failed"),
            }
        }
    }

    /// The look for modules an administrator chose a channel for that they couldn't move to yet, and nothing else.
    /// Costs no more than a question to the database when there are none.
    pub async fn move_asked(&self) -> Result<(), Error> {
        if !self.asked_to_move().await? {
            return Ok(());
        }
        self.check().await?;
        self.move_those(true, &Actor::default(), &|_, _| {}).await.map(|_| ())
    }

    /// One look, as [`Modules::look_after`] does.
    pub async fn look_once(&self) -> Result<(), Error> {
        // A server without modules has nothing to look for.
        if self.installed_versions().await?.is_empty() {
            return Ok(());
        }
        self.check().await?;
        self.bring_back().await?;
        // What an administrator chose, whether or not the module updates itself.
        self.move_due(&Actor::default(), &|_, _| {}).await?;
        self.update_all(true, &Actor::default(), &|_, _| {}).await?;
        self.tell_of_updates().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_that_fits_a_range_is_found() {
        for range in [">=0.12.0", ">=0.9.0 <0.10.0", "^0.8.2", "<0.9.0", ">0.11.3", "~1.2.3"] {
            let v = a_server_in(range).unwrap_or_else(|| panic!("{range}"));
            assert!(range_fits(range, &v, None), "{v} in {range}");
        }
        assert_eq!(a_server_in("whatever"), None);
    }

    #[test]
    fn a_permission_that_reaches_further_has_to_be_agreed_to_again() {
        let network = |hosts: &[&str]| Permission {
            capability: "network".into(),
            hosts: hosts.iter().map(|h| (*h).to_owned()).collect(),
            ..Permission::default()
        };
        let of = |p: Vec<Permission>| Manifest { permissions: p, ..Manifest::default() };
        let agreed = ["network".to_owned()];
        let old = of(vec![network(&["a.example"])]);
        assert!(unagreed(&old, &of(vec![network(&["a.example"])]), &agreed).is_empty());
        assert!(unagreed(&old, &of(vec![network(&[])]), &agreed).is_empty(), "less than before");
        assert_eq!(unagreed(&old, &of(vec![network(&["a.example", "b.example"])]), &agreed), ["network"]);
        let store = |optional| Permission { capability: "store".into(), optional, ..Permission::default() };
        assert_eq!(unagreed(&old, &of(vec![store(false)]), &agreed), ["store"]);
        assert!(unagreed(&old, &of(vec![store(true)]), &agreed).is_empty(), "it can do without");
    }
}
