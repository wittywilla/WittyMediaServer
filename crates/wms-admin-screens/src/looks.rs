// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looks and themes: `you/looks`, where each person chooses a theme and a look, sets colours of their own and makes
//! or brings themes, and `admin/looks`, where an administrator chooses for everyone and says what is required.

use serde_json::{Map, Value, json};
use witty_client_api::types::{Colours, LookChosen, LookList, LookPolicy, PersonalFor, ThemeList, ThemeSummary};
use witty_screens::{Item, Page};
use wms_screens::Ask;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

/// Each person's own page.
pub(crate) const MINE: &str = "you/looks";
/// The name of the upload action that brings a theme package, on either page.
pub(crate) const THEME_UPLOAD: &str = "theme-package";
/// The largest theme package taken, in megabytes.
const PACKAGE_MB: u64 = 25;
const TITLE: &str = "Looks and themes";

/// The colours a theme is made of, and what each is used for.
const COLOURS: [(&str, &str); 11] = [
    ("bg", "The page"),
    ("bg2", "Side menus, panels and dialogs"),
    ("bg3", "Fields, cards and hovered rows"),
    ("bg4", "Pressed buttons and scroll bars"),
    ("fg", "Main text"),
    ("fg2", "Secondary text"),
    ("fg3", "Hints and captions"),
    ("accent", "Buttons, highlights and what is selected"),
    ("danger", "Errors and what can't be undone"),
    ("ok", "What went well"),
    ("warn", "What needs a look"),
];

/// Each person's own looks page.
pub(crate) async fn mine(backend: &dyn Backend, ask: &Ask) -> Page {
    let (looks, policy) = match read_both(backend, ask).await {
        Ok(v) => v,
        Err(fault) => return fault_page("you-looks", TITLE, "settings", &fault, "Looks can't be read."),
    };
    let mut s = Vec::new();
    if let Some(r) = &looks.required_theme {
        s.push(notice(
            "required",
            "info",
            "The theme is chosen for you",
            &format!("An administrator requires the theme {}.", r.value),
        ));
    }
    s.push(form(
        "choose",
        "Theme and look",
        "you.look.choose",
        "",
        "Save",
        vec![list("choose-rows", "", "server.youLookChoose", json!({}), "")],
    ));
    s.push(button("reset", "Use what everyone has", "you.look.reset", json!({}), "", "secondary"));
    let own = ask.viewer.is_admin() || policy.profile_themes == Some(true);
    s.push(heading("colours-heading", "Your colours"));
    s.push(text("colours-about", "body", "Each is a colour such as #e8a33a. Leave one empty to keep the theme's."));
    s.push(form(
        "colours",
        "",
        "you.look.colours",
        "",
        "Save",
        vec![list("colours-rows", "", "server.youColours", json!({}), "")],
    ));
    s.push(button("colours-reset", "Use the theme's colours", "you.look.resetColours", json!({}), "", "secondary"));
    s.push(heading("themes-heading", "Themes"));
    s.push(list("themes", "", "server.youThemes", json!({}), "Only the built-in themes are here."));
    if own {
        s.push(heading("make-heading", "Make a theme"));
        s.push(form(
            "make",
            "",
            "you.look.make",
            "",
            "Make it",
            vec![list("make-rows", "", "server.youThemeMaker", json!({}), "")],
        ));
        s.push(list("import", "Bring a theme file", "server.youThemeImport", json!({}), ""));
    }
    document("you-looks", TITLE, "settings", s)
}

