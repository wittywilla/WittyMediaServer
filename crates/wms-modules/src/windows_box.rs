// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The box around modules' programs on Windows: an AppContainer of its own for each program, from the host kit. It is
//! put round the program from outside, so no program of the server's stands between.
//!
//! What a program may open is written on the folders themselves. So the server keeps a list of what each has been given,
//! and takes back what it no longer has before the program starts again.

use crate::{Error, Modules, Running, manage::blocking, start_guard};
use rusqlite::params;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::task::JoinHandle;
use witty_hostkit::{
    contained::{self, Bridge, Contained, Layer, Sandbox},
    egress::Egress,
};
use wms_sandbox::{Files, Layers, Network, Policy};

/// The setting that keeps what each box was given, by its name. A path a program may also write in has `w` before it,
/// any other `r`.
const GIVEN: &str = "moduleBoxesGiven";

/// What each box was given, by its name.
type Given = BTreeMap<String, BTreeSet<String>>;

/// The parts of the box this system has. The last two are what only a program with the whole network could do more here
/// than it lists; one without it has no port at all.
pub(crate) fn layers() -> Layers {
    let has = contained::layers();
    Layers {
        files: has.files,
        network: has.network,
        ports: false,
        programs: has.programs,
        others: has.processes && has.rights,
        sockets: has.sockets,
        packets: false,
    }
}

/// One program's box.
#[derive(Debug)]
pub(crate) struct Boxed {
    pub(crate) contained: Contained,
    /// Where the Host API answers it, and nobody else.
    pub(crate) host: String,
    /// What it can't start without: its package, its data and its temporary files.
    needs: Given,
    /// The folders of others it was let into. One that can't be given is one it doesn't see.
    more: Given,
    /// Answers it at `host`.
    serving: JoinHandle<()>,
}

impl Drop for Boxed {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

/// What a program is put in its box with.
pub(crate) struct Ask<'a> {
    /// The folder modules are installed in, by which two servers of one computer are told apart.
    pub(crate) root: &'a Path,
    /// The folder of what modules can make again, which may be on another drive.
    pub(crate) cache: &'a Path,
    pub(crate) module: &'a str,
    pub(crate) process: &'a str,
    /// Its program.
    pub(crate) program: &'a Path,
    pub(crate) policy: &'a Policy,
    /// The folder of the server's own sockets.
    pub(crate) sockets: &'a Path,
    /// The server's own program, which also leads to the way out.
    pub(crate) server: &'a Path,
    pub(crate) way_out: Option<&'a Egress>,
    /// What answers the Host API.
    pub(crate) router: axum::Router,
}

