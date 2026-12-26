// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What has to hold before a module's programs start: the box around them is whole, or an administrator let modules run
//! without the parts it lacks, each by its name; and the module's files are the ones its publisher signed.

use std::{
    collections::BTreeSet,
    path::Path,
    sync::{PoisonError, Weak},
    time::Duration,
};

use rusqlite::params;
use witty_hostkit::package;
use witty_manifest::Manifest;
use wms_sandbox::{DAMAGED, DIGESTS, Files, Layers, NativeFiles, SIGNATURE, Unfit};
use wms_words::isolate;

use crate::{
    Actor, Error, Inner, Modules, Row,
    local_store::LOCAL,
    manage::{blocking, note},
    stores::{OFFICIAL_KEY, TEST_KEY},
};

/// The setting that names the parts of the box modules may run without, with spaces between them.
const WAIVER: &str = "modulesBoxWaiver";

/// The slowest disk a check of files is given time for, in bytes a second.
const SLOWEST: u64 = 20 << 20;

/// A part of the box around modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxPart {
    /// Its name, which a waiver uses.
    pub name: &'static str,
    /// Whether this system has it.
    pub there: bool,
    /// What a module could do without it, in plain words.
    pub could: &'static str,
    /// Whether an administrator lets modules run without it.
    pub waived: bool,
}

impl BoxPart {
    /// Whether only modules that use the whole network lack it: the others start all the same.
    pub fn apart(&self) -> bool {
        apart(self.name)
    }
}

/// Whether a part keeps only modules from starting that use the whole network. On Windows a box either has no network
/// but its way out, or all of it, with every port.
fn apart(part: &str) -> bool {
    cfg!(windows) && ["ports", "packets"].contains(&part)
}

/// Whether a module with these grants uses the whole network, or takes connections from it.
fn whole_network(m: &Manifest, grants: &[String]) -> bool {
    let granted = |c: &str| m.permission(c).filter(|_| grants.iter().any(|g| g == c));
    granted("network").is_some_and(|p| p.any || !p.ports.is_empty())
        || granted("network.listen.lan").is_some_and(|p| !p.ports.is_empty())
}

/// The box around modules on this system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoxState {
    /// Every part.
    pub parts: Vec<BoxPart>,
    /// Whether there is a box at all. Without one, only this project's own modules run, and only with every part waived.
    pub any: bool,
}

impl BoxState {
    /// Stands for the parts and what was waived of them: it is another as soon as either is.
    pub fn state(&self) -> String {
        let part = |p: &BoxPart| format!("{}:{}:{}\n", p.name, p.there, p.waived);
        let all: String = self.parts.iter().map(part).collect();
        wms_sandbox::digest(all.as_bytes()).chars().take(16).collect()
    }

    /// Whether modules start: nothing is missing that wasn't waived, but for what only a module that uses the whole
    /// network lacks.
    pub fn starts(&self) -> bool {
        self.parts.iter().all(|p| p.there || p.waived || p.apart())
    }

    /// What modules can do for as long as the waiver holds, in plain words.
    pub fn waived(&self) -> Vec<&'static str> {
        self.parts.iter().filter(|p| !p.there && p.waived).map(|p| p.could).collect()
    }
}

/// The names a waiver holds. One nobody knows waives nothing.
fn named(value: &str) -> Vec<String> {
    let known = Layers::NAMES.into_iter().filter(|n| value.split(' ').any(|w| w == *n));
    known.map(str::to_owned).collect()
}

/// Whether a system with these parts keeps a module in at all. System calls or files alone are something to build on;
/// limits on what a program may use up aren't.
fn any_box(layers: Layers) -> bool {
    layers.files || layers.network
}

/// Why a module signed by `key` doesn't start with these parts and this waiver, when it doesn't.
fn refusal(layers: Layers, waived: &[String], key: &str, whole_network: bool) -> Option<String> {
    if !any_box(layers) && key != OFFICIAL_KEY {
        return Some(
            "This system has no box to keep modules in, so only modules by this project itself can run here.".into(),
        );
    }
    let mut lacking = layers.lacking(waived);
    lacking.retain(|p| whole_network || !apart(p));
    if lacking.is_empty() {
        return None;
    }
    let could: Vec<_> = layers.parts().into_iter().filter(|(n, ..)| lacking.contains(n)).map(|p| p.2).collect();
    Some(format!(
        "This system lacks parts of the box modules run in, so it could {}. An administrator can let modules run \
         without: {}.",
        could.join("; "),
        lacking.join(", ")
    ))
}

