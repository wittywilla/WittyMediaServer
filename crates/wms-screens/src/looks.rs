// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which look, theme, colours and frame placements a person's pages are drawn with: their own choice for the device,
//! else their own for any, else the server's for the device, else the server's for any, else the catalogue's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use witty_screens as ws;
use wms_core::{ArrangedFor, Choice, Chosen, Viewer};

use crate::policy::required_by;
use crate::themes::{Theme, check_colours, check_theme};
use crate::{Error, Screens};

/// A look and, when one was chosen, its theme.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LookChoice {
    /// A look of the catalogue.
    pub look: String,
    /// A theme; empty: the look's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub theme: String,
}

/// What a person's pages are drawn with.
#[derive(Debug, Clone)]
pub struct InForce {
    /// The look.
    pub look: &'static ws::Experience,
    /// The theme's ID.
    pub theme: String,
    /// The administrator's and the person's changes to where the frame's regions are, over the look's.
    pub placements: ws::RegionPlacements,
    /// The colours of each module's pages, by module.
    pub scopes: BTreeMap<String, BTreeMap<String, String>>,
}

/// A theme's colours worked out for one person.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    /// The theme's ID.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// dark, light or auto.
    pub scheme: String,
    /// Its colours with the server's and the person's over them.
    pub tokens: BTreeMap<String, String>,
    /// The whole palette of each module with colours of its own.
    pub modules: BTreeMap<String, BTreeMap<String, String>>,
}

/// One theme in a list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeInfo {
    /// Its ID.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// A few words about it.
    pub description: String,
    /// dark, light or auto.
    pub scheme: String,
    /// Whether every server has it; an imported one can be deleted.
    pub builtin: bool,
    /// The few colours a picker draws it in.
    pub preview: BTreeMap<String, String>,
}

/// The most module scopes with colours of their own.
const MOST_SCOPES: usize = 32;

/// The choice for `form_factor` among a person's own (or the server's): for it, else for any.
fn for_device<'c>(rows: &'c [Chosen], own: bool, form_factor: &str) -> Option<&'c Chosen> {
    let mine = |c: &&Chosen| c.account.is_some() == own;
    rows.iter()
        .filter(mine)
        .find(|c| c.key == form_factor)
        .or_else(|| rows.iter().filter(mine).find(|c| c.key.is_empty()))
}

fn read_look(c: Option<&Chosen>) -> LookChoice {
    c.and_then(|c| serde_json::from_str(&c.value).ok()).unwrap_or_default()
}

fn read_map(c: Option<&Chosen>) -> BTreeMap<String, String> {
    c.and_then(|c| serde_json::from_str(&c.value).ok()).unwrap_or_default()
}

/// The look in force, and the choice it came from. A `required` look (or "") is the only one; one that isn't among the
/// `allowed` (empty: all) is passed over.
pub(crate) fn choose_look(
    rows: &[Chosen],
    form_factor: &str,
    allowed: &[String],
    required: &str,
) -> (&'static ws::Experience, LookChoice) {
    let own = read_look(for_device(rows, true, form_factor));
    let server = read_look(for_device(rows, false, form_factor));
    let policy = ws::ExperiencePolicy {
        default: [(form_factor.to_owned(), server.look.clone())].into(),
        allowed: allowed.to_vec(),
        ..ws::ExperiencePolicy::default()
    };
    let id = policy.choose(required, &own.look, form_factor).to_owned();
    let chosen = if id == own.look {
        own
    } else if id == server.look {
        server
    } else {
        LookChoice::default()
    };
    match ws::catalogue::experience(&id) {
        Some(look) => (look, chosen),
        // The catalogue always has the default look; failing that, its first.
        None => (fallback(), LookChoice::default()),
    }
}

fn fallback() -> &'static ws::Experience {
    static NONE: std::sync::LazyLock<ws::Experience> = std::sync::LazyLock::new(ws::Experience::default);
    ws::catalogue::catalogue().experiences.iter().min_by_key(|e| e.order).unwrap_or(&NONE)
}

