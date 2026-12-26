// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyDiagnoser, as the server's HTTP side asks for it: storage checks of the libraries' folders and the server's
//! own, chosen by id only, and checks of discs, which installed modules do. One check runs at a time on a thread that
//! exists only while there is one; with nothing asked for, nothing runs.

pub mod discs;

use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub use discs::{Claim, DiscCheckers, DiscFailure, DiscKind, DiscOptions, DiscPath, ImageFormat, NoCheckers};

use crate::storage::{
    Finding, JobEnv, Limits, Manager, QueueFull, Report, Severity, StorageContext, StorageOptions, StorageTarget, View,
    report::state,
};

/// How long to wait before asking again when the queue is full.
pub const RETRY_AFTER: Duration = Duration::from_secs(60);

/// Why a check can't be started, or a job found. Each says it in words fit to show.
#[derive(Debug, thiserror::Error)]
pub enum Refusal {
    /// No folder was chosen.
    #[error("Choose at least one folder.")]
    NoTargets,
    /// An id that isn't on the list.
    #[error("One of those folders isn't on the list any more. Load the list again and choose again.")]
    UnknownTarget,
    /// The path holds no disc.
    #[error("That isn't a disc: choose a disc folder (one that is or holds VIDEO_TS or BDMV) or a disc image.")]
    NotADisc,
    /// No installed module checks this kind of disc.
    #[error("{}", .0.no_checker())]
    NoChecker(DiscKind),
    /// Too many checks are waiting.
    #[error(transparent)]
    QueueFull(#[from] QueueFull),
    /// No such check.
    #[error("There's no such check.")]
    NotFound,
    /// The check has already finished.
    #[error("That check has already finished.")]
    Finished,
}

/// The server's own folders a storage check can look at.
#[derive(Debug, Clone, Default)]
pub struct ServerFolders {
    /// The data folder, where reports are kept too.
    pub data: PathBuf,
    /// Where streams are converted.
    pub transcode: PathBuf,
    /// The cache.
    pub cache: PathBuf,
    /// Artwork.
    pub images: PathBuf,
    /// The logs.
    pub logs: PathBuf,
}

impl ServerFolders {
    fn listed(&self) -> [(&'static str, &'static str, &Path); 5] {
        [
            ("data", "Data folder", &self.data),
            ("transcode", "Transcode folder", &self.transcode),
            ("cache", "Cache folder", &self.cache),
            ("images", "Artwork folder", &self.images),
            ("logs", "Log folder", &self.logs),
        ]
    }
}

/// What the diagnoser needs to know about this server.
#[derive(Clone)]
pub struct Setup {
    /// The server's own folders. Reports go in `<data>/diagnostics`.
    pub folders: ServerFolders,
    /// The server version, for reports.
    pub version: String,
    /// Says someone is watching something, so checks give way. `None` means never.
    pub busy: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// What a storage check asks the system and the database.
    pub storage: StorageContext,
    /// The installed modules that check discs.
    pub checkers: Arc<dyn DiscCheckers>,
    /// The limits of a storage check. The default is the real ones; tests use smaller.
    pub limits: Limits,
}

/// A library and its folders, as the diagnoser lists them.
#[derive(Debug, Clone)]
pub struct LibraryFolders {
    /// Its id.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its folders.
    pub folders: Vec<String>,
}

/// The diagnoser. Cloning it is cheap, and it runs nothing until a check is asked for.
#[derive(Clone)]
pub struct Diagnoser {
    inner: Arc<Inner>,
}

struct Inner {
    folders: ServerFolders,
    storage: StorageContext,
    checkers: Arc<dyn DiscCheckers>,
    limits: Limits,
    manager: Manager,
}

impl std::fmt::Debug for Diagnoser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diagnoser").finish_non_exhaustive()
    }
}

