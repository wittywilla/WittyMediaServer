// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages, the menu and the commands pages send, for the apps.

use std::collections::BTreeMap;
use std::path::PathBuf;

use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::Serialize;
use serde_json::Value;
use witty_client_api::types::{
    CommandRequest, FormFactor, GetMenuPersonalQuery, GetPagePersonalQuery, GetPictureQuery, GetSectionItemsQuery,
    GetTopShelfQuery, ListModuleRoutesQuery, ModuleRoute, ModuleRouteList, ModuleRoutes, PersonalChange, PersonalFor,
    ResetMenuPersonalQuery, ResetPagePersonalQuery, SaveMenuPersonalQuery, SavePagePersonalQuery, ScreenParams,
    ScreenRequest, TvSummary, UploadForCommandQuery,
};
use wms_api::server::{AccountsApi, ScreensApi};
use wms_api::{Outcome, Problem};
use wms_core::ArrangedFor;
use wms_library::{self as lib, ItemKind, PictureStore, StillOf};
use wms_pictures::{Rounding, SmallCopy, fit_width, read_header, snap_width, sniff};
use wms_screens::{Ask, Error, MENU_PAGE, Rendered, ServerCan, words::answer_texts};
use wms_words::counted;

use crate::api::{library_problem, not_a_letter, number, problem, signed::Holder};
use crate::{App, Caller};

/// The biggest picture file sent whole.
const MAX_SENT: u64 = 64 << 20;