impl Screens {
    /// The look, theme, placements and module colours this person's pages are drawn with on this kind of device.
    pub async fn in_force(&self, viewer: &Viewer, form_factor: &str) -> Result<InForce, Error> {
        let core = &self.0.core;
        let looks = core.choices_in_use(viewer, Choice::Look).await?;
        let policy = self.kept_policy().await?;
        let (needs_look, needs_theme) = required_by(&policy, viewer);
        let needs_look = needs_look.map(|r| r.value).unwrap_or_default();
        let (look, chosen) = choose_look(&looks, form_factor, &policy.allowed, &needs_look);
        let theme = if chosen.theme.is_empty() { look.theme.clone() } else { chosen.theme };
        let theme = needs_theme.map_or(theme, |r| r.value);
        let places = core.choices_in_use(viewer, Choice::Placements).await?;
        let server: ws::RegionPlacements = read_map_of(places.iter().find(|c| c.account.is_none() && c.key == look.id));
        let own: ws::RegionPlacements = if wms_core::may_arrange(viewer) {
            read_map_of(for_device(&places, true, form_factor))
        } else {
            ws::RegionPlacements::new()
        };
        let placements = ws::merge_placements(&[&look.placements, &server, &own]);
        let colours = core.choices_in_use(viewer, Choice::Colours).await?;
        let mut scopes: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        // The server's first, then the person's over it.
        for own in [false, true] {
            for c in colours.iter().filter(|c| c.account.is_some() == own && !c.key.is_empty()) {
                scopes.entry(c.key.clone()).or_default().extend(read_map(Some(c)));
            }
        }
        Ok(InForce { look, theme, placements, scopes })
    }

    /// Chooses a look (and theme) for the person or, by an administrator, for everyone, on one kind of device or
    /// ("") on any. `None` puts it back.
    pub async fn choose_look(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        form_factor: &str,
        choice: Option<LookChoice>,
    ) -> Result<(), Error> {
        device(form_factor)?;
        if let Some(c) = &choice {
            if ws::catalogue::experience(&c.look).is_none() {
                return Err(Error::Invalid(vec![("/look".into(), "isn't one of the looks".into())]));
            }
            if !c.theme.is_empty() && self.theme(&c.theme).await?.is_none() {
                return Err(Error::Invalid(vec![("/theme".into(), "isn't a theme this server has".into())]));
            }
            let policy = self.kept_policy().await?;
            if !policy.allowed.is_empty() && !policy.allowed.contains(&c.look) {
                return Err(Error::Invalid(vec![("/look".into(), "isn't one of the looks allowed here".into())]));
            }
            if whose == ArrangedFor::Me {
                let (look, theme) = required_by(&policy, viewer);
                let other = |need: Option<ws::RequiredPart>, chose: &str| {
                    !chose.is_empty() && need.is_some_and(|n| n.value != chose)
                };
                if other(look, &c.look) || other(theme, &c.theme) {
                    return Err(Error::Core(wms_core::Error::Conflict("An administrator requires another look.")));
                }
            }
        }
        let value = choice.map(|c| serde_json::to_string(&c)).transpose().map_err(failed)?;
        Ok(self.0.core.choose(viewer, whose, Choice::Look, form_factor, value).await?)
    }

    /// The looks chosen, the person's own and the server's, by form factor ("" for any).
    pub async fn looks_chosen(&self, viewer: &Viewer) -> Result<Vec<(bool, String, LookChoice)>, Error> {
        let rows = self.0.core.choices_in_use(viewer, Choice::Look).await?;
        Ok(rows.iter().map(|c| (c.account.is_some(), c.key.clone(), read_look(Some(c)))).collect())
    }

    /// Every theme: the catalogue's, then those imported.
    pub async fn themes(&self) -> Result<Vec<(Theme, bool)>, Error> {
        let mut out: Vec<(Theme, bool)> = self.0.themes.themes().iter().map(|t| (t.clone(), true)).collect();
        for (id, json) in self.0.core.imported_themes().await? {
            match serde_json::from_str::<Theme>(&json) {
                Ok(t) if !out.iter().any(|(b, _)| b.id == t.id) => out.push((t, false)),
                Ok(_) => {}
                Err(e) => tracing::warn!(theme = %id, error = %e, "an imported theme can't be read"),
            }
        }
        Ok(out)
    }

    /// The themes, as a picker lists them.
    pub async fn theme_list(&self) -> Result<Vec<ThemeInfo>, Error> {
        Ok(self
            .themes()
            .await?
            .into_iter()
            .map(|(t, builtin)| ThemeInfo {
                id: t.id,
                name: t.name,
                description: t.description,
                scheme: t.scheme,
                builtin,
                preview: t.preview,
            })
            .collect())
    }