/// The administrator's looks page.
pub(crate) async fn all(backend: &dyn Backend, ask: &Ask) -> Page {
    if let Err(fault) = read_both(backend, ask).await {
        return fault_page("admin-looks", TITLE, "settings", &fault, "Looks can't be read.");
    }
    let mut s = vec![
        heading("everyone-heading", "For everyone who hasn't chosen"),
        form(
            "everyone",
            "",
            "admin.look.everyone",
            "",
            "Save",
            vec![list("everyone-rows", "", "server.looksEveryone", json!({}), "")],
        ),
        heading("required-heading", "Required"),
        text("required-about", "body", "What is required can't be changed by those it is required of."),
        form(
            "policy",
            "",
            "admin.look.policy",
            "",
            "Save",
            vec![list("policy-rows", "", "server.looksPolicy", json!({}), "")],
        ),
        heading("themes-heading", "Themes"),
        list("themes", "", "server.looksThemes", json!({}), "Only the built-in themes are here."),
        list("import", "Bring a theme file", "server.looksImport", json!({}), ""),
    ];
    s.push(links("own", "", vec![go("mine", "Your own looks", "What only you see", MINE, "user")]));
    document("admin-looks", TITLE, "settings", s)
}

async fn read_both(backend: &dyn Backend, ask: &Ask) -> Result<(LookList, LookPolicy), Fault> {
    let looks = get(backend, &ask.viewer, Read::Looks).await?;
    let policy = get(backend, &ask.viewer, Read::LookPolicy).await?;
    Ok((looks, policy))
}

/// What was chosen for one person or for everyone, on any kind of device.
fn chosen(looks: &LookList, whose: PersonalFor) -> Option<&LookChosen> {
    looks.chosen.iter().find(|c| c.r#for == whose && c.form_factor.is_none())
}

fn choice_rows(looks: &LookList, themes: &ThemeList, whose: PersonalFor) -> Vec<Item> {
    let now = chosen(looks, whose);
    let mut theme: Vec<(&str, &str)> = vec![("", "The look's own"), ("auto", "Dark or light, as the device is")];
    theme.extend(themes.themes.iter().filter(|t| whose == PersonalFor::Me || !t.own).map(|t| (&*t.id, &*t.name)));
    let look: Vec<(&str, &str)> = looks.looks.iter().filter(|l| l.allowed).map(|l| (&*l.id, &*l.name)).collect();
    let now_look = now.map_or_else(|| look.first().map_or("", |l| l.0), |c| c.look.as_str());
    let now_theme = now.and_then(|c| c.theme.as_deref()).unwrap_or("");
    vec![
        with_control(item("look", "Look", "How the menus and pages are laid out"), select("look", now_look, &look)),
        with_control(item("theme", "Theme", "The colours and shapes"), select("theme", now_theme, &theme)),
    ]
}

fn colour_field(name: &str, value: &str) -> witty_screens::Control {
    let mut c = field(name, value, "text", "#e8a33a");
    c.max_length = 30;
    c
}

/// The maker's fields, starting from the first theme's colours.
fn maker_rows(themes: &ThemeList) -> Vec<Item> {
    let start = themes.themes.first().and_then(|t| t.design.get("colors")).and_then(Value::as_object);
    let mut name = field("name", "", "text", "My theme");
    (name.max_length, name.required) = (40, true);
    let mut rows = vec![
        with_control(item("name", "Name", ""), name),
        with_control(
            item("scheme", "Light or dark", ""),
            select("scheme", "dark", &[("dark", "Dark"), ("light", "Light")]),
        ),
        with_control(item("radius", "Rounded corners", "0 is square"), number("radius", 8, 0, 24, "")),
    ];
    rows.extend(COLOURS.iter().map(|(token, about)| {
        let value = start.and_then(|c| c.get(*token)).and_then(Value::as_str).unwrap_or("#808080");
        with_control(item(token, about, ""), colour_field(token, value))
    }));
    rows
}

fn theme_rows(themes: &[ThemeSummary], delete: &str, mine: bool) -> Vec<Item> {
    themes
        .iter()
        .filter(|t| !t.builtin && t.own == mine)
        .map(|t| {
            let save = download(&format!("/api/v2/themes/{}/package", t.id), &format!("{}.zip", t.id));
            with_actions(
                item(&t.id, &t.name, t.author.as_deref().unwrap_or("")),
                vec![
                    ("save", "Download", save),
                    ("delete", "Delete", command(delete, json!({"id": t.id}), "Delete this theme?")),
                ],
            )
        })
        .collect()
}

fn import_row(op: &str) -> Vec<Item> {
    vec![with_actions(
        item("package", "A theme package", "A .zip made by this or another server"),
        vec![("send", "Choose a file", upload(op, THEME_UPLOAD, "application/zip,.zip", PACKAGE_MB))],
    )]
}

/// The rows of the two pages' lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str) -> Result<Listing, Fault> {
    let v = &ask.viewer;
    Ok(match kind {
        "server.youLookChoose" | "server.looksEveryone" => {
            let looks: LookList = get(backend, v, Read::Looks).await?;
            let themes: ThemeList = get(backend, v, Read::Themes).await?;
            let whose = if kind == "server.youLookChoose" { PersonalFor::Me } else { PersonalFor::Everyone };
            choice_rows(&looks, &themes, whose)
        }
        "server.youColours" => {
            let kept: Colours = get(backend, v, Read::MyColours).await?;
            COLOURS
                .iter()
                .map(|(token, about)| {
                    let value = kept.colours.get(*token).and_then(Value::as_str).unwrap_or("");
                    with_control(item(token, about, ""), colour_field(token, value))
                })
                .collect()
        }
        "server.youThemes" => {
            let themes: ThemeList = get(backend, v, Read::Themes).await?;
            theme_rows(&themes.themes, "you.look.delete", true)
        }
        "server.looksThemes" => {
            let themes: ThemeList = get(backend, v, Read::Themes).await?;
            theme_rows(&themes.themes, "admin.look.delete", false)
        }
        "server.youThemeMaker" => {
            let themes: ThemeList = get(backend, v, Read::Themes).await?;
            maker_rows(&themes)
        }
        "server.youThemeImport" => import_row("you.look.import"),
        "server.looksImport" => import_row("admin.look.import"),
        "server.looksPolicy" => {
            let (looks, policy) = read_both(backend, ask).await?;
            let themes: ThemeList = get(backend, v, Read::Themes).await?;
            policy_rows(&looks, &themes, &policy)
        }
        _ => return Err(Fault::Failed("There's no such list.".into())),
    }
    .into())
}

