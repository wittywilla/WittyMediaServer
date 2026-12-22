// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages, the menu and the commands pages send, for the apps.

use std::collections::BTreeMap;
use std::path::PathBuf;

use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde_json::Value;
use witty_client_api::types::{
    CommandRequest, FormFactor, GetMenuPersonalQuery, GetPagePersonalQuery, GetPictureQuery, PersonalChange,
    PersonalFor, ResetMenuPersonalQuery, ResetPagePersonalQuery, SaveMenuPersonalQuery, SavePagePersonalQuery,
    ScreenParams, ScreenRequest, UploadForCommandQuery,
};
use wms_api::server::{AccountsApi, ScreensApi};
use wms_api::{Outcome, Problem};
use wms_core::ArrangedFor;
use wms_library::{self as lib, ItemKind, StillOf};
use wms_pictures::{Rounding, SmallCopy, fit_width, read_header, snap_width, sniff};
use wms_screens::{Ask, Error, MENU_PAGE, Rendered, words::answer_texts};
use wms_words::counted;

use crate::api::{library_problem, number, problem};
use crate::{App, Caller};

/// The biggest picture file sent whole.
const MAX_SENT: u64 = 64 << 20;

impl ScreensApi for App {
    async fn render_screen(&self, caller: Caller, screen_id: String, body: ScreenRequest) -> Outcome<Response> {
        let page = self.screens.page(ask(&caller, body)?, &screen_id).await.map_err(screen_problem)?;
        Ok(answer(&caller, page).into())
    }

    async fn render_menu(&self, caller: Caller, body: ScreenRequest) -> Outcome<Response> {
        let menu = self.screens.menu(ask(&caller, body)?).await.map_err(screen_problem)?;
        Ok(answer(&caller, menu).into())
    }

