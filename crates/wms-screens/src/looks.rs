// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which look, theme, colours and frame placements a person's pages are drawn with: their own choice for the device,
//! else their own for any, else the server's for the device, else the server's for any, else the catalogue's.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use witty_screens as ws;
use wms_core::{ArrangedFor, Choice, Chosen, Viewer};

use crate::policy::required_by;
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
    /// Whether the person chose the theme, rather than the server or the look.
    pub own_theme: bool,
}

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

pub(crate) fn read_map(c: Option<&Chosen>) -> BTreeMap<String, String> {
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
        let own_theme = needs_theme.is_none()
            && !chosen.theme.is_empty()
            && read_look(for_device(&looks, true, form_factor)) == chosen;
        // With no theme chosen, the server's `theme` setting comes before the look's own.
        let theme = if chosen.theme.is_empty() {
            let mut kept = core.stored(vec!["theme".into()]).await?;
            kept.remove("theme").filter(|t| !t.is_empty()).unwrap_or_else(|| look.theme.clone())
        } else {
            chosen.theme
        };
        let theme = needs_theme.map_or(theme, |r| r.value);
        let places = core.choices_in_use(viewer, Choice::Placements).await?;
        let server: ws::RegionPlacements = read_map_of(places.iter().find(|c| c.account.is_none() && c.key == look.id));
        let own: ws::RegionPlacements = if wms_core::may_arrange(viewer) {
            read_map_of(for_device(&places, true, form_factor))
        } else {
            ws::RegionPlacements::new()
        };
        let placements = ws::merge_placements(&[&look.placements, &server, &own]);
        Ok(InForce { look, theme, placements, own_theme })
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
            if !c.theme.is_empty() && !self.has_theme(viewer, whose, &c.theme).await? {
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
pub(crate) fn scope_ok(scope: &str) -> Result<(), Error> {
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
