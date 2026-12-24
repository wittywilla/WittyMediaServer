// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The commands of the looks pages: `you.look.*` for the person asking, `admin.look.*` for everyone. Each calls the
//! handler of the JSON route, which decides who may.

use http::StatusCode;
use serde_json::{Map, Value, json};
use witty_client_api::types::*;
use witty_screens::Answer;
use wms_api::Problem;
use wms_api::server::LooksApi;
use wms_core::ArrangedFor;

use super::admin::{Form, body, done, id_of, put};
use crate::{App, Caller};

/// The colour tokens the forms have.
const TOKENS: [&str; 11] = ["bg", "bg2", "bg3", "bg4", "fg", "fg2", "fg3", "accent", "danger", "ok", "warn"];

impl App {
    pub(super) async fn look_command(
        &self,
        c: Caller,
        op: &str,
        request: &CommandRequest,
        form: &Form<'_>,
        upload: Option<&crate::uploads::Taken>,
    ) -> Result<Answer, Problem> {
        let for_all = op.starts_with("admin.");
        // What is for everyone takes an administrator, whatever page offered it.
        if for_all && !c.viewer()?.is_admin() {
            return Err(Problem::forbidden());
        }
        let whose = if for_all { "everyone" } else { "me" };
        match op {
            "you.look.choose" | "admin.look.everyone" => {
                let mut sent = Map::from_iter([("for".to_owned(), Value::from(whose))]);
                put(&mut sent, "look", form.typed("look"));
                put(&mut sent, "theme", form.typed("theme"));
                self.choose_look(c, body::<LookChoice>(sent.into())?).await?;
                Ok(done("Saved."))
            }
            "you.look.reset" => {
                let query = ResetLookQuery { r#for: PersonalFor::Me, form_factor: None };
                self.reset_look(c, query).await?;
                Ok(done("You have what everyone has."))
            }
            "you.look.colours" => {
                let mut colours = Map::new();
                for token in TOKENS {
                    put(&mut colours, token, form.typed(token).map(|v| v.trim().to_owned()));
                }
                let query = SetColoursQuery { r#for: PersonalFor::Me, module: None };
                let set = self.set_colours(c, query, Colours { colours }).await?.into_value();
                Ok(done(match set.warnings.is_empty() {
                    true => "Saved.",
                    false => "Saved. Some text may be hard to read on these colours.",
                }))
            }
            "you.look.resetColours" => {
                self.reset_colours(c, ResetColoursQuery { r#for: PersonalFor::Me, module: None }).await?;
                Ok(done("The theme's own colours are back."))
            }
            "you.look.make" => {
                let mut seeds = Map::new();
                for token in TOKENS {
                    seeds.insert(token.into(), form.text(token).unwrap_or_default().trim().into());
                }
                let theme = json!({
                    "name": form.text("name").unwrap_or_default(),
                    "scheme": form.text("scheme").unwrap_or_else(|| "dark".into()),
                    "seeds": seeds,
                    "radius": form.int("radius").unwrap_or(8),
                });
                let made: ThemeMade = body(json!({"for": "me", "theme": theme}))?;
                self.make_theme(c, made).await?;
                Ok(done("The theme is made. Choose it above."))
            }
            "you.look.import" | "admin.look.import" => {
                let sent = upload
                    .ok_or_else(|| Problem::new(StatusCode::BAD_REQUEST, "invalid", "Choose a theme file first"))?;
                let zip = tokio::fs::read(sent.path()).await.map_err(|e| Problem::internal(&e))?;
                let viewer = c.viewer()?;
                let whose = if for_all { ArrangedFor::Everyone } else { ArrangedFor::Me };
                self.screens.add_theme(viewer, whose, zip, "").await.map_err(super::screens::screen_problem)?;
                Ok(done("The theme is added."))
            }
            "you.look.delete" | "admin.look.delete" => {
                let id = id_of(form, request, "id")?;
                self.delete_theme(c, id).await?;
                Ok(done("The theme is deleted."))
            }
            "admin.look.policy" => {
                let kept = self.screens.look_policy().await.map_err(super::screens::screen_problem)?;
                let mut policy = serde_json::to_value(kept).map_err(|e| Problem::internal(&e))?;
                let mut required = policy.get("required").and_then(Value::as_object).cloned().unwrap_or_default();
                for (who, _) in wms_admin_screens::REQUIRED_KINDS {
                    let look = form.text(&format!("{who}-look")).unwrap_or_default();
                    let theme = form.text(&format!("{who}-theme")).unwrap_or_default();
                    match wms_admin_screens::requirement(&look, &theme) {
                        Some(r) => _ = required.insert(who.into(), r.into()),
                        None => _ = required.remove(who),
                    }
                }
                if let Some(all) = policy.as_object_mut() {
                    all.remove("placements");
                    all.insert("required".into(), required.into());
                    if let Some(on) = form.flag("profileThemes") {
                        all.insert("profileThemes".into(), on.into());
                    }
                }
                self.set_look_policy(c, body::<LookPolicy>(policy)?).await?;
                Ok(done("Saved."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }
}
