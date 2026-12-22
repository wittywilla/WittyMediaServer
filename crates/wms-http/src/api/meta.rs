// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's metadata editor: one title's fields, match, pictures and moves, the history of changes with
//! undo, titles taken out of libraries, and a show's episode numbers. Films, shows and episodes are all items here, so
//! `{target}` is a check (an item is a film or an episode, a show is a show) and not a second table.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::response::Response;
use wms_api::{Outcome, Problem, rt::Upload, server::MetaApi};
use wms_library as lib;
use wms_metadata::{Source, merge::EpisodeNumber};
use wms_pictures::TitlePoster;

use super::*;
use crate::{App, Caller};

/// The biggest picture shown before it is chosen.
const MAX_PREVIEW: u64 = 64 << 20;

const ARTS: [&str; 4] = ["poster", "backdrop", "banner", "logo"];

fn invalid(field: &str, words: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words).field(field)
}

fn candidate(c: wms_metadata::Candidate) -> MatchCandidate {
    MatchCandidate {
        source: c.source.as_str(),
        id: c.id,
        kind: c.kind.as_str().to_owned(),
        title: c.title,
        year: c.year,
        rating: c.rating,
        overview: c.overview,
        poster: c.poster,
        url: c.url,
        score: i32::from(c.score),
        reasons: c.reasons,
    }
}

fn title_field(f: lib::FieldRow) -> TitleField {
    TitleField {
        can_revert: f.revert_to.is_some(),
        name: f.field,
        label: f.label,
        value: f.value,
        source: f.source,
        source_label: f.source_label,
        locked: f.locked,
        revert_to: f.revert_to,
        revert_from: f.revert_from,
    }
}

fn preview(p: wms_metadata::merge::MatchPreview) -> MatchPreview {
    let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    MatchPreview {
        source: p.source.map(|s| s.as_str()),
        id: p.id,
        kind: p.kind.map(|k| k.as_str().to_owned()),
        url: p.url,
        source_label: p.source_label,
        title: p.title,
        changes: p
            .changes
            .into_iter()
            .map(|c| FieldChange {
                field: c.field,
                label: c.label,
                current: c.current,
                incoming: c.incoming,
                source: c.source.map(|s| s.as_str()),
                locked: c.locked,
                change: c.change,
                apply: c.apply,
                note: c.note,
            })
            .collect(),
        unchanged: count(p.unchanged),
        episodes: p.episodes.map(|e| EpisodePreview {
            total: count(e.total),
            known: count(e.known),
            unknown: e.unknown,
        }),
    }
}

/// Taking a picture from a video can fail for reasons nobody can fix from here: that is 422, not a bad request.
fn frame_problem(error: lib::Error) -> Problem {
    match error {
        lib::Error::Invalid { field, .. } if field == "frame" => {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "no_frame", "No picture could be taken from this video")
        }
        e => library_problem(e),
    }
}

impl App {
    /// The title a route names, which must be of the kind `{target}` says.
    async fn title_ref(&self, target: &str, id: &str) -> Result<(i64, lib::TitleInfo), Problem> {
        let id = number(id)?;
        let info = self.library.title_info(id).await.map_err(library_problem)?;
        let right = match target {
            "item" => info.kind != "show",
            "show" => info.kind == "show",
            _ => false,
        };
        if right { Ok((id, info)) } else { Err(Problem::not_found()) }
    }

    /// Like [`App::title_ref`], for someone who isn't an administrator: the title has to be one they may see.
    async fn visible_title(&self, caller: &Caller, target: &str, id: &str) -> Result<(i64, lib::TitleInfo), Problem> {
        let (item, info) = self.title_ref(target, id).await?;
        self.library.item(caller.viewer()?, item).await.map_err(library_problem)?;
        Ok((item, info))
    }

