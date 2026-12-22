// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Converting a library's files, by hand or after a scan (LIB2-105, LIB2-106, LIB2-117, LIB2-118): what can be
//! converted, a look at one file, a run with what came of each file, and what to do with the originals it kept.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use wms_db::rusqlite::{OptionalExtension, Row, params};
use wms_play::convert::auto;
use wms_play::convert::engine::{Engine, FileOutcome, Phase, RunRequest, Sample, convertible_kind, left_together};
use wms_play::convert::policy::Output;
use wms_play::convert::swap::Record;
use wms_play::convert::{
    CONVERTED_INFIX, FileState, Plan, Policy, Rule, RunControl, RunRecord, RunState, Settings, Summary,
};

use crate::convert_auto::ConvertHooks;
use crate::{Error, Library, now};

const DISC: &str = "Disc images and folders aren't converted: they'd lose their menus. They play as they are, with the server converting while playing if a device needs it.";
const OUTSIDE: &str = "This file isn't inside the library's folders once links are followed, so it's left alone.";
const NO_KIND: &str = "This kind of library doesn't hold video files to convert.";

/// A title of a library and the files it is, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertItem {
    /// The title.
    pub id: i64,
    /// Its name.
    pub title: String,
    /// What it is: a film, an episode, a video.
    pub kind: String,
    /// Its files: one, or the parts of a split film.
    pub paths: Vec<PathBuf>,
}

/// How a library stands with converting.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvertBlock {
    /// How many titles with a file it has.
    pub items: i64,
    /// It is read-only.
    pub read_only: bool,
    /// What its files should become.
    pub rule: Rule,
    /// Why nothing can be converted there now, in a sentence.
    pub blocked: Option<&'static str>,
}

/// What would happen to one file.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvertLook {
    /// The file.
    pub path: PathBuf,
    /// Its size, bytes.
    pub size: i64,
    /// Its length, seconds.
    pub duration: f64,
    /// What was decided.
    pub plan: Plan,
}

/// What a run is asked to do.
#[derive(Debug, Clone)]
pub struct RunAsk {
    /// The library.
    pub library: i64,
    /// Only these titles; none for all of them.
    pub items: Vec<i64>,
    /// The recipe.
    pub policy: Policy,
    /// What becomes of each original.
    pub output: Output,
    /// Look and plan, change nothing.
    pub dry: bool,
    /// A scan found these, and nobody pressed anything.
    pub auto: bool,
    /// Who asked.
    pub by: String,
}

/// How far a run is.
#[derive(Debug, Clone, PartialEq)]
pub struct RunNews {
    /// Files dealt with.
    pub done: usize,
    /// Files in all.
    pub total: usize,
    /// What is happening, in words.
    pub detail: String,
}

/// One file of a run.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConvertedFile {
    /// Its number, for undoing it.
    #[serde(skip)]
    pub id: i64,
    /// The run.
    #[serde(skip)]
    pub run: i64,
    /// The title it belongs to.
    #[serde(skip)]
    pub item: i64,
    /// Which part of it.
    #[serde(skip)]
    pub part: i64,
    /// How it stands.
    #[serde(skip, default = "pending")]
    pub state: FileState,
    /// Where it was.
    pub path: PathBuf,
    /// A sentence: what was done, or why not.
    #[serde(default)]
    pub message: String,
    /// Its size before, bytes.
    #[serde(default)]
    pub size_before: i64,
    /// The new file's size, bytes; 0 if there is none.
    #[serde(default)]
    pub size_after: i64,
    /// The new file.
    #[serde(default)]
    pub made: Option<PathBuf>,
    /// What putting the original back needs, while it is kept.
    #[serde(default)]
    pub kept: Option<Record>,
    /// What was decided.
    #[serde(default)]
    pub plan: Option<Plan>,
}

fn pending() -> FileState {
    FileState::Pending
}

impl ConvertedFile {
    fn new(item: i64, part: usize, path: PathBuf) -> ConvertedFile {
        ConvertedFile {
            id: 0,
            run: 0,
            item,
            part: i64::try_from(part).unwrap_or(0),
            state: FileState::Pending,
            path,
            message: String::new(),
            size_before: 0,
            size_after: 0,
            made: None,
            kept: None,
            plan: None,
        }
    }