/// Makes a program's box, and what answers it there. Nothing is given to it yet: [`Modules::give`] does that.
pub(crate) fn make(ask: Ask<'_>, waived: &[String]) -> std::io::Result<Boxed> {
    let Ask { root, cache, module, process, program, policy, sockets, server, way_out, router } = ask;
    let place = wms_sandbox::digest(root.to_string_lossy().to_lowercase().as_bytes());
    let name = format!("wms-{}-{module}-{process}", &place[..12]);
    let open = matches!(policy.network, Network::Open { .. } | Network::Listen { .. });
    let sandbox = Sandbox::new(&name)
        .programs(policy.programs())
        .network(if open { contained::Network::Open } else { contained::Network::None })
        .gpu(policy.devices.iter().any(|d| d == "gpu"));
    for device in policy.devices.iter().filter(|d| *d != "gpu") {
        tracing::warn!(module, process, device, "Windows can't give a module's box one device, so it doesn't have it");
    }
    // The names are the server's. Memory is held by the supervisor's budgets.
    let agreed = [("files", Layer::Files), ("network", Layer::Network), ("programs", Layer::Programs)];
    let agreed = agreed.into_iter().chain([
        ("others", Layer::Processes),
        ("others", Layer::Rights),
        ("sockets", Layer::Sockets),
    ]);
    let sandbox = agreed.filter(|(n, _)| waived.iter().any(|w| w == n)).fold(sandbox, |s, (_, l)| s.without(l));
    let pipe = |what: &str| format!(r"\\.\pipe\{name}-{what}-{}", unique(sockets));
    let host = pipe("host");
    let listener = contained::listen(&sandbox, &host)?;
    let bridge = match way_out {
        Some(e) => {
            let out = pipe("out");
            e.serve(contained::listen(&sandbox, &out)?);
            Some(Bridge { command: vec![server.to_string_lossy().into_owned()], pipe: out, port: e.port() })
        }
        None => None,
    };
    let (mut needs, mut more) = (BTreeSet::new(), BTreeSet::new());
    needs.insert(format!("r{}", program.display()));
    if bridge.is_some() {
        needs.insert(format!("r{}", server.display()));
    }
    let data = root.parent().unwrap_or(root);
    let lists = [("r", &policy.read), ("r", &policy.run), ("w", &policy.write)];
    for (how, path) in lists.into_iter().flat_map(|(how, all)| all.iter().map(move |p| (how, p))) {
        // Pipes have no folder that says who may open them.
        if path == sockets || !path.is_absolute() || !path.exists() {
            continue;
        }
        let to = if path.starts_with(data) || path.starts_with(cache) { &mut needs } else { &mut more };
        to.insert(format!("{how}{}", path.display()));
    }
    let serving = tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, router).await {
            tracing::error!(%error, "the Host API of a module stopped");
        }
    });
    let one = |all| Given::from([(name.clone(), all)]);
    Ok(Boxed { contained: Contained { sandbox, bridge }, host, needs: one(needs), more: one(more), serving })
}

