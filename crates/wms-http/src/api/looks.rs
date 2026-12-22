// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the apps look: looks, themes, colours, where the frame's regions go, the server's logo and the setup preview.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde::Serialize;
use witty_client_api::types::{
    Colours, FormFactor, GetColoursQuery, GetPlacementsQuery, GetThemeQuery, LookChoice, LookChosen, LookInfo,
    LookList, LookPolicy, PersonalFor, PlacementsChange, PreviewLookQuery, RequiredChoice, ResetColoursQuery,
    ResetLookQuery, ResetPlacementsQuery, SavePlacementsQuery, SetColoursQuery, ThemeImport, ThemeList, ThemeSummary,
};
use wms_api::server::LooksApi;
use wms_api::{Outcome, Problem, rt};
use wms_core::ArrangedFor;

use crate::api::problem;
use crate::api::screens::{form_factor, json_answer, screen_problem, tagged, whose};
use crate::{App, Caller};

/// The picture types a logo may be.
const LOGO_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/svg+xml"];

impl LooksApi for App {
    async fn list_looks(&self, caller: Caller) -> Outcome<LookList> {
        let viewer = caller.viewer()?;
        let mut looks: Vec<&witty_screens::Experience> =
            witty_screens::catalogue::catalogue().experiences.iter().collect();
        looks.sort_by_key(|e| e.order);
        let policy = self.screens.look_policy().await.map_err(screen_problem)?;
        let (required_look, required_theme) = self.screens.required_of(viewer).await.map_err(screen_problem)?;
        let may = |id: &str| match &required_look {
            Some(r) => r.value == id,
            None => policy.allowed.is_empty() || policy.allowed.iter().any(|a| a == id),
        };
        let looks = looks
            .into_iter()
            .map(|e| LookInfo {
                allowed: may(&e.id),
                id: e.id.clone(),
                name: e.name.clone(),
                tagline: e.tagline.clone(),
                icon: e.icon.clone(),
                theme: Some(e.theme.clone()).filter(|t| !t.is_empty()),
            })
            .collect();
        let chosen = self
            .screens
            .looks_chosen(viewer)
            .await
            .map_err(screen_problem)?
            .into_iter()
            .map(|(own, key, c)| LookChosen {
                r#for: if own { PersonalFor::Me } else { PersonalFor::Everyone },
                form_factor: form_factor_of(&key),
                look: c.look,
                theme: Some(c.theme).filter(|t| !t.is_empty()),
            })
            .collect();
        let told = |r: witty_screens::RequiredPart| RequiredChoice {
            value: r.value,
            scope: r.scope,
            by: Some(r.by).filter(|s| !s.is_empty()),
            at: Some(r.at).filter(|s| !s.is_empty()),
        };
        Ok(LookList { looks, chosen, required_look: required_look.map(told), required_theme: required_theme.map(told) }
            .into())
    }

    async fn get_look_policy(&self, _: Caller) -> Outcome<Response> {
        let policy = self.screens.look_policy().await.map_err(screen_problem)?;
        Ok(json_answer(&policy)?.into())
    }

