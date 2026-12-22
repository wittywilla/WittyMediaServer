// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What conversions did, kept across restarts (LIB2-109, LIB2-110, LIB2-120): the newest 20 finished runs of each kind
//! for each library, and what an automatic conversion did to each file.

use std::path::Path;

use wms_db::rusqlite::{OptionalExtension, params};
use wms_play::convert::manager::{KeyChange, Link, ManagerError, validate_link};
use wms_play::convert::state::HISTORY_RUNS;
use wms_play::convert::{Policy, Rule, RunRecord, RunState, Settings};

use crate::convert::ConvertReport;
use crate::{Error, Library, now};

const TRANSCODE: &str = "transcode";
const WITTYINFO: &str = "wittyinfo";

/// A finished `.wittyinfo` conversion as it was kept.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedReport {
    /// The task that ran it.
    pub task: i64,
    /// The libraries it covered.
    pub libraries: Vec<i64>,
    /// When it ended.
    pub at: i64,
    /// What it did.
    pub report: ConvertReport,
}

impl Library {
    async fn keep_run(&self, library: i64, kind: &'static str, finished: bool, record: String) -> Result<i64, Error> {
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO convert_runs (library_id, kind, finished, at, record) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![library, kind, finished, now(), record],
                )?;
                let id = tx.last_insert_rowid();
                // Only finished runs beyond the newest 20 go; one still going is never forgotten.
                tx.execute(
                    "DELETE FROM convert_runs WHERE library_id = ?1 AND kind = ?2 AND finished = 1 AND id NOT IN
                       (SELECT id FROM convert_runs WHERE library_id = ?1 AND kind = ?2 AND finished = 1
                        ORDER BY id DESC LIMIT ?3)
                       AND id NOT IN (SELECT run_id FROM convert_files WHERE leftover = 1)",
                    params![library, kind, HISTORY_RUNS as i64],
                )?;
                Ok::<_, Error>(id)
            })
            .await
    }

    async fn runs_of(&self, library: i64, kind: &'static str) -> Result<Vec<(i64, String)>, Error> {
        self.db
            .read(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT id, record FROM convert_runs WHERE library_id = ?1 AND kind = ?2 ORDER BY id DESC",
                )?;
                Ok::<_, Error>(
                    st.query_map(params![library, kind], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?,
                )
            })
            .await
    }

    /// Keeps a conversion run of a library, newest last in time; the oldest finished ones beyond 20 are forgotten.
    pub async fn transcode_run_keep(&self, run: &RunRecord) -> Result<i64, Error> {
        let json = serde_json::to_string(run).map_err(|e| Error::invalid("run", e.to_string()))?;
        let id = self.keep_run(run.library_id, TRANSCODE, run.state.is_finished(), json).await?;
        // The record carries its own number.
        let mut kept = run.clone();
        kept.id = id;
        self.transcode_run_set(&kept).await?;
        Ok(id)
    }

    /// Replaces a kept run with how it stands now (a run keeps its number): when it ends it counts among the last 20.
    pub async fn transcode_run_set(&self, run: &RunRecord) -> Result<(), Error> {
        let json = serde_json::to_string(run).map_err(|e| Error::invalid("run", e.to_string()))?;
        let (id, library, finished) = (run.id, run.library_id, run.state.is_finished());
        self.db
            .write(move |tx| {
                tx.execute("UPDATE convert_runs SET finished = ?2, record = ?3 WHERE id = ?1", params![id, finished, json])?;
                tx.execute(
                    "DELETE FROM convert_runs WHERE library_id = ?1 AND kind = 'transcode' AND finished = 1 AND id NOT IN
                       (SELECT id FROM convert_runs WHERE library_id = ?1 AND kind = 'transcode' AND finished = 1
                        ORDER BY id DESC LIMIT ?2)
                       AND id NOT IN (SELECT run_id FROM convert_files WHERE leftover = 1)",
                    params![library, HISTORY_RUNS as i64],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// A library's conversion runs, newest first.
    pub async fn transcode_runs(&self, library: i64) -> Result<Vec<RunRecord>, Error> {
        Ok(self
            .runs_of(library, TRANSCODE)
            .await?
            .into_iter()
            .filter_map(|(_, j)| serde_json::from_str(&j).ok())
            .collect())
    }

    /// At a start: runs that were going when the server stopped are marked interrupted, so they show as that and the
    /// next scan or a person starts them again (LIB2-110). Returns how many.
    pub async fn transcode_runs_interrupted(&self) -> Result<usize, Error> {
        self.db
            .write(move |tx| {
                let open: Vec<(i64, String)> = {
                    let mut st =
                        tx.prepare("SELECT id, record FROM convert_runs WHERE kind = 'transcode' AND finished = 0")?;
                    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
                };
                let n = open.len();
                for (id, json) in open {
                    let Ok(mut run) = serde_json::from_str::<RunRecord>(&json) else { continue };
                    run.state = RunState::Interrupted;
                    run.finished_at = Some(now());
                    let json = serde_json::to_string(&run).unwrap_or(json);
                    tx.execute("UPDATE convert_runs SET finished = 1, record = ?2 WHERE id = ?1", params![id, json])?;
                    tx.execute(
                        "UPDATE convert_files SET state = 'pending' WHERE run_id = ?1 AND state = 'running'",
                        [id],
                    )?;
                }
                Ok::<_, Error>(n)
            })
            .await
    }

    /// Keeps what a `.wittyinfo` conversion did, for each library it covered.
    pub async fn convert_report_keep(&self, task: i64, libraries: &[i64], report: &ConvertReport) -> Result<(), Error> {
        let saved = SavedReport { task, libraries: libraries.to_vec(), at: now(), report: report.clone() };
        let json = serde_json::to_string(&saved).map_err(|e| Error::invalid("report", e.to_string()))?;
        for library in libraries {
            self.keep_run(*library, WITTYINFO, true, json.clone()).await?;
        }
        Ok(())
    }

    /// What a `.wittyinfo` conversion did, by its task, when it is still among the last 20 of a library it covered.
    pub async fn convert_report_of(&self, task: i64) -> Result<Option<SavedReport>, Error> {
        let like = format!("{{\"task\":{task},%");
        self.db
            .read(move |c| {
                let json: Option<String> = c
                    .query_row(
                        "SELECT record FROM convert_runs WHERE kind = 'wittyinfo' AND record LIKE ?1 ORDER BY id DESC LIMIT 1",
                        [like],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok::<_, Error>(json.and_then(|j| serde_json::from_str(&j).ok()))
            })
            .await
    }

    /// A library's `.wittyinfo` conversions, newest first.
    pub async fn convert_reports(&self, library: i64) -> Result<Vec<SavedReport>, Error> {
        Ok(self
            .runs_of(library, WITTYINFO)
            .await?
            .into_iter()
            .filter_map(|(_, j)| serde_json::from_str(&j).ok())
            .collect())
    }

    /// What an automatic conversion did to a file when it last looked at it, when the file and the recipe are as they were.
    pub async fn convert_memo_recall(
        &self,
        path: &Path,
        policy: &Policy,
        size: i64,
        mtime: i64,
    ) -> Result<Option<String>, Error> {
        let (path, hash) = (path.to_string_lossy().into_owned(), policy.hash());
        self.db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row(
                        "SELECT outcome FROM convert_memo WHERE path = ?1 AND policy = ?2 AND size = ?3 AND mtime = ?4",
                        params![path, hash, size, mtime],
                        |r| r.get(0),
                    )
                    .optional()?,
                )
            })
            .await
    }

    /// Remembers what an automatic conversion did to a file, in place of what it did before with the same recipe.
    pub async fn convert_memo_remember(
        &self,
        path: &Path,
        policy: &Policy,
        size: i64,
        mtime: i64,
        outcome: &str,
    ) -> Result<(), Error> {
        let (path, hash, outcome) = (path.to_string_lossy().into_owned(), policy.hash(), outcome.to_owned());
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO convert_memo (path, policy, size, mtime, outcome, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT (path, policy) DO UPDATE SET size = ?3, mtime = ?4, outcome = ?5, at = ?6",
                    params![path, hash, size, mtime, outcome, now()],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    async fn config_get(&self, key: String) -> Result<Option<String>, Error> {
        self.db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row("SELECT json FROM convert_config WHERE key = ?1", [key], |r| r.get(0)).optional()?,
                )
            })
            .await
    }

    async fn config_put(&self, key: String, json: String) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO convert_config (key, json) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET json = ?2",
                    params![key, json],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// How conversions run on this server (off until turned on).
    pub async fn convert_settings(&self) -> Result<Settings, Error> {
        Ok(self.config_get("settings".into()).await?.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
    }

    /// Saves the conversion settings, after checking them.
    pub async fn convert_settings_save(&self, settings: Settings) -> Result<Settings, Error> {
        settings.validate().map_err(|e| Error::invalid("settings", e.to_string()))?;
        let json = serde_json::to_string(&settings).map_err(|e| Error::invalid("settings", e.to_string()))?;
        self.config_put("settings".into(), json).await?;
        Ok(settings)
    }

    /// A library's rule: what a person saved, else the safe starting point that never acts by itself.
    pub async fn convert_rule(&self, library: i64) -> Result<Rule, Error> {
        Ok(self
            .config_get(format!("rule:{library}"))
            .await?
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_else(|| Rule::starting_point(library)))
    }

    /// Saves a library's rule, after checking it. Turning automatic runs on starts counting new files from now.
    pub async fn convert_rule_save(&self, mut rule: Rule) -> Result<Rule, Error> {
        rule.policy.validate().map_err(|e| Error::invalid("rule", e.to_string()))?;
        let previous = self
            .config_get(format!("rule:{}", rule.library_id))
            .await?
            .and_then(|j| serde_json::from_str::<Rule>(&j).ok());
        let rule = rule.saved_over(previous.as_ref(), now());
        let json = serde_json::to_string(&rule).map_err(|e| Error::invalid("rule", e.to_string()))?;
        self.config_put(format!("rule:{}", rule.library_id), json).await?;
        Ok(rule)
    }

    /// The connection to a transcode manager, with whether a key is saved (never the key).
    pub async fn manager_link(&self) -> Result<Link, Error> {
        let row: Option<(String, String)> = self
            .db
            .read(|c| {
                Ok::<_, Error>(
                    c.query_row("SELECT link, api_key FROM convert_manager WHERE id = 1", [], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?,
                )
            })
            .await?;
        Ok(match row {
            Some((json, key)) => {
                let mut link: Link = serde_json::from_str(&json).unwrap_or_default();
                link.key_set = !key.is_empty();
                link
            }
            None => Link::default(),
        })
    }

    /// The saved key, for the server's own requests to the saved address. Never sent to a client.
    pub async fn manager_key(&self) -> Result<String, Error> {
        Ok(self
            .db
            .read(|c| {
                Ok::<_, Error>(
                    c.query_row("SELECT api_key FROM convert_manager WHERE id = 1", [], |r| r.get::<_, String>(0))
                        .optional()?,
                )
            })
            .await?
            .unwrap_or_default())
    }

    /// Saves the connection after checking it. A new address clears the old key unless a new one comes with it.
    pub async fn manager_save(&self, link: Link, key: &str, clear: bool) -> Result<Link, Error> {
        let current = self.manager_link().await?;
        let (mut link, change) = validate_link(link, key, clear, &current.url)
            .map_err(|e: ManagerError| Error::invalid("manager", e.to_string()))?;
        let json = serde_json::to_string(&link).map_err(|e| Error::invalid("manager", e.to_string()))?;
        let old = self.manager_key().await?;
        let key = match change {
            KeyChange::Keep => old,
            KeyChange::Clear => String::new(),
            KeyChange::Set(k) => k,
        };
        link.key_set = !key.is_empty();
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO convert_manager (id, link, api_key) VALUES (1, ?1, ?2)
                     ON CONFLICT (id) DO UPDATE SET link = ?1, api_key = ?2",
                    params![json, key],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        Ok(link)
    }

    /// The first file of each of these titles of a library, to send to a transcode manager: its id, its path, and
    /// whether it is a video file (not a disc image).
    pub async fn convert_send_items(&self, library: i64, ids: &[i64]) -> Result<Vec<(i64, String, bool)>, Error> {
        let list = serde_json::to_string(ids).map_err(|e| Error::invalid("items", e.to_string()))?;
        self.db
            .read(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT i.id, f.path FROM items i JOIN media_files f ON f.item_id = i.id AND f.part = 0
                     WHERE i.library_id = ?1 AND i.id IN (SELECT value FROM json_each(?2)) ORDER BY i.id",
                )?;
                let rows =
                    st.query_map(params![library, list], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
                let mut out = Vec::new();
                for row in rows {
                    let (id, path) = row?;
                    let disc = Path::new(&path)
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "iso" | "img" | "ifo" | "bdmv"));
                    out.push((id, path, !disc));
                }
                Ok::<_, Error>(out)
            })
            .await
    }
}