impl Modules {
    /// Which parts of the box this system has. They are tried out once, before the first module starts.
    pub(crate) async fn layers(&self) -> Layers {
        let look = || async {
            let layers = match (self.0.given_layers, &self.0.launcher) {
                (Some(given), _) => given,
                #[cfg(windows)]
                (None, Some(_)) => tokio::task::spawn_blocking(crate::windows_box::layers).await.unwrap_or_default(),
                #[cfg(not(windows))]
                (None, Some(l)) => l.check().await,
                (None, None) => Layers::default(),
            };
            let missing = layers.missing();
            if !missing.is_empty() {
                tracing::warn!(could = missing.join("; "), "modules aren't fully boxed in on this system");
            }
            layers
        };
        *self.0.layers.get_or_init(look).await
    }

    /// The parts an administrator lets modules run without.
    async fn waiver(&self) -> Result<Vec<String>, Error> {
        Ok(self.setting(WAIVER).await?.map(|v| named(&v)).unwrap_or_default())
    }

    /// The box around modules on this system, and what was waived of it.
    pub async fn box_state(&self) -> Result<BoxState, Error> {
        let (layers, waived) = (self.layers().await, self.waiver().await?);
        let part = |(name, there, could)| BoxPart { name, there, could, waived: waived.iter().any(|w| w == name) };
        Ok(BoxState { parts: layers.parts().into_iter().map(part).collect(), any: any_box(layers) })
    }

    /// Lets modules run without these parts of the box, and no others: an empty list takes it back. Those that are on
    /// are started again, or stopped.
    pub async fn waive(&self, parts: &[String], by: &Actor) -> Result<BoxState, Error> {
        let _one = self.0.changing.lock().await;
        self.waive_now(parts, by).await
    }

    /// The same, when letting go of more was decided on the box as it still is: `seen` is its [`BoxState::state`].
    pub async fn waive_seen(&self, parts: &[String], seen: Option<&str>, by: &Actor) -> Result<BoxState, Error> {
        let _one = self.0.changing.lock().await;
        let now = self.box_state().await?;
        let more = parts.iter().any(|w| !now.parts.iter().any(|p| p.name == w && p.waived));
        if more && seen != Some(now.state().as_str()) {
            return Err(Error::Changed("The box is another by now. Look at what modules could do.".into()));
        }
        self.waive_now(parts, by).await
    }