/// A picture at an address that stays when the picture changes: tagged by its bytes and asked about before a kept
/// copy is shown.
pub(super) fn kept_picture(caller: &Caller, mime: &'static str, data: Vec<u8>) -> Response {
    let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
    for b in &data {
        sum = (sum ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    let tag = format!("\"{sum:016x}\"");
    let private = (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    let held = caller.if_none_match.as_deref().unwrap_or_default();
    let mut response = if held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag) {
        (StatusCode::NOT_MODIFIED, [private]).into_response()
    } else {
        ([private, (header::CONTENT_TYPE, HeaderValue::from_static(mime))], data).into_response()
    };
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        response.headers_mut().insert(header::ETAG, tag);
    }
    response
}

/// The file to send for a picture asked at a size: a smaller copy, made once and kept, when the picture is bigger.
pub(super) fn sized_copy(
    store: &PictureStore,
    location: &str,
    at: PathBuf,
    width: Option<u32>,
    height: Option<u32>,
) -> Option<PathBuf> {
    // The size it can be sent at is decided from its header.
    let opened = std::fs::File::open(&at).ok()?;
    // Not a picture that can be measured (a drawing, or one that can't be read): sent as it is, if it is a picture at
    // all, which the caller checks.
    let Ok(header) = read_header(std::io::BufReader::new(opened)) else { return Some(at) };
    let ask = fit_width(header.width, header.height, width, height)?;
    if ask >= header.width {
        return Some(at);
    }
    match store.small(location, ask).ok()? {
        SmallCopy::Made(path) => Some(path),
        SmallCopy::Original => Some(at),
    }
}

impl ScreensApi for App {
    async fn render_screen(&self, caller: Caller, screen_id: String, body: ScreenRequest) -> Outcome<Response> {
        let page = self.page_for(&caller, &screen_id, body).await?;
        self.renders.keep(caller.viewer()?.account.id, &page.etag, &page.json);
        Ok(answer(&caller, page).into())
    }

    async fn render_menu(&self, caller: Caller, body: ScreenRequest) -> Outcome<Response> {
        let menu = self.screens.menu(ask(&caller, body, self.server_can().await?)?).await.map_err(screen_problem)?;
        Ok(answer(&caller, menu).into())
    }

    async fn get_page_personal(
        &self,
        caller: Caller,
        screen_id: String,
        query: GetPagePersonalQuery,
    ) -> Outcome<Response> {
        self.arrangement(&caller, &screen_id, query.r#for, query.form_factor).await
    }

    async fn save_page_personal(
        &self,
        caller: Caller,
        screen_id: String,
        query: SavePagePersonalQuery,
        body: PersonalChange,
    ) -> Outcome<()> {
        let page = page_id(&screen_id)?;
        let viewer = caller.viewer()?;
        let device = device(query.form_factor);
        self.screens.arrange(viewer, page, whose(query.r#for), device, body.personal).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_page_personal(
        &self,
        caller: Caller,
        screen_id: String,
        query: ResetPagePersonalQuery,
    ) -> Outcome<()> {
        let page = page_id(&screen_id)?;
        let device = device(query.form_factor);
        self.core.put_back(caller.viewer()?, page, whose(query.r#for), device).await.map_err(problem)?;
        Ok(().into())
    }

    async fn get_menu_personal(&self, caller: Caller, query: GetMenuPersonalQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let (of, on) = (whose(query.r#for), device(query.form_factor));
        let kept = self.core.arrangement(viewer, MENU_PAGE, of, on).await.map_err(problem)?;
        let json = self.with_menu_extras(viewer, of, on, kept.unwrap_or_else(|| "{}".into())).await?;
        Ok(([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], json).into_response().into())
    }

    async fn save_menu_personal(
        &self,
        caller: Caller,
        query: SaveMenuPersonalQuery,
        body: PersonalChange,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let device = device(query.form_factor);
        let mut personal = body.personal;
        let extras = super::menu_extras::take(&mut personal)?;
        self.screens.arrange(viewer, MENU_PAGE, whose(query.r#for), device, personal).await.map_err(screen_problem)?;
        self.keep_menu_extras(viewer, whose(query.r#for), device, extras).await?;
        Ok(().into())
    }

    async fn reset_menu_personal(&self, caller: Caller, query: ResetMenuPersonalQuery) -> Outcome<()> {
        let device = device(query.form_factor);
        let viewer = caller.viewer()?;
        self.core.put_back(viewer, MENU_PAGE, whose(query.r#for), device).await.map_err(problem)?;
        self.keep_menu_extras(viewer, whose(query.r#for), device, Default::default()).await?;
        Ok(().into())
    }

    async fn get_section_items(
        &self,
        caller: Caller,
        screen_id: String,
        section_id: String,
        query: GetSectionItemsQuery,
    ) -> Outcome<Response> {
        let viewer = caller.viewer()?.clone();
        let GetSectionItemsQuery {
            cursor,
            starts_at,
            season,
            item,
            show,
            library,
            collection,
            person,
            album,
            artist,
            name,
            of,
            q,
            query: rest,
            platform,
            form_factor: device,
            width,
            height,
            scale_percent,
            locale,
        } = query;
        let query = rest.map(|rest| {
            url::form_urlencoded::parse(rest.as_bytes())
                .map(|(k, v)| (k.into_owned(), Value::from(v.into_owned())))
                .collect()
        });
        let params = params(ScreenParams {
            item,
            show,
            library,
            collection,
            person,
            album,
            artist,
            name,
            of,
            q,
            tab: None,
            query,
        });
        let asked = params.values().cloned().collect::<Vec<_>>();
        let holder = Holder::of(&viewer);
        // A device that doesn't say what it is gets a web browser's items.
        let ask = Ask {
            viewer,
            platform: platform.unwrap_or_else(|| "web".into()),
            form_factor: device.map_or("web", form_factor).into(),
            width: width.unwrap_or(1280).into(),
            height: height.unwrap_or(800).into(),
            scale_percent: scale_percent.unwrap_or(100).into(),
            locale: locale.unwrap_or_default(),
            capabilities: Vec::new(),
            native_views: Vec::new(),
            params,
            away: Some(caller.road.away),
            reached: caller.road.reached.clone(),
            server: self.server_can().await?,
            clock: caller.person_clock.clone(),
            kept: wms_screens::Kept::default(),
        };
        let offset = usize::try_from(cursor.unwrap_or(0)).unwrap_or(0);
        let season = season.unwrap_or_default();
        if let Some(text) = starts_at {
            let letter = wms_library::Letter::parse(&text).and_then(|_| text.chars().next());
            ask.kept.jump_to(letter.ok_or_else(not_a_letter)?);
        }
        let mut items =
            self.screens.section(ask, &screen_id, &section_id, offset, &season).await.map_err(screen_problem)?;
        self.mark_pictures(&mut items).await?;
        self.sign_outside(holder, &mut items, &asked);
        let private = (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        let json = (header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        Ok(([private, json], items).into_response().into())
    }

    async fn get_top_shelf(&self, caller: Caller, query: GetTopShelfQuery) -> Outcome<Response> {
        let class = query.device_class.unwrap_or_default();
        if !matches!(class.as_str(), "" | "hd" | "4k") {
            return Err(Problem::new(
                StatusCode::BAD_REQUEST,
                "invalid",
                "That didn't work. Reload the page and try again.",
            )
            .detail("`deviceClass` is hd or 4k.")
            .field("/deviceClass"));
        }
        let viewer = caller.viewer()?.clone();
        let mut shelf = self.screens.top_shelf(viewer, &class).await.map_err(screen_problem)?;
        if let Some(mark) = self.mark_pictures(&mut shelf.json).await? {
            add_to_tag(&mut shelf.etag, &mark);
        }
        Ok(answer(&caller, shelf).into())
    }

    async fn get_tv_summary(&self, caller: Caller, summary_id: String) -> Outcome<TvSummary> {
        let viewer = caller.viewer()?;
        if !summaries().any(|s| s == summary_id) {
            return Err(Problem::not_found());
        }
        let lines = self.summary_lines(viewer, &summary_id).await?;
        // A phone has to be on the home network to open these, and nobody away from it is told them.
        let addresses = if caller.origin.home {
            let own = caller.home_host.iter().filter(|h| !h.is_empty()).map(|h| format!("http://{h}"));
            let mut all: Vec<String> = own.chain(home_addresses(self.network.address().port())).collect();
            all.dedup();
            all
        } else {
            Vec::new()
        };
        Ok(TvSummary { id: summary_id, lines, addresses }.into())
    }

    async fn run_command(&self, caller: Caller, op: String, mut body: CommandRequest) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        if !valid_op(&op) {
            return Err(no_such_command());
        }
        // Nothing is carried out for these, so they are answered before the check of what was offered.
        if super::commands::IN_THE_APP.contains(&op.as_str()) {
            return Err(super::commands::in_the_app(&op));
        }
        // The page this person was sent has to have offered it; the command's own handler checks permission again.
        // A list of module entries answered to this session offers its commands too.
        if !self.screens.offered(viewer.session, &body.screen, &op)
            && !self.screens.listed(viewer.session, viewer.account.id, &op)
        {
            return Err(Problem::new(StatusCode::FORBIDDEN, "not_offered", "That page didn't offer this command")
                .detail("Ask for the page again: the command has to be on the page this device was last sent."));
        }
        // A module's command that is off for this person is refused before the module can have the file.
        self.may_command(viewer, &op).await?;
        let module = op.split_once(':').map(|(module, _)| module);
        // A command that one of the module's routes answers is confirmed on the way to the route.
        let route = match module {
            Some(_) => self.screens.module_command_route(&op).await.map_err(|e| Problem::internal(&e))?,
            None => None,
        };
        // Before a file is taken, which waits for one try: the app sends the command again with the password.
        let confirmed = match module {
            Some(module) if route.is_none() => self.confirmed_command(&caller, module, &op, &mut body).await?,
            _ => false,
        };
        // A file sent for this command is taken now, so a wrong or used ticket is refused before anything runs. It's
        // deleted when this is done with it.
        let upload = match body.params.as_ref().and_then(|p| p.get("upload")).filter(|t| !t.is_null()) {
            None => None,
            Some(ticket) => Some(
                self.uploads.take(viewer.account.id, &op, ticket.as_str().unwrap_or_default()).ok_or_else(|| {
                    Problem::new(StatusCode::GONE, "upload_gone", "The file sent for this isn't here any more").detail(
                        "Send the file again: a file waits an hour, for the account and the command it was sent for.",
                    )
                })?,
            ),
        };
        let holder = Holder::of(viewer);
        let mut asked = Vec::new();
        texts_in(&serde_json::to_value(&body).map_err(|e| Problem::internal(&e))?, &mut asked);
        let answer = match module {
            Some(module) => match &route {
                Some((method, path)) => self.routed_command(&caller, module, &op, (method, path), body).await?,
                None => self.module_command(&caller, module, &op, confirmed, body).await?,
            },
            None => self.area_command(&caller, &op, &body, upload.as_ref()).await?,
        };
        let (mut json, language) = self.said(&caller, answer)?;
        self.sign_outside(holder, &mut json, &asked);
        let headers = [
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::CONTENT_LANGUAGE, HeaderValue::from_static(language)),
        ];
        Ok((headers, json).into_response().into())
    }

    async fn upload_for_command(&self, _: Caller, _: UploadForCommandQuery) -> Outcome<Response> {
        // `uploads::before_router` answers every one of these before it gets here.
        Err(Problem::internal(&"an upload for a command reached the generated route"))
    }

    async fn get_picture(&self, caller: Caller, picture_id: String, query: GetPictureQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let none = || Problem::not_found().detail("There is no such picture.");
        // A picture of a title somebody looked up to wish for it.
        if let Some(token) = picture_id.strip_prefix("wish-") {
            return self.wish_picture(viewer, token).await;
        }
        // The id is a title and a role: "12-poster" (or "12-cover"), "12-backdrop", "12-logo" or "12-thumbnail"; a chapter's still,
        // "12-chapter-3"; a frame at a second, "12-scene-95"; a season's poster, "7-season-2"; or a person: "person-7".
        let person = match picture_id.strip_prefix("person-") {
            Some(n) => Some(number(n).map_err(|_| none())?),
            None => None,
        };
        let mut scene = None;
        let (mut item, role, chapter) = match person {
            Some(_) => (0, "poster", None),
            None => {
                // What follows a dot says which picture was meant; the one the title has now is sent.
                let named = picture_id.split_once('.').map_or(picture_id.as_str(), |(named, _)| named);
                let (item, role) = named.split_once('-').ok_or_else(none)?;
                let item = number(item).map_err(|_| none())?;
                if let Some(sec) = role.strip_prefix("scene-") {
                    scene = Some(sec.parse::<u32>().map_err(|_| none())?);
                }
                let season = match role.strip_prefix("season-") {
                    Some(n) => Some(n.parse::<u16>().map_err(|_| none())?),
                    None => None,
                };
                let (item, role) = match season {
                    Some(n) => {
                        let own = self.library.season_of(viewer, item, n.into()).await.map_err(library_problem)?;
                        let has = match own {
                            Some(id) => self
                                .library
                                .item_picture(viewer, id, "poster")
                                .await
                                .map_err(library_problem)?
                                .is_some(),
                            None => false,
                        };
                        match own.filter(|_| has) {
                            Some(id) => (id, "poster"),
                            None if query.strict == Some(true) => return Err(none()),
                            None => (item, "poster"),
                        }
                    }
                    None if scene.is_some() => (item, "chapter-0"),
                    // An album's or a song's cover, as lists and queues name it: the same picture as its poster.
                    None if role == "cover" => (item, "poster"),
                    None => (item, role),
                };
                match role.strip_prefix("chapter-") {
                    Some(n) => (item, "chapter", Some(n.parse::<usize>().map_err(|_| none())?)),
                    None => {
                        let mut roles = ["poster", "backdrop", "logo", "thumbnail"].into_iter();
                        (item, roles.find(|r| *r == role).ok_or_else(none)?, None)
                    }
                }
            }
        };
        let clamp = |n: i32| u32::try_from(n).unwrap_or(0).clamp(16, 3840);
        let (width, height) = (query.w.map(clamp), query.h.map(clamp));
        // Neither asked for: as stored, but never wider than the most a picture is asked at.
        let ask_width = if width.is_none() && height.is_none() { Some(3840) } else { width };
        let scan = self.scan()?;
        let pictures = scan.pictures();

        let stored = match (person, chapter) {
            (Some(id), _) => self.person_location(viewer, id, scan).await?.map(|l| (l, false)),
            (None, Some(_)) => None,
            (None, None) => self
                .library
                .item_picture(viewer, item, role)
                .await
                .map_err(library_problem)?
                .map(|f| (f.location, f.embedded)),
        };
        // A show with no picture of its own is shown by its first episode: that one's picture, or a frame of it.
        let mut stored = stored;
        if stored.is_none() && person.is_none() && chapter.is_none() && role != "logo" {
            let kind = self.library.item(viewer, item).await.map_err(library_problem)?.kind;
            if kind == ItemKind::Show
                && let Some(episode) = self.library.picture_episode(viewer, item).await.map_err(library_problem)?
            {
                item = episode;
                let found = self.library.item_picture(viewer, item, "thumbnail").await.map_err(library_problem)?;
                stored = found.map(|f| (f.location, f.embedded));
            }
        }
        // How far a photo stands turned; also says that this is a photo, whose picture can change at any time.
        let turn = match person {
            None if chapter.is_none() && role != "logo" => {
                self.library.photo_rotation(viewer, item).await.map_err(library_problem)?
            }
            _ => None,
        };
        let file: PathBuf = match stored {
            None if chapter.is_some() => {
                let n = chapter.unwrap_or(0);
                let ffmpeg = scan.ffmpeg().ok_or_else(none)?;
                let of = self.library.item_file(viewer, item).await.map_err(library_problem)?.ok_or_else(none)?;
                if !matches!(of.kind, ItemKind::Movie | ItemKind::Video | ItemKind::Episode) {
                    return Err(none());
                }
                // The moment the title's own file picks for the chapter, else where it starts.
                let info = self.library.wittyinfo_playback(item).await.map_err(library_problem)?;
                let at_ms = match info.scenes.get(n) {
                    _ if scene.is_some() => i64::from(scene.unwrap_or(0)) * 1000,
                    Some(scene) => scene.thumbnail_ms.unwrap_or(scene.start_ms),
                    None if info.scenes.is_empty() => {
                        let file = self.library.info_chapters(item).await.map_err(library_problem)?;
                        file.get(n).map(|c| (c.start_sec * 1000.0) as i64).ok_or_else(none)?
                    }
                    None => return Err(none()),
                };
                let store = scan.pictures_handle();
                let mtime = lib::mtime_secs(std::path::Path::new(&of.path));
                // Small: a chapter's picture is a thumbnail in a list.
                let still_width = snap_width(width.or(height).unwrap_or(480), Rounding::Down);
                tokio::task::spawn_blocking(move || {
                    let input = vec!["-i".to_owned(), of.path.clone()];
                    let still =
                        StillOf { input: &input, path: &of.path, mtime, size: of.size, runtime_sec: of.runtime_sec };
                    // Never past the end, where there is nothing to take.
                    let last = (of.runtime_sec - 1.0).max(0.0);
                    let at = (at_ms as f64 / 1000.0).clamp(0.0, last);
                    store.video_still_at(&still, at, still_width, &ffmpeg).ok()
                })
                .await
                .ok()
                .flatten()
                .ok_or_else(none)?
            }
            Some((mut location, embedded)) => {
                // A cover inside a song is taken out first; the file is inside the library, as `item_picture` saw.
                if embedded {
                    let (images, ffmpeg) = (scan.online().images.clone(), scan.ffmpeg());
                    location = tokio::task::spawn_blocking(move || {
                        lib::song_cover(&images, std::path::Path::new(&location), ffmpeg.as_ref())
                    })
                    .await
                    .ok()
                    .flatten()
                    .ok_or_else(none)?;
                }
                let original = pictures.path_of(&location).ok_or_else(none)?;
                let store = scan.pictures_handle();
                let at = original.clone();
                let quarter = turn.unwrap_or(0);
                tokio::task::spawn_blocking(move || {
                    if quarter != 0
                        && let Some(turned) = store.turned(&at, quarter, ask_width, height)
                    {
                        return Some(turned);
                    }
                    sized_copy(&store, &location, at, ask_width, height)
                })
                .await
                .ok()
                .flatten()
                .ok_or_else(none)?
            }
            // A photo is its own picture.
            None if turn.is_some() => {
                let ffmpeg = scan.ffmpeg();
                let of = self.library.item_file(viewer, item).await.map_err(library_problem)?.ok_or_else(none)?;
                let store = scan.pictures_handle();
                let size = (ask_width.map(|w| snap_width(w, Rounding::Up)), height);
                tokio::task::spawn_blocking(move || {
                    let mtime = lib::mtime_secs(std::path::Path::new(&of.path));
                    let still = StillOf { input: &[], path: &of.path, mtime, size: of.size, runtime_sec: 0.0 };
                    store.photo(&still, turn.unwrap_or(0), size, ffmpeg.as_ref()).ok()
                })
                .await
                .ok()
                .flatten()
                .ok_or_else(none)?
            }
            // A film or an episode with no picture yet shows a frame of itself, as the first server did.
            None if person.is_none() && matches!(role, "poster" | "backdrop" | "thumbnail") => {
                let ffmpeg = scan.ffmpeg().ok_or_else(none)?;
                let of = self.library.item_file(viewer, item).await.map_err(library_problem)?.ok_or_else(none)?;
                if !matches!(of.kind, ItemKind::Movie | ItemKind::Video | ItemKind::Episode) {
                    return Err(none());
                }
                let store = scan.pictures_handle();
                let mtime = lib::mtime_secs(std::path::Path::new(&of.path));
                let still_width = snap_width(width.or(height).unwrap_or(1280), Rounding::Down);
                tokio::task::spawn_blocking(move || {
                    let input = vec!["-i".to_owned(), of.path.clone()];
                    let still =
                        StillOf { input: &input, path: &of.path, mtime, size: of.size, runtime_sec: of.runtime_sec };
                    store.video_still(&still, still_width, &ffmpeg).ok()
                })
                .await
                .ok()
                .flatten()
                .ok_or_else(none)?
            }
            None => return Err(none()),
        };

        let (file, length, mtime) = tokio::task::spawn_blocking(move || -> Option<(PathBuf, u64, i64)> {
            let meta = std::fs::metadata(&file).ok()?;
            if !meta.is_file() || meta.len() > MAX_SENT {
                return None;
            }
            let mtime = lib::mtime_secs(&file);
            Some((file, meta.len(), mtime))
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(none)?;
        let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
        // What changes the answer: which picture, how it was asked, whether places are left in it, and the file sent
        // with its length and date. A checksum of those is enough for a tag, and no byte of the file is read for it.
        let tag = {
            let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
            let from = file.display();
            for b in format!("{picture_id}|{ask_width:?}x{height:?}|{turn:?}|{may_see}|{from}|{length}|{mtime}").bytes()
            {
                sum = (sum ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            format!("\"{sum:016x}\"")
        };
        let mut headers = HeaderMap::new();
        headers.insert(header::ETAG, HeaderValue::from_str(&tag).map_err(|e| Problem::internal(&e))?);
        // Private: the picture may belong to a title other accounts can't see. The address stays when another picture
        // is chosen or a photo is turned, so a kept copy is asked about before it is shown.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        let held = caller.if_none_match.as_deref().unwrap_or_default();
        if held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response().into());
        }
        let bytes =
            tokio::task::spawn_blocking(move || std::fs::read(&file).ok()).await.ok().flatten().ok_or_else(none)?;
        // Only pictures are ever sent, by what the bytes are: artwork comes from places the owner doesn't control.
        // A drawing is cleaned of scripts, outside references and the rest first, and sent sandboxed.
        let (mime, bytes, policy) = match sniff(&bytes) {
            // A photo's picture can be its own file, with what the camera noted in it.
            Some(kind) => {
                let bytes = super::places::picture_for(may_see, bytes).ok_or_else(none)?;
                (kind.mime(), bytes, "default-src 'none'; sandbox")
            }
            None => {
                let clean = wms_pictures::sanitize_svg(&bytes).map_err(|_| none())?;
                ("image/svg+xml", clean.into_bytes(), wms_pictures::SVG_CSP)
            }
        };
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        Ok((headers, bytes).into_response().into())
    }
}

/// The titles' pictures whose addresses are in a document: where each address's role ends, and whose picture it is.
/// Stills and people's photos aren't among them.
fn pictures_in(json: &[u8]) -> Vec<(usize, i64)> {
    const AT: &[u8] = b"/api/v2/pictures/";
    let (mut out, mut from) = (Vec::new(), 0);
    while let Some(n) = json.get(from..).and_then(|rest| rest.windows(AT.len()).position(|w| w == AT)) {
        let start = from + n + AT.len();
        from = start;
        let rest = &json[start..];
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let id = std::str::from_utf8(&rest[..digits]).ok().and_then(|d| d.parse::<i64>().ok());
        let (Some(id), Some(b'-')) = (id, rest.get(digits)) else { continue };
        let role = &rest[digits + 1..];
        let role = &role[..role.iter().take_while(|b| b.is_ascii_lowercase()).count()];
        let end = start + digits + 1 + role.len();
        let whole = json.get(end).is_none_or(|b| matches!(b, b'?' | b'"' | b'\\'));
        if whole && matches!(role, b"poster" | b"cover" | b"backdrop" | b"logo" | b"thumbnail") {
            out.push((end, id));
        }
    }
    out
}

/// Makes another entity tag of one, for what was changed in its document.
fn add_to_tag(etag: &mut String, mark: &str) {
    let tag = etag.trim_end_matches('"');
    let quote = if tag.len() < etag.len() { "\"" } else { "" };
    *etag = format!("{tag}.{mark}{quote}");
}

impl App {
    /// Puts the mark of which pictures a title has into each address of one in a document, so that an app that has kept
    /// the old picture asks for the new one. Gives a mark of them all, none when there was nothing to mark.
    async fn mark_pictures(&self, json: &mut Vec<u8>) -> Result<Option<String>, Problem> {
        let found = pictures_in(json);
        if found.is_empty() {
            return Ok(None);
        }
        let ids: std::collections::BTreeSet<i64> = found.iter().map(|(_, id)| *id).collect();
        let marks = self.library.picture_marks(ids.into_iter().collect()).await.map_err(library_problem)?;
        let mut marked = Vec::with_capacity(json.len() + found.len() * 9);
        let (mut from, mut sum) = (0, 0x811c_9dc5_u32);
        for (end, id) in found {
            let Some(mark) = marks.get(&id) else { continue };
            marked.extend_from_slice(&json[from..end]);
            marked.push(b'.');
            marked.extend_from_slice(mark.as_bytes());
            from = end;
            for b in mark.bytes() {
                sum = (sum ^ u32::from(b)).wrapping_mul(0x0100_0193);
            }
        }
        if from == 0 {
            return Ok(None);
        }
        marked.extend_from_slice(&json[from..]);
        *json = marked;
        Ok(Some(format!("{sum:08x}")))
    }

    /// Gives every `play` action of a document that names an outside address a signed one of this server's, for this
    /// sign-in. Whether anything changed.
    fn sign_outside(&self, holder: Holder, json: &mut Vec<u8>, asked: &[String]) -> bool {
        if !json.windows(6).any(|w| w == b"\"play\"") {
            return false;
        }
        let Ok(mut document) = serde_json::from_slice::<Value>(json) else { return false };
        let before = document.clone();
        let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
        self.signed.sign_plays(holder, &mut document, &asked);
        match serde_json::to_vec(&document) {
            Ok(after) if document != before => {
                *json = after;
                true
            }
            _ => false,
        }
    }

    /// What a command answered, its words in the language of whoever ran it, and that language.
    fn said(&self, caller: &Caller, answer: Value) -> Result<(Vec<u8>, &'static str), Problem> {
        let mut answer: witty_screens::Answer = serde_json::from_value(answer).map_err(|e| Problem::internal(&e))?;
        let words = caller.words(&self.core);
        answer_texts(&mut answer, &mut |s| words.put(s));
        Ok((serde_json::to_vec(&answer).map_err(|e| Problem::internal(&e))?, words.language()))
    }

    /// Where a person's photo is kept. A photo that is still a web address is fetched once, through the guarded
    /// transport, and kept in the image cache; one beside the media is given only when it lies inside a library folder.
    async fn person_location(
        &self,
        viewer: &wms_core::Viewer,
        id: i64,
        scan: &crate::Scan,
    ) -> Result<Option<String>, Problem> {
        let Some(photo) = self.library.person_photo(viewer, id).await.map_err(library_problem)? else {
            return Ok(None);
        };
        if !(photo.starts_with("http://") || photo.starts_with("https://")) {
            return Ok(Some(photo));
        }
        let Some(kept) = scan.fetch_picture(&photo).await else { return Ok(None) };
        self.library.set_person_photo(id, &kept).await.map_err(library_problem)?;
        Ok(Some(kept))
    }

    /// What a television shows in place of an editor it doesn't offer: a few lines of what is set now. Each line is
    /// only what the asker may already see; the administrators' screens say nothing to anyone else.
    async fn summary_lines(&self, viewer: &wms_core::Viewer, id: &str) -> Result<Vec<String>, Problem> {
        let mut lines = Vec::new();
        if id == "libraries" {
            let libraries = self.core.libraries(viewer).await.map_err(problem)?;
            lines.push(plural(libraries.len(), "library", "libraries"));
            let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
            for l in &libraries {
                *kinds.entry(l.kind.word()).or_default() += 1;
            }
            if !kinds.is_empty() {
                lines.push(kinds.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", "));
            }
            return Ok(lines);
        }
        if !viewer.is_admin() {
            return Ok(lines);
        }
        match id {
            "modules" => {
                if let Some(modules) = self.modules.as_ref() {
                    let all = modules.list().await.map_err(|e| Problem::internal(&e))?;
                    let on = all.iter().filter(|m| m.enabled).count();
                    lines.push(plural(on, "module in use", "modules in use"));
                }
            }
            "backup" => {
                if let Some(backup) = self.backup.as_ref() {
                    let s = backup.schedule();
                    lines.push(match s.frequency {
                        wms_backup::schedule::Frequency::Off => "Automatic backups: off".to_owned(),
                        wms_backup::schedule::Frequency::Daily => {
                            format!("Automatic backups: daily at {:02}:00, keeping {}", s.hour, s.keep)
                        }
                        wms_backup::schedule::Frequency::Weekly => {
                            format!("Automatic backups: weekly at {:02}:00, keeping {}", s.hour, s.keep)
                        }
                    });
                }
            }
            "transcoding" => {
                let settings = self.core.settings().await.map_err(problem)?;
                lines.push(match settings.hw_encoders.as_str() {
                    "" | "none" => "Graphics chip: not used".to_owned(),
                    chips => format!("Graphics chip: {chips}"),
                });
            }
            "network" => lines.push(format!("Listening on {}", self.network.address())),
            "remote" => {
                let settings = self.core.settings().await.map_err(problem)?;
                lines.push(if settings.remote_control { "On" } else { "Off" }.to_owned());
            }
            _ => {}
        }
        Ok(lines)
    }

    /// The arrangement kept for a page or the menu, as JSON: an empty object when nothing is changed.
    async fn arrangement(
        &self,
        caller: &Caller,
        page: &str,
        whose_: PersonalFor,
        on: Option<FormFactor>,
    ) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let page = if page == MENU_PAGE { page } else { page_id(page)? };
        let kept = self.core.arrangement(viewer, page, whose(whose_), device(on)).await.map_err(problem)?;
        let json = kept.unwrap_or_else(|| "{}".into());
        Ok(([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], json).into_response().into())
    }

    /// Runs one of the server's own commands, answering WittyScreens' Answer: those of the server's own areas (the
    /// sign-ins, setup, the administrators' pages and the pages about people) here, and every other one where the
    /// pages' buttons are (`commands`).
    async fn area_command(
        &self,
        caller: &Caller,
        op: &str,
        body: &CommandRequest,
        upload: Option<&crate::uploads::Taken>,
    ) -> Result<Value, Problem> {
        let viewer = caller.viewer()?;
        match op {
            "session.end" => {
                // One of this person's sessions, or without one (or as `current`) the one they are using.
                let session = match body.params.as_ref().and_then(|p| p.get("session")) {
                    None | Some(Value::Null) => viewer.session,
                    Some(Value::Number(n)) => n.as_i64().ok_or_else(no_such_session)?,
                    Some(Value::String(s)) if matches!(s.trim(), "" | "current") => viewer.session,
                    Some(Value::String(s)) => s.trim().parse().map_err(|_| no_such_session())?,
                    Some(_) => return Err(no_such_session()),
                };
                self.core.sign_out(viewer, session).await.map_err(problem)?;
                self.screens.forget(session);
                let answer = if session == viewer.session {
                    witty_screens::Answer::go(witty_screens::Action::navigate("/"))
                } else {
                    witty_screens::Answer::refresh().with_message("Signed out on that device.", "success")
                };
                serde_json::to_value(answer).map_err(|e| Problem::internal(&e))
            }
            "sessions.endOthers" => {
                let ended = self.delete_other_sessions(caller.clone()).await?.into_value().ended;
                let words = match ended {
                    0 => "You weren't signed in anywhere else.".to_owned(),
                    n => counted(
                        "Signed out on {count} other device.",
                        "Signed out on {count} other devices.",
                        n.try_into().unwrap_or_default(),
                    ),
                };
                serde_json::to_value(witty_screens::Answer::refresh().with_message(words, "success"))
                    .map_err(|e| Problem::internal(&e))
            }
            // A module's setup step, gone through in first-run setup or put off (the Dismiss of its notice on Home).
            "setup.done" => self.end_setup_step(caller, body, false).await,
            "setup.skip" => self.end_setup_step(caller, body, true).await,
            // "Later" on Home's notice of a newer server.
            "update.later" => self.put_off_update(caller, body).await,
            // A module's settings when a module is named or the page is one's, and the server's otherwise.
            "settings.save" if self.for_a_module(body).await? => self.save_module_settings(caller, body).await,
            // The server's own areas' commands, declared with the screens; each handler checks permission again.
            "settings.save" => self.admin_command(caller, op, body, upload).await,
            op if wms_admin_screens::is_command(op) && op.starts_with("admin.") => {
                self.admin_command(caller, op, body, upload).await
            }
            op if wms_admin_screens::is_command(op) => self.people_command(caller, op, body, upload).await,
            // What the buttons of the pages do, and the commands this server knows but doesn't run yet.
            _ => self.server_command(caller, op, body).await,
        }
    }
}

fn no_such_session() -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
        .detail("`session` is the number of one of your sessions.")
        .field("/params/session")
}

pub(super) fn no_such_command() -> Problem {
    Problem::not_found().detail("There's no such command.")
}

/// A command's name: a server's (library.rescan) or a module's (<module>:<op>), letters, digits, dots and dashes.
fn valid_op(op: &str) -> bool {
    let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    match op.split_once(':') {
        Some((module, name)) => word(module) && word(name),
        None => word(op),
    }
}

/// A form factor in WittyScreens' words.
pub(crate) fn form_factor(f: FormFactor) -> &'static str {
    match f {
        FormFactor::Tv => "tv",
        FormFactor::Phone => "phone",
        FormFactor::Tablet => "tablet",
        FormFactor::Desktop => "desktop",
        // A device the contract doesn't know yet gets the web's pages.
        FormFactor::Web | FormFactor::Unknown => "web",
        FormFactor::Headset => "headset",
    }
}

/// The kind of device an arrangement is kept for: "" for any.
fn device(f: Option<FormFactor>) -> &'static str {
    f.map(form_factor).unwrap_or_default()
}

/// Who asks, from the session, and on what, from the request.
pub(crate) fn ask(caller: &Caller, body: ScreenRequest, server: ServerCan) -> Result<Ask, Problem> {
    let viewer = caller.viewer()?.clone();
    Ok(Ask {
        viewer,
        platform: body.platform,
        form_factor: form_factor(body.form_factor).into(),
        width: body.width.into(),
        height: body.height.into(),
        scale_percent: body.scale_percent.into(),
        locale: body.locale,
        capabilities: body.capabilities.unwrap_or_default(),
        native_views: body.native_views.unwrap_or_default(),
        params: body.params.map(params).unwrap_or_default(),
        away: Some(caller.road.away),
        reached: caller.road.reached.clone(),
        server,
        clock: caller.person_clock.clone(),
        kept: wms_screens::Kept::default(),
    })
}

/// Every text in what was sent, however deep.
fn texts_in(sent: &Value, found: &mut Vec<String>) {
    match sent {
        Value::String(text) => found.push(text.clone()),
        Value::Array(all) => all.iter().for_each(|v| texts_in(v, found)),
        Value::Object(map) => map.iter().for_each(|(name, v)| {
            found.push(name.clone());
            texts_in(v, found);
        }),
        _ => {}
    }
}

/// The longest value a page's address gives (`ScreenParams.query`), and the most of them that are read.
const QUERY_VALUE: usize = 300;
const QUERY_VALUES: usize = 40;

/// What a page is about, by the routes table's names, and the rest of its address (tab, sort, a filter), which never
/// replaces those. A value that isn't a text, or is too long, is left out.
pub(crate) fn params(p: ScreenParams) -> BTreeMap<String, String> {
    let ScreenParams { item, show, library, collection, person, album, artist, name, of, q, tab, query } = p;
    let mut all: BTreeMap<String, String> = query
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| match v {
            Value::String(v) if v.chars().count() <= QUERY_VALUE => Some((k, v)),
            _ => None,
        })
        .take(QUERY_VALUES)
        .collect();
    let named = [
        ("item", item),
        ("show", show),
        ("library", library),
        ("collection", collection),
        ("person", person),
        ("album", album),
        ("artist", artist),
        ("name", name),
        ("of", of),
        ("q", q),
        ("tab", tab),
    ];
    all.extend(named.into_iter().filter_map(|(k, v)| v.map(|v| (k.to_owned(), v))));
    all
}

/// JSON as it is, never kept by a shared cache.
pub(crate) fn json_answer(value: &impl Serialize) -> Result<Response, Problem> {
    let json = serde_json::to_vec(value).map_err(|e| Problem::internal(&e))?;
    let private = (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    Ok(([private, (header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], json).into_response())
}

/// JSON with an entity tag made from it, or 304 when the device already has it.
pub(crate) fn tagged(caller: &Caller, kind: &str, json: Vec<u8>) -> Response {
    use sha2::{Digest, Sha256};
    let sum = Sha256::digest(&json);
    let etag = format!("W/\"{kind}-{}\"", sum.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>());
    with_tag(caller, json, &etag)
}

/// The ids of the summaries the catalogue's tvLevels name.
fn summaries() -> impl Iterator<Item = &'static str> {
    let screens = &witty_screens::catalogue::catalogue().tv_levels.screens;
    screens.iter().map(|s| s.summary.as_str()).filter(|s| !s.is_empty())
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The server's addresses on the home network, for a television's QR code.
fn home_addresses(port: u16) -> Vec<String> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else { return Vec::new() };
    let mut out: Vec<String> = interfaces
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(v4) if v4.is_private() => Some(format!("http://{v4}:{port}")),
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    out.truncate(4);
    out
}

/// The document with its entity tag, or 304 when the device already has it. Never kept by a shared cache: it's one
/// person's.
fn answer(caller: &Caller, rendered: Rendered) -> Response {
    let mut response = with_tag(caller, rendered.json, &rendered.etag);
    response.headers_mut().insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(rendered.language));
    response
}

/// JSON under this entity tag, or 304 when the device already has it. Never kept by a shared cache.
fn with_tag(caller: &Caller, json: Vec<u8>, etag: &str) -> Response {
    let private = (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    let has = caller
        .if_none_match
        .as_deref()
        .is_some_and(|tags| tags.split(',').map(str::trim).any(|t| t == etag || t == "*"));
    let mut response = if has {
        (StatusCode::NOT_MODIFIED, [private]).into_response()
    } else {
        ([private, (header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], json).into_response()
    };
    if let Ok(etag) = HeaderValue::from_str(etag) {
        response.headers_mut().insert(header::ETAG, etag);
    }
    response
}

impl App {
    /// A page as this sign-in is sent it: addresses that apps outside the web app need are signed, and the tag says so.
    pub(crate) async fn page_for(
        &self,
        caller: &Caller,
        screen_id: &str,
        body: ScreenRequest,
    ) -> Result<Rendered, Problem> {
        let ask = ask(caller, body, self.server_can().await?)?;
        let (holder, asked) = (Holder::of(&ask.viewer), ask.params.values().cloned().collect::<Vec<_>>());
        let mut page = self.screens.page(ask, screen_id).await.map_err(screen_problem)?;
        if let Some(mark) = self.mark_pictures(&mut page.json).await? {
            add_to_tag(&mut page.etag, &mark);
        }
        if self.sign_outside(holder, &mut page.json, &asked) {
            // Signed addresses are for this sign-in and its limits, and end with the server's run: so does the tag.
            add_to_tag(&mut page.etag, &self.signed.mark(holder));
        }
        Ok(page)
    }

    /// The routes of the modules this person may open the pages of.
    pub(super) async fn module_routes(&self, caller: &Caller, query: ListModuleRoutesQuery) -> Outcome<Response> {
        // The device's kind alone: a page may be only for some.
        let ask = Ask {
            viewer: caller.viewer()?.clone(),
            platform: query.platform.unwrap_or_else(|| "web".into()),
            form_factor: query.form_factor.map_or("web", form_factor).into(),
            width: 1280,
            height: 800,
            scale_percent: 100,
            locale: String::new(),
            capabilities: Vec::new(),
            native_views: Vec::new(),
            params: BTreeMap::new(),
            away: Some(caller.road.away),
            reached: caller.road.reached.clone(),
            server: self.server_can().await?,
            clock: caller.person_clock.clone(),
            kept: wms_screens::Kept::default(),
        };
        let all = self.screens.module_routes(&ask).await.map_err(screen_problem)?;
        let modules = all
            .into_iter()
            .map(|(id, routes)| ModuleRoutes {
                id,
                routes: routes
                    .into_iter()
                    .map(|r| ModuleRoute {
                        pattern: r.pattern,
                        page: r.page,
                        params: r.params.into_iter().map(|(name, from)| (name, from.into())).collect(),
                    })
                    .collect(),
            })
            .collect();
        let json = serde_json::to_vec(&ModuleRouteList { modules }).map_err(|e| Problem::internal(&e))?;
        // A checksum of the answer is enough for its tag.
        let sum =
            json.iter().fold(0xcbf2_9ce4_8422_2325_u64, |s, b| (s ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
        Ok(with_tag(caller, json, &format!("\"{sum:016x}\"")).into())
    }
}

pub(crate) fn screen_problem(error: Error) -> Problem {
    match error {
        Error::NotFound => Problem::not_found(),
        Error::Core(e) => problem(e),
        Error::Failed(why) => Problem::internal(&why),
        e @ Error::NotByName => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(e.to_string())
                .field("/startsAt")
        }
        Error::Invalid(wrong) => wrong.into_iter().fold(
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", "Check what you entered"),
            |p, (field, detail)| p.wrong(field, detail),
        ),
        Error::Busy(wait) => Problem::new(StatusCode::TOO_MANY_REQUESTS, "busy", "Too many at once")
            .detail("Try again in a moment.")
            .retry_after(wait),
    }
}

pub(crate) fn whose(of: PersonalFor) -> ArrangedFor {
    match of {
        PersonalFor::Everyone => ArrangedFor::Everyone,
        // The contract's check lets only the two words through.
        _ => ArrangedFor::Me,
    }
}

/// A page's ID as the address gave it: the catalogue's IDs are short words.
fn page_id(id: &str) -> Result<&str, Problem> {
    let fine = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if fine { Ok(id) } else { Err(Problem::not_found()) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{params, valid_op};

    #[test]
    fn a_command_is_a_server_name_or_a_module_and_a_name() {
        assert!(valid_op("library.rescan"));
        assert!(valid_op("wittyplay:room.create"));
        for bad in ["", ":x", "x:", "a b", "../x", "a:b:c"] {
            assert!(!valid_op(bad), "{bad}");
        }
    }

    #[test]
    fn the_rest_of_a_pages_address_reaches_it() {
        let long = "x".repeat(301);
        let asked = serde_json::json!({
            "library": "7",
            "query": {"sort": "added", "desc": "1", "genre": "Drama", "library": "8", "season": 2, "search": long},
        });
        let got = params(serde_json::from_value(asked).unwrap());
        let want = [("desc", "1"), ("genre", "Drama"), ("library", "7"), ("sort", "added")];
        assert_eq!(got.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(), want);
    }
}
