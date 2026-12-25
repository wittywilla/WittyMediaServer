// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Downloading the special features an administrator asked for, one at a time; and, for a library that has it turned
//! on, finding those of newly added movies and series.
//!
//! * Only the source's names for a file come from whoever asks. Its address and its license are asked of the source
//!   again, and again when its turn comes: what isn't free then isn't downloaded.
//! * Requests go through the guarded client, and are redirected only within the source's own hosts.
//! * By itself the server only queues sure matches that are free to download, a few titles at a time, each title once,
//!   and only while a source is turned on.
//! * The file is written into the server's own folder, never a library's, until it is whole and the media check has
//!   read it. A stop, a pause or a lost connection keeps what arrived, and the next try carries on from there.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use http::StatusCode;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{Notify, watch};
use wms_api::Problem;
use wms_core::{Showing, Viewer};
use wms_library::{ItemKind, NewDownload, Provenance, SpecialDownload};
use wms_metadata::find_extras::{Details, Gone, Site, matched, open};
use wms_metadata::pull::{Pull, Pulled};

use crate::App;
use crate::api::{library_problem, problem};

/// What stays free on a disk.
const LEFT_FREE: u64 = 2 << 30;
/// The rest between two downloads.
const BETWEEN: Duration = Duration::from_secs(2);
/// How often progress is written down.
const NOTED_EVERY: Duration = Duration::from_millis(500);
/// The task's name among what the server is doing.
const TASK: &str = "specials.download";
const FINDING: &str = "specials.find";
/// The most titles searched in one run, and of one title, the most queued.
const TITLES_PER_RUN: usize = 5;
const MOST_PER_TITLE: usize = 3;
/// The rest between two titles.
const BETWEEN_TITLES: Duration = Duration::from_secs(5);
/// How long after the start it first looks, and how often then.
const FIRST_LOOK: Duration = Duration::from_secs(10 * 60);
const LOOK_EVERY: Duration = Duration::from_secs(30 * 60);

pub(crate) struct Downloads {
    pub(crate) pull: Option<Arc<dyn Pull>>,
    /// One at a time.
    turn: tokio::sync::Mutex<()>,
    wake: Notify,
    /// The number of one that was just paused or taken out.
    stop: watch::Sender<i64>,
    between_titles: Duration,
}

impl Downloads {
    pub(crate) fn new(pull: Option<Arc<dyn Pull>>) -> Downloads {
        Downloads {
            pull,
            turn: tokio::sync::Mutex::new(()),
            wake: Notify::new(),
            stop: watch::Sender::new(0),
            between_titles: BETWEEN_TITLES,
        }
    }
}

impl std::fmt::Debug for Downloads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Downloads")
    }
}

/// How one ended short of being kept.
enum Short {
    /// Paused or taken out: nothing is said.
    Stopped,
    /// It failed. `discard`: what arrived is of no use.
    Failed { why: String, discard: bool },
}

/// Failed, keeping what arrived.
fn later(why: &str) -> Short {
    Short::Failed { why: why.to_owned(), discard: false }
}

/// Failed, and what arrived is thrown away.
fn over(why: &str) -> Short {
    Short::Failed { why: why.to_owned(), discard: true }
}

const NOT_FREE: &str = "Its source doesn't say it is free to download, so it isn't downloaded.";
const TOO_LARGE: &str = "It is larger than this server takes. The upload size in Settings sets the limit.";
const NO_ROOM: &str = "There isn't enough free space on the server's disk.";
const NOT_WRITTEN: &str = "It couldn't be written to the server's disk.";
const CUT: &str = "The connection stopped. Retry carries on where it left off.";

fn gone(why: Gone) -> &'static str {
    match why {
        Gone::NoAnswer => "The source didn't answer. Try again later.",
        Gone::NotThere => "The source doesn't have that file any more.",
        Gone::LedAway => "The source led somewhere that isn't followed.",
    }
}

fn conflict(words: &str) -> Problem {
    Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
}

fn part_name(id: i64) -> String {
    format!("{id}.part")
}

/// Whether what is sent can be a video at all.
fn a_video_kind(said: Option<&str>) -> bool {
    let said = said.unwrap_or_default().split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    said.is_empty()
        || said.starts_with("video/")
        || said.starts_with("audio/")
        || matches!(
            said.as_str(),
            "application/octet-stream" | "binary/octet-stream" | "application/ogg" | "application/x-matroska"
        )
}

