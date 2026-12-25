// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Titles: lists, one title, search, and where an account got to. Everything goes through the caller's limits, so a
//! title they may not see isn't there for them.

use axum::response::Response;
use wms_api::{Outcome, Problem, server::ItemsApi};
use wms_core::Change;
use wms_library as lib;

use super::*;
use crate::{App, Caller};

/// Where the API is served, as the addresses it gives are signed with it.
const API: &str = "/api/v2";

pub(super) fn kind(k: lib::ItemKind) -> ItemKind {
    // The same words on both sides.
    same(&k.word()).unwrap_or(ItemKind::Unknown)
}

pub(super) fn progress(p: lib::Progress) -> Progress {
    Progress { position_ms: p.position_ms, watched: p.watched }
}

/// The ids of a title's pictures, by role. The picture route turns them into pictures. A photo is its own poster: the
/// route draws it from the photo's file.
/// Each ends in the mark of which pictures the title has, so another picture is another id.
fn pictures(i: &lib::Item) -> Option<Pictures> {
    let mark = i.pictures_mark.as_ref().map(|m| format!(".{m}")).unwrap_or_default();
    let named = |role: &str| format!("{}-{role}{mark}", i.id);
    let has = |role: &str| i.pictures.iter().any(|r| r == role).then(|| named(role));
    let found = Pictures {
        poster: has("poster")
            .or_else(|| has("cover"))
            .or_else(|| (i.kind == lib::ItemKind::Photo).then(|| named("poster"))),
        backdrop: has("backdrop"),
        logo: has("logo"),
        thumbnail: has("thumbnail"),
    };
    (found.poster.is_some() || found.backdrop.is_some() || found.logo.is_some() || found.thumbnail.is_some())
        .then_some(found)
}

fn attached(v: lib::Attached) -> Attached {
    let some = |t: String| (!t.is_empty()).then_some(t);
    Attached {
        id: v.id.to_string(),
        title: v.title,
        link: link(v.link),
        extra_type: some(v.extra_type),
        label: some(v.label),
        runtime_ms: v.runtime_ms,
        width: v.width.and_then(|w| i32::try_from(w).ok()),
        height: v.height.and_then(|h| i32::try_from(h).ok()),
        size_bytes: (v.size > 0).then_some(v.size),
    }
}

fn version_copy(v: lib::VersionCopy) -> VersionCopy {
    VersionCopy {
        id: v.id.to_string(),
        library_id: v.library.to_string(),
        title: v.title,
        year: v.year.and_then(|y| i32::try_from(y).ok()),
        label: (!v.label.is_empty()).then_some(v.label),
        runtime_ms: v.runtime_ms,
        width: v.width.and_then(|w| i32::try_from(w).ok()),
        height: v.height.and_then(|h| i32::try_from(h).ok()),
        size_bytes: v.size,
    }
}

fn link(l: lib::Link) -> LinkKind {
    match l {
        lib::Link::Extra => LinkKind::Extra,
        lib::Link::Version => LinkKind::Version,
    }
}

/// The module an item is by and its kind for it, for someone who may be told of these modules alone. None: every one.
pub(super) fn by_module(
    module: Option<String>,
    kind: Option<String>,
    told: Option<&[String]>,
) -> (Option<String>, Option<String>) {
    match told {
        Some(told) if !module.as_ref().is_some_and(|m| told.contains(m)) => (None, None),
        _ => (module, kind),
    }
}