    /// The converted copy that waits beside its original, when this file has one.
    pub fn copy(&self) -> Option<&Path> {
        let made = self.made.as_deref().filter(|_| self.state == FileState::Done && self.kept.is_none())?;
        let name = made.file_name()?.to_string_lossy().to_ascii_lowercase();
        name.contains(CONVERTED_INFIX).then_some(made)
    }

    /// The bytes waiting for a decision: a kept original's, or a copy's.
    pub fn left_bytes(&self) -> i64 {
        match (&self.kept, self.copy()) {
            (Some(_), _) => self.size_before,
            (None, Some(_)) => self.size_after,
            (None, None) => 0,
        }
    }

    fn leftover(&self) -> bool {
        self.kept.is_some() || self.copy().is_some()
    }

    fn take(&mut self, o: &FileOutcome) {
        self.state = o.state;
        self.message.clone_from(&o.message);
        self.size_before = o.size_before;
        self.size_after = if o.state == FileState::Done { o.size_after } else { 0 };
        self.made.clone_from(&o.made);
        self.kept.clone_from(&o.record);
        self.plan.clone_from(&o.plan);
    }

    fn read(r: &Row<'_>) -> wms_db::rusqlite::Result<ConvertedFile> {
        let (word, facts): (String, String) = (r.get(4)?, r.get(5)?);
        let mut f: ConvertedFile =
            serde_json::from_str(&facts).unwrap_or_else(|_| ConvertedFile::new(0, 0, PathBuf::new()));
        f.id = r.get(0)?;
        f.run = r.get(1)?;
        f.item = r.get(2)?;
        f.part = r.get(3)?;
        f.state = FileState::ALL.into_iter().find(|s| s.as_str() == word).unwrap_or(FileState::Pending);
        Ok(f)
    }
}

const FILE: &str = "f.id, f.run_id, f.item_id, f.part, f.state, f.facts";

fn is_disc(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    matches!(ext.as_str(), "iso" | "img" | "ifo" | "bdmv" | "mpls") || path.is_dir()
}

/// Whether a file is inside the library's folders once links are followed: a link to somewhere else is never written
/// through.
fn inside(path: &Path, roots: &[PathBuf]) -> bool {
    // A file that has gone is told as that by the engine.
    let Ok(real) = std::fs::canonicalize(path) else { return true };
    roots.iter().filter_map(|r| std::fs::canonicalize(r).ok()).any(|r| real.starts_with(r))
}

fn left_alone(path: &Path, roots: &[PathBuf]) -> Option<&'static str> {
    if is_disc(path) {
        Some(DISC)
    } else if !inside(path, roots) {
        Some(OUTSIDE)
    } else {
        None
    }
}

/// Why none of a title's files is converted: what [`left_alone`] says of any of them.
fn title_left_alone(paths: &[PathBuf], roots: &[PathBuf]) -> Option<String> {
    let why = paths.iter().find_map(|p| left_alone(p, roots))?;
    Some(if paths.len() > 1 { left_together(why) } else { why.into() })
}

fn refuse(e: wms_play::convert::Error) -> Error {
    Error::Conflict(e.to_string())
}

fn cut_off() -> Error {
    Error::Conflict("It was cut off.".into())
}

fn changed_at(path: &Path) -> Option<(i64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((i64::try_from(meta.len()).unwrap_or(i64::MAX), i64::try_from(mtime.as_secs()).unwrap_or(0)))
}

fn doing(phase: Phase) -> &'static str {
    match phase {
        Phase::Preparing => "Looking at",
        Phase::Held => "Waiting to go on with",
        Phase::Converting => "Converting",
        Phase::Checking => "Checking",
        Phase::Waiting => "Waiting until nobody plays",
        Phase::Swapping => "Putting in place",
    }
}

impl Library {
    // ------------------------------------------------------------------------------------------ what there is

