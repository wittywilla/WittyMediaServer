// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Themes: the colours a look is drawn in. The built-in ones and how colours are worked out from a few come from a
//! [`ThemeCatalogue`]; administrators import more.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use witty_screens as ws;

/// A theme as it is imported and exported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    /// Its name: lower-case letters, digits, - and _.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// A few words about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Who made it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// dark, light or auto.
    pub scheme: String,
    /// The few colours a picker draws it in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preview: BTreeMap<String, String>,
    /// Its colours, by token.
    pub colors: BTreeMap<String, String>,
    /// Whatever else it says, such as its shape and type, kept as it came.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// The built-in themes, the colour tokens there are, and how a few colours make the rest.
pub trait ThemeCatalogue: Send + Sync {
    /// The themes every server has.
    fn themes(&self) -> &[Theme];
    /// The colour tokens a theme has.
    fn tokens(&self) -> &[&'static str];
    /// `over` with the colours worked out from it added, laid on `base`: an accent alone gets its tints.
    fn derive(&self, base: &BTreeMap<String, String>, over: &BTreeMap<String, String>) -> BTreeMap<String, String>;
}

/// The colour tokens of a theme, as the apps' stylesheets name them.
const TOKENS: [&str; 29] = [
    "bg",
    "bg2",
    "bg3",
    "bg4",
    "fg",
    "fg2",
    "fg3",
    "accent",
    "accentHover",
    "accentFg",
    "accentText",
    "brandAccent",
    "danger",
    "ok",
    "warn",
    "border",
    "borderStrong",
    "controlLine",
    "hover",
    "pressed",
    "accentSoft",
    "accentLine",
    "okSoft",
    "warnSoft",
    "dangerSoft",
    "focus",
    "onImage",
    "scrim",
    "overlay",
];

/// The house theme's colours, token by token, in the order of [`TOKENS`].
const HOUSE: [&str; 29] = [
    "#0f1115",
    "#171a21",
    "#1f232c",
    "#2a2f3a",
    "#e8eaf0",
    "#a9afbd",
    "#848b99",
    "#6334ff",
    "#6a4df0",
    "#ffffff",
    "#9a7bff",
    "#9271ff",
    "#ff5c6c",
    "#3ad29f",
    "#e0a030",
    "#e8eaf01a",
    "#e8eaf033",
    "#6f7480",
    "#e8eaf012",
    "#e8eaf01f",
    "#6334ff24",
    "#6334ff73",
    "#3ad29f21",
    "#e0a03021",
    "#ff5c6c1c",
    "#9a7bff",
    "#ffffff",
    "#000000ad",
    "#00000099",
];

/// The see-through shades: each is another token's colour with this much alpha.
const TINTS: [(&str, &str, u8); 9] = [
    ("border", "fg", 0x1a),
    ("borderStrong", "fg", 0x33),
    ("hover", "fg", 0x12),
    ("pressed", "fg", 0x1f),
    ("accentSoft", "accent", 0x24),
    ("accentLine", "accent", 0x73),
    ("okSoft", "ok", 0x21),
    ("warnSoft", "warn", 0x21),
    ("dangerSoft", "danger", 0x1c),
];

/// The catalogue until witty-screens carries the themes: the house theme, and the tints worked out from a colour.
#[derive(Debug)]
pub struct Plain {
    themes: Vec<Theme>,
}

impl Default for Plain {
    fn default() -> Self {
        let colors: BTreeMap<String, String> =
            TOKENS.iter().zip(HOUSE).map(|(t, c)| ((*t).to_owned(), c.to_owned())).collect();
        let preview = [("bg", "bg"), ("surface", "bg3"), ("text", "fg"), ("accent", "accent")]
            .into_iter()
            .map(|(k, t)| (k.to_owned(), colors.get(t).cloned().unwrap_or_default()))
            .collect();
        let house = Theme {
            id: "default".into(),
            name: "Witty".into(),
            description: "The house look: deep slate with a violet accent.".into(),
            author: "WittyMediaServer".into(),
            scheme: "dark".into(),
            preview,
            colors,
            rest: Map::new(),
        };
        Plain { themes: vec![house] }
    }
}

impl ThemeCatalogue for Plain {
    fn themes(&self) -> &[Theme] {
        &self.themes
    }

    fn tokens(&self) -> &[&'static str] {
        &TOKENS
    }

