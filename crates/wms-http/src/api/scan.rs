// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking after a library's files: scans, and forgetting what was downloaded.

use http::StatusCode;
use witty_client_api::types as api;
use wms_api::Problem;
use wms_library as lib;

use super::*;
use crate::{App, Caller, Scan};

/// How a scan is asked for, from the contract's words.
fn mode(word: Option<api::ScanMode>) -> Result<lib::ScanMode, Problem> {
    match word {
        None | Some(api::ScanMode::Changes) => Ok(lib::ScanMode::Changes),
        Some(api::ScanMode::Full) => Ok(lib::ScanMode::Full),
        Some(api::ScanMode::Unknown) => {
            Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                .detail("A scan reads what changed, or everything.")
                .field("/mode"))
        }
    }
}

fn mode_word(mode: lib::ScanMode) -> api::ScanMode {
    match mode {
        lib::ScanMode::Changes => api::ScanMode::Changes,
        lib::ScanMode::Full => api::ScanMode::Full,
    }
}

fn state(state: lib::State) -> api::ScanState {
    match state {
        lib::State::Idle => api::ScanState::Idle,
        lib::State::Queued => api::ScanState::Queued,
        lib::State::Running => api::ScanState::Running,
        lib::State::Paused => api::ScanState::Paused,
    }
}

fn phase(phase: lib::Phase) -> api::ScanPhase {
    match phase {
        lib::Phase::Waiting => api::ScanPhase::Waiting,
        lib::Phase::Looking => api::ScanPhase::Looking,
        lib::Phase::Tidying => api::ScanPhase::Tidying,
        lib::Phase::Sound => api::ScanPhase::Sound,
        lib::Phase::Describing => api::ScanPhase::Describing,
    }
}