    /// The titles of a library with a file, by name: those whose name has `find` in it, at most `limit`.
    pub async fn convert_items(&self, library: i64, find: &str, limit: usize) -> Result<Vec<ConvertItem>, Error> {
        let find = find.trim().to_lowercase();
        self.db
            .read(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT i.id, i.title, i.kind, f.path, s.title, p.number, i.number
                     FROM items i JOIN media_files f ON f.item_id = i.id AND f.missing = 0
                     LEFT JOIN items p ON p.id = i.parent_id AND i.kind = 'episode'
                     LEFT JOIN items s ON s.id = p.parent_id
                     WHERE i.library_id = ?1 AND i.missing = 0
                     ORDER BY COALESCE(s.sort_title, i.sort_title), p.number, i.number, i.id, f.part",
                )?;
                let mut rows = st.query([library])?;
                let mut out: Vec<ConvertItem> = Vec::new();
                while let Some(r) = rows.next()? {
                    let (id, path): (i64, String) = (r.get(0)?, r.get(3)?);
                    if let Some(last) = out.last_mut().filter(|l| l.id == id) {
                        last.paths.push(path.into());
                        continue;
                    }
                    let title: String = r.get(1)?;
                    let title = match (
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<i64>>(5)?,
                        r.get::<_, Option<i64>>(6)?,
                    ) {
                        (Some(show), Some(season), Some(n)) => format!("{show} S{season:02}E{n:02} {title}"),
                        (Some(show), ..) => format!("{show} {title}"),
                        _ => title,
                    };
                    if !find.is_empty() && !title.to_lowercase().contains(&find) {
                        continue;
                    }
                    if out.len() == limit {
                        break;
                    }
                    out.push(ConvertItem { id, title, kind: r.get(2)?, paths: vec![path.into()] });
                }
                Ok::<_, Error>(out)
            })
            .await
    }

    async fn convert_item(&self, library: i64, item: i64) -> Result<ConvertItem, Error> {
        let all = self.convert_items(library, "", usize::MAX).await?;
        all.into_iter().find(|i| i.id == item).ok_or(Error::NotFound)
    }

    async fn convert_roots(&self, library: i64) -> Result<Vec<PathBuf>, Error> {
        self.db
            .read(move |c| {
                let mut st = c.prepare_cached("SELECT path FROM library_folders WHERE library_id = ?1")?;
                let rows = st.query_map([library], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// How a library stands with converting. `Invalid` for a kind that holds no video files to convert.
    pub async fn convert_standing(&self, library: i64, save_metadata: bool) -> Result<ConvertBlock, Error> {
        let (kind, read_only) = self.auto_library(library).await?;
        if !convertible_kind(&kind) {
            return Err(Error::invalid("library", NO_KIND));
        }
        let (settings, rule) = (self.convert_settings().await?, self.convert_rule(library).await?);
        let items = self
            .db
            .read(move |c| {
                Ok::<_, Error>(c.query_row(
                    "SELECT COUNT(DISTINCT i.id) FROM items i JOIN media_files f ON f.item_id = i.id AND f.missing = 0
                     WHERE i.library_id = ?1 AND i.missing = 0",
                    [library],
                    |r| r.get(0),
                )?)
            })
            .await?;
        let blocked = auto::blocked(&kind, read_only, &settings, &rule, save_metadata);
        Ok(ConvertBlock { items, read_only, rule, blocked })
    }

    // ------------------------------------------------------------------------------------------ one file

    /// What a recipe would do to each file of a title, reading only (LIB2-095).
    pub async fn convert_look(
        &self,
        engine: &Engine,
        library: i64,
        item: i64,
        policy: &Policy,
        sidecars: bool,
    ) -> Result<(ConvertItem, Vec<ConvertLook>), Error> {
        let item = self.convert_item(library, item).await?;
        let roots = self.convert_roots(library).await?;
        engine.set_settings(self.convert_settings().await?);
        let env = engine.env(sidecars).await;
        let refused = |why: String| item.paths.iter().map(|_| (0.0, Plan::refuse(why.clone()))).collect::<Vec<_>>();
        let plans = match title_left_alone(&item.paths, &roots) {
            Some(why) => refused(why),
            None => match engine.plan_title(&item.paths, policy, &env).await {
                Ok(planned) => planned.into_iter().map(|p| (p.source.duration, p.plan)).collect(),
                Err(wms_play::convert::Error::Refused(why)) => refused(why),
                Err(e) => return Err(refuse(e)),
            },
        };
        let looks = item.paths.iter().zip(plans).map(|(path, (duration, plan))| {
            let size = changed_at(path).map_or(0, |(size, _)| size);
            ConvertLook { path: path.clone(), size, duration, plan }
        });
        let looks = looks.collect();
        Ok((item, looks))
    }

    /// Really converts a short stretch of a title's first file into `work`, a folder of the server's own, and measures it
    /// (LIB2-105). One at a time.
    #[allow(clippy::too_many_arguments)]
    pub async fn convert_try(
        &self,
        engine: &Engine,
        hooks: &ConvertHooks,
        library: i64,
        item: i64,
        policy: &Policy,
        sidecars: bool,
        work: &Path,
    ) -> Result<Sample, Error> {
        let item = self.convert_item(library, item).await?;
        let path = item.paths.first().ok_or(Error::NotFound)?;
        if let Some(why) = title_left_alone(&item.paths, &self.convert_roots(library).await?) {
            return Err(Error::Conflict(why));
        }
        engine.set_settings(self.convert_settings().await?);
        let _one = hooks.trying.lock().await;
        let tried = engine.sample(&item.paths, policy, sidecars, work, &RunControl::new()).await;
        hooks.finished_with(path);
        tried.map_err(refuse)
    }

    // ------------------------------------------------------------------------------------------ a run

    /// Writes down a run that is about to start, with its files waiting. `Conflict` when the library can't be converted
    /// now, with the reason in a sentence; a dry run only needs a library of video files.
    pub async fn convert_begin(&self, ask: RunAsk, save_metadata: bool) -> Result<RunRecord, Error> {
        let library = ask.library;
        let standing = self.convert_standing(library, save_metadata).await?;
        if !ask.dry {
            if let Some(why) = standing.blocked {
                return Err(Error::Conflict(why.into()));
            }
            if self.transcode_runs(library).await?.iter().any(|r| !r.dry && !r.state.is_finished()) {
                return Err(Error::Conflict("This library is being converted already.".into()));
            }
        }
        let mut items = self.convert_items(library, "", usize::MAX).await?;
        if !ask.items.is_empty() {
            let wanted: std::collections::HashSet<i64> = ask.items.iter().copied().collect();
            items.retain(|i| wanted.contains(&i.id));
            if items.is_empty() {
                return Err(Error::NotFound);
            }
        }
        let roots = self.convert_roots(library).await?;
        let files: Vec<ConvertedFile> = tokio::task::spawn_blocking(move || {
            let mut files = Vec::new();
            for item in items {
                let why = title_left_alone(&item.paths, &roots);
                for (n, path) in item.paths.into_iter().enumerate() {
                    let mut f = ConvertedFile::new(item.id, n, path);
                    if let Some(why) = &why {
                        f.state = FileState::Refused;
                        f.message.clone_from(why);
                        f.size_before = changed_at(&f.path).map_or(0, |(size, _)| size);
                        f.plan = Some(Plan::refuse(why.clone()));
                    }
                    files.push(f);
                }
            }
            files
        })
        .await
        .map_err(|_| cut_off())?;
        let mut run = RunRecord {
            id: 0,
            library_id: library,
            dry: ask.dry,
            auto: ask.auto,
            policy: ask.policy,
            output: ask.output,
            state: RunState::Queued,
            by: ask.by,
            created_at: now(),
            finished_at: None,
            summary: Summary { files: u32::try_from(files.len()).unwrap_or(u32::MAX), ..Summary::default() },
        };
        run.id = self.transcode_run_keep(&run).await?;
        let id = run.id;
        self.db
            .write(move |tx| {
                let mut st = tx.prepare(
                    "INSERT INTO convert_files (run_id, item_id, part, state, leftover, facts) VALUES (?1, ?2, ?3, ?4, 0, ?5)",
                )?;
                for f in files {
                    let facts = serde_json::to_string(&f).map_err(|e| Error::invalid("file", e.to_string()))?;
                    st.execute(params![id, f.item, f.part, f.state.as_str(), facts])?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        Ok(run)
    }

    /// Carries out a run that was begun: each file through the engine, what came of it kept as it comes, and the
    /// library's records following the files that were swapped. `told` hears how far it is about once a second, and may
    /// cancel through the control it was made with.
    pub async fn convert_go(
        &self,
        engine: &Arc<Engine>,
        hooks: &ConvertHooks,
        mut run: RunRecord,
        control: RunControl,
        told: impl Fn(RunNews),
    ) -> Result<RunRecord, Error> {
        let went = self.convert_went(engine, hooks, &mut run, control, told).await;
        run.finished_at = Some(now());
        if went.is_err() {
            run.state = RunState::Failed;
        }
        self.transcode_run_set(&run).await?;
        went.map(|()| run)
    }

    async fn convert_went(
        &self,
        engine: &Arc<Engine>,
        hooks: &ConvertHooks,
        run: &mut RunRecord,
        control: RunControl,
        told: impl Fn(RunNews),
    ) -> Result<(), Error> {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        // A run that only looks doesn't wait for one that converts.
        let _turn = if run.dry {
            None
        } else {
            let turn = hooks.turn.lock();
            tokio::pin!(turn);
            loop {
                tokio::select! {
                    turn = &mut turn => break Some(turn),
                    _ = tick.tick() => told(RunNews { done: 0, total: 0, detail: "Waiting for its turn".into() }),
                }
                if control.is_cancelled() {
                    run.state = RunState::Cancelled;
                    return Ok(());
                }
            }
        };
        let settings: Settings = self.convert_settings().await?;
        engine.set_settings(settings);
        let all = self.convert_files_all(run.id).await?;
        let refused: Vec<i64> = all.iter().filter(|f| f.state == FileState::Refused).map(|f| f.size_before).collect();
        let mut files: Vec<ConvertedFile> = all.into_iter().filter(|f| f.state == FileState::Pending).collect();
        run.state = RunState::Running;
        self.transcode_run_set(run).await?;
        let save = self.core.settings().await.map(|s| s.save_metadata).unwrap_or(false);
        let sidecars = save || self.convert_rule(run.library_id).await?.allow_writes;
        let paths: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
        let request = RunRequest {
            // The parts of a title are one after the other.
            titles: files
                .chunk_by(|a, b| a.item == b.item)
                .map(|t| t.iter().map(|f| f.path.clone()).collect())
                .collect(),
            policy: run.policy.clone(),
            output: run.output,
            dry: run.dry,
            auto: run.auto,
            sidecars,
        };
        let total = files.len();
        let mut finished = vec![false; total];
        let (tell, mut came) = tokio::sync::mpsc::unbounded_channel();
        let work = engine.run_telling(request, control, move |i, o| {
            let _ = tell.send((i, o.clone()));
        });
        tokio::pin!(work);
        let report = loop {
            let ended = tokio::select! {
                Some((i, o)) = came.recv() => {
                    self.convert_came(hooks, run, &mut files, &mut finished, i, &o).await;
                    None
                }
                _ = tick.tick() => {
                    let live = hooks.working_on(&paths);
                    for (i, ..) in live.iter().filter(|(i, ..)| !finished[*i]) {
                        if files[*i].state != FileState::Running {
                            files[*i].state = FileState::Running;
                            self.convert_file_put(&files[*i]).await;
                        }
                    }
                    let done = finished.iter().filter(|f| **f).count();
                    let busy = live.iter().find(|(_, phase, _)| *phase == Phase::Converting).or(live.first());
                    let detail = busy.map_or_else(String::new, |(i, phase, pct)| {
                        let name = paths[*i].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        match phase {
                            Phase::Converting => format!("Converting {name}: {pct:.0}%"),
                            other => format!("{} {name}", doing(*other)),
                        }
                    });
                    told(RunNews { done, total, detail });
                    None
                }
                report = &mut work => Some(report),
            };
            if let Some(report) = ended {
                break report;
            }
        };
        while let Ok((i, o)) = came.try_recv() {
            self.convert_came(hooks, run, &mut files, &mut finished, i, &o).await;
        }
        run.summary = report.summary;
        // The files that were left alone before the engine saw them count too.
        for size in refused {
            run.summary.files += 1;
            run.summary.refuse += 1;
            run.summary.bytes_before += size;
            run.summary.est_bytes += size;
        }
        run.state = report.state;
        Ok(())
    }

    /// Keeps what came of a file. A record that can't be written is told in the log: the conversion itself goes on.
    async fn convert_came(
        &self,
        hooks: &ConvertHooks,
        run: &RunRecord,
        files: &mut [ConvertedFile],
        finished: &mut [bool],
        i: usize,
        o: &FileOutcome,
    ) {
        hooks.finished_with(&o.path);
        finished[i] = true;
        files[i].take(o);
        self.convert_file_put(&files[i]).await;
        for (old, new) in hooks.take_replaced() {
            if let Err(error) = self.convert_follow(&old, &new).await {
                tracing::warn!(%error, "the library couldn't follow a converted file; the next scan will");
            }
        }
        if run.auto
            && let Err(error) = self.convert_memo(run, o).await
        {
            tracing::warn!(%error, "what a conversion came to couldn't be remembered");
        }
    }

    /// What an automatic run did to a file, so that it isn't taken up again until it changes (LIB2-109).
    async fn convert_memo(&self, run: &RunRecord, o: &FileOutcome) -> Result<(), Error> {
        let cancelled = o.state == FileState::Failed && o.message.contains("cancelled");
        if let Some((size, mtime)) = o.seen
            && let Some(word) = auto::outcome_to_remember(&[(o.state, o.no_room)], cancelled)
        {
            self.convert_memo_remember(&o.path, &run.policy, size, mtime, word).await?;
        }
        // The file that took its place is the recipe's own work: it isn't looked at again.
        if let (FileState::Done, Some(made)) = (o.state, o.made.as_deref())
            && let Some((size, mtime)) = changed_at(made)
        {
            self.convert_memo_remember(made, &run.policy, size, mtime, "done").await?;
        }
        Ok(())
    }

    /// The library's record of a file follows it to its new name, and is read again by the next scan.
    async fn convert_follow(&self, old: &Path, new: &Path) -> Result<(), Error> {
        let size = changed_at(new).map_or(0, |(size, _)| size);
        let (old, new) = (old.to_string_lossy().into_owned(), new.to_string_lossy().into_owned());
        self.db
            .write(move |tx| {
                let item: Option<i64> =
                    tx.query_row("SELECT item_id FROM media_files WHERE path = ?1", [&old], |r| r.get(0)).optional()?;
                let Some(item) = item else { return Ok(()) };
                if old != new {
                    // A scan that saw the new name first took it for a new title.
                    tx.execute(
                        "DELETE FROM items WHERE id <> ?2 AND id IN (SELECT item_id FROM media_files WHERE path = ?1)
                           AND (SELECT COUNT(*) FROM media_files m WHERE m.item_id = items.id) = 1",
                        params![new, item],
                    )?;
                    tx.execute("DELETE FROM media_files WHERE path = ?1", [&new])?;
                }
                // A film's key is its file.
                tx.execute("UPDATE items SET key = ?2 WHERE id = ?3 AND key = ?1", params![old, new, item])?;
                tx.execute(
                    "UPDATE media_files SET path = ?2, size = ?3, read_at = 0 WHERE path = ?1",
                    params![old, new, size],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    async fn convert_file_put(&self, f: &ConvertedFile) {
        let (id, state, leftover) = (f.id, f.state.as_str(), f.leftover());
        let put = match serde_json::to_string(f) {
            Ok(facts) => {
                self.db
                    .write(move |tx| {
                        tx.execute(
                            "UPDATE convert_files SET state = ?2, leftover = ?3, facts = ?4 WHERE id = ?1",
                            params![id, state, leftover, facts],
                        )?;
                        Ok::<_, Error>(())
                    })
                    .await
            }
            Err(e) => Err(Error::invalid("file", e.to_string())),
        };
        if let Err(error) = put {
            tracing::warn!(%error, file = id, "what came of a converted file couldn't be kept");
        }
    }

    // ------------------------------------------------------------------------------------------ what was done

    /// The newest runs, of one library or of all.
    pub async fn convert_runs_newest(&self, library: Option<i64>, limit: u32) -> Result<Vec<RunRecord>, Error> {
        self.db
            .read(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT record FROM convert_runs WHERE kind = 'transcode' AND (?1 IS NULL OR library_id = ?1)
                     ORDER BY id DESC LIMIT ?2",
                )?;
                let rows = st.query_map(params![library, limit], |r| r.get::<_, String>(0))?;
                let mut out = Vec::new();
                for json in rows {
                    out.extend(serde_json::from_str::<RunRecord>(&json?).ok());
                }
                Ok::<_, Error>(out)
            })
            .await
    }

    /// One run.
    pub async fn convert_run(&self, id: i64) -> Result<RunRecord, Error> {
        let json: Option<String> = self
            .db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row("SELECT record FROM convert_runs WHERE id = ?1 AND kind = 'transcode'", [id], |r| {
                        r.get(0)
                    })
                    .optional()?,
                )
            })
            .await?;
        json.and_then(|j| serde_json::from_str(&j).ok()).ok_or(Error::NotFound)
    }

    pub(crate) async fn convert_run_forget(&self, id: i64) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.execute("DELETE FROM convert_runs WHERE id = ?1", [id])?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// The titles a run didn't finish: those with a file still waiting, stopped, failed or put off. All of them, for a run
    /// that only looked.
    pub async fn convert_unfinished(&self, run: &RunRecord) -> Result<Vec<i64>, Error> {
        let (id, dry) = (run.id, run.dry);
        self.db
            .read(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT DISTINCT item_id FROM convert_files WHERE run_id = ?1
                       AND (?2 OR state IN ('pending', 'running', 'failed', 'postponed', 'changed')) ORDER BY item_id",
                )?;
                Ok::<_, Error>(st.query_map(params![id, dry], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    async fn convert_files_all(&self, run: i64) -> Result<Vec<ConvertedFile>, Error> {
        self.db
            .read(move |c| {
                let mut st =
                    c.prepare_cached(&format!("SELECT {FILE} FROM convert_files f WHERE f.run_id = ?1 ORDER BY f.id"))?;
                Ok::<_, Error>(st.query_map([run], ConvertedFile::read)?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The files of a run, those being worked on first, then those that failed; and how many there are. `state` keeps
    /// to one state.
    pub async fn convert_files(
        &self,
        run: i64,
        state: Option<FileState>,
        limit: u32,
        offset: u32,
    ) -> Result<(Vec<ConvertedFile>, i64), Error> {
        self.convert_run(run).await?;
        let state = state.map(FileState::as_str);
        self.db
            .read(move |c| {
                let total = c.query_row(
                    "SELECT COUNT(*) FROM convert_files WHERE run_id = ?1 AND (?2 IS NULL OR state = ?2)",
                    params![run, state],
                    |r| r.get(0),
                )?;
                let mut st = c.prepare_cached(&format!(
                    "SELECT {FILE} FROM convert_files f WHERE f.run_id = ?1 AND (?2 IS NULL OR f.state = ?2)
                     ORDER BY CASE f.state WHEN 'running' THEN 0 WHEN 'failed' THEN 1 ELSE 2 END, f.id
                     LIMIT ?3 OFFSET ?4"
                ))?;
                let rows = st.query_map(params![run, state, limit, offset], ConvertedFile::read)?;
                Ok::<_, Error>((rows.collect::<Result<_, _>>()?, total))
            })
            .await
    }

    /// The originals that were kept and the copies that wait beside theirs, newest first, and the bytes of all of them.
    pub async fn convert_leftovers(
        &self,
        library: Option<i64>,
        limit: usize,
    ) -> Result<(Vec<ConvertedFile>, i64), Error> {
        let mut files: Vec<ConvertedFile> = self
            .db
            .read(move |c| {
                let mut st = c.prepare_cached(&format!(
                    "SELECT {FILE} FROM convert_files f JOIN convert_runs r ON r.id = f.run_id
                     WHERE f.leftover = 1 AND (?1 IS NULL OR r.library_id = ?1) ORDER BY f.id DESC"
                ))?;
                Ok::<_, Error>(st.query_map([library], ConvertedFile::read)?.collect::<Result<_, _>>()?)
            })
            .await?;
        let bytes = files.iter().map(ConvertedFile::left_bytes).sum();
        files.truncate(limit);
        Ok((files, bytes))
    }

    /// The parts of the title a file belongs to, in the same run: a split film is dealt with as a whole.
    async fn convert_parts(&self, file: i64) -> Result<Vec<ConvertedFile>, Error> {
        let parts: Vec<ConvertedFile> = self
            .db
            .read(move |c| {
                let mut st = c.prepare_cached(&format!(
                    "SELECT {FILE} FROM convert_files f JOIN convert_files one ON one.id = ?1
                     WHERE f.run_id = one.run_id AND f.item_id = one.item_id ORDER BY f.part"
                ))?;
                Ok::<_, Error>(st.query_map([file], ConvertedFile::read)?.collect::<Result<_, _>>()?)
            })
            .await?;
        if parts.is_empty() { Err(Error::NotFound) } else { Ok(parts) }
    }

    /// Puts the original of a converted file back (LIB2-117), with the other parts of a split film. Automatic conversion
    /// leaves it alone from then on.
    pub async fn convert_undo(&self, engine: &Arc<Engine>, hooks: &ConvertHooks, file: i64) -> Result<(), Error> {
        let parts: Vec<ConvertedFile> =
            self.convert_parts(file).await?.into_iter().filter(|f| f.kept.is_some()).collect();
        let Some(first) = parts.first() else {
            return Err(Error::Conflict("There's no kept original to put back.".into()));
        };
        let library = self.convert_run(first.run).await?.library_id;
        let policy = self.convert_rule(library).await?.policy;
        for mut f in parts {
            let Some(record) = f.kept.take() else { continue };
            let (engine, rec) = (Arc::clone(engine), record.clone());
            tokio::task::spawn_blocking(move || engine.undo(&rec)).await.map_err(|_| cut_off())?.map_err(refuse)?;
            f.state = FileState::Undone;
            f.message = "The original was put back.".into();
            f.made = None;
            f.size_after = 0;
            self.convert_file_put(&f).await;
            hooks.take_replaced();
            self.convert_follow(&record.made, &record.was).await?;
            if let Some((size, mtime)) = changed_at(&record.was) {
                self.convert_memo_remember(&record.was, &policy, size, mtime, "undone").await?;
            }
        }
        Ok(())
    }

    /// Makes the converted copy beside an original the library's file (LIB2-117); the original is kept, so this can be
    /// undone too.
    pub async fn convert_use_copy(&self, engine: &Arc<Engine>, hooks: &ConvertHooks, file: i64) -> Result<(), Error> {
        let mut any = false;
        for mut f in self.convert_parts(file).await? {
            let Some(copy) = f.copy().map(Path::to_path_buf) else { continue };
            any = true;
            let (engine, original, size) = (Arc::clone(engine), f.path.clone(), f.size_before);
            let ext = copy.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
            let record = tokio::task::spawn_blocking(move || engine.use_copy(&original, &copy, &ext, size))
                .await
                .map_err(|_| cut_off())?
                .map_err(refuse)?;
            hooks.take_replaced();
            self.convert_follow(&f.path, &record.made).await?;
            f.made = Some(record.made.clone());
            f.kept = Some(record);
            self.convert_file_put(&f).await;
        }
        if any { Ok(()) } else { Err(Error::Conflict("There's no converted copy to use.".into())) }
    }

    /// Deletes what a conversion left over (LIB2-117): the original it kept, or the copy waiting beside its original.
    pub async fn convert_delete_leftover(&self, engine: &Arc<Engine>, file: i64) -> Result<(), Error> {
        let mut any = false;
        for mut f in self.convert_parts(file).await? {
            if let Some(record) = f.kept.take() {
                let engine = Arc::clone(engine);
                tokio::task::spawn_blocking(move || engine.delete_leftover(&record))
                    .await
                    .map_err(|_| cut_off())?
                    .map_err(refuse)?;
            } else if let Some(copy) = f.copy().map(Path::to_path_buf) {
                match std::fs::remove_file(&copy) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(Error::Conflict("That file couldn't be deleted. It may be in use.".into()));
                    }
                    _ => f.made = None,
                }
            } else {
                continue;
            }
            any = true;
            self.convert_file_put(&f).await;
        }
        if any { Ok(()) } else { Err(Error::Conflict("There's nothing left over from this conversion.".into())) }
    }
}