    fn derive(&self, base: &BTreeMap<String, String>, over: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut out = over.clone();
        for (token, from, alpha) in TINTS {
            if over.contains_key(token) || base.get(from) == over.get(from) {
                continue;
            }
            if let Some(rgb) = over.get(from).and_then(|c| rgb(c)) {
                out.insert(token.to_owned(), format!("{rgb}{alpha:02x}"));
            }
        }
        out
    }
}

/// `#rrggbb` of a colour written `#rgb`, `#rrggbb` or `#rrggbbaa`; `None` for `rgb()`.
fn rgb(colour: &str) -> Option<String> {
    let hex = colour.strip_prefix('#')?;
    let long = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => hex[..6].to_owned(),
        _ => return None,
    };
    long.bytes().all(|b| b.is_ascii_hexdigit()).then(|| format!("#{}", long.to_ascii_lowercase()))
}

/// What's wrong with a set of colours, as (field, words): tokens there are, each a colour.
pub(crate) fn check_colours(
    colours: &BTreeMap<String, String>,
    tokens: &[&str],
    at: &str,
) -> Vec<(String, String)> {
    let mut wrong = Vec::new();
    if colours.len() > tokens.len() {
        wrong.push((at.to_owned(), format!("has at most {} colours", tokens.len())));
    }
    for (token, colour) in colours {
        if !tokens.contains(&token.as_str()) {
            wrong.push((format!("{at}/{token}"), "isn't a colour token a theme has".into()));
        } else if !ws::valid_colour(colour) {
            wrong.push((format!("{at}/{token}"), "isn't a colour: use #rrggbb, #rrggbbaa or rgb()".into()));
        }
    }
    wrong
}

/// What's wrong with a theme someone sent, as (field, words).
pub(crate) fn check_theme(theme: &Theme, tokens: &[&str]) -> Vec<(String, String)> {
    let mut wrong = Vec::new();
    if !ws::valid_id(&theme.id) || theme.id.len() > 40 {
        wrong.push(("/theme/id".into(), "is lower-case letters, digits, - and _, at most 40".into()));
    }
    if theme.name.trim().is_empty() || theme.name.chars().count() > 60 || theme.name.contains(char::is_control) {
        wrong.push(("/theme/name".into(), "is 1 to 60 characters on one line".into()));
    }
    if theme.description.chars().count() > 300 || theme.author.chars().count() > 100 {
        wrong.push(("/theme/description".into(), "is too long".into()));
    }
    if !matches!(theme.scheme.as_str(), "dark" | "light" | "auto") {
        wrong.push(("/theme/scheme".into(), "is dark, light or auto".into()));
    }
    for needed in ["bg", "fg", "accent"] {
        if !theme.colors.contains_key(needed) {
            wrong.push((format!("/theme/colors/{needed}"), "is needed".into()));
        }
    }
    wrong.extend(check_colours(&theme.colors, tokens, "/theme/colors"));
    let preview = ["bg", "surface", "text", "accent"];
    for (key, colour) in &theme.preview {
        if !preview.contains(&key.as_str()) || !ws::valid_colour(colour) {
            wrong.push((format!("/theme/preview/{key}"), "is bg, surface, text or accent, as a colour".into()));
        }
    }
    wrong
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accent_brings_its_tints_and_keeps_what_was_set() {
        let plain = Plain::default();
        let base = &plain.themes()[0].colors;
        let over: BTreeMap<String, String> =
            [("accent".to_owned(), "#FF0000".to_owned()), ("accentLine".to_owned(), "#00ff00".to_owned())].into();
        let out = plain.derive(base, &over);
        assert_eq!(out["accentSoft"], "#ff000024");
        assert_eq!(out["accentLine"], "#00ff00", "what was set stays");
        assert!(!out.contains_key("border"), "fg didn't change");
        assert_eq!(plain.derive(base, &BTreeMap::new()), BTreeMap::new());
    }

    #[test]
    fn the_house_theme_passes_its_own_checks() {
        let plain = Plain::default();
        let house = &plain.themes()[0];
        assert_eq!(check_theme(house, plain.tokens()), Vec::new());
        let wrong = Theme { id: "Bad id".into(), scheme: "dim".into(), colors: BTreeMap::new(), ..house.clone() };
        let fields: Vec<String> = check_theme(&wrong, plain.tokens()).into_iter().map(|(f, _)| f).collect();
        assert!(fields.contains(&"/theme/id".to_owned()) && fields.contains(&"/theme/scheme".to_owned()));
        assert!(fields.contains(&"/theme/colors/accent".to_owned()));
    }
}