/// A scan as the contract says it. What names a file or folder is for administrators.
pub(super) fn status(status: lib::Status, admin: bool) -> api::ScanStatus {
    let progress = status.progress.map(|p| api::ScanProgress {
        phase: phase(p.phase),
        phase_words: p.phase.words().to_owned(),
        current: (admin && !p.current.is_empty()).then_some(p.current),
        done: i64::try_from(p.done).unwrap_or(i64::MAX),
        total: i64::try_from(p.total).unwrap_or(i64::MAX),
        started_at: when(p.started_at),
        mode: mode_word(p.mode),
        resumed: p.resumed,
    });
    let problems = status
        .problems
        .into_iter()
        .map(|p| api::ScanProblem {
            path: (admin && !p.path.is_empty()).then_some(p.path),
            message: p.message,
            count: i64::try_from(p.count).unwrap_or(i64::MAX),
        })
        .collect();
    api::ScanStatus {
        scanning: matches!(status.state, lib::State::Queued | lib::State::Running | lib::State::Paused),
        state: state(status.state),
        progress,
        problems,
        result: status.result,
    }
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// How long forgetting waits for the scans of other libraries to let go of the disk.
const HOLD_FOR: std::time::Duration = std::time::Duration::from_secs(15);

impl App {
    /// Keeps every scan waiting while something is taken away that a scan would write again.
    async fn hold_scans(&self) -> Result<tokio::sync::OwnedSemaphorePermit, Problem> {
        tokio::time::timeout(HOLD_FOR, self.scan()?.scanner.hold()).await.map_err(|_| {
            Problem::new(StatusCode::CONFLICT, "scanning", "Another library is being scanned")
                .detail("Try again once the scan has ended.")
        })
    }

    /// What looks after the libraries' files.
    pub(super) fn scan(&self) -> Result<&Scan, Problem> {
        Ok(&self.scan)
    }

    /// Describing's way to the outside, with the keys and switches as the settings have them now.
    async fn describing(&self) -> Result<lib::Sources, Problem> {
        self.scan()?.sources().await.map_err(problem)
    }

    /// The numbers of the libraries being scanned.
    pub(super) async fn scanning(&self) -> Result<Vec<i64>, Problem> {
        let scan = self.scan()?;
        let libraries = self.core.libraries_for_server().await.map_err(problem)?;
        Ok(libraries.into_iter().map(|l| l.id).filter(|id| scan.scanner.running(*id)).collect())
    }

    pub(super) async fn start_scan_of(
        &self,
        library: &str,
        body: api::ScanRequest,
    ) -> Result<api::ScanStarted, Problem> {
        let scan = self.scan()?;
        let mode = mode(body.mode)?;
        let started = scan.scanner.start(number(library)?, mode).await.map_err(library_problem)?;
        let outcome = match started {
            lib::Started::Started => api::ScanOutcome::Started,
            lib::Started::AlreadyRunning => api::ScanOutcome::AlreadyRunning,
            lib::Started::NothingToScan => api::ScanOutcome::NothingToScan,
        };
        Ok(api::ScanStarted { outcome, mode: mode_word(mode) })
    }

    /// A library was added or its folders were saved: scan it, as the old server did. A scan that cannot start is
    /// not a reason to refuse the change.
    pub(super) async fn scan_after_change(&self, library: i64) {
        let Ok(scan) = self.scan() else { return };
        if let Err(error) = scan.scanner.start(library, lib::ScanMode::Changes).await {
            tracing::warn!(%error, library, "the scan of a changed library couldn't be started");
        }
    }

    pub(super) async fn scan_of(&self, caller: &Caller, library: &str) -> Result<api::ScanStatus, Problem> {
        let viewer = caller.viewer()?;
        let id = number(library)?;
        // What a person may not see isn't there for them.
        self.core.library(viewer, id).await.map_err(problem)?;
        Ok(status(self.scan()?.scanner.status(id), viewer.is_admin()))
    }

    pub(super) async fn choose_nfo(&self, library: &str, use_it: bool) -> Result<(), Problem> {
        let scan = self.scan()?;
        let id = number(library)?;
        self.library.set_switch(id, "readNfo", use_it).await.map_err(library_problem)?;
        // What an NFO said is taken out or brought back by reading every file again.
        scan.scanner.start(id, lib::ScanMode::Full).await.map_err(library_problem)?;
        Ok(())
    }

    pub(super) async fn choose_read_only(&self, library: &str, read_only: bool) -> Result<(), Problem> {
        self.library.set_switch(number(library)?, "readOnly", read_only).await.map_err(library_problem)
    }

    pub(super) async fn purge(&self, library: &str) -> Result<api::PurgeResult, Problem> {
        let scan = self.scan()?;
        let id = number(library)?;
        if self.library.switches(id).await.map_err(library_problem)?.read_only {
            return Err(Problem::new(StatusCode::CONFLICT, "read_only", "This library is read-only")
                .detail("Nothing is deleted from a read-only library."));
        }
        let _hold = self.hold_scans().await?;
        let sources = self.describing().await?;
        let forgotten = self
            .library
            .forget(Some(id), lib::ForgetWhat { files: true, details: false }, &sources)
            .await
            .map_err(library_problem)?;
        scan.scanner.start(id, lib::ScanMode::Full).await.map_err(library_problem)?;
        Ok(api::PurgeResult { deleted: count(forgotten.removed) })
    }

    pub(super) async fn forget_metadata(
        &self,
        library: Option<&str>,
        body: api::ForgetRequest,
    ) -> Result<api::ForgetResult, Problem> {
        let scan = self.scan()?;
        let id = library.map(number).transpose()?;
        let what = lib::ForgetWhat { files: body.files.unwrap_or(true), details: body.details.unwrap_or(true) };
        if !what.files && !what.details {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                .detail("Choose what to forget: the files, the details, or both.")
                .field("/details"));
        }
        let busy = match id {
            Some(id) => scan.scanner.running(id),
            None => !self.scanning().await?.is_empty(),
        };
        if busy {
            return Err(Problem::new(StatusCode::CONFLICT, "scanning", "A scan is under way")
                .detail("Wait for the scan to end, or cancel it, before forgetting what was downloaded."));
        }
        // Whether the library is there is told before anything is forgotten.
        if let Some(id) = id {
            self.library.switches(id).await.map_err(library_problem)?;
        }
        let _hold = self.hold_scans().await?;
        let sources = self.describing().await?;
        let done = self.library.forget(id, what, &sources).await.map_err(library_problem)?;
        if body.rescan.unwrap_or(false) {
            let ids = match id {
                Some(id) => vec![id],
                None => self.core.libraries_for_server().await.map_err(problem)?.into_iter().map(|l| l.id).collect(),
            };
            for id in ids {
                scan.scanner.start(id, lib::ScanMode::Full).await.map_err(library_problem)?;
            }
        }
        Ok(api::ForgetResult {
            libraries: count(done.libraries),
            removed: count(done.removed),
            restored: count(done.restored),
            skipped: count(done.skipped),
            titles: count(done.titles),
            shows: count(done.shows),
            cached: count(done.cached),
            logos: count(done.logos),
            locked_kept: count(done.locked_kept),
            not_reset: done.not_reset,
        })
    }
}
