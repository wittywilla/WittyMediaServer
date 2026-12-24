// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's look policy: the look each kind of device starts with, which may be chosen, what is required of
//! whom, and whether profiles bring themes of their own. The looks each device starts with are the server's own look
//! choices, so they're kept once; the rest is kept beside the settings. Where a look's regions go is kept apart, as
//! placements.
//!
//! A requirement is of everyone, of one kind of person (adults, kids or guests) or of one profile.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use witty_screens as ws;
use wms_core::{ArrangedFor, Choice, Viewer};

use crate::ask::profile_kind;
use crate::looks::{LookChoice, failed};
use crate::{Error, Screens};

/// The look policy, as it is sent and kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LookPolicy {
    /// The look each form factor starts with.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub default: BTreeMap<String, String>,
    /// The looks profiles may choose; empty: every one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<String>,
    /// What is required of whom.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<LookRules>,
    /// Profiles may bring themes of their own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub profile_themes: bool,
}

/// What is required of whom. The most specific wins, part by part: the profile's own, then its kind's, then
/// everyone's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LookRules {
    /// Of everyone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub everyone: Option<ws::Requirement>,
    /// Of every adult's profile, administrators' too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adults: Option<ws::Requirement>,
    /// Of every child's profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kids: Option<ws::Requirement>,
    /// Of every guest's profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guests: Option<ws::Requirement>,
    /// Of one profile, by its ID.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, ws::Requirement>,
}

impl LookRules {
    /// Every requirement, by where it is in the document.
    fn all(&self) -> impl Iterator<Item = (String, &ws::Requirement)> {
        let kinds =
            [("everyone", &self.everyone), ("adults", &self.adults), ("kids", &self.kids), ("guests", &self.guests)];
        let kinds = kinds.into_iter().filter_map(|(key, r)| Some((key.to_owned(), r.as_ref()?)));
        kinds.chain(self.profiles.iter().map(|(id, r)| (format!("profiles/{id}"), r)))
    }

    /// The look and the theme required of this person.
    fn resolve(&self, viewer: &Viewer) -> (Option<ws::RequiredPart>, Option<ws::RequiredPart>) {
        let kind = match profile_kind(viewer) {
            "kids" => ("kids", self.kids.as_ref()),
            "guest" => ("guests", self.guests.as_ref()),
            _ => ("adults", self.adults.as_ref()),
        };
        let own = ("profile", self.profiles.get(&viewer.account.id.to_string()));
        let layers = [own, kind, ("everyone", self.everyone.as_ref())];
        let part = |of: fn(&ws::Requirement) -> &String| {
            layers.iter().filter_map(|(scope, r)| Some((*scope, (*r)?))).find(|(_, r)| !of(r).is_empty()).map(
                |(scope, r)| ws::RequiredPart {
                    value: of(r).clone(),
                    scope: scope.into(),
                    by: r.by.clone(),
                    at: r.at.clone(),
                },
            )
        };
        (part(|r| &r.experience), part(|r| &r.theme))
    }
}

impl Screens {
    /// The policy in force. Anyone may read it: resolving a page does.
    pub async fn look_policy(&self) -> Result<LookPolicy, Error> {
        let mut policy = self.kept_policy().await?;
        policy.default = self
            .server_looks()
            .await?
            .into_iter()
            .filter(|(device, _)| !device.is_empty())
            .map(|(device, c)| (device, c.look))
            .collect();
        Ok(policy)
    }

