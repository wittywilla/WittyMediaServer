// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the apps look: looks, themes, colours, where the frame's regions go and the setup preview.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde::Serialize;
use witty_client_api::types::{
    AddThemeQuery, Colours, ColoursSet, FormFactor, GetColoursQuery, GetPlacementsQuery, GetThemeFileQuery,
    GetThemeQuery, LookChoice, LookChosen, LookInfo, LookList, LookPolicy, PersonalFor, PlacementsChange,
    PreviewLookQuery, RequiredChoice, ResetColoursQuery, ResetLookQuery, ResetPlacementsQuery, SavePlacementsQuery,
    SetColoursQuery, ThemeList, ThemeMade, ThemeSummary,
};
use wms_api::server::LooksApi;
use wms_api::{Outcome, Problem, rt};
use wms_core::ArrangedFor;

use crate::api::problem;
use crate::api::screens::{form_factor, json_answer, screen_problem, tagged, whose};
use crate::{App, Caller};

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

    async fn list_themes(&self, caller: Caller) -> Outcome<ThemeList> {
        let themes = self.screens.themes(caller.viewer()?).await.map_err(screen_problem)?;
        let scales = self.core.theme_scales(Some(caller.viewer()?)).await.map_err(problem)?;
        let one = |t: wms_screens::ThemeInfo| {
            let scale = scales.get(&t.meta.id).copied().unwrap_or(1.0);
            summary(t, scale)
        };
        Ok(ThemeList { themes: themes.into_iter().map(one).collect::<Result<_, _>>()? }.into())
    }

    async fn add_theme(&self, caller: Caller, query: AddThemeQuery, mut body: rt::Upload) -> Outcome<ThemeSummary> {
        let viewer = caller.viewer()?;
        let mut zip = Vec::new();
        while let Some(piece) = body.chunk().await? {
            zip.extend_from_slice(&piece);
        }
        let name = query.name.unwrap_or_default();
        let added = self.screens.add_theme(viewer, whose(query.r#for), zip, &name).await.map_err(screen_problem)?;
        Ok(summary(added, 1.0)?.into())
    }

    async fn make_theme(&self, caller: Caller, body: ThemeMade) -> Outcome<ThemeSummary> {
        let viewer = caller.viewer()?;
        let scale = wms_core::theme_scale(body.scale).map_err(problem)?;
        let made = self.screens.make_theme(viewer, whose(body.r#for), body.theme).await.map_err(screen_problem)?;
        if scale != 1.0 {
            self.core.set_theme_scale(viewer, &made.meta.id, scale).await.map_err(problem)?;
        }
        Ok(summary(made, scale)?.into())
    }

    async fn get_theme_tokens(&self, caller: Caller, theme_id: String) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let theme = self.screens.theme(viewer, &theme_id).await.map_err(screen_problem)?;
        let scales = self.core.theme_scales(Some(viewer)).await.map_err(problem)?;
        let mut answer = serde_json::to_value(&theme).map_err(|e| Problem::internal(&e))?;
        if let Some(answer) = answer.as_object_mut() {
            answer.insert("fontScale".into(), scales.get(&theme_id).copied().unwrap_or(1.0).into());
        }
        Ok(json_answer(&answer)?.into())
    }

    async fn download_theme(&self, caller: Caller, theme_id: String) -> Outcome<Response> {
        let zip = self.screens.theme_package(caller.viewer()?, &theme_id).await.map_err(screen_problem)?;
        // The ID was found, so it's lower-case letters, digits, dots, dashes and underscores.
        let name = HeaderValue::from_str(&format!("attachment; filename=\"{theme_id}.zip\""))
            .map_err(|e| Problem::internal(&e))?;
        let kind = HeaderValue::from_static("application/zip");
        Ok(([(header::CONTENT_TYPE, kind), (header::CONTENT_DISPOSITION, name)], zip).into_response().into())
    }

    async fn get_theme_file(&self, caller: Caller, theme_id: String, query: GetThemeFileQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let file = self.screens.theme_file(viewer, &theme_id, &query.name).await.map_err(screen_problem)?;
        let headers = [
            (header::CONTENT_TYPE, HeaderValue::from_static(file.kind)),
            (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600")),
            (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
            // Someone else's file: opened by itself, it runs nothing and reaches nothing.
            (header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox")),
        ];
        Ok((headers, file.body).into_response().into())
    }

    async fn delete_theme(&self, caller: Caller, theme_id: String) -> Outcome<()> {
        self.screens.delete_theme(caller.viewer()?, &theme_id).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn get_theme(&self, caller: Caller, query: GetThemeQuery) -> Outcome<Response> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer {
            #[serde(flatten)]
            theme: witty_screens::themes::Resolved,
            name_warnings: Vec<wms_screens::NameWarning>,
            font_scale: f64,
        }
        let viewer = caller.viewer()?;
        let device = query.form_factor.map(form_factor).unwrap_or("web");
        let theme = self.screens.resolved_theme(viewer, device).await.map_err(screen_problem)?;
        let s = self.core.settings().await.map_err(problem)?;
        let parts = wms_core::name_parts(&s.server_name, &s.name_colouring, &s.name_spans);
        let name_warnings = wms_screens::name_warnings(&theme, &parts);
        let scales = self.core.theme_scales(Some(viewer)).await.map_err(problem)?;
        let font_scale = scales.get(&theme.id).copied().unwrap_or(1.0);
        let json = serde_json::to_vec(&Answer { theme, name_warnings, font_scale }).map_err(|e| Problem::internal(&e))?;
        Ok(tagged(&caller, "theme", json).into())
    }

    async fn get_colours(&self, caller: Caller, query: GetColoursQuery) -> Outcome<Colours> {
        let viewer = caller.viewer()?;
        let scope = query.module.unwrap_or_default();
        let kept = self.screens.colours(viewer, whose(query.r#for), &scope).await.map_err(screen_problem)?;
        let colours = serde_json::to_value(kept).ok().and_then(|v| v.as_object().cloned()).unwrap_or_default();
        Ok(Colours { colours }.into())
    }

    async fn set_colours(&self, caller: Caller, query: SetColoursQuery, body: Colours) -> Outcome<ColoursSet> {
        let viewer = caller.viewer()?;
        let scope = query.module.unwrap_or_default();
        let colours = Some(body.colours);
        let warnings =
            self.screens.set_colours(viewer, whose(query.r#for), &scope, colours).await.map_err(screen_problem)?;
        Ok(ColoursSet { warnings: warnings.iter().map(object).collect::<Result<_, _>>()? }.into())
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
        let everyone = query.r#for.map(whose) == Some(ArrangedFor::Everyone);
        // Everyone's are kept by look: the one asked about, or else the one in force here.
        let look = match query.look.filter(|l| everyone && !l.is_empty()) {
            Some(id) => witty_screens::catalogue::experience(&id).ok_or_else(Problem::not_found)?,
            None => in_force.look,
        };
        let (of, key) = if everyone { (ArrangedFor::Everyone, look.id.as_str()) } else { (ArrangedFor::Me, device) };
        // Everyone's are refused to all but an administrator.
        let own = self.screens.placements(viewer, of, key).await.map_err(screen_problem)?;
        let server_wide;
        let placements = if everyone {
            server_wide = witty_screens::merge_placements(&[&look.placements, &own]);
            &server_wide
        } else {
            &in_force.placements
        };
        #[derive(Serialize)]
        struct Answer<'a> {
            look: &'a str,
            regions: &'a [witty_screens::Region],
            placements: &'a witty_screens::RegionPlacements,
            own: &'a witty_screens::RegionPlacements,
            editable: bool,
        }
        let answer = Answer {
            look: &look.id,
            regions: &witty_screens::catalogue::catalogue().lists.regions,
            placements,
            own: &own,
            editable: wms_core::may_rearrange(viewer),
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

    async fn preview_look(&self, _: Caller, query: PreviewLookQuery) -> Outcome<Response> {
        let device = query.form_factor.map(form_factor).unwrap_or("web");
        let viewport = (i64::from(query.width.unwrap_or(1280)), i64::from(query.height.unwrap_or(800)));
        let theme = query.theme.unwrap_or_default();
        let preview = self.screens.preview_look(&query.look, &theme, device, viewport).await.map_err(screen_problem)?;
        Ok(json_answer(&preview)?.into())
    }
}

/// A theme, as the list says it.
pub(super) fn summary(t: wms_screens::ThemeInfo, scale: f64) -> Result<ThemeSummary, Problem> {
    let m = t.meta;
    let text = |s: String| Some(s).filter(|s| !s.is_empty());
    let design = Design {
        colors: &m.colors,
        radius: m.radius,
        shape: &m.shape,
        type_tokens: &m.type_tokens,
        tv: &m.tv,
        finish: &m.finish,
        scene: &m.scene,
        preview: &m.preview,
        fonts: &m.fonts,
    };
    let design = object(&design)?;
    Ok(ThemeSummary {
        id: m.id,
        name: m.name,
        description: text(m.description),
        author: text(m.author),
        version: text(m.version),
        scheme: m.scheme.as_str().into(),
        builtin: m.builtin,
        own: t.own,
        size: i64::try_from(m.size).unwrap_or(i64::MAX),
        changed_at: (m.mod_time > 0).then_some(m.mod_time),
        design,
        scale: Some(scale),
    })
}

/// What a theme in a list looks like.
#[derive(Serialize)]
struct Design<'a> {
    colors: &'a witty_screens::themes::Palette,
    radius: f64,
    shape: &'a witty_screens::themes::Shape,
    #[serde(rename = "type")]
    type_tokens: &'a witty_screens::themes::TypeTokens,
    tv: &'a witty_screens::themes::Tv,
    finish: &'a witty_screens::themes::Finish,
    scene: &'a witty_screens::themes::Scene,
    preview: &'a witty_screens::themes::Preview,
    fonts: &'a [witty_screens::themes::FontFace],
}

/// Something of the renderer's as the JSON object the contract sends it as.
fn object(value: &impl Serialize) -> Result<serde_json::Map<String, serde_json::Value>, Problem> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::Object(o)) => Ok(o),
        Ok(_) => Err(Problem::internal(&"not an object")),
        Err(e) => Err(Problem::internal(&e)),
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
