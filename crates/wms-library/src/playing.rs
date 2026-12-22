// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a title is made of on disk: its files, and the files beside them. The playback routes read these.

use std::path::PathBuf;

use wms_core::Viewer;
use wms_db::rusqlite::params;
use wms_media::MediaInfo;

use crate::{Error, Library, items};

/// One file of a title. A film in two parts has two.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaFile {
    /// Its place among the title's parts, from 0.
    pub part: i64,
    /// Where it is.
    pub path: PathBuf,
    /// Its size in bytes, as the last scan saw it.
    pub size: i64,
    /// What the probe found. None until it has run, or when it couldn't read the file.
    pub info: Option<MediaInfo>,
}

/// A file that belongs to a title but isn't it: a subtitle file, lyrics.
#[derive(Debug, Clone, PartialEq)]
pub struct SideFile {
    /// What it is: subtitle, lyrics.
    pub role: String,
    /// Where it is.
    pub path: PathBuf,
    /// Language, forced, sdh, default, title and format, as the scan wrote them.
    pub facts: serde_json::Value,
}

impl Library {
    /// The files of a title the viewer may see, in part order. Files the scan lost aren't listed.
    pub async fn media_files(&self, viewer: &Viewer, id: i64) -> Result<Vec<MediaFile>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                items::get(c, &viewer, id)?;
                let mut files = c.prepare_cached(
                    "SELECT part, path, size, probe FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part",
                )?;
                let rows = files.query_map([id], |r| {
                    let probe: Option<String> = r.get(3)?;
                    Ok(MediaFile {
                        part: r.get(0)?,
                        path: PathBuf::from(r.get::<_, String>(1)?),
                        size: r.get(2)?,
                        info: probe.and_then(|p| serde_json::from_str(&p).ok()),
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /// The files beside a title that the viewer may see it by.
    pub async fn side_files(&self, viewer: &Viewer, id: i64, role: &str) -> Result<Vec<SideFile>, Error> {
        let (viewer, role) = (viewer.clone(), role.to_owned());
        self.db
            .read(move |c| {
                items::get(c, &viewer, id)?;
                let mut files = c.prepare_cached(
                    "SELECT role, path, facts FROM side_files WHERE item_id = ?1 AND role = ?2 ORDER BY path",
                )?;
                let rows = files.query_map(params![id, role], |r| {
                    let facts: String = r.get(2)?;
                    Ok(SideFile {
                        role: r.get(0)?,
                        path: PathBuf::from(r.get::<_, String>(1)?),
                        facts: serde_json::from_str(&facts).unwrap_or_default(),
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }
}
