// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The small ready-to-loop copy of every canvas: H.264 without sound, its loop cut and blended, so a player loops it as
//! it is and never fetches the clip as it was given. Which title has which clip is written in the library, where lists
//! read it; copies are made one at a time, in the background at low priority, and kept in the server's own folder.
//! Songs that show the same clip share one copy.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use sha2::{Digest, Sha256};
use wms_api::{Outcome, server::CanvasApi};
use wms_core::{TaskSpec, Unfinished};
use wms_library::{CanvasFrom, CanvasPlace, CanvasRow, ItemKind};
use wms_play::canvas;
use wms_scan::music::extras;

use super::canvas::{Found, allowed_encoders, machine};
use super::*;
use crate::{App, Caller};

/// How many titles' files are looked over at a time.
const PLACES: u32 = 2000;

/// The copy a title's clip should have.
struct Wanted {
    row: CanvasRow,
    /// The clip.
    source: PathBuf,
    /// What of it the copy is.
    cut: canvas::Cut,
    /// The copy's file name.
    name: String,
}

/// Which clip and part, as a word: another clip, another part or another size of machine gives another.
fn key(source: &Path, tag: &str, part: Option<(i64, i64)>, shape: canvas::Shape) -> String {
    let said = format!("{}\0{tag}\0{part:?}\0{}x{}", source.display(), shape.height, shape.fps);
    Sha256::digest(said.as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Whose clip it is, by where it lies: a `canvas.mp4` in a folder is the album's for a song, the season's or show's for
/// an episode.
fn whose(found: &Found, kind: ItemKind) -> CanvasFrom {
    let folder = found.source == CanvasSource::Beside
        && found.path.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("canvas"));
    match kind {
        ItemKind::Track if folder => CanvasFrom::Album,
        ItemKind::Episode if folder => CanvasFrom::Show,
        _ => CanvasFrom::Own,
    }
}

/// Whether a title has a file beside it that could be its canvas, from each folder's list of names, read once.
fn may_have(place: &CanvasPlace, listed: &mut HashMap<PathBuf, HashSet<String>>) -> bool {
    let folder = place.path.extension().is_none() && place.path.is_dir();
    let show = (place.kind == ItemKind::Episode).then(|| place.path.parent().and_then(Path::parent)).flatten();
    extras::canvas_candidates(&place.path, folder, show).iter().any(|wanted| {
        let (Some(dir), Some(name)) = (wanted.parent(), wanted.file_name()) else { return false };
        let names = listed.entry(dir.to_owned()).or_insert_with(|| {
            let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
            entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect()
        });
        names.contains(name.to_string_lossy().as_ref())
    })
}

impl App {
    /// Writes down what a title's canvas is now, and lets go of a copy no title shows any more. What is still to be
    /// made is answered.
    async fn canvas_record(&self, item: i64) -> Result<Option<Wanted>, Problem> {
        let Ok(engine) = self.engine() else { return Ok(None) };
        let old = self.library.canvas_row(item).await.map_err(library_problem)?;
        let Some(kind) = self.library.canvas_kind(item).await.map_err(library_problem)? else {
            self.library.set_canvas_row(item, None).await.map_err(library_problem)?;
            return Ok(None);
        };
        let found = self.canvas_of(item, kind).await?.filter(|f| f.refused().is_none());
        let mut wanted = None;
        let row = match found {
            None => None,
            Some(found) => {
                let shape = canvas::shape(machine());
                let part = self.library.canvas_loop(item, found.tag.clone()).await.map_err(library_problem)?;
                let ms = |v: i64| u64::try_from(v).unwrap_or(0);
                let cut = match (part, found.clip.duration_ms) {
                    (Some((start, end)), _) => canvas::Cut::looped(ms(start), ms(end - start)),
                    (None, Some(all)) => canvas::Cut::looped(0, ms(all)),
                    // A clip of unknown length is taken whole, without a blend.
                    (None, None) => {
                        let longest = u64::from(extras::MAX_CANVAS_SECONDS) * 1000;
                        canvas::Cut { start_ms: 0, duration_ms: longest, fade_ms: 0, crop: None }
                    }
                };
                let key = key(&found.path, &found.tag, part, shape);
                // What the server cut itself, and nobody narrowed, is such a copy already.
                let as_is = found.source == CanvasSource::Made && part.is_none();
                let name = match as_is {
                    true => format!("{item}.mp4"),
                    false => format!("ready-{key}.mp4"),
                };
                let ready = if tokio::fs::metadata(engine.canvas_dir.join(&name)).await.is_ok() {
                    Some(name.clone())
                } else {
                    // One that couldn't be made is not tried again until the clip or its part changes.
                    old.as_ref().filter(|o| o.key == key).and_then(|o| o.ready.clone()).filter(String::is_empty)
                };
                let row = CanvasRow { from: whose(&found, kind), key, ready };
                if row.ready.is_none() {
                    wanted = Some(Wanted { row: row.clone(), source: found.path, cut, name });
                }
                Some(row)
            }
        };
        if old != row {
            self.library.set_canvas_row(item, row.clone()).await.map_err(library_problem)?;
            let was = old.and_then(|o| o.ready).filter(|n| n.starts_with("ready-"));
            if let Some(was) = was
                && !self.library.canvas_ready_names().await.map_err(library_problem)?.contains(&was)
            {
                let _ = tokio::fs::remove_file(engine.canvas_dir.join(was)).await;
            }
        }
        Ok(wanted)
    }

    /// [`Self::canvas_record`], and starts making what is missing.
    pub(super) async fn canvas_refresh(&self, item: i64) -> Result<(), Problem> {
        if self.canvas_record(item).await?.is_some() {
            self.canvas_prepare().await;
        }
        Ok(())
    }

    /// Looks over every title for a canvas (at the start and after a scan: a clip may have come or gone beside the
    /// media), clears away copies nothing shows and makes the missing ones.
    pub(crate) async fn discover_canvases(&self) {
        if let Err(error) = self.look_for_canvases().await {
            tracing::warn!(?error, "the canvases couldn't be looked over");
        }
        self.canvas_prepare().await;
    }

    async fn look_for_canvases(&self) -> Result<(), Problem> {
        let engine = self.engine()?.clone();
        let mut ids: BTreeSet<i64> = self.library.canvas_items().await.map_err(library_problem)?.into_iter().collect();
        let (dir, meta) = (engine.canvas_dir.clone(), self.scan.shared.meta_dir.clone());
        let held = tokio::task::spawn_blocking(move || {
            let mut held: BTreeSet<i64> = extras::canvases_in_folder(&meta).into_keys().collect();
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.contains(".tmp")
                    && let Some(id) = name.split('.').next().and_then(|n| n.parse().ok())
                {
                    held.insert(id);
                }
            }
            held
        });
        ids.extend(held.await.map_err(|e| Problem::internal(&e))?);
        let (mut after, mut listed) = (0, HashMap::new());
        loop {
            let places = self.library.canvas_places(after, PLACES).await.map_err(library_problem)?;
            let Some(last) = places.last() else { break };
            after = last.item;
            let looked = tokio::task::spawn_blocking(move || {
                let found: Vec<i64> = places.iter().filter(|p| may_have(p, &mut listed)).map(|p| p.item).collect();
                (found, listed)
            });
            let (found, kept) = looked.await.map_err(|e| Problem::internal(&e))?;
            ids.extend(found);
            listed = kept;
        }
        for item in ids {
            self.canvas_record(item).await?;
        }
        let shown = self.library.canvas_ready_names().await.map_err(library_problem)?;
        let Ok(mut dir) = tokio::fs::read_dir(&engine.canvas_dir).await else { return Ok(()) };
        while let Ok(Some(entry)) = dir.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("ready-") && !name.contains(".tmp") && !shown.contains(&name) {
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
        }
        Ok(())
    }

    /// Starts the task that makes the missing copies, unless it runs already or there is nothing to make.
    async fn canvas_prepare(&self) {
        let Ok(engine) = self.engine().map(std::sync::Arc::clone) else { return };
        let Ok(settings) = self.core.settings().await else { return };
        let encoders = allowed_encoders(&settings.hw_encoders, canvas::encoders(&engine.tools));
        if encoders.is_empty() || self.library.canvas_pending(1).await.is_ok_and(|p| p.is_empty()) {
            return;
        }
        let app = self.clone();
        let spec = TaskSpec::new("canvasReady", "Getting canvases ready");
        // Refused when it is running: that one takes the new ones too.
        let _ = self
            .core
            .start_task(spec, move |progress| async move {
                let mut tried = HashSet::new();
                let mut made = 0u32;
                loop {
                    progress.check()?;
                    // One whose files can't be looked at stays on the list; it is passed over, and holds up no other.
                    let most = u32::try_from(tried.len()).unwrap_or(u32::MAX).saturating_add(1);
                    let next = app.library.canvas_pending(most).await.map_err(|e| Unfinished::Failed(e.to_string()))?;
                    let Some(item) = next.into_iter().find(|i| tried.insert(*i)) else { break };
                    let wanted = match app.canvas_record(item).await {
                        Ok(Some(wanted)) => wanted,
                        _ => continue,
                    };
                    progress.report(None, "Making a loop");
                    // One at a time, together with the cutting of new ones.
                    let _turn = engine.canvas_turn.acquire().await;
                    let out = engine.canvas_dir.join(&wanted.name);
                    let tmp = out.with_extension("tmp.mp4");
                    let _ = tokio::fs::create_dir_all(&engine.canvas_dir).await;
                    let tell = |_| progress.check().is_ok();
                    let shape = canvas::shape(machine());
                    let mut result = Err(canvas::Error::Failed("no encoder".into()));
                    for encoder in &encoders {
                        result =
                            canvas::make(&engine.tools, shape, &wanted.cut, encoder, &wanted.source, &tmp, tell).await;
                        if matches!(&result, Err(canvas::Error::Failed(text)) if wanted.cut.fade_ms > 0 && text.contains("xfade"))
                        {
                            let plain = canvas::Cut { fade_ms: 0, ..wanted.cut.clone() };
                            result =
                                canvas::make(&engine.tools, shape, &plain, encoder, &wanted.source, &tmp, tell).await;
                        }
                        if !matches!(result, Err(canvas::Error::Failed(_))) {
                            break;
                        }
                    }
                    let ready = match result {
                        Ok(()) if tokio::fs::rename(&tmp, &out).await.is_ok() => {
                            made += 1;
                            wanted.name
                        }
                        Err(canvas::Error::Cancelled) => {
                            let _ = tokio::fs::remove_file(&tmp).await;
                            return Err(Unfinished::Cancelled);
                        }
                        other => {
                            let _ = tokio::fs::remove_file(&tmp).await;
                            tracing::warn!(error = ?other.err(), item, "a canvas couldn't be made ready");
                            String::new()
                        }
                    };
                    let kept = app.library.set_canvas_ready(wanted.row.key, ready).await;
                    kept.map_err(|e| Unfinished::Failed(e.to_string()))?;
                }
                Ok(format!("{made} made"))
            })
            .await;
    }
}