/// Told apart from the pipes of a server that ran before: the folder's own name is a new one each time.
fn unique(sockets: &Path) -> String {
    let name = sockets.file_name().unwrap_or_default().to_string_lossy();
    name.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Looks at a module's files before each start, as the box of the other systems does.
pub(crate) fn before(files: Option<Files>) -> Option<witty_hostkit::process::Before> {
    let files = files?;
    Some(Arc::new(move || files.check().map_err(|e| start_guard::unfit(&e))))
}

/// The sandbox `name` with one folder or file it may open.
fn with(name: &str, given: &str) -> Sandbox {
    let (how, path) = given.split_at(1);
    let sandbox = Sandbox::new(name);
    if how == "w" { sandbox.write(path) } else { sandbox.read(path) }
}

/// The path of an entry.
fn path(given: &str) -> PathBuf {
    given.get(1..).unwrap_or_default().into()
}

/// What `old` has that isn't in `new`, whatever may be done with it.
fn gone(old: &BTreeSet<String>, new: Option<&BTreeSet<String>>) -> Vec<PathBuf> {
    let still: BTreeSet<PathBuf> = new.into_iter().flatten().map(|g| path(g)).collect();
    old.iter().map(|g| path(g)).filter(|p| !still.contains(p)).collect()
}

/// Both together.
fn both(a: &Given, b: &Given) -> Given {
    let mut all = a.clone();
    for (name, given) in b {
        all.entry(name.clone()).or_default().extend(given.iter().cloned());
    }
    all
}

impl Modules {
    /// Gives a module's programs what they may open, and takes back what they had before and have no longer. None of
    /// them may run yet. When something can't be taken back, or a program's own folders can't be given, it isn't started.
    pub(crate) async fn give(&self, id: &str, now: &Running) -> Result<(), Error> {
        let old = self.given(id).await?;
        let (mut needs, mut more) = (Given::new(), Given::new());
        for b in now.boxes.values() {
            needs = both(&needs, &b.needs);
            more = both(&more, &b.more);
        }
        let new = both(&needs, &more);
        // Written down first, so that nothing is forgotten when the server ends in the middle.
        self.keep_given(id, &both(&old, &new)).await?;
        let (had, module) = (old.clone(), id.to_owned());
        let later = blocking(move || {
            for (name, given) in &had {
                let left = gone(given, new.get(name));
                if new.contains_key(name) {
                    left.iter().try_for_each(|p| witty_sandbox::withdraw(name, p))?;
                } else {
                    let left: Vec<&Path> = left.iter().map(PathBuf::as_path).collect();
                    witty_sandbox::remove(name, &left)?;
                }
            }
            for (name, given) in &needs {
                given.iter().try_for_each(|g| with(name, g).prepare())?;
            }
            // A library can hold a great many files. What a program had before it has still, but for files that were
            // moved there since, so those folders are gone through again while it runs already.
            let mut later = Vec::new();
            for (name, given) in more {
                let had = had.get(&name);
                for g in given {
                    if had.is_some_and(|h| h.contains(&g)) {
                        later.push((name.clone(), g));
                    } else {
                        allow(&module, &name, &g);
                    }
                }
            }
            Ok(later)
        })
        .await?;
        let mut new = Given::new();
        for b in now.boxes.values() {
            new = both(&new, &both(&b.needs, &b.more));
        }
        self.keep_given(id, &new).await?;
        if !later.is_empty() {
            let module = id.to_owned();
            tokio::task::spawn_blocking(move || later.iter().for_each(|(name, g)| allow(&module, name, g)));
        }
        Ok(())
    }

    /// Takes back all that a module's programs were given, and removes their boxes. For one that leaves the server.
    pub(crate) async fn close_boxes(&self, id: &str) -> Result<(), Error> {
        let old = self.given(id).await?;
        let left = blocking(move || {
            let mut left = Given::new();
            for (name, given) in old {
                let paths = gone(&given, None);
                let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
                if let Err(error) = witty_sandbox::remove(&name, &paths) {
                    tracing::warn!(%error, name, "what a module could open couldn't all be taken back");
                    left.insert(name, given);
                }
            }
            Ok(left)
        })
        .await?;
        self.keep_given(id, &left).await
    }

    /// What a module's boxes were given.
    async fn given(&self, id: &str) -> Result<Given, Error> {
        Ok(self.all_given().await?.remove(id).unwrap_or_default())
    }

    async fn all_given(&self) -> Result<BTreeMap<String, Given>, Error> {
        let kept = self.setting(GIVEN).await?.unwrap_or_else(|| "{}".into());
        serde_json::from_str(&kept).map_err(|e| Error::Invalid(format!("what modules may open can't be read: {e}")))
    }

    async fn keep_given(&self, id: &str, given: &Given) -> Result<(), Error> {
        let mut all = self.all_given().await?;
        if given.is_empty() {
            all.remove(id);
        } else {
            all.insert(id.to_owned(), given.clone());
        }
        let kept = serde_json::to_string(&all).map_err(|e| Error::Invalid(e.to_string()))?;
        let write = self.0.db.write(move |tx| {
            let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
            tx.execute(sql, params![GIVEN, kept])?;
            Ok::<_, Error>(())
        });
        write.await
    }
}

/// Lets a box open one folder that isn't the server's own. When that can't be, the module doesn't see it.
fn allow(module: &str, name: &str, given: &str) {
    if let Err(error) = with(name, given).prepare() {
        tracing::warn!(module, %error, "a module can't be let into a folder, so it doesn't see what is there");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(all: &[&str]) -> BTreeSet<String> {
        all.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn what_is_no_longer_given_is_taken_back() {
        let old = set(&[r"rC:\a", r"wC:\b", r"rC:\c"]);
        let new = set(&[r"rC:\a", r"rC:\b"]);
        assert_eq!(gone(&old, Some(&new)), [PathBuf::from(r"C:\c")], "one that may only be read now is given anew");
        assert_eq!(gone(&old, None).len(), 3);
    }

    #[test]
    fn what_only_the_whole_network_needs_is_said_to_be_missing() {
        let l = layers();
        assert!(l.files && l.programs && l.others && l.sockets && !l.ports && !l.packets);
    }
}