    /// One theme by its ID.
    pub async fn theme(&self, id: &str) -> Result<Option<Theme>, Error> {
        Ok(self.themes().await?.into_iter().map(|(t, _)| t).find(|t| t.id == id))
    }

    /// Checks a theme an administrator sent and keeps it. A built-in theme's ID is taken.
    pub async fn import_theme(
        &self,
        viewer: &Viewer,
        theme: serde_json::Map<String, serde_json::Value>,
    ) -> Result<Theme, Error> {
        let theme: Theme = serde_json::from_value(theme.into())
            .map_err(|e| Error::Invalid(vec![("/theme".into(), format!("isn't a theme: {e}"))]))?;
        let wrong = check_theme(&theme, self.0.themes.tokens());
        if !wrong.is_empty() {
            return Err(Error::Invalid(wrong));
        }
        if self.0.themes.themes().iter().any(|t| t.id == theme.id) {
            return Err(Error::Invalid(vec![("/theme/id".into(), "is a built-in theme's".into())]));
        }
        let json = serde_json::to_string(&theme).map_err(failed)?;
        self.0.core.import_theme(viewer, &theme.id, json).await?;
        Ok(theme)
    }

    /// Deletes an imported theme. A built-in one can't be.
    pub async fn delete_theme(&self, viewer: &Viewer, id: &str) -> Result<(), Error> {
        if self.0.themes.themes().iter().any(|t| t.id == id) {
            return Err(Error::Core(wms_core::Error::Conflict("A built-in theme can't be deleted.")));
        }
        Ok(self.0.core.delete_theme(viewer, id).await?)
    }