impl CanvasApi for App {
    async fn get_canvas_ready(&self, caller: Caller, item_id: String, _: GetCanvasReadyQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let item = number(&item_id)?;
        let not_ready = || Problem::not_found().detail("This canvas isn't ready.");
        // Held to the person's limits like the title itself.
        self.library.item(viewer, item).await.map_err(|_| not_ready())?;
        let row = self.library.canvas_row(item).await.map_err(library_problem)?;
        let name = row.and_then(|r| r.ready).filter(|n| !n.is_empty()).ok_or_else(not_ready)?;
        let path = self.engine()?.canvas_dir.join(name);
        let meta = tokio::fs::metadata(&path).await.map_err(|_| not_ready())?;
        let nanos = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        let tag = format!("\"{:x}-{:x}\"", meta.len(), nanos.map_or(0, |d| d.as_nanos()));
        let mut headers = http::HeaderMap::new();
        headers.insert(header::ETAG, HeaderValue::from_str(&tag).map_err(|e| Problem::internal(&e))?);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        let held = caller.if_none_match.as_deref().unwrap_or_default();
        if held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response().into());
        }
        let mut response = super::ranged::serve(&path, "video/mp4", caller.range(), None, None).await?;
        response.headers_mut().extend(headers);
        Ok(response.into())
    }
}