/// An item as someone sees it who may be told of these modules ([`App::told_modules`]).
pub(super) fn item(i: lib::Item, progress: Option<Progress>, told: Option<&[String]>) -> Item {
    let pictures = pictures(&i);
    let poster_titled = i.poster_titled.then_some(true);
    let (module, module_kind) = by_module(i.module, i.module_kind, told);
    let tmdb_id = i.ids.get("tmdb").filter(|id| !id.is_empty()).cloned();
    let service_ids: Vec<ItemServiceId> =
        i.ids.into_iter().filter(|(_, id)| !id.is_empty()).map(|(service, id)| ItemServiceId { service, id }).collect();
    Item {
        id: i.id.to_string(),
        library_id: i.library_id.to_string(),
        parent_id: i.parent_id.map(|p| p.to_string()),
        kind: kind(i.kind),
        module,
        module_kind,
        library_kind: same(&i.library_kind),
        title: i.title,
        index: i.number.and_then(|n| i32::try_from(n).ok()),
        year: i.year.and_then(|y| i32::try_from(y).ok()),
        overview: i.overview,
        runtime_ms: i.runtime_ms,
        genres: (!i.genres.is_empty()).then_some(i.genres),
        added_at: when(i.added_at),
        progress,
        pictures,
        poster_titled,
        attached: None,
        attached_to: None,
        source: None,
        motion: None,
        disc: None,
        network: i.network.filter(|n| !n.is_empty()),
        tmdb_id,
        service_ids: (!service_ids.is_empty()).then_some(service_ids),
        described_by: None,
        reaction: None,
        path: None,
        canvas: i.canvas.map(canvas),
    }
}

/// The item as someone sees it who may not want to know what happens in an episode they haven't started.
pub(super) fn untold(mut i: lib::Item, progress: Option<&Progress>, secret: wms_core::Spoilers) -> lib::Item {
    if !progress.is_some_and(|p| p.watched || p.position_ms > 0) {
        i.keep_secret(secret);
    }
    i
}

/// The canvas a title has, with the address of its ready copy once that is made.
pub(super) fn canvas(mark: lib::CanvasMark) -> ItemCanvas {
    let url = mark.ready.then(|| super::canvas::ready_url(mark.owner, &mark.key));
    let from = match mark.from {
        lib::CanvasFrom::Own => ItemCanvasFrom::Own,
        lib::CanvasFrom::Album => ItemCanvasFrom::Album,
        lib::CanvasFrom::Show => ItemCanvasFrom::Show,
    };
    ItemCanvas { id: mark.key, from, ready: mark.ready, url }
}

impl App {
    /// Marks a title, or everything under it, watched or not.
    async fn watched(&self, caller: &Caller, item_id: &str, watched: bool) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let input = lib::ProgressInput { position_ms: 0, watched: Some(watched), made_at: None };
        self.library.save_progress(viewer, number(item_id)?, input).await.map_err(library_problem)?;
        self.core.tell(Change::Progress { account: viewer.account.id });
        Ok(().into())
    }

    /// What the viewer wants kept from them, asked only for a list with episodes in it.
    pub(super) async fn spoilers(&self, viewer: &wms_core::Viewer, list: &[lib::Item]) -> wms_core::Spoilers {
        if !list.iter().any(|i| i.kind == lib::ItemKind::Episode) {
            return wms_core::Spoilers::Shown;
        }
        self.core.my_preferences(viewer).await.map(|p| p.spoilers).unwrap_or_default()
    }

    /// A page of titles with where the caller got to in each.
    async fn item_page(&self, caller: &Caller, query: lib::Query) -> Result<ItemPage, Problem> {
        let viewer = caller.viewer()?;
        let told = self.told_modules(viewer);
        let query = lib::Query { told_of: told.clone(), ..query };
        let page = self.library.items(viewer, query).await.map_err(library_problem)?;
        let ids: Vec<i64> = page.items.iter().map(|i| i.id).collect();
        let mut kept = self.library.progress_of(viewer, &ids).await.map_err(library_problem)?;
        let secret = self.spoilers(viewer, &page.items).await;
        let items = page
            .items
            .into_iter()
            .map(|i| {
                let started = kept.remove(&i.id).map(progress);
                item(untold(i, started.as_ref(), secret), started, told.as_deref())
            })
            .collect();
        Ok(ItemPage { items, total: page.total, next_cursor: page.next_cursor })
    }
}