    /// The colours the person (or, by an administrator, the server) set, for the whole theme ("") or a module.
    pub async fn colours(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        scope: &str,
    ) -> Result<BTreeMap<String, String>, Error> {
        scope_ok(scope)?;
        let kept = self.0.core.choice(viewer, whose, Choice::Colours, scope).await?;
        Ok(kept.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
    }

    /// Checks colours someone sent and keeps them in place of what was set; nothing puts them back.
    pub async fn set_colours(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        scope: &str,
        colours: Option<serde_json::Map<String, serde_json::Value>>,
    ) -> Result<(), Error> {
        scope_ok(scope)?;
        let value = match colours {
            None => None,
            Some(c) => {
                let c: BTreeMap<String, String> = serde_json::from_value(c.into())
                    .map_err(|_| Error::Invalid(vec![("/colours".into(), "is tokens and colours, as text".into())]))?;
                let wrong = check_colours(&c, self.0.themes.tokens(), "/colours");
                if !wrong.is_empty() {
                    return Err(Error::Invalid(wrong));
                }
                if !scope.is_empty() {
                    let kept = self.0.core.choices_in_use(viewer, Choice::Colours).await?;
                    let others = kept.iter().filter(|k| !k.key.is_empty() && k.key != scope).count();
                    if others >= MOST_SCOPES {
                        return Err(Error::Invalid(vec![("/module".into(), "too many modules have colours".into())]));
                    }
                }
                (!c.is_empty()).then(|| serde_json::to_string(&c)).transpose().map_err(failed)?
            }
        };
        Ok(self.0.core.choose(viewer, whose, Choice::Colours, scope, value).await?)
    }

    /// The theme in force for this person on this kind of device, with every colour worked out.
    pub async fn resolved_theme(&self, viewer: &Viewer, form_factor: &str) -> Result<Resolved, Error> {
        let looks = self.in_force(viewer, form_factor).await?;
        let themes = self.themes().await?;
        let theme = themes
            .iter()
            .map(|(t, _)| t)
            .find(|t| t.id == looks.theme)
            .or_else(|| themes.first().map(|(t, _)| t))
            .ok_or_else(|| Error::Failed("there are no themes".into()))?;
        let colours = self.0.core.choices_in_use(viewer, Choice::Colours).await?;
        let mut tokens = theme.colors.clone();
        // The server's overrides, then the person's, each with what it changes worked out.
        for own in [false, true] {
            let over = read_map(colours.iter().find(|c| c.account.is_some() == own && c.key.is_empty()));
            let derived = self.0.themes.derive(&tokens, &over);
            tokens.extend(derived);
        }
        let modules = looks
            .scopes
            .iter()
            .map(|(module, over)| {
                let mut all = tokens.clone();
                all.extend(self.0.themes.derive(&tokens, over));
                (module.clone(), all)
            })
            .collect();
        Ok(Resolved { id: theme.id.clone(), name: theme.name.clone(), scheme: theme.scheme.clone(), tokens, modules })
    }

    /// Where the frame's regions are kept by the person for a kind of device, or by an administrator for a look.
    pub async fn placements(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        key: &str,
    ) -> Result<ws::RegionPlacements, Error> {
        let kept = self.0.core.choice(viewer, whose, Choice::Placements, key).await?;
        Ok(kept.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
    }

    /// Checks placements someone sent and keeps them in place of what was kept; `None` puts them back. A person's are
    /// for a kind of device ("" for any), an administrator's for everyone are for a look.
    pub async fn set_placements(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        key: &str,
        placements: Option<serde_json::Map<String, serde_json::Value>>,
    ) -> Result<(), Error> {
        match whose {
            ArrangedFor::Me => device(key)?,
            ArrangedFor::Everyone if ws::catalogue::experience(key).is_none() => {
                return Err(Error::Invalid(vec![("/look".into(), "isn't one of the looks".into())]));
            }
            ArrangedFor::Everyone => {}
        }
        let value = match placements {
            None => None,
            Some(p) => {
                let p: ws::RegionPlacements = serde_json::from_value(p.into())
                    .map_err(|e| Error::Invalid(vec![("/placements".into(), format!("aren't placements: {e}"))]))?;
                let wrong: Vec<(String, String)> = ws::validate_placements(&p, "/placements")
                    .into_iter()
                    .filter(|i| i.severity == ws::Severity::Error)
                    .map(|i| (i.path, i.message))
                    .collect();
                if !wrong.is_empty() {
                    return Err(Error::Invalid(wrong));
                }
                (!p.is_empty()).then(|| serde_json::to_string(&p)).transpose().map_err(failed)?
            }
        };
        Ok(self.0.core.choose(viewer, whose, Choice::Placements, key, value).await?)
    }
}

fn read_map_of<T: serde::de::DeserializeOwned + Default>(c: Option<&Chosen>) -> T {
    c.and_then(|c| serde_json::from_str(&c.value).ok()).unwrap_or_default()
}

/// A form factor: one of the core's, or "" for any.
pub(crate) fn device(form_factor: &str) -> Result<(), Error> {
    if form_factor.is_empty() || wms_core::FORM_FACTORS.contains(&form_factor) {
        Ok(())
    } else {
        Err(Error::Invalid(vec![("/formFactor".into(), "isn't a kind of device".into())]))
    }
}

/// "" for the whole theme, or a module's ID.
fn scope_ok(scope: &str) -> Result<(), Error> {
    let fine = scope.len() <= 64 && scope.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if fine { Ok(()) } else { Err(Error::Invalid(vec![("/module".into(), "isn't a module's ID".into())])) }
}

pub(crate) fn failed(e: impl std::fmt::Display) -> Error {
    Error::Failed(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(account: Option<i64>, key: &str, look: &str) -> Chosen {
        Chosen { account, key: key.into(), value: format!(r#"{{"look":"{look}"}}"#) }
    }

    #[test]
    fn a_look_is_the_persons_for_the_device_then_any_then_the_servers() {
        let looks: Vec<&str> = ws::catalogue::catalogue().experiences.iter().map(|e| e.id.as_str()).collect();
        let [a, b, c, d] = [looks[1], looks[2], looks[3], looks[4]];
        let rows = vec![row(None, "", a), row(None, "tv", b), row(Some(1), "", c), row(Some(1), "tv", d)];
        assert_eq!(choose_look(&rows, "tv", &[], "").0.id, d);
        assert_eq!(choose_look(&rows, "web", &[], "").0.id, c);
        assert_eq!(choose_look(&rows[..2], "tv", &[], "").0.id, b);
        assert_eq!(choose_look(&rows[..2], "web", &[], "").0.id, a);
        assert_eq!(choose_look(&[], "web", &[], "").0.id, ws::DEFAULT_EXPERIENCE);
        let gone = [row(Some(1), "", "no-such-look")];
        assert_eq!(
            choose_look(&gone, "web", &[], "").0.id,
            ws::DEFAULT_EXPERIENCE,
            "a look that's gone is passed over"
        );
    }
}
