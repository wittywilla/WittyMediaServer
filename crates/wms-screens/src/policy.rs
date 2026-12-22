// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's look policy: the look each kind of device starts with, which may be chosen, what is required of
//! whom, and whether profiles bring themes of their own. The looks each device starts with are the server's own look
//! choices, so they're kept once; the rest is kept beside the settings. Where a look's regions go is kept apart, as
//! placements.

use std::collections::BTreeMap;

use witty_screens as ws;
use wms_core::{ArrangedFor, Choice, Viewer};

use crate::looks::{LookChoice, failed};
use crate::{Error, Screens};

impl Screens {
    /// The policy in force. Anyone may read it: resolving a page does.
    pub async fn look_policy(&self) -> Result<ws::ExperiencePolicy, Error> {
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
    pub(crate) async fn kept_policy(&self) -> Result<ws::ExperiencePolicy, Error> {
        let kept = self.0.core.look_policy().await?;
        Ok(kept.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
    }

    async fn server_looks(&self) -> Result<BTreeMap<String, LookChoice>, Error> {
        let rows = self.0.core.server_choices(Choice::Look).await?;
        Ok(rows.into_iter().filter_map(|c| Some((c.key, serde_json::from_str(&c.value).ok()?))).collect())
    }

    /// Checks a whole policy an administrator sent and keeps it in place of the one kept. A requirement says who made
    /// it and when; one that stays as it was keeps that.
    pub async fn set_look_policy(&self, viewer: &Viewer, mut policy: ws::ExperiencePolicy) -> Result<(), Error> {
        if !viewer.is_admin() {
            return Err(Error::Core(wms_core::Error::NotAllowed("That takes an administrator.")));
        }
        let mut wrong: Vec<(String, String)> = policy
            .validate()
            .into_iter()
            .filter(|i| i.severity == ws::Severity::Error)
            .map(|i| (i.path, i.message))
            .collect();
        if !policy.placements.is_empty() {
            wrong.push(("/placements".into(), "are saved as placements, not here".into()));
        }
        let required = policy.required.clone().unwrap_or_default();
        for profile in required.profiles.keys() {
            if profile.parse::<i64>().is_err() {
                wrong.push((format!("/required/profiles/{profile}"), "isn't a profile's number".into()));
            }
        }
        for theme in required.themes() {
            if !self.has_theme(viewer, ArrangedFor::Everyone, theme).await? {
                wrong.push(("/required".into(), format!("{theme:?} isn't a theme this server has")));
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
            if let Some(everyone) = r.everyone.as_mut() {
                stamp(everyone, before.everyone.as_ref());
            }
            if let Some(kids) = r.kids.as_mut() {
                stamp(kids, before.kids.as_ref());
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
    policy: &ws::ExperiencePolicy,
    viewer: &Viewer,
) -> (Option<ws::RequiredPart>, Option<ws::RequiredPart>) {
    let kids = viewer.account.role == wms_core::Role::Kids;
    policy.required.as_ref().map_or((None, None), |r| r.resolve(&viewer.account.id.to_string(), kids))
}
