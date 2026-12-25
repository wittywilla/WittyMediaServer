// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The queue of special features to download. Only the source's names for a file are kept; where it is and whether it
//! is free are asked of the source again when its turn comes. The transfer itself is the server's (`wms-http`); this
//! keeps the queue, and the finished file.

use std::{
    fs,
    path::{Path, PathBuf},
};

use wms_core::Viewer;
use wms_db::rusqlite::{OptionalExtension, Row, params};
use wms_media::MediaInfo;

use crate::specials::{Provenance, clean_title, only_admins, special_kind, taking};
use crate::{Error, Library, now};

/// The most entries the queue holds, finished ones included.
pub const MOST_QUEUED: i64 = 200;

/// A file a person wants downloaded.
#[derive(Debug, Clone)]
pub struct NewDownload {
    /// What it belongs to.
    pub on: i64,
    /// The source's word.
    pub source: String,
    /// The source's name for it.
    pub r#ref: String,
    /// The file in it.
    pub file: String,
    /// Its title.
    pub title: String,
    /// Its kind of bonus feature.
    pub kind: String,
    /// Its size, when the source says it.
    pub size: Option<i64>,
    /// The server asked for it by itself, for a library that has that turned on.
    pub automatic: bool,
}

/// An entry of the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialDownload {
    /// Its number.
    pub id: i64,
    /// What it belongs to.
    pub on: i64,
    /// That title's name.
    pub on_title: String,
    /// Who asked for it.
    pub by: i64,
    /// The source's word.
    pub source: String,
    /// The source's name for it.
    pub r#ref: String,
    /// The file in it.
    pub file: String,
    /// Its title.
    pub title: String,
    /// Its kind of bonus feature.
    pub kind: String,
    /// `waiting`, `running`, `paused`, `failed` or `done`.
    pub state: String,
    /// How many bytes have arrived.
    pub got: i64,
    /// How many there are, when known.
    pub size: Option<i64>,
    /// What the source said of the file's version, to carry on only with the same one.
    pub mark: String,
    /// Why it failed, in words.
    pub error: String,
}

const SELECT: &str = "SELECT d.id, d.item_id, i.title, d.account_id, d.source, d.ref, d.file, d.title, d.kind, d.state,
    d.got, d.size, d.mark, d.error FROM special_downloads d JOIN items i ON i.id = d.item_id";

fn read(r: &Row<'_>) -> wms_db::rusqlite::Result<SpecialDownload> {
    Ok(SpecialDownload {
        id: r.get(0)?,
        on: r.get(1)?,
        on_title: r.get(2)?,
        by: r.get(3)?,
        source: r.get(4)?,
        r#ref: r.get(5)?,
        file: r.get(6)?,
        title: r.get(7)?,
        kind: r.get(8)?,
        state: r.get(9)?,
        got: r.get(10)?,
        size: r.get(11)?,
        mark: r.get(12)?,
        error: r.get(13)?,
    })
}