    async fn set_look_policy(&self, caller: Caller, body: LookPolicy) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let json = serde_json::to_value(body).map_err(|e| Problem::internal(&e))?;
        let policy = serde_json::from_value(json).map_err(|e| {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", "What was sent isn't right")
                .wrong("/", format!("isn't a look policy: {e}"))
        })?;
        self.screens.set_look_policy(viewer, policy).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn choose_look(&self, caller: Caller, body: LookChoice) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let choice = wms_screens::LookChoice { look: body.look, theme: body.theme.unwrap_or_default() };
        let device = body.form_factor.map(form_factor).unwrap_or_default();
        self.screens.choose_look(viewer, whose(body.r#for), device, Some(choice)).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_look(&self, caller: Caller, query: ResetLookQuery) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let device = query.form_factor.map(form_factor).unwrap_or_default();
        self.screens.choose_look(viewer, whose(query.r#for), device, None).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn get_look(&self, _: Caller, look_id: String) -> Outcome<Response> {
        let look = witty_screens::catalogue::experience(&look_id).ok_or_else(Problem::not_found)?;
        Ok(json_answer(look)?.into())
    }

    async fn list_themes(&self, _: Caller) -> Outcome<ThemeList> {
        let themes = self.screens.theme_list().await.map_err(screen_problem)?;
        let themes = themes
            .into_iter()
            .map(|t| ThemeSummary {
                id: t.id,
                name: t.name,
                description: Some(t.description).filter(|d| !d.is_empty()),
                scheme: t.scheme,
                builtin: t.builtin,
                preview: serde_json::to_value(t.preview).ok().and_then(|v| v.as_object().cloned()),
            })
            .collect();
        Ok(ThemeList { themes }.into())
    }

    async fn import_theme(&self, caller: Caller, body: ThemeImport) -> Outcome<ThemeSummary> {
        let viewer = caller.viewer()?;
        let t = self.screens.import_theme(viewer, body.theme).await.map_err(screen_problem)?;
        Ok(ThemeSummary {
            id: t.id,
            name: t.name,
            description: Some(t.description).filter(|d| !d.is_empty()),
            scheme: t.scheme,
            builtin: false,
            preview: serde_json::to_value(t.preview).ok().and_then(|v| v.as_object().cloned()),
        }
        .into())
    }

    async fn export_theme(&self, _: Caller, theme_id: String) -> Outcome<Response> {
        let theme = self.screens.theme(&theme_id).await.map_err(screen_problem)?.ok_or_else(Problem::not_found)?;
        Ok(json_answer(&theme)?.into())
    }

    async fn delete_theme(&self, caller: Caller, theme_id: String) -> Outcome<()> {
        self.screens.delete_theme(caller.viewer()?, &theme_id).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn get_theme(&self, caller: Caller, query: GetThemeQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let device = query.form_factor.map(form_factor).unwrap_or("web");
        let theme = self.screens.resolved_theme(viewer, device).await.map_err(screen_problem)?;
        let json = serde_json::to_vec(&theme).map_err(|e| Problem::internal(&e))?;
        Ok(tagged(&caller, "theme", json).into())
    }

    async fn get_colours(&self, caller: Caller, query: GetColoursQuery) -> Outcome<Colours> {
        let viewer = caller.viewer()?;
        let scope = query.module.unwrap_or_default();
        let kept = self.screens.colours(viewer, whose(query.r#for), &scope).await.map_err(screen_problem)?;
        let colours = serde_json::to_value(kept).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default();
        Ok(Colours { colours }.into())
    }

    async fn set_colours(&self, caller: Caller, query: SetColoursQuery, body: Colours) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let scope = query.module.unwrap_or_default();
        let colours = Some(body.colours);
        self.screens.set_colours(viewer, whose(query.r#for), &scope, colours).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_colours(&self, caller: Caller, query: ResetColoursQuery) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let scope = query.module.unwrap_or_default();
        self.screens.set_colours(viewer, whose(query.r#for), &scope, None).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn get_placements(&self, caller: Caller, query: GetPlacementsQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let device = form_factor(query.form_factor);
        let in_force = self.screens.in_force(viewer, device).await.map_err(screen_problem)?;
        let own = self.screens.placements(viewer, ArrangedFor::Me, device).await.map_err(screen_problem)?;
        #[derive(Serialize)]
        struct Answer<'a> {
            look: &'a str,
            regions: &'a [witty_screens::Region],
            placements: &'a witty_screens::RegionPlacements,
            own: &'a witty_screens::RegionPlacements,
            editable: bool,
        }
        let answer = Answer {
            look: &in_force.look.id,
            regions: &witty_screens::catalogue::catalogue().lists.regions,
            placements: &in_force.placements,
            own: &own,
            editable: wms_core::may_arrange(viewer),
        };
        Ok(json_answer(&answer)?.into())
    }

    async fn save_placements(&self, caller: Caller, query: SavePlacementsQuery, body: PlacementsChange) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let (whose, key) = placements_key(query.r#for, query.form_factor, query.look)?;
        self.screens.set_placements(viewer, whose, &key, Some(body.placements)).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_placements(&self, caller: Caller, query: ResetPlacementsQuery) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let (whose, key) = placements_key(query.r#for, query.form_factor, query.look)?;
        self.screens.set_placements(viewer, whose, &key, None).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn get_server_logo(&self, caller: Caller) -> Outcome<Response> {
        let tag = self.core.logo_tag().await.map_err(problem)?.ok_or_else(Problem::not_found)?;
        let public = (header::CACHE_CONTROL, HeaderValue::from_static("public, no-cache"));
        if has_tag(&caller, &tag) {
            let mut response = (StatusCode::NOT_MODIFIED, [public]).into_response();
            if let Ok(etag) = HeaderValue::from_str(&tag) {
                response.headers_mut().insert(header::ETAG, etag);
            }
            return Ok(response.into());
        }
        let logo = self.core.logo().await.map_err(problem)?.ok_or_else(Problem::not_found)?;
        let kind = HeaderValue::from_str(&logo.kind).map_err(|e| Problem::internal(&e))?;
        let mut response = ([public, (header::CONTENT_TYPE, kind)], logo.picture).into_response();
        if let Ok(etag) = HeaderValue::from_str(&logo.etag) {
            response.headers_mut().insert(header::ETAG, etag);
        }
        if logo.kind == "image/svg+xml" {
            response
                .headers_mut()
                .insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(wms_pictures::SVG_CSP));
        }
        Ok(response.into())
    }

    async fn set_server_logo(&self, caller: Caller, mut body: rt::Upload) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let mut bytes = Vec::new();
        while let Some(piece) = body.chunk().await? {
            bytes.extend_from_slice(&piece);
        }
        let picture = logo(&body.kind, bytes)?;
        self.core.set_logo(viewer, &body.kind, picture).await.map_err(problem)?;
        Ok(().into())
    }

    async fn remove_server_logo(&self, caller: Caller) -> Outcome<()> {
        self.core.remove_logo(caller.viewer()?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn preview_look(&self, _: Caller, query: PreviewLookQuery) -> Outcome<Response> {
        let device = query.form_factor.map(form_factor).unwrap_or("web");
        let viewport = (i64::from(query.width.unwrap_or(1280)), i64::from(query.height.unwrap_or(800)));
        let theme = query.theme.unwrap_or_default();
        let preview = self.screens.preview_look(&query.look, &theme, device, viewport).await.map_err(screen_problem)?;
        Ok(json_answer(&preview)?.into())
    }
}

/// Whose placements, and the key they're kept under: a kind of device for a person's, a look for everyone's.
fn placements_key(
    of: PersonalFor,
    device: Option<FormFactor>,
    look: Option<String>,
) -> Result<(ArrangedFor, String), Problem> {
    match whose(of) {
        ArrangedFor::Me => Ok((ArrangedFor::Me, device.map(form_factor).unwrap_or_default().to_owned())),
        ArrangedFor::Everyone => {
            let look = look.filter(|l| !l.is_empty()).ok_or_else(|| {
                Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                    .detail("Say which look the placements are for, with look.")
                    .field("/look")
            })?;
            Ok((ArrangedFor::Everyone, look))
        }
    }
}

/// A form factor from how it's kept ("" for any).
fn form_factor_of(key: &str) -> Option<FormFactor> {
    serde_json::from_value(serde_json::Value::String(key.to_owned())).ok().filter(|f| *f != FormFactor::Unknown)
}

fn has_tag(caller: &Caller, tag: &str) -> bool {
    caller.if_none_match.as_deref().is_some_and(|tags| tags.split(',').map(str::trim).any(|t| t == tag || t == "*"))
}

/// A logo as it's kept: what it says it is, and an SVG cleaned of anything active.
fn logo(kind: &str, bytes: Vec<u8>) -> Result<Vec<u8>, Problem> {
    let wrong = |detail: &str| {
        Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "not_a_picture", "That isn't a picture this server takes")
            .detail(detail.to_owned())
    };
    if !LOGO_TYPES.contains(&kind) {
        return Err(wrong("Send a PNG, JPEG, WebP or SVG."));
    }
    if kind == "image/svg+xml" {
        let clean = wms_pictures::sanitize_svg(&bytes).map_err(|_| wrong("That SVG can't be read."))?;
        return Ok(clean.into_bytes());
    }
    let found = match wms_pictures::sniff(&bytes) {
        Some(wms_pictures::PictureKind::Png) => "image/png",
        Some(wms_pictures::PictureKind::Jpeg) => "image/jpeg",
        Some(wms_pictures::PictureKind::Webp) => "image/webp",
        _ => "",
    };
    if found != kind {
        return Err(wrong("The file isn't the kind of picture its type says."));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_is_what_it_says_and_an_svg_is_cleaned() {
        let png = b"\x89PNG\r\n\x1a\n0000".to_vec();
        assert!(logo("image/png", png.clone()).is_ok());
        assert!(logo("image/jpeg", png).is_err(), "a PNG sent as a JPEG");
        assert!(logo("image/gif", b"GIF89a".to_vec()).is_err());
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><script>alert(1)</script><rect width="1" height="1"/></svg>"#;
        let clean = String::from_utf8(logo("image/svg+xml", svg.to_vec()).unwrap_or_default()).unwrap_or_default();
        assert!(clean.contains("<rect") && !clean.contains("script"), "{clean}");
    }
}