    /// Everything the editor shows of a title.
    async fn editor(&self, id: i64) -> Result<TitleEditor, Problem> {
        let info = self.library.title_info(id).await.map_err(library_problem)?;
        let page = self.library.match_page(id).await.map_err(library_problem)?;
        let moves = self.library.move_options(id).await.map_err(library_problem)?;
        let source = page.provider.as_deref().map(Source::parse);
        let mode = match page.mode.as_str() {
            "manual" => MatchMode::Manual,
            "none" => MatchMode::None,
            _ => MatchMode::Auto,
        };
        Ok(TitleEditor {
            target: if info.kind == "show" { "show" } else { "item" }.to_owned(),
            id: id.to_string(),
            library_id: info.library_id.to_string(),
            name: info.name,
            file: info.file,
            kind: match info.kind {
                "show" => TitleKind::Show,
                "episode" => TitleKind::Episode,
                _ => TitleKind::Movie,
            },
            updated_at: when(info.updated_at),
            runtime_ms: info.runtime_ms,
            fields: page.fields.into_iter().map(title_field).collect(),
            matching: TitleMatching {
                source: page.provider,
                source_label: source.as_ref().map(Source::label),
                id: page.provider_id,
                url: page.url,
                mode,
                confidence: i32::from(page.confidence),
                reasons: page.reasons,
                suggestions: page.suggestions.into_iter().map(candidate).collect(),
                can_undo: page.can_undo,
            },
            move_info: MoveInfo {
                can: moves.can,
                why: (!moves.why.is_empty()).then_some(moves.why),
                options: moves
                    .options
                    .into_iter()
                    .map(|o| MoveOption { id: o.id.to_string(), name: o.name, kind: o.kind })
                    .collect(),
                moved_from_id: moves.moved_from.as_ref().map(|m| m.0.to_string()),
                moved_from_name: moves.moved_from.map(|m| m.1),
            },
            intro_auto: info.intro_auto,
            can_delete: true,
        })
    }

    async fn edited(&self, id: i64, batch: String) -> Result<EditorResult, Problem> {
        Ok(EditorResult { editor: self.editor(id).await?, batch })
    }

    /// Writes what changed beside the media, as the settings and the library allow. A failure is the file system's
    /// trouble, not a reason to refuse what was just kept.
    async fn persist(&self, id: i64, s: &lib::Sources) {
        if let Err(error) = self.library.save_item_metadata(id, s).await {
            tracing::warn!(id, %error, "a title's details couldn't be saved beside its media");
        }
    }
}

fn account_of(caller: &Caller) -> Result<Option<i64>, Problem> {
    Ok(Some(caller.viewer()?.account.id))
}

impl MetaApi for App {
    async fn get_title_editor(&self, _: Caller, target: String, id: String) -> Outcome<TitleEditor> {
        let (item, _) = self.title_ref(&target, &id).await?;
        Ok(self.editor(item).await?.into())
    }