impl Library {
    /// Puts a file at the end of the queue.
    pub async fn queue_special_download(&self, viewer: &Viewer, new: NewDownload) -> Result<i64, Error> {
        only_admins(viewer)?;
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let (library, _) = taking(tx, &viewer, new.on)?;
                // Turned off while it was being searched: nothing more is taken.
                if new.automatic && !crate::special_auto::is_on(tx, library)? {
                    return Err(Error::Conflict("That is turned off for this library.".into()));
                }
                let twice = "SELECT EXISTS (SELECT 1 FROM special_downloads WHERE item_id = ?1 AND source = ?2
                    AND ref = ?3 AND file = ?4 AND (state != 'done'
                    OR EXISTS (SELECT 1 FROM item_links l WHERE l.item_id = special_id)))";
                if tx.query_row(twice, params![new.on, new.source, new.r#ref, new.file], |r| r.get(0))? {
                    return Err(Error::Conflict("That one is in the list of downloads already.".into()));
                }
                let held: i64 = tx.query_row("SELECT count(*) FROM special_downloads", [], |r| r.get(0))?;
                if held >= MOST_QUEUED {
                    return Err(Error::Conflict("The list of downloads is full. Take some out first.".into()));
                }
                tx.execute(
                    "INSERT INTO special_downloads
                       (item_id, account_id, source, ref, file, title, kind, size, created_at, automatic)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        new.on,
                        viewer.account.id,
                        new.source,
                        new.r#ref,
                        new.file,
                        clean_title(&new.title),
                        special_kind(&new.kind),
                        new.size,
                        now(),
                        new.automatic
                    ],
                )?;
                Ok(tx.last_insert_rowid())
            })
            .await
    }

    /// The queue, oldest first.
    pub async fn special_downloads(&self, viewer: &Viewer) -> Result<Vec<SpecialDownload>, Error> {
        only_admins(viewer)?;
        self.db
            .read(|c| {
                let mut q = c.prepare_cached(&format!("{SELECT} ORDER BY d.id"))?;
                let found = q.query_map([], read)?;
                Ok::<_, Error>(found.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// One entry, while it is in the queue.
    pub async fn special_download(&self, id: i64) -> Result<Option<SpecialDownload>, Error> {
        self.db.read(move |c| Ok(c.query_row(&format!("{SELECT} WHERE d.id = ?1"), [id], read).optional()?)).await
    }

    /// Pauses, resumes or retries an entry: `pause`, `resume` or `retry`.
    pub async fn steer_special_download(&self, viewer: &Viewer, id: i64, action: &str) -> Result<(), Error> {
        only_admins(viewer)?;
        let (from, to) = match action {
            "pause" => ("'waiting', 'running'", "paused"),
            "resume" => ("'paused'", "waiting"),
            "retry" => ("'failed'", "waiting"),
            _ => return Err(Error::invalid("action", "That isn't known.")),
        };
        self.db
            .write(move |tx| {
                let sql =
                    format!("UPDATE special_downloads SET state = ?2, error = '' WHERE id = ?1 AND state IN ({from})");
                if tx.execute(&sql, params![id, to])? > 0 {
                    return Ok(());
                }
                let there = "SELECT EXISTS (SELECT 1 FROM special_downloads WHERE id = ?1)";
                match tx.query_row(there, [id], |r| r.get::<_, bool>(0))? {
                    true => Err(Error::Conflict("That can't be done to it now.".into())),
                    false => Err(Error::NotFound),
                }
            })
            .await
    }

    /// Takes an entry out of the queue. A finished special feature stays where it is.
    pub async fn remove_special_download(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        only_admins(viewer)?;
        self.db
            .write(move |tx| match tx.execute("DELETE FROM special_downloads WHERE id = ?1", [id])? {
                0 => Err(Error::NotFound),
                _ => Ok(()),
            })
            .await
    }

    /// Puts back in line what a stop of the server cut short.
    pub async fn restart_special_downloads(&self) -> Result<(), Error> {
        self.db
            .write(|tx| {
                tx.execute("UPDATE special_downloads SET state = 'waiting' WHERE state = 'running'", [])?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Takes the next one that waits, and marks it as running.
    pub async fn next_special_download(&self) -> Result<Option<SpecialDownload>, Error> {
        self.db
            .write(|tx| {
                let sql = format!("{SELECT} WHERE d.state = 'waiting' ORDER BY d.id LIMIT 1");
                let found = tx.query_row(&sql, [], read).optional()?;
                if let Some(next) = &found {
                    tx.execute("UPDATE special_downloads SET state = 'running' WHERE id = ?1", [next.id])?;
                }
                Ok::<_, Error>(found)
            })
            .await
    }

    /// Says how far a running one is. `false` when it is no longer running.
    pub async fn note_special_download(&self, id: i64, got: i64, size: Option<i64>, mark: &str) -> Result<bool, Error> {
        let mark = mark.to_owned();
        self.db
            .write(move |tx| {
                let noted = tx.execute(
                    "UPDATE special_downloads SET got = ?2, size = ?3, mark = ?4 WHERE id = ?1 AND state = 'running'",
                    params![id, got, size, mark],
                )?;
                Ok::<_, Error>(noted > 0)
            })
            .await
    }

    /// Says why a running one failed.
    pub async fn fail_special_download(&self, id: i64, why: &str) -> Result<(), Error> {
        let why = why.to_owned();
        self.db
            .write(move |tx| {
                let sql =
                    "UPDATE special_downloads SET state = 'failed', error = ?2 WHERE id = ?1 AND state = 'running'";
                tx.execute(sql, params![id, why])?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Keeps a whole download that passed the media check, the way a file added by hand is kept: beside its title, or
    /// in the server's own folder where the library is read-only. `part` is in the server's own folder, and is gone
    /// afterwards. The server chooses the name; `ending` is the source file's.
    #[allow(clippy::too_many_arguments)]
    pub async fn keep_download(
        &self,
        viewer: &Viewer,
        download: &SpecialDownload,
        part: &Path,
        ending: &str,
        from: Provenance,
        probe: MediaInfo,
        free: fn(&Path) -> Option<u64>,
    ) -> Result<i64, Error> {
        only_admins(viewer)?;
        let ending = ending.to_ascii_lowercase();
        if !(1..=8).contains(&ending.len()) || !ending.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::invalid("file", "That isn't a video file."));
        }
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).map_err(|_| Error::Conflict("The server has no random numbers.".into()))?;
        let random: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let kind = special_kind(&download.kind);
        let named: PathBuf = part.with_file_name(format!("{kind}-{random}.{ending}"));
        fs::rename(part, &named).map_err(|_| Error::Conflict("The server can't write the file.".into()))?;
        let kept = self.keep_file(viewer, download, &named, from, probe, free).await;
        if kept.is_err() {
            // Back under its name, so that a retry doesn't fetch it all again.
            let _ = fs::rename(&named, part);
        }
        kept
    }
}