fn policy_rows(looks: &LookList, themes: &ThemeList, policy: &LookPolicy) -> Vec<Item> {
    let required = serde_json::to_value(&policy.required).unwrap_or_default();
    let now = |who: &str, what: &str| -> String {
        required.get(who).and_then(|r| r.get(what)).and_then(Value::as_str).unwrap_or("").to_owned()
    };
    let mut theme: Vec<(&str, &str)> = vec![("", "Not required")];
    theme.extend(themes.themes.iter().filter(|t| !t.own).map(|t| (&*t.id, &*t.name)));
    let mut look: Vec<(&str, &str)> = vec![("", "Not required")];
    look.extend(looks.looks.iter().map(|l| (&*l.id, &*l.name)));
    let mut rows = Vec::new();
    for (who, of) in REQUIRED_KINDS {
        let name = format!("{who}-theme");
        rows.push(with_control(item(&name, &format!("Theme for {of}"), ""), select(&name, &now(who, "theme"), &theme)));
        let name = format!("{who}-look");
        rows.push(with_control(
            item(&name, &format!("Look for {of}"), ""),
            select(&name, &now(who, "experience"), &look),
        ));
    }
    rows.push(with_control(
        item("profileThemes", "Profiles may bring their own themes", ""),
        switch("profileThemes", policy.profile_themes == Some(true)),
    ));
    rows
}

/// Whom a look or theme can be required of besides one profile: the key in the policy, and the words for it.
pub const REQUIRED_KINDS: [(&str, &str); 4] =
    [("everyone", "everyone"), ("adults", "adult profiles"), ("kids", "Kids profiles"), ("guests", "guest profiles")];

/// A requirement in the policy as a form left it: nothing when neither is chosen.
pub fn requirement(look: &str, theme: &str) -> Option<Map<String, Value>> {
    let mut r = Map::new();
    for (key, value) in [("experience", look), ("theme", theme)] {
        if !value.is_empty() {
            r.insert(key.into(), value.into());
        }
    }
    (!r.is_empty()).then_some(r)
}
