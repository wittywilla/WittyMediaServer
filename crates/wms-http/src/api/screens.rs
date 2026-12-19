// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages, the menu and the commands pages send, for the apps.

use std::collections::BTreeMap;

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde::Serialize;
use serde_json::{Value, json};
use witty_client_api::types::{
    CommandRequest, FormFactor, GetMenuPersonalQuery, GetPagePersonalQuery, GetSectionItemsQuery, GetTopShelfQuery,
    PersonalChange, PersonalFor, ResetMenuPersonalQuery, ResetPagePersonalQuery, SaveMenuPersonalQuery,
    SavePagePersonalQuery, ScreenParams, ScreenRequest, TvSummary,
};
use wms_api::server::ScreensApi;
use wms_api::{Outcome, Problem};
use wms_core::ArrangedFor;
use wms_screens::{Ask, Error, MENU_PAGE, Rendered};

use crate::api::problem;
use crate::{App, Caller};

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
        self.arrangement(&caller, MENU_PAGE, query.r#for, query.form_factor).await
    }

    async fn save_menu_personal(
        &self,
        caller: Caller,
        query: SaveMenuPersonalQuery,
        body: PersonalChange,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let device = device(query.form_factor);
        self.screens
            .arrange(viewer, MENU_PAGE, whose(query.r#for), device, body.personal)
            .await
            .map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_menu_personal(&self, caller: Caller, query: ResetMenuPersonalQuery) -> Outcome<()> {
        let device = device(query.form_factor);
        self.core.put_back(caller.viewer()?, MENU_PAGE, whose(query.r#for), device).await.map_err(problem)?;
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
            season,
            item,
            show,
            library,
            collection,
            person,
            album,
            artist,
            name,
            q,
            platform,
            form_factor: device,
            width,
            height,
            scale_percent,
            locale,
        } = query;
        let params = params(ScreenParams { item, show, library, collection, person, album, artist, name, q });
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
        };
        let offset = usize::try_from(cursor.unwrap_or(0)).unwrap_or(0);
        let season = season.unwrap_or_default();
        let items =
            self.screens.section(ask, &screen_id, &section_id, offset, &season).await.map_err(screen_problem)?;
        let private = (header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        let json = (header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        Ok(([private, json], items).into_response().into())
    }

    async fn get_top_shelf(&self, caller: Caller, query: GetTopShelfQuery) -> Outcome<Response> {
        let class = query.device_class.unwrap_or_default();
        if !matches!(class.as_str(), "" | "hd" | "4k") {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                .detail("`deviceClass` is hd or 4k.")
                .field("/deviceClass"));
        }
        let viewer = caller.viewer()?.clone();
        let shelf = self.screens.top_shelf(viewer, &class).await.map_err(screen_problem)?;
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
        let answer = match op.split_once(':') {
            Some((module, _)) => self.module_command(module, &op).await?,
            None => self.server_command(&caller, &op, &body).await?,
        };
        let json = serde_json::to_vec(&answer).map_err(|e| Problem::internal(&e))?;
        Ok(([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], json).into_response().into())
    }
}

impl App {
    /// The arrangement kept for a page or the menu, as JSON: an empty object when nothing is changed.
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

    /// Runs one of the server's own commands, answering WittyScreens' Answer.
    async fn server_command(&self, caller: &Caller, op: &str, _body: &CommandRequest) -> Result<Value, Problem> {
        let viewer = caller.viewer()?;
        match op {
            "refresh" => Ok(json!({"refresh": true})),
            "session.end" => {
                self.core.sign_out(viewer, viewer.session).await.map_err(problem)?;
                Ok(json!({"go": "/"}))
            }
            // Commands the catalogue lists that this server doesn't run yet.
            _ if witty_screens::catalogue::command(op).is_some() => Err(Problem::planned(op)),
            _ => Err(no_such_command()),
        }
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
pub(crate) fn ask(caller: &Caller, body: ScreenRequest) -> Result<Ask, Problem> {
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
    })
}

/// What a page is about, by the routes table's names.
pub(crate) fn params(p: ScreenParams) -> BTreeMap<String, String> {
    let ScreenParams { item, show, library, collection, person, album, artist, name, q } = p;
    [
        ("item", item),
        ("show", show),
        ("library", library),
        ("collection", collection),
        ("person", person),
        ("album", album),
        ("artist", artist),
        ("name", name),
        ("q", q),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| (k.to_owned(), v)))
    .collect()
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
    answer(caller, Rendered { json, etag })
}

/// The ids of the summaries the catalogue's tvLevels name.
fn summaries() -> impl Iterator<Item = &'static str> {
    let screens = witty_screens::catalogue::catalogue().tv_levels["screens"].as_array();
    screens.into_iter().flatten().filter_map(|s| s["summary"].as_str())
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
    response
}

pub(crate) fn screen_problem(error: Error) -> Problem {
    match error {
        Error::NotFound => Problem::not_found(),
        Error::Core(e) => problem(e),
        Error::Failed(why) => Problem::internal(&why),
        Error::Invalid(wrong) => wrong.into_iter().fold(
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", "What was sent isn't right"),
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
mod tests {
    use super::valid_op;

    #[test]
    fn a_command_is_a_server_name_or_a_module_and_a_name() {
        assert!(valid_op("library.rescan"));
        assert!(valid_op("wittyplay:room.create"));
        for bad in ["", ":x", "x:", "a b", "../x", "a:b:c"] {
            assert!(!valid_op(bad), "{bad}");
        }
    }
}