/// Which of the library's kinds a contract's kind is.
fn wanted(k: Option<ItemKind>) -> Vec<lib::ItemKind> {
    k.and_then(|k| same::<_, String>(&k)).and_then(|w| lib::ItemKind::from_word(&w)).into_iter().collect()
}

fn sort(s: Option<ItemSort>) -> lib::Sort {
    match s {
        Some(ItemSort::Added) => lib::Sort::Added,
        Some(ItemSort::Released) => lib::Sort::Released,
        Some(ItemSort::Rating) => lib::Sort::Rating,
        Some(ItemSort::Runtime) => lib::Sort::Runtime,
        Some(ItemSort::Title | ItemSort::Unknown) | None => lib::Sort::Title,
    }
}

impl ItemsApi for App {
    async fn get_disc_titles(&self, caller: Caller, item_id: String) -> Outcome<DiscTitles> {
        let viewer = caller.viewer()?;
        let id = number(&item_id)?;
        let kept = self.library.disc_titles(viewer, id).await.map_err(library_problem)?;
        // A player of a module they are kept from isn't there for them.
        let route = self.library.item_modules(id).await.map_err(library_problem)?.play_route;
        let route = route.filter(|r| self.may_play_with(viewer, r));
        let short = |n: i64| i32::try_from(n).unwrap_or(i32::MAX);
        let titles = kept
            .into_iter()
            .map(|t| DiscTitle {
                title: short(t.title),
                episode: short(t.episode),
                position_ms: t.position_ms,
                runtime_ms: t.runtime_ms,
                watched: t.watched,
            })
            .collect();
        Ok(DiscTitles { route, titles }.into())
    }

    async fn save_disc_title(
        &self,
        caller: Caller,
        item_id: String,
        title: String,
        body: DiscTitleInput,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let input = lib::DiscTitleInput {
            title: number(&title)?,
            position_ms: body.position_ms,
            runtime_ms: body.runtime_ms,
            watched: body.watched,
            episodes: body.episodes.into_iter().map(i64::from).collect(),
        };
        self.library.save_disc_title(viewer, number(&item_id)?, input).await.map_err(library_problem)?;
        // Counted as watching, and never refused, as a file's place is.
        self.core.still_watching(viewer).await;
        self.core.tell(Change::Progress { account: viewer.account.id });
        Ok(().into())
    }

    async fn list_items(&self, caller: Caller, query: ListItemsQuery) -> Outcome<ItemPage> {
        let wanted_kind = wanted(query.kind);
        let query = lib::Query {
            library: query.library.as_deref().map(number).transpose()?,
            parent: query.parent.as_deref().map(number).transpose()?,
            search: query.search.filter(|s| !s.trim().is_empty()),
            kinds: wanted_kind,
            module: query.module.filter(|m| !m.is_empty()),
            module_kind: query.module_kind.filter(|k| !k.is_empty()),
            // Said by `item_page`, for whoever asks.
            told_of: None,
            sort: sort(query.sort),
            descending: query.descending.unwrap_or(false),
            limit: query.limit.and_then(|l| u32::try_from(l).ok()),
            cursor: query.cursor,
        };
        Ok(self.item_page(&caller, query).await?.into())
    }

