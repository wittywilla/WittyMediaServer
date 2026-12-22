// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Going back to what was saved: changing a theme that is there already, and what an administrator placed for everyone.

use serde_json::{Map, Value};
use witty_screens as ws;
use witty_screens::themes::{self as catalogue, ThemeFile, ThemePackage};
use wms_core::{ArrangedFor, Viewer};

use crate::looks::failed;
use crate::themes::refused;
use crate::{Error, Screens, ThemeInfo};

/// What of a theme can be changed in place. Its ID, and what its package brought (typefaces, scene, finish), stay.
const CHANGED: [&str; 9] =
    ["name", "description", "scheme", "seeds", "overrides", "radius", "shape", "type", "tvTheme"];

/// Puts a change into a theme: what is named takes the place of what was there, an object's own names one by one, and
/// null puts a name back to what is worked out.
fn merge(into: &mut Value, change: Value) {
    match (into, change) {
        (Value::Object(into), Value::Object(change)) => {
            for (name, value) in change {
                if value.is_null() {
                    into.remove(&name);
                } else {
                    // An object that wasn't there is filled from nothing, so that a null in it never stays.
                    let start = if value.is_object() { Value::Object(Map::new()) } else { Value::Null };
                    merge(into.entry(name).or_insert(start), value);
                }
            }
        }
        (into, change) => *into = change,
    }
}

fn changed(theme: &ThemeFile, change: Map<String, Value>) -> Result<ThemeFile, Error> {
    let not_these: Vec<(String, String)> = change
        .keys()
        .filter(|k| !CHANGED.contains(&k.as_str()))
        .map(|k| (format!("/theme/{k}"), "can't be changed in a theme".to_owned()))
        .collect();
    if !not_these.is_empty() {
        return Err(Error::Invalid(not_these));
    }
    let mut whole = serde_json::to_value(theme).map_err(failed)?;
    merge(&mut whole, change.into());
    serde_json::from_value(whole)
        .map_err(|e| Error::Invalid(vec![("/theme".into(), format!("doesn't make a theme: {e}"))]))
}

impl Screens {
    /// Changes a theme someone added, in place: its name, colours, corners and type. It keeps its ID, so everyone who
    /// chose it still has it, and the typefaces and pictures of its package. A person's own is theirs to change, one for
    /// everyone an administrator's; another person's own isn't there, for an administrator either.
    pub async fn change_theme(
        &self,
        viewer: &Viewer,
        id: &str,
        change: Map<String, Value>,
    ) -> Result<ThemeInfo, Error> {
        if catalogue::is_built_in(id) {
            return Err(Error::Core(wms_core::Error::Conflict(
                "A built-in theme can't be changed. Make one from it instead.",
            )));
        }
        let kept = self.0.core.themes(Some(viewer)).await?;
        let kept = kept.into_iter().find(|t| t.id == id).ok_or(Error::NotFound)?;
        let whose = if kept.own { ArrangedFor::Me } else { ArrangedFor::Everyone };
        self.may_add(viewer, whose).await?;
        let zip = self.0.core.theme_package(Some(viewer), id).await?.ok_or(Error::NotFound)?;
        let name = kept.id.clone();
        let package = tokio::task::spawn_blocking(move || {
            let mut package = ThemePackage::read(&zip, &name).map_err(failed)?;
            package.theme = changed(&package.theme, change)?;
            package.theme.id = name;
            let files = package.file_names().map(str::to_owned).collect();
            package.theme.check(&files).map_err(|e| refused("/theme", &e))?;
            Ok::<_, Error>(package)
        });
        let info = self.keep_theme(viewer, whose, package.await.map_err(failed)??).await?;
        self.0.memo.forget(id);
        Ok(info)
    }

    /// What an administrator placed for everyone in a look, as it was saved: empty when nothing was.
    pub async fn everyones_placements(&self, viewer: &Viewer, look: &str) -> Result<ws::RegionPlacements, Error> {
        if !viewer.is_admin() {
            return Err(Error::Core(wms_core::Error::NotAllowed("That takes an administrator.")));
        }
        if ws::catalogue::experience(look).is_none() {
            return Err(Error::Invalid(vec![("/look".into(), "isn't one of the looks".into())]));
        }
        self.placements(viewer, ArrangedFor::Everyone, look).await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    fn theme() -> ThemeFile {
        catalogue::built_in("default").unwrap().file.clone()
    }

    fn with(change: Value) -> Result<ThemeFile, Error> {
        let Value::Object(change) = change else { panic!("an object") };
        changed(&theme(), change)
    }

    #[test]
    fn only_what_is_named_changes_and_null_puts_it_back() {
        let one = with(json!({ "name": "Dusk", "radius": 4, "overrides": { "accentHover": "#112233" } })).unwrap();
        assert_eq!((one.name.as_str(), one.radius), ("Dusk", 4.0));
        assert_eq!(one.seeds, theme().seeds);
        assert_eq!(one.fonts, theme().fonts);
        assert_eq!(one.overrides["accentHover"], "#112233");
        let Value::Object(back) = json!({ "overrides": { "accentHover": null } }) else { unreachable!() };
        assert!(!changed(&one, back).unwrap().overrides.contains_key("accentHover"));
    }

    #[test]
    fn what_a_package_brought_can_not_be_swapped() {
        for name in ["id", "fonts", "scene", "finish"] {
            assert!(matches!(with(json!({ name: "x" })), Err(Error::Invalid(_))), "{name}");
        }
        assert!(matches!(with(json!({ "name": null })), Err(Error::Invalid(_))));
        assert!(matches!(with(json!({ "seeds": { "nothing": "#112233" } })), Err(Error::Invalid(_))));
    }
}
