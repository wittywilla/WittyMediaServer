// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app keeps about the main menu beside WittyScreens' arrangement: whether the side menu is folded, what it
//! shows then, each entry's group and where the menu is.

use std::collections::BTreeMap;

use http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use wms_api::Problem;
use wms_core::{ArrangedFor, Viewer};

use crate::App;
use crate::api::problem;

/// The arrangement these are kept under. No page can be called this.
const PAGE: &str = ":menu-extras";
/// The fields of `personal` that are these and not WittyScreens'.
const FIELDS: [&str; 4] = ["sideFolded", "foldedShows", "entryGroups", "menuStyle"];
/// What the answer carries beside them, which is not kept.
const IN_FORCE: &str = "inForce";

const MOST_ENTRIES: usize = 100;
const MOST_ID: usize = 100;
const MOST_NAME: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FoldedShows {
    Icons,
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum MenuStyle {
    Side,
    Top,
    Both,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MenuExtras {
    #[serde(skip_serializing_if = "Option::is_none")]
    side_folded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folded_shows: Option<FoldedShows>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", default)]
    entry_groups: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    menu_style: Option<MenuStyle>,
}

fn wrong(field: &str, why: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(why).field(field)
}

/// Takes the app's own fields out of an arrangement, checked; what is left is WittyScreens'.
pub(crate) fn take(personal: &mut Map<String, Value>) -> Result<MenuExtras, Problem> {
    personal.remove(IN_FORCE);
    let mut own = Map::new();
    for field in FIELDS {
        if let Some(value) = personal.remove(field).filter(|v| !v.is_null()) {
            // One at a time, so a wrong one is named.
            let one = Map::from_iter([(field.to_owned(), value.clone())]);
            serde_json::from_value::<MenuExtras>(one.into())
                .map_err(|_| wrong(&format!("/personal/{field}"), "That isn't a choice the menu has."))?;
            own.insert(field.to_owned(), value);
        }
    }
    let extras: MenuExtras = serde_json::from_value(own.into()).map_err(|e| Problem::internal(&e))?;
    let fits = |text: &str, most: usize| {
        !text.trim().is_empty() && text.chars().count() <= most && !text.chars().any(char::is_control)
    };
    if extras.entry_groups.len() > MOST_ENTRIES
        // An empty name puts the entry in no group, over the group it would otherwise be in.
        || extras.entry_groups.iter().any(|(id, group)| {
            !fits(id, MOST_ID) || !(group.is_empty() || fits(group, MOST_NAME))
        })
    {
        return Err(wrong(
            "/personal/entryGroups",
            "Groups are for up to 100 entries, with names of up to 40 characters; an empty one is no group.",
        ));
    }
    Ok(extras)
}

impl App {
    /// Keeps them in place of what was kept. The caller keeps the rest of the arrangement first, which checks who may.
    pub(crate) async fn keep_menu_extras(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        form_factor: &str,
        extras: MenuExtras,
    ) -> Result<(), Problem> {
        if extras == MenuExtras::default() {
            return self.core.put_back(viewer, PAGE, whose, form_factor).await.map_err(problem);
        }
        let json = serde_json::to_string(&extras).map_err(|e| Problem::internal(&e))?;
        self.core.arrange(viewer, PAGE, whose, form_factor, json).await.map_err(problem)
    }

    /// The menu's arrangement as kept (`kept`, JSON) with them in it, and for a person's own, `inForce`: the ones the
    /// app goes by, their own or else everyone's.
    pub(crate) async fn with_menu_extras(
        &self,
        viewer: &Viewer,
        whose: ArrangedFor,
        form_factor: &str,
        kept: String,
    ) -> Result<String, Problem> {
        let mut answer: Map<String, Value> = serde_json::from_str(&kept).unwrap_or_default();
        let object = |json: Option<String>| json.and_then(|j| serde_json::from_str::<Map<String, Value>>(&j).ok());
        let own = self.core.arrangement(viewer, PAGE, whose, form_factor).await.map_err(problem)?;
        answer.extend(object(own).unwrap_or_default());
        if whose == ArrangedFor::Me {
            let own =
                wms_core::may_arrange(viewer) && self.core.settings().await.map_err(problem)?.page_personalisation;
            let in_force = self.core.arrangement_in_use(viewer, PAGE, form_factor, own).await.map_err(problem)?;
            if let Some(in_force) = object(in_force) {
                answer.insert(IN_FORCE.into(), in_force.into());
            }
        }
        serde_json::to_string(&answer).map_err(|e| Problem::internal(&e))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::take;

    #[test]
    fn the_apps_own_fields_are_taken_out_and_checked() {
        let mut personal = json!({"grouped": true, "menuStyle": "both", "sideFolded": true, "inForce": {}})
            .as_object()
            .unwrap()
            .clone();
        take(&mut personal).unwrap();
        assert_eq!(serde_json::Value::from(personal), json!({"grouped": true}));
        let mut none = json!({"entryGroups": {"a": ""}}).as_object().unwrap().clone();
        assert_eq!(take(&mut none).unwrap().entry_groups.get("a").map(String::as_str), Some(""));
        for bad in [json!({"menuStyle": "under"}), json!({"entryGroups": {"a": "  "}}), json!({"sideFolded": "yes"})] {
            assert!(take(&mut bad.as_object().unwrap().clone()).is_err());
        }
    }
}