    async fn get_item(&self, caller: Caller, item_id: String) -> Outcome<Item> {
        let viewer = caller.viewer()?;
        let id = number(&item_id)?;
        let mut found = self.library.item(viewer, id).await.map_err(library_problem)?;
        // Before what is hidden as a spoiler is taken out, so a translation brings none of it back.
        self.library.translate_item(&mut found, &caller.reads(&self.core)).await;
        let kept = self.library.progress_of(viewer, &[id]).await.map_err(library_problem)?;
        let told = self.told_modules(viewer);
        let secret = self.spoilers(viewer, std::slice::from_ref(&found)).await;
        let started = kept.get(&id).copied().map(progress);
        let mut shown = item(untold(found, started.as_ref(), secret), started, told.as_deref());
        // An album is as long as its songs together.
        if shown.kind == ItemKind::Album {
            let length = self.library.album_runtime(viewer, id).await.map_err(library_problem)?;
            shown.runtime_ms = length.or(shown.runtime_ms);
        }
        // What is attached, and where the file comes from, are told here, where a person has chosen a title.
        let others = self.library.attached_to(viewer, id, None).await.map_err(library_problem)?;
        shown.attached = (!others.is_empty()).then(|| others.into_iter().map(attached).collect());
        shown.attached_to =
            self.library.attached_as(viewer, id).await.map_err(library_problem)?.map(|(main, how, extra, label)| {
                let some = |t: String| (!t.is_empty()).then_some(t);
                AttachedTo { id: main.to_string(), link: link(how), extra_type: some(extra), label: some(label) }
            });
        let from = self.library.item_source(id).await.map_err(library_problem)?;
        shown.source = Some(match from.source {
            "disc-image" => ItemSourceKind::DiscImage,
            "disc-folder" => ItemSourceKind::DiscFolder,
            _ => ItemSourceKind::File,
        });
        shown.disc = from.disc_kind.map(|k| ItemDisc {
            kind: match k.as_str() {
                "dvd" => DiscKind::Dvd,
                "cd" => DiscKind::Cd,
                _ => DiscKind::Bluray,
            },
            root: from.disc_root.filter(|_| viewer.is_admin()),
        });
        let told = self.library.item_told(viewer, id).await.map_err(library_problem)?;
        shown.described_by = told.described_by.map(|d| ItemDescribedBy { provider: d.provider, name: d.name });
        shown.reaction = i32::try_from(told.reaction).ok();
        shown.path = told.path;
        // A live photo's clip comes with an address that works for an hour, for this account.
        if self.library.item_motion(viewer, id).await.map_err(library_problem)?.is_some() {
            let path = format!("{API}/items/{id}/motion");
            let query = self.core.sign_address(&path, viewer.account.id, std::time::Duration::from_secs(3600));
            shown.motion = Some(format!("{path}?{query}"));
        }
        Ok(shown.into())
    }

    async fn get_item_motion(&self, caller: Caller, item_id: String, query: GetItemMotionQuery) -> Outcome<Response> {
        // Not signed in: the address is what says who is asking, and for how long.
        let id = number(&item_id)?;
        let path = format!("{API}/items/{id}/motion");
        let signed = format!("a={}&exp={}&sig={}", query.a, query.exp, query.sig);
        let viewer = self.core.address_viewer(&path, &signed).await.map_err(problem)?;
        viewer.two_factor_met(&caller.origin).map_err(problem)?;
        self.motion_clip(&viewer, id, caller.range.as_deref()).await
    }

