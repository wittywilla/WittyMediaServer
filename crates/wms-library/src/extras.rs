// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What goes with a title besides its file: the skip markers of every source merged into one answer (its `.wittyinfo`,
//! what an administrator set, a `.skip.json` or `.edl` beside it, its chapters, what listening found), and the canvas
//! that lies beside the media, with the part of it to loop.

use std::path::{Path, PathBuf};

use wms_db::rusqlite::{OptionalExtension, params};
use wms_scan::markers::{self, Action, Kind, Layer, Marker as Range, Merged, Source};
use wms_scan::music::extras;
use wms_scan::sidecars::pictures;

use crate::{Error, InfoPlayback, Library};

/// The longest name a range someone sets may have, in letters.
const MAX_LABEL: usize = 200;

/// A title's file and the folders of its library.
struct Placed {
    path: PathBuf,
    roots: Vec<String>,
    /// The folder of the show an episode is in.
    show: Option<PathBuf>,
}

fn plain(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

/// Whether a file is inside one of the folders as the disk has them now: a link out of them leads nowhere.
fn inside(p: &Path, roots: &[PathBuf]) -> bool {
    std::fs::canonicalize(p).is_ok_and(|real| roots.iter().any(|r| real.starts_with(r)))
}

/// The skip files beside a video, `.skip.json` before `.edl`: named after it with or without its own ending.
fn skip_layers(media: &Path, runtime_ms: i64) -> Vec<Layer> {
    let base = media.with_extension("");
    let named = |stem: &Path, ext: &str| {
        let mut name = stem.as_os_str().to_owned();
        name.push(ext);
        PathBuf::from(name)
    };
    let read = |ext: &str| {
        [named(&base, ext), named(media, ext)]
            .iter()
            .filter(|p| plain(p))
            .find_map(|p| pictures::read_plain(p, markers::MAX_SIDECAR as u64).ok())
    };
    let mut out = Vec::new();
    if let Some(found) = read(".skip.json").and_then(|raw| markers::parse_skip_json(&raw, runtime_ms).ok()) {
        out.push(Layer::new(Source::SkipJson, found));
    }
    if let Some(raw) = read(".edl") {
        out.push(Layer::new(Source::Edl, markers::parse_edl(&raw)));
    }
    out.retain(|l| !l.markers.is_empty());
    out
}

impl Library {
    async fn placed(&self, item: i64) -> Result<Option<Placed>, Error> {
        self.db
            .read(move |c| {
                let found: Option<(String, i64, String)> = c
                    .query_row(
                        "SELECT m.path, i.library_id, i.kind FROM media_files m JOIN items i ON i.id = m.item_id
                         WHERE m.item_id = ?1 AND m.missing = 0 ORDER BY m.part LIMIT 1",
                        [item],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                let Some((path, library, kind)) = found else { return Ok::<_, Error>(None) };
                let mut q = c.prepare_cached("SELECT path FROM library_folders WHERE library_id = ?1")?;
                let roots = q.query_map([library], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
                let show: Option<(i64, String)> = if kind == "episode" {
                    c.query_row(
                        "SELECT s.id, s.key FROM items e JOIN items p ON p.id = e.parent_id
                         JOIN items s ON s.id = p.parent_id WHERE e.id = ?1",
                        [item],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                } else {
                    None
                };
                let show = match show {
                    Some((id, key)) => {
                        let roots: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
                        crate::describe::run::show_dir_of(c, id, &key, &roots)?
                    }
                    None => None,
                };
                Ok(Some(Placed { path: path.into(), roots, show }))
            })
            .await
    }

    /// Every marked stretch of a title, each kind from the most trusted source that has it. `info` is what its
    /// `.wittyinfo` files say to the player ([`Library::wittyinfo_playback`]).
    pub async fn merged_markers(
        &self,
        item: i64,
        info: &InfoPlayback,
        runtime_ms: Option<i64>,
    ) -> Result<Merged, Error> {
        let runtime = runtime_ms.unwrap_or(0).max(0);
        let mut layers = info.segments.clone();
        let stored = self.markers(item).await?;
        for source in [Source::Manual, Source::Chapters, Source::Detected] {
            let mine: Vec<Range> = stored
                .iter()
                .filter(|m| {
                    source
                        == match m.source.as_str() {
                            "manual" => Source::Manual,
                            "detected" => Source::Detected,
                            _ => Source::Chapters,
                        }
                })
                .filter_map(|m| {
                    let mut range = Range::new(Kind::parse(&m.kind)?, m.start_ms, m.end_ms, source);
                    range.label.clone_from(&m.label);
                    range.action = Action::parse(&m.action);
                    Some(range)
                })
                .collect();
            if !mine.is_empty() {
                layers.push(Layer::new(source, mine));
            }
        }
        if let Some(at) = self.placed(item).await? {
            // A slow or sleeping drive must not hold the server's other work.
            layers
                .extend(tokio::task::spawn_blocking(move || skip_layers(&at.path, runtime)).await.unwrap_or_default());
        }
        layers.sort_by_key(|l| l.source);
        let mut merged = markers::merge(&layers);
        markers::fill_ends(&mut merged, runtime);
        Ok(merged)
    }

    /// Sets the stretches an administrator marked, in place of the ones set before; none lets the other sources speak
    /// again. No scan touches them. A range that ends at 0 runs to the end of the title.
    pub async fn set_manual_markers(&self, item: i64, mut ranges: Vec<Range>) -> Result<(), Error> {
        if ranges.len() > markers::MAX_RANGES {
            return Err(Error::invalid("/segments", format!("At most {} parts can be marked.", markers::MAX_RANGES)));
        }
        let runtime: Option<i64> = self
            .db
            .read(move |c| {
                c.query_row("SELECT runtime_ms FROM items WHERE id = ?1", [item], |r| r.get(0))
                    .optional()?
                    .ok_or(Error::NotFound)
            })
            .await?;
        let runtime = runtime.unwrap_or(0).max(0);
        for (n, m) in ranges.iter_mut().enumerate() {
            let at = |field: &str| format!("/segments/{n}/{field}");
            if m.end_ms == 0 {
                if runtime == 0 {
                    return Err(Error::invalid(
                        at("endMs"),
                        "How long this title is isn't known, so say where it ends.",
                    ));
                }
                m.end_ms = runtime;
            }
            if m.start_ms < 0 || (runtime > 0 && m.start_ms >= runtime) {
                return Err(Error::invalid(at("startMs"), "It has to start inside the title."));
            }
            if m.end_ms <= m.start_ms {
                return Err(Error::invalid(at("endMs"), "It has to end after it starts."));
            }
            if runtime > 0 {
                m.end_ms = m.end_ms.min(runtime);
            }
            m.label = m.label.trim().to_owned();
            if m.label.chars().count() > MAX_LABEL || m.label.chars().any(char::is_control) {
                return Err(Error::invalid(
                    at("label"),
                    format!("A name has at most {MAX_LABEL} letters, on one line."),
                ));
            }
        }
        for kind in [Kind::Intro, Kind::Recap, Kind::Credits, Kind::Preview, Kind::PostCredits] {
            if ranges.iter().filter(|m| m.kind == kind).count() > 1 {
                return Err(Error::invalid("/segments", format!("A title has one {} at most.", kind.as_str())));
            }
        }
        self.db
            .write(move |tx| {
                tx.execute("DELETE FROM markers WHERE item_id = ?1 AND source = 'manual'", [item])?;
                for m in &ranges {
                    tx.execute(
                        "INSERT OR REPLACE INTO markers (item_id, kind, source, start_ms, end_ms, label, action)
                         VALUES (?1, ?2, 'manual', ?3, ?4, ?5, ?6)",
                        params![
                            item,
                            m.kind.as_str(),
                            m.start_ms,
                            m.end_ms,
                            m.label,
                            m.action.map_or("", |a| match a {
                                Action::Button => "button",
                                Action::Auto => "auto",
                                Action::Mark => "mark",
                            })
                        ],
                    )?;
                }
                Ok(())
            })
            .await
    }

    /// The looping clip that lies beside a title's file: its own, its folder's (an album's, a season's), then its
    /// show's. Only an ordinary file inside the library's folders counts.
    pub async fn canvas_beside(&self, item: i64) -> Result<Option<PathBuf>, Error> {
        let Some(at) = self.placed(item).await? else { return Ok(None) };
        Ok(tokio::task::spawn_blocking(move || {
            let roots: Vec<PathBuf> = at.roots.iter().filter_map(|r| std::fs::canonicalize(r).ok()).collect();
            // The library's own folder is nobody's show.
            let show =
                at.show.as_deref().filter(|dir| std::fs::canonicalize(dir).is_ok_and(|real| !roots.contains(&real)));
            extras::canvas_candidates(&at.path, at.path.is_dir(), show)
                .into_iter()
                .find(|p| plain(p) && inside(p, &roots))
        })
        .await
        .unwrap_or_default())
    }

    /// The part of a title's canvas to loop, if one was set on this very clip.
    pub async fn canvas_loop(&self, item: i64, clip: String) -> Result<Option<(i64, i64)>, Error> {
        self.db
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT start_ms, end_ms FROM canvas_loops WHERE item_id = ?1 AND clip = ?2",
                    params![item, clip],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
            })
            .await
    }

    /// Sets the part of a title's canvas to loop, on the clip it has now; `None` plays all of it again.
    pub async fn set_canvas_loop(&self, item: i64, part: Option<(String, i64, i64)>) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                match part {
                    Some((clip, start, end)) => tx.execute(
                        "INSERT OR REPLACE INTO canvas_loops (item_id, clip, start_ms, end_ms) VALUES (?1, ?2, ?3, ?4)",
                        params![item, clip, start, end],
                    )?,
                    None => tx.execute("DELETE FROM canvas_loops WHERE item_id = ?1", [item])?,
                };
                Ok(())
            })
            .await
    }
}