/// What the answer says of the file's version, for carrying on only with the same one.
fn mark_of(answer: &Pulled) -> String {
    let etag = answer.header("etag").filter(|e| !e.starts_with("W/"));
    etag.or_else(|| answer.header("last-modified")).filter(|m| m.len() <= 200).unwrap_or_default().to_owned()
}

/// `bytes 10-99/100`: where the piece starts, and how long the whole is.
fn range_of(said: Option<&str>) -> Option<(u64, u64)> {
    let (range, total) = said?.trim().strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split_once('-')?.0.parse().ok()?, total.parse().ok()?))
}

impl App {
    async fn most_bytes(&self) -> Result<u64, Problem> {
        Ok(u64::from(self.core.settings().await.map_err(problem)?.upload_max_mb) << 20)
    }

    /// Takes downloads through `pull`; for tests, which never use the network.
    #[doc(hidden)]
    #[must_use]
    pub fn download_specials_with(self, pull: Arc<dyn Pull>) -> App {
        let downloads = Downloads { between_titles: Duration::ZERO, ..Downloads::new(Some(pull)) };
        App { downloads: Arc::new(downloads), ..self }
    }

    /// Puts a file of a source in the queue, after asking the source what it is.
    pub(crate) async fn want_special(
        &self,
        viewer: &Viewer,
        on: i64,
        source: &str,
        r#ref: &str,
        file: &str,
        automatic: bool,
    ) -> Result<i64, Problem> {
        let site = Site::from_word(source).ok_or_else(Problem::not_found)?;
        let item = self.library.item(viewer, on).await.map_err(library_problem)?;
        let mut title = item.clone();
        for _ in 0..2 {
            match (title.kind, title.parent_id) {
                (ItemKind::Season | ItemKind::Episode, Some(parent)) => {
                    title = self.library.item(viewer, parent).await.map_err(library_problem)?;
                }
                _ => break,
            }
        }
        if !self.special_sources().await?.contains(&site) {
            return Err(conflict("That place to search is turned off."));
        }
        let details = self.extras_finder()?.details(site, r#ref, file).await.map_err(|e| conflict(gone(e)))?;
        if !details.downloadable() {
            return Err(Problem::new(StatusCode::FORBIDDEN, "not_free", "This can't be downloaded").detail(NOT_FREE));
        }
        let too_large = || Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "This file is too large");
        let most = self.most_bytes().await?;
        if details.size.is_some_and(|s| s > most) {
            return Err(too_large().detail(TOO_LARGE));
        }
        let dir = self.library.special_downloads_dir().ok_or_else(|| conflict(NOT_WRITTEN))?;
        tokio::fs::create_dir_all(&dir).await.map_err(|_| conflict(NOT_WRITTEN))?;
        let needed = details.size.unwrap_or(0).saturating_add(LEFT_FREE);
        if wms_diag::machine::free_bytes(&dir).is_some_and(|free| free < needed) {
            return Err(
                Problem::new(StatusCode::INSUFFICIENT_STORAGE, "no_room", "The disk is nearly full").detail(NO_ROOM)
            );
        }
        let kind = matched(&title.title, title.year, &details.title, None).map_or("other", |m| m.0);
        let id = self
            .library
            .queue_special_download(
                viewer,
                NewDownload {
                    on,
                    source: site.word().into(),
                    r#ref: r#ref.into(),
                    file: file.into(),
                    title: details.title,
                    kind: kind.into(),
                    size: details.size.and_then(|s| i64::try_from(s).ok()),
                    automatic,
                },
            )
            .await
            .map_err(library_problem)?;
        self.downloads.wake.notify_one();
        Ok(id)
    }

    /// Pauses, resumes or retries one.
    pub(crate) async fn steer_download(&self, viewer: &Viewer, id: i64, action: &str) -> Result<(), Problem> {
        self.library.steer_special_download(viewer, id, action).await.map_err(library_problem)?;
        match action {
            "pause" => {
                self.downloads.stop.send_replace(id);
            }
            _ => self.downloads.wake.notify_one(),
        }
        Ok(())
    }

    /// Takes one out of the queue, with what had arrived of it.
    pub(crate) async fn drop_download(&self, viewer: &Viewer, id: i64) -> Result<(), Problem> {
        self.library.remove_special_download(viewer, id).await.map_err(library_problem)?;
        self.downloads.stop.send_replace(id);
        if let Some(dir) = self.library.special_downloads_dir() {
            let _ = tokio::fs::remove_file(dir.join(part_name(id))).await;
        }
        Ok(())
    }