    async fn waive_now(&self, parts: &[String], by: &Actor) -> Result<BoxState, Error> {
        if let Some(unknown) = parts.iter().find(|p| !Layers::NAMES.contains(&p.as_str())) {
            return Err(Error::Invalid(format!("There is no part of the box called {unknown}.")));
        }
        let value = named(&parts.join(" ")).join(" ");
        if self.waiver().await?.join(" ") != value {
            tracing::warn!(parts = value, "an administrator chose which parts of their box modules may run without");
            let (by, kept) = (by.clone(), value);
            let write = self.0.db.write(move |tx| {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                    [WAIVER, &kept],
                )?;
                let detail = if kept.is_empty() { "nothing" } else { &kept };
                note(tx, "", "box-waived", None, &by, Some(detail))
            });
            write.await?;
            // Each program carries the waiver it was started with.
            let running: Vec<String> =
                self.0.running.read().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect();
            for id in running {
                self.quiesce(&id).await;
                self.halt(&id).await;
            }
            self.settle().await?;
        }
        self.box_state().await
    }

    /// Refuses a module whose programs may not start, for the box or for its files. Answers what was waived, which its
    /// programs are started with.
    pub(crate) async fn may_start(&self, row: &Row, m: &Manifest) -> Result<Vec<String>, Error> {
        if m.processes.is_empty() {
            return Ok(Vec::new());
        }
        let Some(k) = self.kept(&row.id).await? else { return Err(Error::NotFound(row.id.clone())) };
        if let Some(why) = &k.damaged {
            return Err(Error::Damaged(why.clone()));
        }
        let (layers, waived) = (self.layers().await, self.waiver().await?);
        match refusal(layers, &waived, &k.signed_by, whole_network(m, &row.grants)) {
            Some(why) => Err(Error::Unboxed(why)),
            None => Ok(waived),
        }
    }

    /// What is checked before each start of a module's programs. The publisher's signature of the list of files is
    /// checked here.
    pub(crate) fn signed_files(&self, m: &Manifest, dir: &Path, key: &str, native: bool) -> Result<Files, Error> {
        let read = |name: &str| {
            std::fs::read(dir.join(name)).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Error::Damaged(format!("{name} is missing")),
                _ => Error::Io(e),
            })
        };
        let (list, line) = (read(DIGESTS)?, read(SIGNATURE)?);
        package::signed_by(&list, &line, Some(key))
            .map_err(|_| Error::Damaged(format!("{DIGESTS} isn't the list its publisher signed")))?;
        let native = (native && !m.native.is_empty())
            .then(|| NativeFiles { list: dir.join(&m.native), folder: self.0.native.join(&m.id) });
        Ok(Files { package: dir.to_owned(), list: wms_sandbox::digest(&list), native })
    }

    /// Marks a module's version as damaged, so that it isn't started again until it is installed again, and tells the
    /// administrators.
    pub(crate) async fn mark_damaged(&self, id: &str, version: &str, why: &str) -> Result<(), Error> {
        tracing::error!(module = id, version, why, "a module's files aren't the ones that were installed");
        let (row, v, words) = (id.to_owned(), version.to_owned(), why.to_owned());
        let write = self.0.db.write(move |tx| {
            let sql = "UPDATE modules SET damaged = ?3 WHERE id = ?1 AND version = ?2 AND damaged IS NOT ?3";
            if tx.execute(sql, params![row, v, words])? > 0 {
                note(tx, &row, "damaged", Some(&v), &Actor::default(), Some(&words))?;
                return Ok::<_, Error>(true);
            }
            Ok(false)
        });
        if write.await? {
            let name = self.get(id).await?.name;
            let body = format!("Its files aren't the ones that were installed: {}. Install it again.", isolate(why));
            let about = format!("module-damaged:{id}@{version}:{}", jiff::Timestamp::now().as_second());
            self.tell(format!("{} is damaged and was stopped", isolate(&name)), body, &about).await;
        }
        Ok(())
    }

    /// Hears that a program wasn't started because of its files. Called where nothing may wait. They are looked at
    /// again here, as the program's own word isn't taken for it.
    pub(crate) fn looks_damaged(inner: &Weak<Inner>, id: String, version: String, files: Files) {
        let Some(inner) = inner.upgrade() else { return };
        inner.tasks.clone().spawn(async move {
            let m = Modules(inner);
            let _one = m.0.changing.lock().await;
            if !m.get(&id).await.is_ok_and(|now| now.enabled && now.version == version) {
                return;
            }
            let why = match blocking(move || Ok(files.check())).await {
                Ok(Err(Unfit::Damaged(why))) => why,
                Ok(Err(Unfit::Unread(why))) => {
                    tracing::warn!(module = id, why, "a module's files can't be checked");
                    return;
                }
                _ => return,
            };
            let done = async {
                m.mark_damaged(&id, &version, &why).await?;
                m.halt(&id).await;
                m.settle().await
            };
            if let Err(error) = done.await {
                tracing::error!(module = id, %error, "a damaged module couldn't be put aside");
            }
        });
    }

    /// Lets go of downloaded native files that the version in `dir` doesn't list as they are. The module fetches them
    /// again.
    pub(crate) async fn sweep_native(&self, m: &Manifest, dir: &Path) -> Result<(), Error> {
        if m.native.is_empty() {
            return Ok(());
        }
        let native = NativeFiles { list: dir.join(&m.native), folder: self.0.native.join(&m.id) };
        let sweep = move || {
            let wrong = native.wrong().map_err(|e| Error::Package(e.to_string()))?;
            for (file, why) in wrong {
                tracing::info!(%why, "a native file goes");
                let link = std::fs::symlink_metadata(&file)?;
                if link.is_dir() { std::fs::remove_dir_all(&file)? } else { std::fs::remove_file(&file)? }
            }
            Ok(())
        };
        blocking(sweep).await
    }

    /// The publishers this server knows already.
    pub(crate) async fn known_publishers(&self) -> Result<Known, Error> {
        let read = self.0.db.read(|c| {
            let mut q = c.prepare("SELECT signed_by FROM modules")?;
            let all = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<BTreeSet<_>, _>>()?;
            Ok::<_, Error>(all)
        });
        let mut known = Known { keys: read.await?, listed: BTreeSet::new() };
        known.keys.insert(OFFICIAL_KEY.into());
        known.keys.extend(TEST_KEY.map(str::to_owned));
        for (store, catalog) in self.catalogs().await? {
            if store.official() {
                known.listed.extend(catalog.modules.into_iter().map(|m| (m.id, m.publisher)));
            } else if store.id != LOCAL {
                // An administrator compared the key of a store they added. Nobody did for the folder named at the
                // start, so who made what is in it is asked, whoever signed its catalogue.
                known.keys.extend(store.keys);
            }
        }
        Ok(known)
    }
}