/// The last part of a path, for a name.
fn last_part(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Diagnoser {
    /// A diagnoser. It starts nothing.
    pub fn new(setup: Setup) -> Diagnoser {
        let env = JobEnv { data_dir: setup.folders.data.clone(), version: setup.version, busy: setup.busy };
        Diagnoser {
            inner: Arc::new(Inner {
                folders: setup.folders,
                storage: setup.storage,
                checkers: setup.checkers,
                limits: setup.limits,
                manager: Manager::new(env),
            }),
        }
    }

    /// The job manager, for waiting on it in tests and at shutdown.
    pub fn manager(&self) -> &Manager {
        &self.inner.manager
    }

    /// Every folder a storage check can look at: each library's folders, then the server's own. A library folder's id
    /// is `library-<library>-<n>`, counting its folders from 1; the server's are `data`, `transcode`, `cache`, `images`
    /// and `logs`.
    pub fn targets(&self, libraries: &[LibraryFolders]) -> Vec<StorageTarget> {
        let mut out = Vec::new();
        for (n, library) in libraries.iter().enumerate() {
            let several = library.folders.len() > 1;
            for (i, folder) in library.folders.iter().enumerate() {
                let label =
                    if several { format!("{}: {}", library.name, last_part(folder)) } else { library.name.clone() };
                out.push(StorageTarget {
                    id: format!("library-{}-{}", library.id, i + 1),
                    role: "library".into(),
                    label,
                    plain: format!("Library {}, folder {}", n + 1, i + 1),
                    path: PathBuf::from(folder),
                    library_id: library.id,
                });
            }
        }
        for (role, label, path) in self.inner.folders.listed() {
            if path.as_os_str().is_empty() {
                continue;
            }
            out.push(StorageTarget {
                id: role.into(),
                role: role.into(),
                label: label.into(),
                plain: label.into(),
                path: path.to_path_buf(),
                library_id: 0,
            });
        }
        out
    }

    /// Queues a storage check of the folders with these ids. Each id must be one [`targets`](Self::targets) lists; the
    /// same one twice is checked once. The write test stays out of every library folder.
    pub fn check_storage(
        &self,
        ids: &[String],
        parts: StorageParts,
        libraries: &[LibraryFolders],
    ) -> Result<String, Refusal> {
        if ids.is_empty() {
            return Err(Refusal::NoTargets);
        }
        let known = self.targets(libraries);
        let mut seen = HashSet::new();
        let mut chosen = Vec::new();
        for id in ids {
            let target = known.iter().find(|t| &t.id == id).ok_or(Refusal::UnknownTarget)?;
            if seen.insert(id.as_str()) {
                chosen.push(target.clone());
            }
        }
        let options = StorageOptions {
            read_test: parts.read_test,
            write_test: parts.write_test,
            walk: parts.walk,
            libraries: libraries.iter().flat_map(|l| l.folders.iter().map(PathBuf::from)).collect(),
            limits: self.inner.limits,
        };
        Ok(self.inner.manager.submit_storage(chosen, options, self.inner.storage.clone())?)
    }

    /// What kind of disc a path is, and whether an installed module checks it. `path` must already be whole and
    /// allowed: the caller decides who may name it.
    pub fn disc_at(&self, path: &Path) -> Result<(DiscPath, Vec<Claim>), Refusal> {
        let disc = discs::identify(path).ok_or(Refusal::NotADisc)?;
        let claims = self.inner.checkers.claims(disc.kind);
        if claims.is_empty() {
            return Err(Refusal::NoChecker(disc.kind));
        }
        Ok((disc, claims))
    }

    /// The kinds of disc a module checks now: `dvd`, `bluray` and `cd`.
    pub fn checked_kinds(&self) -> Vec<&'static str> {
        [
            ("dvd", DiscKind::DvdFolder),
            ("bluray", DiscKind::BlurayFolder),
            ("cd", DiscKind::Image(discs::ImageFormat::Cue)),
        ]
        .into_iter()
        .filter(|(_, kind)| !self.inner.checkers.claims(*kind).is_empty())
        .map(|(name, _)| name)
        .collect()
    }

    /// Queues a check of the disc at `path` by the modules that claim its kind: the first that reads it checks it.
    pub fn check_disc(&self, path: &Path, options: DiscOptions) -> Result<String, Refusal> {
        let (disc, claims) = self.disc_at(path)?;
        let checkers = Arc::clone(&self.inner.checkers);
        let scrub = vec![(disc.path.to_string_lossy().into_owned(), "this disc".to_string())];
        let opts = BTreeMap::from([("crawl".to_string(), options.crawl), ("damage".to_string(), options.damage)]);
        let id = self.inner.manager.submit("disc", &disc.kind.words(), opts, scrub, move |job| {
            job.set_label(&disc.name());
            for claim in &claims {
                if job.cancelled() {
                    return;
                }
                job.step(&format!("{} is checking the disc", claim.name), 0.0);
                job.set_checker(&claim.name);
                match checkers.check(claim, &disc, options, job) {
                    Ok(()) => return,
                    Err(DiscFailure::NotMine) => continue,
                    Err(DiscFailure::Failed(why)) => {
                        job.add(
                            Finding::new(Severity::Problem, "The check couldn't finish")
                                .what(format!("{} couldn't check this disc: {why}", claim.name))
                                .fix("Try again. If it keeps failing, look at the module in Settings, Modules."),
                        );
                        return;
                    }
                }
            }
            job.set_checker("");
            job.add(
                Finding::new(Severity::Warn, "No installed module could read this disc")
                    .what(format!(
                        "The modules that check {} looked, and none of them reads this one.",
                        disc.kind.words().to_lowercase()
                    ))
                    .fix("It may be a kind of disc no installed module knows. Look for one in Settings, Modules."),
            );
        })?;
        Ok(id)
    }

    /// What's running and waiting, then the saved reports, newest first, without their findings.
    pub fn jobs(&self) -> Vec<View> {
        self.inner.manager.jobs()
    }

    /// One job, with its findings.
    pub fn job(&self, id: &str) -> Result<View, Refusal> {
        self.inner.manager.job_view(id).ok_or(Refusal::NotFound)
    }

    /// Stops a job that is running or waiting.
    pub fn cancel(&self, id: &str) -> Result<View, Refusal> {
        let view = self.job(id)?;
        if matches!(view.report.state.as_str(), state::DONE | state::CANCELLED) {
            return Err(Refusal::Finished);
        }
        if !self.inner.manager.cancel(id) {
            return Err(Refusal::NotFound);
        }
        self.job(id)
    }

    /// A job's report, with names taken out when it's to be shared.
    pub fn report(&self, id: &str, redact: bool) -> Result<Report, Refusal> {
        let report = self.inner.manager.report_for(id).ok_or(Refusal::NotFound)?;
        Ok(if redact { report.redact() } else { report })
    }
}

/// The parts of a storage check a person chose.
#[derive(Debug, Clone, Copy, Default)]
pub struct StorageParts {
    /// Measure how fast it reads.
    pub read_test: bool,
    /// Try a small write, where that's allowed.
    pub write_test: bool,
    /// Go through every file.
    pub walk: bool,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
