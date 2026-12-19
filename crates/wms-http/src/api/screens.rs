// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages, the menu and the commands pages send, for the apps.

use std::collections::BTreeMap;

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde_json::{Value, json};
use witty_client_api::types::{
    CommandRequest, FormFactor, GetMenuPersonalQuery, GetPagePersonalQuery, PersonalChange, PersonalFor,
    ResetMenuPersonalQuery, ResetPagePersonalQuery, SaveMenuPersonalQuery, SavePagePersonalQuery, ScreenParams,
    ScreenRequest, UploadFileQuery, UploadTicket,
};
use wms_api::server::ScreensApi;
use wms_api::{Outcome, Problem, rt};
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

    async fn upload_file(&self, caller: Caller, query: UploadFileQuery, mut body: rt::Upload) -> Outcome<UploadTicket> {
        use tokio::io::AsyncWriteExt;
        let viewer = caller.viewer()?;
        let not_offered = || {
            Problem::new(StatusCode::FORBIDDEN, "not_offered", "That page didn't offer this upload")
                .detail("Ask for the page again: the upload has to be on the page this device was last sent.")
        };
        let (screen, name) = query.action.rsplit_once('/').ok_or_else(not_offered)?;
        let action = self.screens.upload_offered(viewer.session, screen, name).ok_or_else(not_offered)?;
        if !action.takes(&body.kind) {
            return Err(Problem::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "wrong_type",
                "This kind of file isn't taken here",
            )
            .detail(format!("Send one of: {}.", action.accept.join(", "))));
        }
        body.at_most(usize::try_from(action.max_bytes).unwrap_or(usize::MAX))?;
        let account = viewer.account.id;
        let refused = |r: crate::uploads::Refused| match r {
            crate::uploads::Refused::TooMany => {
                Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many", "Too many files are waiting")
                    .detail("Finish what the files sent already are for, or wait an hour.")
            }
            crate::uploads::Refused::Io(e) => Problem::internal(&e),
        };
        let file = self.uploads.file(account).map_err(refused)?;
        let mut out = tokio::fs::File::from_std(file.reopen().map_err(|e| Problem::internal(&e))?);
        let mut size = 0u64;
        while let Some(piece) = body.chunk().await? {
            size += piece.len() as u64;
            out.write_all(&piece).await.map_err(|e| Problem::internal(&e))?;
        }
        out.flush().await.map_err(|e| Problem::internal(&e))?;
        drop(out);
        let ticket = self.uploads.keep(account, &action.op, file).map_err(refused)?;
        let expires = jiff::Timestamp::now() + crate::uploads::KEPT;
        Ok(UploadTicket { upload: ticket, size: size as i64, expires_at: expires.to_string() }.into())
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
        // A file sent for this command is taken now, so a wrong ticket is refused before anything runs; it's deleted
        // when the command is done with it.
        let upload = match body.params.as_ref().and_then(|p| p.get("upload")) {
            None => None,
            Some(ticket) => {
                let ticket = ticket.as_str().unwrap_or_default();
                let taken = self.uploads.take(viewer.account.id, &op, ticket);
                if let Some(t) = &taken {
                    tracing::info!(op, bytes = t.size, file = %t.path().display(), "a command takes the file sent for it");
                }
                Some(taken.ok_or_else(|| {
                    Problem::new(StatusCode::GONE, "upload_gone", "The file sent for this isn't here any more").detail(
                        "Send the file again: a file waits an hour, for the account and the command it was sent for.",
                    )
                })?)
            }
        };
        let answer = match op.split_once(':') {
            Some((module, _)) => self.module_command(module, &op).await?,
            None => self.server_command(&caller, &op, &body, upload.as_ref()).await?,
        };
        let json = serde_json::to_vec(&answer).map_err(|e| Problem::internal(&e))?;
        Ok(([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], json).into_response().into())
    }
}

impl App {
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
        _body: &CommandRequest,
        _upload: Option<&crate::uploads::Taken>,
    ) -> Result<Value, Problem> {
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

/// What a page is about, by the routes table's names.
fn params(p: ScreenParams) -> BTreeMap<String, String> {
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