    /// Turns getting special features by itself on or off for a library.
    pub(crate) async fn choose_auto_specials(&self, viewer: &Viewer, library: i64, on: bool) -> Result<(), Problem> {
        let gone = self.library.set_auto_specials(viewer, library, on).await.map_err(library_problem)?;
        if let Some(dir) = self.library.special_downloads_dir() {
            for id in gone {
                let _ = tokio::fs::remove_file(dir.join(part_name(id))).await;
            }
        }
        Ok(())
    }

    /// Looks now and then for special features of newly added titles, for as long as the server runs. Not while
    /// something plays.
    pub async fn find_new_specials(self) {
        tokio::time::sleep(FIRST_LOOK).await;
        loop {
            if self.core.playing_now() == 0 {
                self.find_new_specials_step().await;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// One run: searches a few new titles, and queues what is surely theirs and free. Answers how many titles were
    /// searched.
    #[doc(hidden)]
    pub async fn find_new_specials_step(&self) -> usize {
        let searched = self.search_new_titles().await.unwrap_or_else(|error| {
            tracing::warn!(cat = "specials", error = %error.words(), "new titles couldn't be searched");
            0
        });
        self.core.show_task(FINDING, None);
        searched
    }

    async fn search_new_titles(&self) -> Result<usize, Problem> {
        let (mut searched, mut after) = (0, 0);
        while searched < TITLES_PER_RUN {
            // Asked again for each title: a source or a library may have been turned off meanwhile.
            let sources = self.special_sources().await?;
            if sources.is_empty() || self.library.auto_special_room().await.map_err(library_problem)? == 0 {
                break;
            }
            let Some(next) = self.library.next_auto_special(after).await.map_err(library_problem)? else { break };
            after = next.id;
            let viewer = self.core.viewer_for(next.by).await.map_err(problem)?.filter(Viewer::is_admin);
            let Some(viewer) = viewer else { continue };
            if searched > 0 {
                tokio::time::sleep(self.downloads.between_titles).await;
            }
            let showing = Showing {
                title: "Looking for special features".into(),
                percent: None,
                detail: Some(next.title.clone()),
            };
            self.core.show_task(FINDING, Some(showing));
            let found = self.extras_finder()?.search(&sources, &next.title, Some(next.year)).await;
            // No source answered: it wasn't searched, and the others wait for the next run.
            if found.failed.len() == sources.len() {
                break;
            }
            searched += 1;
            self.library.note_special_search(next.id).await.map_err(library_problem)?;
            let room = self.library.auto_special_room().await.map_err(library_problem)?;
            let wanted = found.hits.iter().filter(|h| h.sure && h.downloadable()).take(room.min(MOST_PER_TITLE));
            for hit in wanted {
                let Some(file) = &hit.file else { continue };
                if let Err(error) = self.want_special(&viewer, next.id, hit.site.word(), &hit.id, file, true).await {
                    tracing::info!(cat = "specials", item = next.id, why = %error.words(), "a find wasn't queued");
                }
            }
        }
        Ok(searched)
    }

    /// Downloads what is in the queue, one after another, for as long as the server runs. What a stop of the server
    /// cut short carries on.
    pub async fn download_specials(self) {
        if let Err(error) = self.library.restart_special_downloads().await {
            tracing::warn!(cat = "specials", %error, "the downloads couldn't be taken up again");
        }
        self.sweep_downloads().await;
        loop {
            while self.download_specials_step().await {
                tokio::time::sleep(BETWEEN).await;
            }
            let _ = tokio::time::timeout(Duration::from_secs(60), self.downloads.wake.notified()).await;
        }
    }

    /// Removes what no entry of the queue has a use for.
    async fn sweep_downloads(&self) {
        let Some(dir) = self.library.special_downloads_dir() else { return };
        let Ok(mut entries) = tokio::fs::read_dir(&dir).await else { return };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name();
            let id = name.to_str().and_then(|n| n.strip_suffix(".part")).and_then(|n| n.parse::<i64>().ok());
            let wanted = match id {
                Some(id) => !matches!(self.library.special_download(id).await, Ok(None)),
                None => false,
            };
            if !wanted {
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
        }
    }

    /// Downloads the next one that waits. `false` when none does.
    #[doc(hidden)]
    pub async fn download_specials_step(&self) -> bool {
        let _turn = self.downloads.turn.lock().await;
        let mut stop = self.downloads.stop.subscribe();
        let next = match self.library.next_special_download().await {
            Ok(Some(next)) => next,
            Ok(None) => return false,
            Err(error) => {
                tracing::warn!(cat = "specials", %error, "the downloads couldn't be read");
                return false;
            }
        };
        let id = next.id;
        let Some(part) = self.library.special_downloads_dir().map(|d| d.join(part_name(id))) else {
            let _ = self.library.fail_special_download(id, NOT_WRITTEN).await;
            return true;
        };
        self.show_download(&next.title, None);
        let stopped = async {
            while stop.changed().await.is_ok() {
                if *stop.borrow_and_update() == id {
                    return;
                }
            }
            std::future::pending().await
        };
        // Only the transfer and the checks can be cut off; keeping the file looks for itself.
        let ended = tokio::select! {
            ready = self.take(&next, &part) => ready,
            () = stopped => Err(Short::Stopped),
        };
        let ended = match ended {
            Ok((viewer, ending, from, probe)) => self
                .library
                .keep_download(&viewer, &next, &part, &ending, from, probe, wms_diag::machine::free_bytes)
                .await
                .map(|_| ())
                .map_err(|e| later(&library_problem(e).words())),
            Err(short) => Err(short),
        };
        match ended {
            Ok(()) => tracing::info!(cat = "specials", download = id, "a special feature was downloaded"),
            Err(Short::Stopped) => {}
            Err(Short::Failed { why, discard }) => {
                if discard {
                    let _ = tokio::fs::remove_file(&part).await;
                }
                tracing::info!(cat = "specials", download = id, why, "a download failed");
                if let Err(error) = self.library.fail_special_download(id, &why).await {
                    tracing::warn!(cat = "specials", %error, "a download's end couldn't be kept");
                }
            }
        }
        // Taken out meanwhile: nothing of it stays.
        if matches!(self.library.special_download(id).await, Ok(None)) {
            let _ = tokio::fs::remove_file(&part).await;
        }
        self.core.show_task(TASK, None);
        true
    }

    fn show_download(&self, title: &str, percent: Option<u8>) {
        let showing = Showing { title: "Downloading a special feature".into(), percent, detail: Some(title.into()) };
        self.core.show_task(TASK, Some(showing));
    }

    /// Fetches a file into `part` and checks it. Answers what is needed to keep it.
    async fn take(
        &self,
        next: &SpecialDownload,
        part: &Path,
    ) -> Result<(Viewer, String, Provenance, wms_media::MediaInfo), Short> {
        let failed = |_| later("Something went wrong on the server. Its log has the details.");
        let viewer = self.core.viewer_for(next.by).await.map_err(failed)?.filter(Viewer::is_admin);
        let viewer = viewer.ok_or_else(|| over("Whoever asked for it is no longer an administrator."))?;
        let site = Site::from_word(&next.source).ok_or_else(|| over("That source isn't known."))?;
        let sources = self.special_sources().await.map_err(|_| later(CUT))?;
        if !sources.contains(&site) {
            return Err(later("That place to search is turned off."));
        }
        let finder = self.extras_finder().map_err(|_| later("This server can't make secure connections."))?;
        let details = finder.details(site, &next.r#ref, &next.file).await.map_err(|e| later(gone(e)))?;
        if !details.downloadable() {
            return Err(over(NOT_FREE));
        }
        self.transfer(next, site, &details, part).await?;
        let probe = match self.special_probe(part).await {
            None => return Err(later("This server has no FFmpeg to check the file with.")),
            Some(Ok(info)) if info.video().is_some() => info,
            Some(_) => return Err(over("The media check couldn't read it as a video.")),
        };
        let wrong_length = |(said, read): (i64, i64)| said.abs_diff(read) > (said.unsigned_abs() / 10).max(5000);
        if details.runtime_ms.zip(probe.duration_ms).is_some_and(wrong_length) {
            return Err(over("It isn't as long as its source says, so it isn't kept."));
        }
        let ending = next.file.rsplit_once('.').map(|(_, e)| e.to_owned()).unwrap_or_default();
        let from = Provenance {
            source: site.word().into(),
            license: details.license.word(),
            license_url: details.license.url().unwrap_or_default(),
            credit: details.credit,
            page: details.page,
        };
        Ok((viewer, ending, from, probe))
    }

    async fn transfer(&self, next: &SpecialDownload, site: Site, details: &Details, part: &Path) -> Result<(), Short> {
        let pull = self.downloads.pull.clone().ok_or_else(|| later("This server can't make secure connections."))?;
        let most = self.most_bytes().await.map_err(|_| later(CUT))?;
        if details.size.is_some_and(|s| s > most) {
            return Err(over(TOO_LARGE));
        }
        let dir = part.parent().ok_or_else(|| later(NOT_WRITTEN))?;
        tokio::fs::create_dir_all(dir).await.map_err(|_| later(NOT_WRITTEN))?;
        let mut have = tokio::fs::metadata(part).await.map_or(0, |m| m.len());
        // Another size than before is another file.
        let listed = details.size.and_then(|s| i64::try_from(s).ok());
        let changed = matches!((next.size, listed), (Some(a), Some(b)) if a != b);
        if changed || details.size.is_some_and(|s| have > s) {
            have = 0;
        }
        if have > 0 && details.size == Some(have) {
            return Ok(());
        }
        let room = |needed: u64| wms_diag::machine::free_bytes(dir).is_none_or(|free| free >= needed + LEFT_FREE);
        if !room(details.size.map_or(0, |s| s.saturating_sub(have))) {
            return Err(later(NO_ROOM));
        }
        let mark = Some(next.mark.as_str()).filter(|m| !m.is_empty() && have > 0);
        let mut answer = open(pull.as_ref(), site, &details.url, have, mark).await.map_err(|e| later(gone(e)))?;
        match answer.status {
            200 => have = 0,
            206 => {
                let fits = range_of(answer.header("content-range"))
                    .is_some_and(|(from, total)| from == have && details.size.is_none_or(|s| s == total));
                if !fits {
                    return Err(over("The source sent another piece than was asked for. Retry starts again."));
                }
            }
            416 => return Err(over("The file at the source changed. Retry starts again.")),
            404 | 410 => return Err(later(gone(Gone::NotThere))),
            429 => return Err(later("The source asks to be left alone for a while.")),
            _ => return Err(later("The source has a problem. Try again later.")),
        }
        if !a_video_kind(answer.header("content-type")) {
            return Err(over("The source sent something that isn't a video."));
        }
        let length = answer.header("content-length").and_then(|l| l.parse::<u64>().ok());
        let whole = range_of(answer.header("content-range")).filter(|_| answer.status == 206).map(|(_, t)| t);
        let total = details.size.or(whole).or(length.map(|l| have + l));
        let total = total.ok_or_else(|| over("The source doesn't say how large it is."))?;
        if total > most {
            return Err(over(TOO_LARGE));
        }
        if length.is_some_and(|l| have.checked_add(l) != Some(total)) {
            return Err(over("It isn't the size its source says, so it isn't kept."));
        }
        let mark = mark_of(&answer);
        let size = i64::try_from(total).ok();
        self.note_download(next, have, size, &mark).await?;
        let mut options = tokio::fs::OpenOptions::new();
        options.create(true);
        if have == 0 {
            options.write(true).truncate(true);
        } else {
            options.append(true);
        }
        let mut file = options.open(part).await.map_err(|_| later(NOT_WRITTEN))?;
        let (mut got, mut noted, mut looked) = (have, Instant::now(), have);
        let ended = loop {
            let piece = match answer.body.next().await {
                Ok(Some(piece)) => piece,
                Ok(None) => break Ok(()),
                Err(_) => break Err(later(CUT)),
            };
            got += piece.len() as u64;
            if got > total {
                break Err(over("It is larger than its source says, so it isn't kept."));
            }
            if file.write_all(&piece).await.is_err() {
                break Err(later(NOT_WRITTEN));
            }
            if got - looked >= 64 << 20 {
                looked = got;
                if !room(0) {
                    break Err(later(NO_ROOM));
                }
            }
            if noted.elapsed() >= NOTED_EVERY {
                noted = Instant::now();
                if let Err(short) = self.note_download(next, got, size, &mark).await {
                    break Err(short);
                }
            }
        };
        // What arrived is on the disk before anything else is said of it.
        file.flush().await.map_err(|_| later(NOT_WRITTEN))?;
        self.note_download(next, got, size, &mark).await?;
        ended?;
        if got < total {
            return Err(later(CUT));
        }
        file.sync_all().await.map_err(|_| later(NOT_WRITTEN))
    }

    /// Writes down how far it is. An error when it is no longer to be downloaded.
    async fn note_download(
        &self,
        next: &SpecialDownload,
        got: u64,
        size: Option<i64>,
        mark: &str,
    ) -> Result<(), Short> {
        let got = i64::try_from(got).unwrap_or(i64::MAX);
        let running = self.library.note_special_download(next.id, got, size, mark).await;
        if !running.map_err(|_| later(NOT_WRITTEN))? {
            return Err(Short::Stopped);
        }
        let percent = size.filter(|s| *s > 0).and_then(|s| u8::try_from((got.saturating_mul(100) / s).min(100)).ok());
        self.show_download(&next.title, percent);
        Ok(())
    }
}
