// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking after a library's files: scans, and forgetting what was downloaded.

use http::StatusCode;
use std::sync::Arc;
use witty_client_api::types as api;
use wms_api::Problem;

use wms_library as lib;

use super::*;
use crate::scan::SuggestTurn;
use crate::{App, Caller, Scan};

/// How a scan is asked for, from the contract's words.
fn mode(word: Option<api::ScanMode>) -> Result<lib::ScanMode, Problem> {
    match word {
        None | Some(api::ScanMode::Changes) => Ok(lib::ScanMode::Changes),
        Some(api::ScanMode::Full) => Ok(lib::ScanMode::Full),
        Some(api::ScanMode::Unknown) => {
            Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail("A scan reads what changed, or everything.")
                .field("/mode"))
        }
    }
}

/// Where a title can be watched, as the API says it.
pub(super) fn watch_offers(found: lib::Watching) -> api::WatchOffers {
    use wms_metadata::listings::OfferKind;
    let some = |s: String| Some(s).filter(|s| !s.is_empty());
    let mut groups: Vec<api::WatchGroup> = Vec::new();
    for offer in found.offers {
        let kind = match offer.kind {
            OfferKind::Stream => api::WatchKind::Subscription,
            OfferKind::Free => api::WatchKind::Free,
            OfferKind::Ads => api::WatchKind::Ads,
            OfferKind::Rent => api::WatchKind::Rent,
            OfferKind::Buy => api::WatchKind::Buy,
        };
        let service = api::WatchService { key: offer.key, name: offer.name, logo: some(offer.logo) };
        match groups.last_mut() {
            Some(group) if group.kind == kind => group.services.push(service),
            _ => groups.push(api::WatchGroup { kind, services: vec![service] }),
        }
    }
    api::WatchOffers {
        here: found.here.map(|h| api::WatchHere {
            item_id: h.id.to_string(),
            title: h.title,
            quality: some(h.quality.to_owned()),
            copies: h
                .copies
                .into_iter()
                .map(|c| api::WatchCopy {
                    item_id: c.id.to_string(),
                    label: some(c.label),
                    quality: some(c.quality.to_owned()),
                    size_bytes: c.size,
                })
                .collect(),
        }),
        region: found.region,
        credit: (!groups.is_empty()).then(|| "Where to watch comes from JustWatch, by way of TMDB.".to_owned()),
        groups,
        link: some(found.link),
        reason: found.reason.map(|r| match r {
            lib::NoOffers::Off => api::WatchReason::Off,
            lib::NoOffers::NoKey => api::WatchReason::NoKey,
            lib::NoOffers::NotMatched => api::WatchReason::NotMatched,
            lib::NoOffers::Unavailable => api::WatchReason::Unavailable,
        }),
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
    pub(super) async fn describing(&self) -> Result<lib::Sources, Problem> {
        self.scan()?.sources().await.map_err(problem)
    }

    /// The numbers of the libraries being scanned.
    pub(super) async fn scanning(&self) -> Result<Vec<i64>, Problem> {
        let scan = self.scan()?;
        let libraries = self.core.libraries_for_server().await.map_err(problem)?;
        Ok(libraries.into_iter().map(|l| l.id).filter(|id| scan.scanner.running(*id)).collect())
    }

    /// Starts a scan again from the list of tasks, and gives the number of its new task.
    pub(super) async fn scan_again(&self, viewer: &core::Viewer, library: i64, full: bool) -> Result<i64, Problem> {
        let mode = if full { lib::ScanMode::Full } else { lib::ScanMode::Changes };
        let refused = |why: String| Err(library_problem(lib::Error::Conflict(why)));
        match self.scan()?.scanner.start_by(library, mode, viewer.account.id).await.map_err(library_problem)? {
            (lib::Started::Started, Some(task)) => Ok(task),
            (lib::Started::ModuleOff { name, .. }, _) => {
                refused(format!("{name} is turned off, and it scans this library."))
            }
            (lib::Started::NothingToScan, _) => refused("There is nothing to scan in that library now.".into()),
            _ => refused("That library is being scanned already.".into()),
        }
    }

    pub(super) async fn start_scan_of(
        &self,
        caller: &Caller,
        library: &str,
        body: api::ScanRequest,
    ) -> Result<api::ScanStarted, Problem> {
        let scan = self.scan()?;
        let mode = mode(body.mode)?;
        let by = caller.viewer()?.account.id;
        let (started, _) = scan.scanner.start_by(number(library)?, mode, by).await.map_err(library_problem)?;
        let mut module = None;
        let outcome = match started {
            lib::Started::Started => api::ScanOutcome::Started,
            lib::Started::AlreadyRunning => api::ScanOutcome::AlreadyRunning,
            lib::Started::NothingToScan => api::ScanOutcome::NothingToScan,
            lib::Started::ModuleOff { id, name } => {
                module = Some(api::ScanModule { id, name });
                api::ScanOutcome::ModuleOff
            }
        };
        Ok(api::ScanStarted { outcome, mode: mode_word(mode), module })
    }

    /// A library was added or its folders were saved: scan it, as the old server did. A scan that cannot start is
    /// not a reason to refuse the change.
    pub(super) async fn scan_after_change(&self, library: i64) {
        let Ok(scan) = self.scan() else { return };
        scan.rewatch();
        if let Err(error) = scan.scanner.start(library, lib::ScanMode::Changes).await {
            tracing::warn!(%error, library, "the scan of a changed library couldn't be started");
        }
    }

    /// A key for posters was just saved: the films and shows without one are asked about now, not hours from now.
    pub(super) async fn ask_posters_again(&self) {
        match self.library.ask_posters_again().await {
            Ok(libraries) => {
                for library in libraries {
                    self.scan_after_change(library).await;
                }
            }
            Err(error) => tracing::warn!(%error, "posters couldn't be asked for again"),
        }
    }

    pub(super) async fn scan_of(&self, caller: &Caller, library: &str) -> Result<api::ScanStatus, Problem> {
        let viewer = caller.viewer()?;
        let id = number(library)?;
        // What a person may not see isn't there for them.
        self.core.library(viewer, id).await.map_err(problem)?;
        Ok(status(self.scan()?.scanner.status(id), viewer.is_admin()))
    }

    /// Pauses, resumes or cancels a library's scan (LIB-005). `how` says whether there was one.
    pub(super) async fn steer_scan(
        &self,
        caller: &Caller,
        library: &str,
        how: fn(&lib::Scanner, i64) -> bool,
    ) -> Result<api::ScanStatus, Problem> {
        let viewer = caller.viewer()?;
        let id = number(library)?;
        self.core.library(viewer, id).await.map_err(problem)?;
        let scanner = &self.scan()?.scanner;
        if !how(scanner, id) {
            return Err(library_problem(lib::Error::Conflict("That library isn't being scanned.".into())));
        }
        Ok(status(scanner.status(id), viewer.is_admin()))
    }

    /// The search for suggested matches, as it is or as the last one ended.
    pub(super) fn suggest_run(&self) -> api::SuggestRun {
        let run = self.scan.shared.work.suggesting();
        api::SuggestRun {
            running: run.stop.is_some(),
            library: run.status.library.map(|id| id.to_string()),
            done: count(run.status.done),
            total: count(run.status.total),
            found: count(run.status.found),
        }
    }

    /// Starts looking for suggested matches in the background: one run at a time on the whole server (LIB-050).
    pub(super) async fn start_suggest_run(
        &self,
        caller: &Caller,
        body: api::SuggestRequest,
    ) -> Result<api::SuggestRun, Problem> {
        use std::sync::atomic::Ordering;
        let viewer = caller.viewer()?;
        let library = body.library.as_deref().map(number).transpose()?;
        let named = match library {
            Some(id) => Some(self.core.library(viewer, id).await.map_err(problem)?).map(|l| (l.id, l.name)),
            None => None,
        };
        let sources = self.describing().await?;
        let shared = Arc::clone(&self.scan.shared);
        let Some((turn, stop)) = SuggestTurn::take(&shared, library) else {
            return Err(library_problem(lib::Error::Conflict(
                "Matches are already being looked for. Wait for that to finish, or stop it.".into(),
            )));
        };
        let spec = wms_core::TaskSpec {
            by: Some(viewer.account.id),
            library: named,
            ..wms_core::TaskSpec::new("suggestions", "Finding suggested matches")
        };
        let titles = self.library.clone();
        let gate = self.scan.suggest_gate.lock().ok().and_then(|g| g.clone());
        self.core
            .start_task(spec, move |progress| async move {
                if let Some(gate) = gate {
                    gate.notified().await;
                }
                let told = progress.clone();
                let asked = Arc::clone(&stop);
                let each = move |status: lib::SuggestStatus| {
                    turn.0.work.suggesting().status = status;
                    told.report_count(count(status.done), count(status.total), "titles");
                    if told.check().is_err() {
                        asked.store(true, Ordering::SeqCst);
                    }
                };
                match titles.suggest_matches(library, &sources, &stop, &each).await {
                    Ok(report) if report.stopped => Err(wms_core::Unfinished::Cancelled),
                    Ok(report) => Ok(format!("{} titles have suggestions", report.found)),
                    Err(error) => {
                        tracing::warn!(%error, "looking for suggested matches failed");
                        Err(wms_core::Unfinished::Failed(error.to_string()))
                    }
                }
            })
            .await
            .map_err(problem)?;
        Ok(self.suggest_run())
    }

    pub(super) async fn choose_nfo(&self, library: &str, use_it: bool) -> Result<(), Problem> {
        let scan = self.scan()?;
        let id = number(library)?;
        self.library.set_switch(id, "readNfo", use_it).await.map_err(library_problem)?;
        // What an NFO said is taken out or brought back by reading every file again.
        scan.scanner.start(id, lib::ScanMode::Full).await.map_err(library_problem)?;
        Ok(())
    }

    /// Whether a library's folders are watched, and if not, why (LIB-008).
    pub(super) async fn watch_of(&self, library: &str) -> Result<api::WatchStatus, Problem> {
        let id = number(library)?;
        let on = self.library.switches(id).await.map_err(library_problem)?.watch;
        let state = self.scan()?.watch.state(id);
        let (word, folders) = match &state {
            lib::WatchState::Watching { folders } => {
                (api::WatchState::Watching, Some(i64::try_from(*folders).unwrap_or(i64::MAX)))
            }
            lib::WatchState::Off => (api::WatchState::Off, None),
            lib::WatchState::Periodic(_) => (api::WatchState::Periodic, None),
        };
        Ok(api::WatchStatus { watch: on, state: word, folders, reason: state.reason() })
    }

    /// Turns watching a library's folders on or off, and says how it is now.
    pub(super) async fn choose_watch(&self, library: &str, on: bool) -> Result<api::WatchStatus, Problem> {
        let id = number(library)?;
        self.library.set_switch(id, "watch", on).await.map_err(library_problem)?;
        self.scan()?.watch.refresh().await.map_err(library_problem)?;
        self.watch_of(library).await
    }

    /// Ends the scan of a library that is gone, and sets the watches up again.
    pub(super) fn library_gone(&self, library: i64) {
        if let Ok(scan) = self.scan() {
            scan.scanner.cancel(library);
            scan.rewatch();
        }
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
            return Err(Problem::new(
                StatusCode::BAD_REQUEST,
                "invalid",
                "That didn't work. Reload the page and try again.",
            )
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

// --- what runs in the background: rules, listings, networks, listening ---------------------------------------------

fn rule_in(r: api::MatchRule) -> wms_scan::names::MatchRule {
    wms_scan::names::MatchRule {
        id: r.id.unwrap_or(0),
        position: r.position.unwrap_or(0),
        pattern: r.pattern,
        lookup: r.lookup.unwrap_or_default(),
        tags: r.tags.unwrap_or_default(),
        extra: r.extra.as_deref().and_then(wms_scan::names::ExtraType::parse),
        enabled: r.enabled.unwrap_or(false),
    }
}

fn rule_out(r: wms_scan::names::MatchRule) -> api::MatchRule {
    api::MatchRule {
        id: Some(r.id),
        position: Some(r.position),
        pattern: r.pattern,
        lookup: Some(r.lookup),
        tags: Some(r.tags),
        extra: Some(r.extra.map_or_else(String::new, |e| e.as_str().to_owned())),
        enabled: Some(r.enabled),
    }
}

/// An extra the contract can't hold in a word that isn't one is refused where it is read, not dropped.
fn checked_extras(rules: &[api::MatchRule]) -> Result<(), Problem> {
    for r in rules {
        if let Some(e) = r.extra.as_deref().filter(|e| !e.is_empty())
            && wms_scan::names::ExtraType::parse(e).is_none()
        {
            return Err(Problem::new(
                StatusCode::BAD_REQUEST,
                "invalid",
                "That didn't work. Reload the page and try again.",
            )
            .detail(format!("unknown kind of bonus feature: {e}")));
        }
    }
    Ok(())
}

fn tried(t: wms_scan::names::rules::RuleTry) -> api::MatchRuleTry {
    let r = t.result;
    api::MatchRuleTry {
        file: t.file,
        result: api::MatchRuleResult {
            matched: r.matched,
            rule: Some(r.rule),
            title: r.title,
            year: r.year,
            edition: (!r.edition.is_empty()).then_some(r.edition),
            source: r.id.as_ref().map(|i| i.source.clone()),
            id: r.id.map(|i| i.id),
            lookup: Some(r.lookup),
            tags: (!r.tags.is_empty()).then_some(r.tags),
            extra: r.extra.map(|e| e.as_str().to_owned()),
        },
    }
}

impl App {
    pub(super) async fn match_rules_of(&self, library: &str) -> Result<api::MatchRules, Problem> {
        let rules = self.library.match_rules(number(library)?).await.map_err(library_problem)?;
        Ok(api::MatchRules { rules: rules.into_iter().map(rule_out).collect() })
    }

    pub(super) async fn save_match_rules(&self, body: api::MatchRulesInput) -> Result<api::MatchRules, Problem> {
        checked_extras(&body.rules)?;
        let rules = body.rules.into_iter().map(rule_in).collect();
        let kept = self.library.set_match_rules(number(&body.library)?, rules).await.map_err(library_problem)?;
        Ok(api::MatchRules { rules: kept.into_iter().map(rule_out).collect() })
    }

    pub(super) async fn try_rules(&self, body: api::MatchRulesInput) -> Result<api::MatchRulesTried, Problem> {
        checked_extras(&body.rules)?;
        let rules = body.rules.into_iter().map(rule_in).collect();
        let matches = self.library.try_match_rules(number(&body.library)?, rules).await.map_err(library_problem)?;
        Ok(api::MatchRulesTried { matches: matches.into_iter().map(tried).collect() })
    }

    pub(super) async fn listing_status(&self, admin: bool) -> Result<api::ListingStatus, Problem> {
        let st = self.library.listing_settings().await.map_err(library_problem)?;
        let services = self.library.listed_services(None).await.map_err(library_problem)?;
        Ok(api::ListingStatus {
            enabled: st.on,
            region: st.region,
            accepted: st.accepted,
            accepted_at: st.accepted_at.map(super::when),
            statements: st.statements.into_iter().map(str::to_owned).collect(),
            services: services
                .into_iter()
                .map(|s| api::ListedService { key: s.key, name: s.name, titles: s.titles })
                .collect(),
            checking: admin.then(|| self.scan.shared.work.listing.load(std::sync::atomic::Ordering::SeqCst)),
        })
    }

    pub(super) async fn choose_listings(&self, body: api::ListingChoice) -> Result<api::ListingStatus, Problem> {
        let sources = self.describing().await?;
        let accepted = body.accepted.unwrap_or_default();
        self.library.set_listings(body.enabled, &body.region, &accepted, &sources).await.map_err(library_problem)?;
        self.listing_status(true).await
    }

    /// Asks the services again, a few hundred titles of each library at a time, in the background.
    pub(super) async fn recheck_listings(&self) -> Result<api::ListingStatus, Problem> {
        use std::sync::atomic::Ordering;
        let st = self.library.listing_settings().await.map_err(library_problem)?;
        if st.on && !self.scan.shared.work.listing.swap(true, Ordering::SeqCst) {
            let sources = self.describing().await?;
            let (library, core, scan) = (self.library.clone(), self.core.clone(), Arc::clone(&self.scan));
            tokio::spawn(async move {
                if let Ok(libraries) = core.libraries_for_server().await {
                    for l in libraries {
                        // Bounded: a library is asked about in rounds, and a round that asks nothing ends it.
                        for _ in 0..50 {
                            match library.check_listings(l.id, 200, &sources).await {
                                Ok(0) | Err(_) => break,
                                Ok(_) => {}
                            }
                        }
                    }
                }
                scan.shared.work.listing.store(false, Ordering::SeqCst);
            });
        }
        self.listing_status(true).await
    }

    pub(super) fn network_progress(&self) -> api::NetworkFacts {
        let p = self.library.network_facts_progress();
        let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
        api::NetworkFacts { running: p.running, total: n(p.total), done: n(p.done), found: n(p.found) }
    }

    /// Fills in the network facts of shows scanned before channels existed, in the background, every library in turn.
    pub(super) async fn fill_networks(&self) -> Result<api::NetworkFacts, Problem> {
        if !self.library.network_facts_progress().running {
            let sources = self.describing().await?;
            let (library, core) = (self.library.clone(), self.core.clone());
            tokio::spawn(async move {
                if let Ok(libraries) = core.libraries_for_server().await {
                    for l in libraries {
                        if let Err(error) = library.fill_network_facts(l.id, &sources).await {
                            tracing::warn!(library = l.id, %error, "network facts couldn't be filled in");
                        }
                    }
                }
            });
        }
        Ok(self.network_progress())
    }

    /// Listens to a show's episodes now (an administrator asked): one run at a time on the whole server.
    pub(super) async fn listen_to_show(
        &self,
        viewer: &wms_core::Viewer,
        show: &str,
        body: api::IntroRequest,
    ) -> Result<api::IntroStarted, Problem> {
        use std::sync::atomic::Ordering;
        let shared = &self.scan.shared;
        let again = serde_json::to_string(&(show, &body)).ok();
        let show = number(show)?;
        let season = body.season.map(i64::from);
        let (episodes, seasons) = self.library.listenable(show, season).await.map_err(library_problem)?;
        if episodes == 0 {
            return Err(library_problem(lib::Error::Conflict(
                "There is nothing to compare: a season needs at least two episodes that are files in a library.".into(),
            )));
        }
        let Some(tools) = shared.tools.as_ref() else {
            return Err(Problem::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "FFmpeg isn't available, and it is what listens to the episodes",
            ));
        };
        let ffmpeg = tools.ffmpeg.clone();
        if shared.work.listening.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Err(library_problem(lib::Error::Conflict(
                "Intros are already being looked for. Wait for that to finish.".into(),
            )));
        }
        let (shared, library) = (Arc::clone(&self.scan.shared), self.library.clone());
        let total = episodes;
        let reset = Arc::clone(&shared);
        let library_id = self.library.library_of(show).await.map_err(library_problem)?;
        let spec = wms_core::TaskSpec {
            by: Some(viewer.account.id),
            library: self.core.library(viewer, library_id).await.ok().map(|l| (l.id, l.name)),
            can_pause: true,
            again,
            // The show's number, so that its page can show the work.
            key: Some(show.to_string()),
            ..wms_core::TaskSpec::new("intros", "Finding intros and credits")
        };
        let started = self
            .core
            .start_task(spec, move |progress| async move {
                let run = shared.listening(&progress);
                let done = std::sync::atomic::AtomicUsize::new(0);
                let told = progress.clone();
                let heard_one = move || {
                    let n = done.fetch_add(1, Ordering::SeqCst) + 1;
                    told.report_count(
                        i64::try_from(n).unwrap_or(i64::MAX),
                        i64::try_from(total).unwrap_or(i64::MAX),
                        "episodes",
                    );
                };
                let result = library.find_intros(show, season, ffmpeg, &run, &heard_one).await;
                shared.work.listening.store(false, Ordering::SeqCst);
                match result {
                    Ok(_) if progress.check().is_err() => Err(wms_core::Unfinished::Cancelled),
                    Ok(heard) => {
                        tracing::info!(show, ?heard, "intros looked for");
                        Ok(format!(
                            "{} episodes heard, {} intros and {} credits found",
                            heard.episodes, heard.intros, heard.credits
                        ))
                    }
                    Err(error) => {
                        tracing::warn!(show, %error, "looking for intros failed");
                        Err(wms_core::Unfinished::Failed(error.to_string()))
                    }
                }
            })
            .await;
        if let Err(error) = started {
            reset.work.listening.store(false, Ordering::SeqCst);
            return Err(problem(error));
        }
        Ok(api::IntroStarted {
            episodes: i32::try_from(episodes).unwrap_or(i32::MAX),
            seasons: i32::try_from(seasons).unwrap_or(i32::MAX),
        })
    }
}