    async fn attach_item(&self, _: Caller, item_id: String, body: LinkInput) -> Outcome<()> {
        let (item, main) = (number(&item_id)?, number(&body.main_id)?);
        let how = match body.link {
            LinkKind::Extra => lib::Link::Extra,
            LinkKind::Version => lib::Link::Version,
            LinkKind::Unknown => {
                return Err(Problem::new(
                    http::StatusCode::BAD_REQUEST,
                    "invalid",
                    "That didn't work. Reload the page and try again.",
                )
                .detail("That isn't a way to attach a title.")
                .field("/link"));
            }
        };
        let (extra, label) = (body.extra_type.unwrap_or_default(), body.label.unwrap_or_default());
        self.library.attach(item, main, how, &extra, &label).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn get_versions(&self, caller: Caller) -> Outcome<VersionsOverview> {
        let found = self.library.versions_overview(caller.viewer()?).await.map_err(library_problem)?;
        let groups = |list: Vec<Vec<lib::VersionCopy>>| {
            list.into_iter().map(|g| VersionGroup { copies: g.into_iter().map(version_copy).collect() }).collect()
        };
        Ok(VersionsOverview { joined: groups(found.joined), likely: groups(found.likely) }.into())
    }

    async fn join_versions(&self, _: Caller, body: VersionsJoin) -> Outcome<()> {
        let ids = body.ids.iter().map(|id| number(id)).collect::<Result<Vec<_>, _>>()?;
        self.library.make_versions(&ids).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn detach_item(&self, _: Caller, item_id: String) -> Outcome<()> {
        self.library.detach(number(&item_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn get_progress(&self, caller: Caller, item_id: String) -> Outcome<Progress> {
        let kept = self.library.progress(caller.viewer()?, number(&item_id)?).await.map_err(library_problem)?;
        Ok(kept.map_or(Progress { position_ms: 0, watched: false }, progress).into())
    }

    async fn save_progress(&self, caller: Caller, item_id: String, body: ProgressInput) -> Outcome<()> {
        let (viewer, item) = (caller.viewer()?, number(&item_id)?);
        let made_at = body.made_at.as_deref().map(|at| time_of(at, "/madeAt")).transpose()?;
        let input = lib::ProgressInput { position_ms: body.position_ms, watched: body.watched, made_at };
        // One sent long after it was made, by a device that was away, is no sign that anything plays now.
        let live = made_at.is_none_or(|at| jiff::Timestamp::now().as_second() - at < 90);
        if live {
            let what = wms_notify::Played::Item(item);
            self.player_did(wms_notify::Heard::Goes { session: viewer.session, what, paused: body.paused });
        }
        self.library.save_progress(viewer, item, input).await.map_err(library_problem)?;
        // Counted as watching, and never refused: where they got to is kept when their time is up.
        if live {
            self.core.still_watching(viewer).await;
        }
        self.core.tell(Change::Progress { account: viewer.account.id });
        Ok(().into())
    }

    async fn mark_many_watched(&self, caller: Caller, body: ManyWatched) -> Outcome<ManyMarked> {
        let viewer = caller.viewer()?;
        // Each once; what isn't a number is the id of nothing.
        let (mut ids, mut not_found) = (Vec::new(), Vec::new());
        for text in &body.items {
            match number(text) {
                Ok(id) if !ids.contains(&id) => ids.push(id),
                Ok(_) => {}
                Err(_) => not_found.push(text.clone()),
            }
        }
        let unknown = self.library.mark_many(viewer, &ids, body.watched).await.map_err(library_problem)?;
        let marked = i32::try_from(ids.len() - unknown.len()).unwrap_or(i32::MAX);
        not_found.extend(unknown.into_iter().map(|id| id.to_string()));
        self.core.tell(Change::Progress { account: viewer.account.id });
        Ok(ManyMarked { marked, not_found }.into())
    }

    async fn set_watched(&self, caller: Caller, item_id: String) -> Outcome<()> {
        self.watched(&caller, &item_id, true).await
    }

    async fn clear_watched(&self, caller: Caller, item_id: String) -> Outcome<()> {
        self.watched(&caller, &item_id, false).await
    }

    async fn search_items(&self, caller: Caller, query: SearchItemsQuery) -> Outcome<ItemPage> {
        // Searches are remembered for the profiles that keep things; typing asks again every few letters, and the
        // library folds a search that carries on from the last one into it. Only the first page counts.
        let viewer = caller.viewer()?;
        if query.cursor.is_none() && viewer.account.role != wms_core::Role::Guest {
            self.library.note_search(viewer, &query.q).await.map_err(library_problem)?;
        }
        let query = lib::Query {
            library: query.library.as_deref().map(number).transpose()?,
            search: Some(query.q),
            kinds: wanted(query.kind),
            module: query.module.filter(|m| !m.is_empty()),
            module_kind: query.module_kind.filter(|k| !k.is_empty()),
            limit: query.limit.and_then(|l| u32::try_from(l).ok()),
            cursor: query.cursor,
            ..lib::Query::default()
        };
        Ok(self.item_page(&caller, query).await?.into())
    }

    async fn get_reader(&self, caller: Caller, item_id: String) -> Outcome<Reading> {
        Ok(self.reading(&caller, &item_id).await?.into())
    }

    async fn get_reader_page(&self, caller: Caller, item_id: String, n: String) -> Outcome<Response> {
        Ok(self.reader_page(&caller, &item_id, &n).await?.into())
    }

    async fn get_reader_chapter(
        &self,
        caller: Caller,
        item_id: String,
        query: GetReaderChapterQuery,
    ) -> Outcome<Response> {
        Ok(self.reader_chapter(&caller, &item_id, &query.path).await?.into())
    }

    async fn get_reader_words(&self, caller: Caller, item_id: String, n: String) -> Outcome<ReaderWords> {
        Ok(self.reader_words(&caller, &item_id, &n).await?.into())
    }

    async fn search_reader(&self, caller: Caller, item_id: String, query: SearchReaderQuery) -> Outcome<ReaderHits> {
        Ok(self.reader_search(&caller, &item_id, &query.q).await?.into())
    }

    async fn get_item_file(&self, caller: Caller, item_id: String) -> Outcome<Response> {
        Ok(self.title_file(caller, item_id).await?.into())
    }

    async fn stream_item_audio(&self, caller: Caller, item_id: String) -> Outcome<Response> {
        Ok(self.stream_audio(caller, item_id).await?.into())
    }
}

impl App {
    /// The modules someone may be told of by name, which are those they aren't kept from. None: every module. When the
    /// modules aren't running nobody can say what one is about, so none is told of.
    pub(super) fn told_modules(&self, viewer: &wms_core::Viewer) -> Option<Vec<String>> {
        match &self.modules {
            Some(modules) => modules.told(&super::modules::acting(viewer)),
            None => viewer.limits.keeps_from_some().then(Vec::new),
        }
    }

    /// Whether someone may use the module whose player this route is.
    pub(super) fn may_play_with(&self, viewer: &wms_core::Viewer, route: &str) -> bool {
        let module = wms_modules::route_module(route);
        self.told_modules(viewer).is_none_or(|told| module.is_some_and(|m| told.iter().any(|t| t == m)))
    }

    /// Refuses a title that plays in a module they are kept from: not in the server's own player instead either, and
    /// without naming it.
    pub(crate) async fn check_player(&self, viewer: &wms_core::Viewer, item: i64) -> Result<(), Problem> {
        let route = self.library.item_modules(item).await.map_err(library_problem)?.play_route;
        if route.is_some_and(|r| !self.may_play_with(viewer, &r)) { Err(Problem::forbidden()) } else { Ok(()) }
    }

    /// Titles as the caller sees them, each with where they got to.
    pub(super) async fn shown(&self, caller: &Caller, found: Vec<lib::Item>) -> Result<Vec<Item>, Problem> {
        let viewer = caller.viewer()?;
        let told = self.told_modules(viewer);
        let ids: Vec<i64> = found.iter().map(|i| i.id).collect();
        let mut kept = self.library.progress_of(viewer, &ids).await.map_err(library_problem)?;
        let secret = self.spoilers(viewer, &found).await;
        Ok(found
            .into_iter()
            .map(|i| {
                let started = kept.remove(&i.id).map(progress);
                item(untold(i, started.as_ref(), secret), started, told.as_deref())
            })
            .collect())
    }
}

impl App {
    /// The short clip of a live photo, or the range of it asked for, for someone who may see the photo.
    pub(super) async fn motion_clip(
        &self,
        viewer: &wms_core::Viewer,
        id: i64,
        range: Option<&str>,
    ) -> Outcome<Response> {
        let clip = self.library.item_motion(viewer, id).await.map_err(library_problem)?;
        let clip = std::path::PathBuf::from(clip.ok_or_else(|| Problem::not_found().detail("There is no clip."))?);
        let mime = match clip.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("mov") => "video/quicktime",
            _ => "video/mp4",
        };
        let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
        let (clip, mime, written) = self.plays_for(may_see, clip, mime).await?;
        let size = std::fs::metadata(&clip).map_err(|_| Problem::not_found())?.len();
        super::offline::send_range_written(clip, size, range, mime, written)
    }
}