    async fn get_page_personal(
        &self,
        caller: Caller,
        screen_id: String,
        query: GetPagePersonalQuery,
    ) -> Outcome<Response> {
        self.arrangement(&caller, &screen_id, query.r#for).await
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
        self.screens.arrange(viewer, page, whose(query.r#for), body.personal).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_page_personal(
        &self,
        caller: Caller,
        screen_id: String,
        query: ResetPagePersonalQuery,
    ) -> Outcome<()> {
        let page = page_id(&screen_id)?;
        self.core.put_back(caller.viewer()?, page, whose(query.r#for)).await.map_err(problem)?;
        Ok(().into())
    }

    async fn get_menu_personal(&self, caller: Caller, query: GetMenuPersonalQuery) -> Outcome<Response> {
        self.arrangement(&caller, MENU_PAGE, query.r#for).await
    }

    async fn save_menu_personal(
        &self,
        caller: Caller,
        query: SaveMenuPersonalQuery,
        body: PersonalChange,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.screens.arrange(viewer, MENU_PAGE, whose(query.r#for), body.personal).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_menu_personal(&self, caller: Caller, query: ResetMenuPersonalQuery) -> Outcome<()> {
        self.core.put_back(caller.viewer()?, MENU_PAGE, whose(query.r#for)).await.map_err(problem)?;
        Ok(().into())
    }

    async fn run_command(&self, caller: Caller, op: String, body: CommandRequest) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        if !valid_op(&op) {
            return Err(no_such_command());
        }
        // The page this person was sent has to have offered it; the command's own handler checks permission again.
        if !self.screens.offered(viewer.session, &body.screen, &op) {
            return Err(Problem::new(StatusCode::FORBIDDEN, "not_offered", "That page didn't offer this command")
                .detail("Ask for the page again: the command has to be on the page this device was last sent."));
        }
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
        let answer = match op.split_once(':') {
            Some((module, _)) => self.module_command(module, &op).await?,
            None => self.server_command(&caller, &op, &body, upload.as_ref()).await?,
        };
        let (json, language) = self.said(&caller, answer)?;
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
        // The id is a title and a role: "12-poster", "12-backdrop", "12-logo" or "12-thumbnail"; a chapter's still,
        // "12-chapter-3"; a frame at a second, "12-scene-95"; a season's poster, "7-season-2"; or a person: "person-7".
        let person = match picture_id.strip_prefix("person-") {
            Some(n) => Some(number(n).map_err(|_| none())?),
            None => None,
        };
        let mut scene = None;
        let (mut item, role, chapter) = match person {
            Some(_) => (0, "poster", None),
            None => {
                let (item, role) = picture_id.split_once('-').ok_or_else(none)?;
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
            (Some(id), _) => self.person_location(viewer, id, scan).await?,
            (None, Some(_)) => None,
            (None, None) => {
                self.library.item_picture(viewer, item, role).await.map_err(library_problem)?.map(|f| f.location)
            }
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
                stored = found.map(|f| f.location);
            }
        }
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
            Some(location) => {
                let original = pictures.path_of(&location).ok_or_else(none)?;
                let store = scan.pictures_handle();
                let at = original.clone();
                // The size it can be sent at is decided from its header; the copy is made once and kept.
                tokio::task::spawn_blocking(move || -> Option<PathBuf> {
                    let opened = std::fs::File::open(&at).ok()?;
                    // Not a picture that can be measured (a drawing, or one that can't be read): sent as it is, if
                    // it is a picture at all, which is checked below.
                    let Ok(header) = read_header(std::io::BufReader::new(opened)) else { return Some(at) };
                    let ask = fit_width(header.width, header.height, ask_width, height)?;
                    if ask >= header.width {
                        return Some(at);
                    }
                    match store.small(&location, ask).ok()? {
                        SmallCopy::Made(path) => Some(path),
                        SmallCopy::Original => Some(at),
                    }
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

        let sent = tokio::task::spawn_blocking(move || -> Option<(Vec<u8>, i64)> {
            let meta = std::fs::metadata(&file).ok()?;
            if !meta.is_file() || meta.len() > MAX_SENT {
                return None;
            }
            let mtime = lib::mtime_secs(&file);
            Some((std::fs::read(&file).ok()?, mtime))
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(none)?;
        let (bytes, mtime) = sent;
        // Only pictures are ever sent, by what the bytes are: artwork comes from places the owner doesn't control.
        // A drawing is cleaned of scripts, outside references and the rest first, and sent sandboxed.
        let (mime, bytes, policy) = match sniff(&bytes) {
            Some(kind) => (kind.mime(), bytes, "default-src 'none'; sandbox"),
            None => {
                let clean = wms_pictures::sanitize_svg(&bytes).map_err(|_| none())?;
                ("image/svg+xml", clean.into_bytes(), wms_pictures::SVG_CSP)
            }
        };
        // What changes the answer: which picture, how big it was asked, and the file's own length and date. A
        // checksum of those (not of the bytes) is enough for a tag, and cheap.
        let tag = {
            let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
            for b in format!("{picture_id}|{ask_width:?}x{height:?}|{}|{mtime}", bytes.len()).bytes() {
                sum = (sum ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            format!("\"{sum:016x}\"")
        };
        let mut headers = HeaderMap::new();
        headers.insert(header::ETAG, HeaderValue::from_str(&tag).map_err(|e| Problem::internal(&e))?);
        // Private: the picture may belong to a title other accounts can't see.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        let held = caller.if_none_match.as_deref().unwrap_or_default();
        if held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response().into());
        }
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        Ok((headers, bytes).into_response().into())
    }
}

impl App {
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

    /// The arrangement kept for a page or the menu, as JSON: an empty object when nothing is changed.
    async fn arrangement(&self, caller: &Caller, page: &str, whose_: PersonalFor) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let page = if page == MENU_PAGE { page } else { page_id(page)? };
        let kept = self.core.arrangement(viewer, page, whose(whose_)).await.map_err(problem)?;
        let json = kept.unwrap_or_else(|| "{}".into());
        Ok(([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], json).into_response().into())
    }

    /// Runs one of the server's own commands, answering WittyScreens' Answer.
    async fn server_command(
        &self,
        caller: &Caller,
        op: &str,
        body: &CommandRequest,
        upload: Option<&crate::uploads::Taken>,
    ) -> Result<Value, Problem> {
        let viewer = caller.viewer()?;
        match op {
            "refresh" => serde_json::to_value(witty_screens::Answer::refresh()).map_err(|e| Problem::internal(&e)),
            "session.end" => {
                // One of this person's sessions, or without one the one they are using.
                let session = match body.params.as_ref().and_then(|p| p.get("session")) {
                    None | Some(Value::Null) => viewer.session,
                    Some(Value::Number(n)) => n.as_i64().ok_or_else(no_such_session)?,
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
            // A module's setup step, put off (the Dismiss of its notice on Home) or gone through in first-run setup.
            "setup.skip" | "setup.done" => self.setup_step(caller, op, body).await,
            // The server's own areas' commands, declared with the screens; each handler checks permission again.
            "settings.save" => self.admin_command(caller, op, body, upload).await,
            op if wms_admin_screens::is_command(op) && op.starts_with("admin.") => {
                self.admin_command(caller, op, body, upload).await
            }
            op if wms_admin_screens::is_command(op) => self.people_command(caller, op, body).await,
            wms_library_screens::transcode::SAVE => self.transcode_manager_form(viewer, body.params.as_ref()).await,
            wms_library_screens::transcode::TEST => self.transcode_manager_look(viewer).await,
            wms_library_screens::transcode::SEND => {
                self.transcode_manager_send_item(viewer, body.item.as_deref()).await
            }
            // Commands this server knows (the catalogue's, and the areas') that it doesn't run yet.
            _ if self.screens.command(op).is_some() => Err(Problem::planned(op)),
            _ => Err(no_such_command()),
        }
    }

    /// `setup.skip` and `setup.done`, for administrators: a step that a module in use declares, named by
    /// `params.module` and `params.step`. Modules don't run in the Rust server yet, so none declares a step and every
    /// one is answered as not found; the server keeps no record of steps gone through until they do.
    async fn setup_step(&self, caller: &Caller, op: &str, body: &CommandRequest) -> Result<Value, Problem> {
        if !caller.viewer()?.is_admin() {
            return Err(Problem::forbidden());
        }
        let param = |name: &str| {
            body.params.as_ref().and_then(|p| p.get(name)).and_then(Value::as_str).map(str::trim).unwrap_or_default()
        };
        let (module, step) = (param("module"), param("step"));
        if module.is_empty() || step.is_empty() {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                .detail("A setup step is named by `module` and `step`.")
                .field(if module.is_empty() { "/params/module" } else { "/params/step" }));
        }
        let on = match self.modules.as_ref() {
            Some(m) => m.get(module).await.is_ok_and(|i| i.enabled),
            None => false,
        };
        if on {
            // The module is in use, but the Rust server can't ask it for its setup steps yet.
            return Err(Problem::planned(op));
        }
        Err(Problem::not_found().detail("No module in use has that setup step."))
    }

    /// Passes a module's command to it. Until the module system takes commands, an installed module's answer 501.
    async fn module_command(&self, module: &str, op: &str) -> Result<Value, Problem> {
        let on = match self.modules.as_ref() {
            Some(m) => m.get(module).await.is_ok_and(|i| i.enabled),
            None => false,
        };
        if on { Err(Problem::planned(op)) } else { Err(no_such_command()) }
    }
}

fn no_such_session() -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
        .detail("`session` is the number of one of your sessions.")
        .field("/params/session")
}

fn no_such_command() -> Problem {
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

/// Who asks, from the session, and on what, from the request.
fn ask(caller: &Caller, body: ScreenRequest) -> Result<Ask, Problem> {
    let viewer = caller.viewer()?.clone();
    let form_factor = match body.form_factor {
        FormFactor::Tv => "tv",
        FormFactor::Phone => "phone",
        FormFactor::Tablet => "tablet",
        FormFactor::Desktop => "desktop",
        // A device the contract doesn't know yet gets the web's pages.
        FormFactor::Web | FormFactor::Unknown => "web",
        FormFactor::Headset => "headset",
    };
    Ok(Ask {
        viewer,
        platform: body.platform,
        form_factor: form_factor.into(),
        width: body.width.into(),
        height: body.height.into(),
        scale_percent: body.scale_percent.into(),
        locale: body.locale,
        capabilities: body.capabilities.unwrap_or_default(),
        native_views: body.native_views.unwrap_or_default(),
        params: body.params.map(params).unwrap_or_default(),
    })
}

/// The longest value a page's address gives (`ScreenParams.query`), and the most of them that are read.
const QUERY_VALUE: usize = 300;
const QUERY_VALUES: usize = 40;

/// What a page is about, by the routes table's names, and the rest of its address (tab, sort, a filter), which never
/// replaces those. A value that isn't a text, or is too long, is left out.
fn params(p: ScreenParams) -> BTreeMap<String, String> {
    let ScreenParams { item, show, library, collection, person, album, artist, name, q, tab, query } = p;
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
        ("q", q),
        ("tab", tab),
    ];
    all.extend(named.into_iter().filter_map(|(k, v)| v.map(|v| (k.to_owned(), v))));
    all
}

/// The document with its entity tag, or 304 when the device already has it. Never kept by a shared cache: it's one
/// person's.
fn answer(caller: &Caller, rendered: Rendered) -> Response {
    let private = (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    let has = caller
        .if_none_match
        .as_deref()
        .is_some_and(|tags| tags.split(',').map(str::trim).any(|t| t == rendered.etag || t == "*"));
    let mut response = if has {
        (StatusCode::NOT_MODIFIED, [private]).into_response()
    } else {
        ([private, (header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], rendered.json).into_response()
    };
    if let Ok(etag) = HeaderValue::from_str(&rendered.etag) {
        response.headers_mut().insert(header::ETAG, etag);
    }
    response.headers_mut().insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(rendered.language));
    response
}

fn screen_problem(error: Error) -> Problem {
    match error {
        Error::NotFound => Problem::not_found(),
        Error::Core(e) => problem(e),
        Error::Failed(why) => Problem::internal(&why),
        Error::Invalid(wrong) => wrong.into_iter().fold(
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", "That arrangement isn't right"),
            |p, (field, detail)| p.wrong(field, detail),
        ),
    }
}

fn whose(of: PersonalFor) -> ArrangedFor {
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