    /// The policy without the looks devices start with, which `in_force` reads with everyone's other choices.
    pub(crate) async fn kept_policy(&self) -> Result<LookPolicy, Error> {
        let kept = self.0.core.look_policy().await?;
        Ok(kept.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
    }

    async fn server_looks(&self) -> Result<BTreeMap<String, LookChoice>, Error> {
        let rows = self.0.core.server_choices(Choice::Look).await?;
        Ok(rows.into_iter().filter_map(|c| Some((c.key, serde_json::from_str(&c.value).ok()?))).collect())
    }

    /// Checks a whole policy an administrator sent and keeps it in place of the one kept. A requirement says who made
    /// it and when; one that stays as it was keeps that.
    pub async fn set_look_policy(&self, viewer: &Viewer, mut policy: LookPolicy) -> Result<(), Error> {
        if !viewer.is_admin() {
            return Err(Error::Core(wms_core::Error::NotAllowed("That takes an administrator.")));
        }
        let looks_only = ws::ExperiencePolicy {
            default: policy.default.clone(),
            allowed: policy.allowed.clone(),
            ..ws::ExperiencePolicy::default()
        };
        let mut wrong: Vec<(String, String)> = looks_only
            .validate()
            .into_iter()
            .filter(|i| i.severity == ws::Severity::Error)
            .map(|i| (i.path, i.message))
            .collect();
        let required = policy.required.clone().unwrap_or_default();
        for profile in required.profiles.keys() {
            if profile.parse::<i64>().is_err() {
                wrong.push((format!("/required/profiles/{profile}"), "isn't a profile's number".into()));
            }
        }
        for (path, r) in required.all() {
            if !r.experience.is_empty() && ws::catalogue::experience(&r.experience).is_none() {
                wrong.push((format!("/required/{path}/experience"), format!("{:?} is not a look", r.experience)));
            }
            if !r.theme.is_empty() && !self.has_theme(viewer, ArrangedFor::Everyone, &r.theme).await? {
                wrong.push((format!("/required/{path}/theme"), format!("{:?} isn't a theme this server has", r.theme)));
            }
        }
        if !wrong.is_empty() {
            return Err(Error::Invalid(wrong));
        }

        let before = self.kept_policy().await?.required.unwrap_or_default();
        let now = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second()).map_err(failed)?.to_string();
        let stamp = |r: &mut ws::Requirement, was: Option<&ws::Requirement>| match was {
            Some(w) if w.experience == r.experience && w.theme == r.theme => {
                r.by.clone_from(&w.by);
                r.at.clone_from(&w.at);
            }
            _ => {
                r.by.clone_from(&viewer.account.name);
                r.at.clone_from(&now);
            }
        };
        if let Some(r) = policy.required.as_mut() {
            let kinds = [
                (&mut r.everyone, &before.everyone),
                (&mut r.adults, &before.adults),
                (&mut r.kids, &before.kids),
                (&mut r.guests, &before.guests),
            ];
            for (rule, was) in kinds {
                if let Some(rule) = rule {
                    stamp(rule, was.as_ref());
                }
            }
            for (id, profile) in &mut r.profiles {
                stamp(profile, before.profiles.get(id));
            }
        }

        // Each device's starting look keeps its theme while it stays the same look.
        let had = self.server_looks().await?;
        let mut defaults = Vec::new();
        for (device, look) in std::mem::take(&mut policy.default) {
            let choice = had
                .get(&device)
                .filter(|c| c.look == look)
                .cloned()
                .unwrap_or_else(|| LookChoice { look, theme: String::new() });
            defaults.push((device, serde_json::to_string(&choice).map_err(failed)?));
        }
        let json = serde_json::to_string(&policy).map_err(failed)?;
        Ok(self.0.core.set_look_policy(viewer, json, defaults).await?)
    }

    /// What an administrator requires of this person: the look and the theme.
    pub async fn required_of(
        &self,
        viewer: &Viewer,
    ) -> Result<(Option<ws::RequiredPart>, Option<ws::RequiredPart>), Error> {
        let policy = self.kept_policy().await?;
        Ok(required_by(&policy, viewer))
    }
}

/// What a policy requires of this person.
pub(crate) fn required_by(
    policy: &LookPolicy,
    viewer: &Viewer,
) -> (Option<ws::RequiredPart>, Option<ws::RequiredPart>) {
    policy.required.as_ref().map_or((None, None), |r| r.resolve(viewer))
}