    async fn edit_title(&self, caller: Caller, target: String, id: String, body: TitleEdit) -> Outcome<EditorResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let edit = lib::TitleEdit {
            fields: body.fields.unwrap_or_default().into_iter().map(|f| (f.name, f.value)).collect(),
            lock: body.lock.unwrap_or_default(),
            unlock: body.unlock.unwrap_or_default(),
            lock_all: body.lock_all.unwrap_or(false),
            unlock_all: body.unlock_all.unwrap_or(false),
            keep_unlocked: body.keep_unlocked.unwrap_or(false),
        };
        let changed = !edit.fields.is_empty();
        let batch = self.library.edit_title(item, edit, account_of(&caller)?, &s).await.map_err(library_problem)?;
        if changed {
            self.persist(item, &s).await;
        }
        Ok(self.edited(item, batch).await?.into())
    }

    async fn remove_title(&self, _: Caller, target: String, id: String) -> Outcome<TitleRemoved> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let (path, library) = self.library.remove_title(item).await.map_err(library_problem)?;
        Ok(TitleRemoved { path, library_id: library.to_string() }.into())
    }

    async fn match_title(
        &self,
        caller: Caller,
        target: String,
        id: String,
        body: MatchChoice,
    ) -> Outcome<EditorResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let only = body.fields.map(|f| f.into_iter().collect::<BTreeSet<String>>());
        let done = self
            .library
            .match_apply(item, Source::parse(&body.source), &body.id, only, account_of(&caller)?, &s)
            .await
            .map_err(library_problem)?;
        self.persist(item, &s).await;
        Ok(self.edited(item, done.batch).await?.into())
    }

    async fn accept_matches(&self, caller: Caller, body: MatchChoices) -> Outcome<MatchesAccepted> {
        let account = account_of(&caller)?;
        let s = self.scan.sources().await.map_err(problem)?;
        let mut out = MatchesAccepted { done: 0, batches: Vec::new(), failed: Vec::new() };
        for choice in body.choices {
            let (item, info) = match self.title_ref(&choice.target, &choice.id).await {
                Ok(found) => found,
                Err(_) => {
                    out.failed.push(format!("{} {}: There is no such title.", choice.target, choice.id));
                    continue;
                }
            };
            let source = Source::parse(&choice.source);
            match self.library.match_apply(item, source, &choice.source_id, None, account, &s).await {
                Ok(done) => {
                    self.persist(item, &s).await;
                    out.done += 1;
                    out.batches.push(done.batch);
                }
                Err(e) => out.failed.push(format!("{}: {e}", info.name)),
            }
        }
        Ok(out.into())
    }

    async fn get_artwork_credits(&self, caller: Caller) -> Outcome<ArtworkCredits> {
        let found = self.library.art_credits(caller.viewer()?).await.map_err(library_problem)?;
        let text = |t: String| (!t.is_empty()).then_some(t);
        let pictures = found
            .into_iter()
            .map(|c| ArtworkCredit {
                target: if c.show { "show" } else { "item" }.to_owned(),
                id: c.item.to_string(),
                title: c.title,
                kind: c.kind,
                page: c.picture.page,
                license: c.picture.license,
                license_url: text(c.picture.license_url),
                credit: text(c.picture.credit),
            })
            .collect();
        Ok(ArtworkCredits { pictures }.into())
    }

    async fn preview_artwork(&self, _: Caller, query: PreviewArtworkQuery) -> Outcome<Response> {
        let s = self.scan.sources().await.map_err(problem)?;
        // A web address is fetched through the guarded transport and kept; a file has to lie in a library.
        let kept = self.library.check_picture(&query.src, &s).await.map_err(library_problem)?;
        let path = match kept.strip_prefix("cache:") {
            Some(name) => s.images.path_of(name).map_err(|_| Problem::not_found())?,
            None if kept.is_empty() => return Err(invalid("/src", "Say which picture.")),
            None => std::path::PathBuf::from(&kept),
        };
        let not_one = || invalid("/src", "That isn't a picture.");
        if std::fs::metadata(&path).map_err(|_| Problem::not_found())?.len() > MAX_PREVIEW {
            return Err(not_one());
        }
        let bytes = tokio::fs::read(path).await.map_err(|_| Problem::not_found())?;
        let kind = wms_pictures::sniff(&bytes).ok_or_else(not_one)?;
        let mut response = axum::response::IntoResponse::into_response(bytes);
        let headers = response.headers_mut();
        headers.insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static(kind.mime()));
        headers.insert(http::header::CACHE_CONTROL, http::HeaderValue::from_static("private, max-age=300"));
        headers.insert(http::header::X_CONTENT_TYPE_OPTIONS, http::HeaderValue::from_static("nosniff"));
        Ok(response.into())
    }

    async fn unmatch_title(&self, caller: Caller, target: String, id: String) -> Outcome<EditorResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let batch = self.library.match_remove(item, account_of(&caller)?).await.map_err(library_problem)?;
        Ok(self.edited(item, batch).await?.into())
    }

    async fn revert_title_field(
        &self,
        caller: Caller,
        target: String,
        id: String,
        body: FieldRevert,
    ) -> Outcome<EditorResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let batch =
            self.library.revert_title_field(item, &body.field, account_of(&caller)?).await.map_err(library_problem)?;
        let s = self.scan.sources().await.map_err(problem)?;
        self.persist(item, &s).await;
        Ok(self.edited(item, batch).await?.into())
    }

    async fn search_title_matches(
        &self,
        _: Caller,
        target: String,
        id: String,
        body: MatchSearch,
    ) -> Outcome<MatchSearchResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let found = self.library.match_search(item, &body.query, body.year, &s).await.map_err(library_problem)?;
        // Nothing found and a source that couldn't say so is a failure, not "nothing exists".
        if found.results.is_empty()
            && let Some(why) = found.warnings.first()
        {
            return Err(library_problem(lib::Error::Source(why.clone())));
        }
        Ok(MatchSearchResult {
            results: found.results.into_iter().map(candidate).collect(),
            warnings: found.warnings,
            sources: found.sources,
            exact: found.exact,
        }
        .into())
    }

    async fn preview_title_match(
        &self,
        _: Caller,
        target: String,
        id: String,
        body: MatchPreviewInput,
    ) -> Outcome<MatchPreview> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let shown = match body.source.filter(|s| !s.is_empty()) {
            Some(source) => {
                let id = body.id.unwrap_or_default();
                self.library.match_preview(item, Source::parse(&source), &id, &s).await
            }
            None => self.library.refresh_preview(item, &s).await,
        };
        Ok(preview(shown.map_err(library_problem)?).into())
    }

    async fn refresh_title(
        &self,
        caller: Caller,
        target: String,
        id: String,
        body: RefreshInput,
    ) -> Outcome<EditorResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let only = body.fields.map(|f| f.into_iter().collect::<BTreeSet<String>>());
        let done = self.library.refresh_item(item, only, account_of(&caller)?, &s).await.map_err(library_problem)?;
        self.persist(item, &s).await;
        Ok(self.edited(item, done.batch).await?.into())
    }

    async fn suggest_title_matches(&self, _: Caller, target: String, id: String) -> Outcome<MatchSuggestions> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let list = self.library.suggest_title(item, &s).await.map_err(library_problem)?;
        Ok(MatchSuggestions { suggestions: list.into_iter().map(candidate).collect() }.into())
    }

    async fn leave_title(&self, caller: Caller, target: String, id: String, body: LeaveInput) -> Outcome<BatchRef> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let batch = self.library.leave_title(item, body.keep, account_of(&caller)?).await.map_err(library_problem)?;
        Ok(BatchRef { batch }.into())
    }

    async fn list_title_artwork(
        &self,
        _: Caller,
        target: String,
        id: String,
        query: ListTitleArtworkQuery,
    ) -> Outcome<ArtChoices> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let found = self.library.art_choices(item, query.kind.as_str(), &s).await.map_err(library_problem)?;
        Ok(ArtChoices {
            candidates: found
                .candidates
                .into_iter()
                .map(|c| ArtChoice { url: c.url, source: c.source, source_label: c.source_label, selected: c.selected })
                .collect(),
            warnings: found.warnings,
        }
        .into())
    }

    async fn upload_title_art(
        &self,
        caller: Caller,
        target: String,
        id: String,
        kind: String,
        body: Upload,
    ) -> Outcome<EditorResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        if !ARTS.contains(&kind.as_str()) {
            return Err(invalid("/kind", "That isn't a kind of artwork."));
        }
        let s = self.scan.sources().await.map_err(problem)?;
        let reference = self.library.stage_picture(body.all().await?.to_vec(), &s).await.map_err(library_problem)?;
        let edit = lib::TitleEdit { fields: vec![(kind, reference)], ..lib::TitleEdit::default() };
        let batch = self.library.edit_title(item, edit, account_of(&caller)?, &s).await.map_err(library_problem)?;
        self.persist(item, &s).await;
        Ok(self.edited(item, batch).await?.into())
    }

    async fn stage_title_art(
        &self,
        _: Caller,
        target: String,
        id: String,
        kind: String,
        body: Upload,
    ) -> Outcome<StagedPicture> {
        self.title_ref(&target, &id).await?;
        if !ARTS.contains(&kind.as_str()) {
            return Err(invalid("/kind", "That isn't a kind of artwork."));
        }
        let s = self.scan.sources().await.map_err(problem)?;
        let url = self.library.stage_picture(body.all().await?.to_vec(), &s).await.map_err(library_problem)?;
        Ok(StagedPicture { url }.into())
    }

    async fn get_title_art(&self, caller: Caller, target: String, id: String, kind: String) -> Outcome<Response> {
        let (item, _) = self.visible_title(&caller, &target, &id).await?;
        if !matches!(kind.as_str(), "banner" | "logo") {
            return Err(Problem::not_found());
        }
        let location =
            self.library.art_location(item, &kind).await.map_err(library_problem)?.ok_or_else(Problem::not_found)?;
        let path = match location.strip_prefix("cache:") {
            Some(name) => {
                self.scan.sources().await.map_err(problem)?.images.path_of(name).map_err(|_| Problem::not_found())?
            }
            None => std::path::PathBuf::from(&location),
        };
        let bytes = tokio::fs::read(path).await.map_err(|_| Problem::not_found())?;
        let kind = wms_pictures::sniff(&bytes).ok_or_else(Problem::not_found)?;
        let mut response = axum::response::IntoResponse::into_response(bytes);
        let headers = response.headers_mut();
        headers.insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static(kind.mime()));
        headers.insert(http::header::CACHE_CONTROL, http::HeaderValue::from_static("private, max-age=300"));
        Ok(response.into())
    }

    async fn grab_title_frame(&self, _: Caller, target: String, id: String) -> Outcome<StagedPicture> {
        let (item, info) = self.title_ref(&target, &id).await?;
        if info.kind == "show" {
            return Err(invalid("/target", "A show has no video of its own: choose one of its episodes."));
        }
        let s = self.scan.sources().await.map_err(problem)?;
        let url = self.library.frame_of(item, &s, self.scan.ffmpeg()).await.map_err(frame_problem)?;
        Ok(StagedPicture { url }.into())
    }

    async fn make_title_poster(
        &self,
        _: Caller,
        target: String,
        id: String,
        body: TitlePosterInput,
    ) -> Outcome<StagedPicture> {
        let (item, info) = self.title_ref(&target, &id).await?;
        let frame = body.frame.unwrap_or(false);
        if frame && info.kind == "show" {
            return Err(invalid("/frame", "A show has no video of its own: choose its colour instead."));
        }
        let hue = body.hue.and_then(|h| u16::try_from(h).ok());
        let poster = TitlePoster { title: body.title, line: body.line.unwrap_or_default(), hue, frame };
        let s = self.scan.sources().await.map_err(problem)?;
        let url = self.library.made_poster(item, poster, &s, self.scan.ffmpeg()).await.map_err(frame_problem)?;
        Ok(StagedPicture { url }.into())
    }

    async fn get_title_listings(&self, caller: Caller, target: String, id: String) -> Outcome<TitleListings> {
        let (item, _) = self.visible_title(&caller, &target, &id).await?;
        let found = self.library.title_listings(item).await.map_err(library_problem)?;
        Ok(TitleListings {
            platforms: found.platforms.into_iter().map(|(key, name)| ListingPlatform { key, name }).collect(),
            as_of: (found.as_of > 0).then(|| when(found.as_of)),
            region: found.region,
            enabled: found.on,
            attribution: wms_metadata::listings::ATTRIBUTION.to_owned(),
        }
        .into())
    }

    async fn move_title(&self, _: Caller, target: String, id: String, body: MoveInput) -> Outcome<TitleEditor> {
        let (item, _) = self.title_ref(&target, &id).await?;
        self.library.move_title(item, number(&body.library)?).await.map_err(library_problem)?;
        Ok(self.editor(item).await?.into())
    }

    async fn bulk_edit_titles(&self, caller: Caller, body: BulkEditInput) -> Outcome<BulkResult> {
        let ids: Vec<i64> = body.titles.iter().filter_map(|t| t.id.parse().ok()).collect();
        let s = self.scan.sources().await.map_err(problem)?;
        let edit = lib::BulkEdit {
            set: body.set.unwrap_or_default().into_iter().map(|f| (f.name, f.value)).collect(),
            add_genres: body.add_genres.unwrap_or_default(),
            remove_genres: body.remove_genres.unwrap_or_default(),
            add_tags: body.add_tags.unwrap_or_default(),
            remove_tags: body.remove_tags.unwrap_or_default(),
            lock: body.lock.unwrap_or_default(),
            unlock: body.unlock.unwrap_or_default(),
        };
        let changed = !edit.set.is_empty()
            || !edit.add_genres.is_empty()
            || !edit.remove_genres.is_empty()
            || !edit.add_tags.is_empty()
            || !edit.remove_tags.is_empty();
        let done = self.library.bulk_edit(&ids, edit, account_of(&caller)?, &s).await.map_err(library_problem)?;
        if changed {
            for id in ids {
                self.persist(id, &s).await;
            }
        }
        Ok(BulkResult { done: i32::try_from(done.done).unwrap_or(i32::MAX), failed: done.failed, batch: done.batch }
            .into())
    }

    async fn list_meta_history(&self, caller: Caller, query: ListMetaHistoryQuery) -> Outcome<MetaHistory> {
        let limit = query.limit.and_then(|l| usize::try_from(l).ok()).unwrap_or(50);
        let list = self.library.meta_history(limit).await.map_err(library_problem)?;
        let names: std::collections::HashMap<i64, String> = self
            .core
            .accounts(caller.viewer()?)
            .await
            .map_err(problem)?
            .into_iter()
            .map(|a| (a.id, a.display_name.unwrap_or(a.name)))
            .collect();
        Ok(MetaHistory {
            history: list
                .into_iter()
                .map(|e| HistoryEntry {
                    user: e.account.and_then(|a| names.get(&a).cloned()),
                    batch: e.batch,
                    at: when(e.at),
                    action: e.action,
                    title: e.title,
                    count: i32::try_from(e.count).unwrap_or(i32::MAX),
                    undone: e.undone,
                })
                .collect(),
        }
        .into())
    }

    async fn list_removed_titles(&self, _: Caller, query: ListRemovedTitlesQuery) -> Outcome<RemovedTitles> {
        let library = query.library.as_deref().map(number).transpose()?.filter(|l| *l != 0);
        let list = self.library.removed_titles(library).await.map_err(library_problem)?;
        Ok(RemovedTitles {
            removed: list
                .into_iter()
                .map(|r| RemovedTitle {
                    path: r.path,
                    title: r.title,
                    library_id: r.library_id.to_string(),
                    at: when(r.at),
                })
                .collect(),
        }
        .into())
    }

    async fn restore_removed_title(&self, _: Caller, body: RestoreInput) -> Outcome<()> {
        self.library.restore_removed(&body.path).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn undo_meta_batch(&self, _: Caller, body: UndoInput) -> Outcome<UndoResult> {
        match self.library.undo_batch(&body.batch).await.map_err(library_problem)? {
            lib::UndoneBatch::Undone(n) => Ok(UndoResult { undone: i32::try_from(n).unwrap_or(i32::MAX) }.into()),
            lib::UndoneBatch::NothingToUndo => {
                Err(Problem::new(StatusCode::NOT_FOUND, "nothing_to_undo", "There's nothing to undo"))
            }
            lib::UndoneBatch::AlreadyUndone => {
                Err(Problem::new(StatusCode::CONFLICT, "already_undone", "That has already been undone"))
            }
        }
    }

    async fn get_episode_map(&self, _: Caller, target: String, id: String) -> Outcome<EpisodeMap> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let map = self.library.episode_map(item, &s).await.map_err(library_problem)?;
        Ok(EpisodeMap {
            rows: map
                .rows
                .into_iter()
                .map(|r| EpisodeRow {
                    id: r.id.to_string(),
                    file: r.file,
                    title: r.title,
                    season: r.season,
                    episode: r.episode,
                    episode_end: r.episode_end,
                    locked: r.locked,
                    known: r.known,
                })
                .collect(),
            listed: map
                .listed
                .into_iter()
                .map(|l| EpisodeListing { season: l.season, episode: l.episode, title: l.title, aired: l.aired })
                .collect(),
            source: map.source,
            note: map.note,
        }
        .into())
    }

    async fn remap_episodes(
        &self,
        caller: Caller,
        target: String,
        id: String,
        body: EpisodeRemap,
    ) -> Outcome<RemapResult> {
        let (item, _) = self.title_ref(&target, &id).await?;
        let s = self.scan.sources().await.map_err(problem)?;
        let list = body
            .episodes
            .into_iter()
            .map(|e| {
                Ok(EpisodeNumber {
                    id: number(&e.id)?,
                    season: e.season,
                    episode: e.episode,
                    episode_end: e.episode_end,
                })
            })
            .collect::<Result<Vec<_>, Problem>>()?;
        let changed =
            self.library.remap_episodes(item, list, account_of(&caller)?, &s).await.map_err(library_problem)?;
        Ok(RemapResult { changed: i32::try_from(changed).unwrap_or(i32::MAX) }.into())
    }

    async fn get_match_queue(&self, _: Caller, query: GetMatchQueueQuery) -> Outcome<MatchQueue> {
        let library = query.library.as_deref().map(number).transpose()?.filter(|l| *l != 0);
        let count = |n: Option<i32>| n.and_then(|n| usize::try_from(n).ok());
        let found = self
            .library
            .match_queue(lib::QueueQuery {
                library,
                state: query.state,
                search: query.search,
                limit: count(query.limit).filter(|l| *l > 0),
                offset: count(query.offset).unwrap_or(0),
            })
            .await
            .map_err(library_problem)?;
        let to_i32 = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        Ok(MatchQueue {
            rows: found
                .rows
                .into_iter()
                .map(|r| QueueRow {
                    target: if r.kind == "show" { "show" } else { "item" }.to_owned(),
                    id: r.id.to_string(),
                    library_id: r.library_id.to_string(),
                    title: r.title,
                    year: r.year,
                    file: r.file_name,
                    kind: r.kind,
                    source: r.provider,
                    source_id: r.provider_id,
                    source_label: r.source_label,
                    url: r.url,
                    poster: r.poster,
                    updated_at: when(r.updated_at),
                    confidence: i32::from(r.confidence),
                    reasons: r.reasons,
                    state: r.state,
                    suggestions: r.suggestions.into_iter().map(candidate).collect(),
                })
                .collect(),
            total: to_i32(found.total),
            counts: found.counts.into_iter().map(|(state, n)| QueueCount { state, count: to_i32(n) }).collect(),
        }
        .into())
    }

    async fn start_match_suggestions(&self, _: Caller, body: SuggestAllInput) -> Outcome<SuggestStarted> {
        let library = body.library.as_deref().map(number).transpose()?.unwrap_or(0);
        let stop = Arc::new(AtomicBool::new(false));
        let started = {
            let mut held =
                self.scan.suggesting.lock().map_err(|_| Problem::internal(&"the search's lock is broken"))?;
            if self.library.suggest_status().running {
                false
            } else {
                *held = Some(Arc::clone(&stop));
                true
            }
        };
        if started {
            let sources = self.scan.sources().await.map_err(problem)?;
            let rows = self.library.clone();
            tokio::spawn(async move {
                // What it finds is kept for the queue; one that fails is asked again next time.
                if let Err(error) = rows.suggest_matches(library, &sources, &stop).await {
                    tracing::debug!(%error, "the search for suggested matches ended early");
                }
            });
        }
        Ok(SuggestStarted { started, job: self.suggest_progress() }.into())
    }

    async fn get_match_suggestions(&self, _: Caller) -> Outcome<SuggestProgress> {
        Ok(self.suggest_progress().into())
    }

    async fn stop_match_suggestions(&self, _: Caller) -> Outcome<SuggestProgress> {
        if let Some(stop) =
            self.scan.suggesting.lock().map_err(|_| Problem::internal(&"the search's lock is broken"))?.as_ref()
        {
            stop.store(true, Ordering::Relaxed);
        }
        Ok(self.suggest_progress().into())
    }
}

impl App {
    fn suggest_progress(&self) -> SuggestProgress {
        let s = self.library.suggest_status();
        let to_i32 = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        SuggestProgress {
            running: s.running,
            library: s.running.then(|| s.library.to_string()),
            done: to_i32(s.done),
            total: to_i32(s.total),
            found: to_i32(s.found),
        }
    }
}