/// The publishers a server knows.
#[derive(Debug)]
pub(crate) struct Known {
    /// This project's own key, those of modules the server has or had, and those of the stores an administrator added.
    keys: BTreeSet<String>,
    /// Who this project's own store names for each module.
    listed: BTreeSet<(String, String)>,
}

impl Known {
    /// Whether whoever signs with `key` is known, for the module `id`.
    pub(crate) fn has(&self, id: &str, key: &str) -> bool {
        self.keys.contains(key) || self.listed.contains(&(id.to_owned(), key.to_owned()))
    }
}

/// How it is said that a program wasn't started because its files aren't as they were signed.
#[cfg(windows)]
const NOT_AS_SIGNED: &str = "its files aren't as they were signed";

/// Why a program isn't started, when it's for its files.
#[cfg(windows)]
pub(crate) fn unfit(why: &Unfit) -> String {
    match why {
        Unfit::Damaged(_) => format!("{NOT_AS_SIGNED}: {why}"),
        Unfit::Unread(_) => format!("its files can't be checked: {why}"),
    }
}

/// Whether a process ended because its files weren't as they were signed, from why it stopped.
pub(crate) fn says_damaged(why: &str) -> bool {
    #[cfg(windows)]
    if why.contains(NOT_AS_SIGNED) {
        return true;
    }
    // As the system words an exit: `exit status: 125`, `exit code: 125`.
    [": ", " "]
        .iter()
        .any(|s| why.contains(&format!("exit status{s}{DAMAGED}")) || why.contains(&format!("exit code{s}{DAMAGED}")))
}

/// How much longer a program may take to start, for its files to be read first.
pub(crate) fn reading(files: &Files) -> Duration {
    Duration::from_secs(files.size() / SLOWEST)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const OTHER: &str = "ed25519:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    fn all() -> Vec<String> {
        Layers::NAMES.map(str::to_owned).into()
    }

    #[test]
    fn a_whole_box_asks_nothing() {
        assert_eq!(refusal(Layers::ALL, &[], OTHER, true), None);
    }

    #[test]
    fn a_missing_part_has_to_be_waived_by_its_own_name() {
        let layers = Layers { sockets: false, packets: false, ..Layers::ALL };
        let why = refusal(layers, &["sockets".into()], OTHER, true).unwrap();
        assert!(why.contains("packets") && !why.contains("sockets"), "{why}");
        assert!(refusal(layers, &["files".into(), "network".into()], OFFICIAL_KEY, true).is_some());
        assert_eq!(refusal(layers, &["packets".into(), "sockets".into()], OTHER, true), None);
    }

    #[test]
    fn without_a_box_only_this_projects_modules_run_and_only_when_waived() {
        for none in [Layers::default(), Layers { programs: true, ..Layers::default() }] {
            assert!(refusal(none, &all(), OTHER, true).unwrap().contains("this project"));
            assert!(refusal(none, &[], OFFICIAL_KEY, true).is_some());
            assert_eq!(refusal(none, &all(), OFFICIAL_KEY, true), None);
        }
    }

    #[test]
    fn a_waiver_is_read_by_its_names() {
        assert_eq!(named("sockets nothing files"), ["files", "sockets"]);
        assert!(named("").is_empty() && named("all *").is_empty());
    }

    #[test]
    fn why_a_program_ended_says_its_files_were_changed() {
        assert!(says_damaged("it ended while starting (exit status: 125)"));
        assert!(says_damaged("it ended while starting (exit code: 125); that was 5 times in 60s"));
        for other in ["it ended while starting (exit status: 126)", "it ended by itself (signal: 9)", "125"] {
            assert!(!says_damaged(other), "{other}");
        }
    }
}
