// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's settings: an index of every admin screen, and the forms for the settings themselves.

use std::iter;

use serde_json::json;
use witty_client_api::types::Settings;
use witty_screens::{Item, Page, Props, PropsExt};
use wms_core::ratings::RATING_COUNTRIES;
use wms_screens::Ask;
use wms_words::{LANGUAGES, isolate};

use crate::{
    Fault, LOGO_UPLOAD, Listing,
    backend::{Backend, Read, get},
    find,
    parts::*,
    values,
};

/// The sections of settings: (id, title, what it holds).
pub(crate) const SECTIONS: [(&str, &str, &str); 3] = [
    (
        "general",
        "Name and region",
        "The server's name and how it looks, its language, the country whose age ratings are used, update checks, and whether apps at home can find it",
    ),
    (
        "people",
        "People and sign-in",
        "How the sign-in screen looks, who looks after kids' accounts, and the parents' PIN",
    ),
    (
        "playback",
        "Playback and remote control",
        "Hardware encoders, streaming away from home, remote control and watch parties",
    ),
];

/// The page for `settings` (the index) or `settings/<section>`.
pub(crate) fn page(ask: &Ask, rest: &str) -> Option<Page> {
    let Some(section) = rest.strip_prefix("settings/") else {
        return (rest == "settings").then(|| index(ask));
    };
    let (id, title, about) = match values::section(section) {
        Some(s) => (s.id, s.title, s.about),
        None => *SECTIONS.iter().find(|s| s.0 == section)?,
    };
    let mut sections = vec![text("about", "body", about)];
    sections.push(form(
        "settings",
        "",
        "settings.save",
        id,
        "Save",
        vec![list("rows", "", "server.settings", json!({"section": id}), "")],
    ));
    if id == "people" {
        sections.push(button(
            "clear-pin",
            "Take the parents' PIN away",
            "admin.settings.clearPin",
            json!({}),
            "Take the parents' PIN away? Anyone will then be able to change kids' limits.",
            "secondary",
        ));
    }
    if id == "metadata" {
        let about = "Web services of your own that know about titles";
        sections.push(links("agents", "", vec![go("custom-agents", "Custom agents", about, "admin/agents", "globe")]));
    }
    sections.push(links("back", "", vec![go("all-settings", "All settings", "", "admin/settings", "settings")]));
    Some(document(&format!("admin-settings-{id}"), title, "settings", sections))
}

/// Every screen of the administrator, in the groups the index lists them in: (id, title, the screens).
pub(crate) fn groups() -> [(&'static str, &'static str, Vec<Link>); 4] {
    let mut server: Vec<Link> = SECTIONS
        .iter()
        .map(|(id, title, about)| go(id, title, about, &format!("admin/settings/{id}"), "settings"))
        .collect();
    server.push(go("update", "Updates", "Look for a new release and install it", "admin/update", "download"));
    server.push(go("looks", "Looks and themes", "What everyone sees, and what is required", "admin/looks", "settings"));
    let content = values::SECTIONS
        .iter()
        .map(|s| go(s.id, s.title, s.about, &format!("admin/settings/{}", s.id), s.icon))
        .collect();
    let care = vec![
        go("wishes", "Wishes", "What people would like to have here", "wishes/all", "star"),
        go("missing", "Missing episodes", "What has come out and isn't here", "coming/missing", "calendar"),
        go("room", "Make room", "What takes the most room, and what nobody watches", "room/make", "folder"),
        go("backup", "Backup", "Back up and restore the server's data", "admin/backup", "history"),
        go("tasks", "Tasks", "What the server is doing by itself, and its regular jobs", "admin/tasks", "history"),
        go("data", "Data folder", "Where the server keeps its data, and moving it", "admin/data", "folder"),
        go("logs", "Logs", "What the server has been doing, and crash reports", "admin/logs", "list"),
        go("health", "Health", "How the server and its drives are doing", "admin/health", "chart"),
        go("legal", "Legal", "Terms of use, and what leaves this server", crate::you::LEGAL, "list"),
    ];
    let reach = vec![
        go(
            "connect",
            "Remote access and private connections",
            "Use the server away from home",
            "admin/connect",
            "globe",
        ),
        go(
            "notifications",
            "Notifications",
            "Where the server sends what you ought to know",
            "admin/notifications",
            "info",
        ),
        go(
            "home-automation",
            "Home automation",
            "Lights down when a movie starts, through a hub in your house",
            "admin/home-automation",
            "home",
        ),
    ];
    [
        ("server", "Server", server),
        ("content", "Playing and content", content),
        ("care", "Looking after the server", care),
        ("reach", "Reaching the server", reach),
    ]
}

/// Every screen of the administrator, as one list to choose from, and a box to find one or a setting in.
fn index(ask: &Ask) -> Page {
    let mut sections = find::searching(ask, "server.settingsFound");
    if !find::is_searching(ask) {
        sections.extend(groups().into_iter().map(|(id, title, screens)| links(id, title, screens)));
        sections.push(version());
    }
    document("admin-settings", "Server settings", "settings", sections)
}

/// The rows of one section of settings.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, source: &Props) -> Result<Listing, Fault> {
    let s: Settings = get(backend, &ask.viewer, Read::Settings).await?;
    let rows: Vec<Item> = match source.text("section") {
        "general" => {
            // Each language calls itself what its speakers do, whatever language this page is in.
            let names: Vec<(&str, String)> = LANGUAGES.iter().map(|(code, name)| (*code, isolate(name))).collect();
            let languages: Vec<(&str, &str)> =
                iter::once(("", "Each device's own")).chain(names.iter().map(|(c, n)| (*c, n.as_str()))).collect();
            let countries: Vec<(&str, &str)> = RATING_COUNTRIES.iter().map(|c| (c.code, c.name)).collect();
            vec![
                with_control(
                    item("serverName", "Server name", "What the apps call this server"),
                    field("serverName", &s.server_name, "text", "A name for this server"),
                ),
                with_control(
                    item(
                        "nameColouring",
                        "Name colors",
                        "auto, one, or pick: followed by the colors. The name keeps the colors it has in the menu.",
                    ),
                    field("nameColouring", &s.name_colouring, "text", "auto"),
                ),
                with_control(
                    item("markKind", "Server icon", "Beside the name in every app and in the browser tab"),
                    select(
                        "markKind",
                        &word(&s.name_mark.kind),
                        &[
                            ("letter", "WittyMediaServer logo"),
                            ("initials", "Letters: initials"),
                            ("text", "Letters: your own"),
                            ("image", "Your own picture"),
                        ],
                    ),
                ),
                with_control(
                    item("markText", "Badge text", "One or two characters, when the badge shows your own"),
                    field("markText", s.name_mark.text.as_deref().unwrap_or(""), "text", ""),
                ),
                with_actions(
                    item(
                        "picture",
                        "Your own picture",
                        "For the badge, in place of the app's own. A PNG, JPEG, WebP or SVG of up to 2 MB.",
                    ),
                    vec![
                        (
                            "send",
                            "Choose a picture",
                            upload(
                                "admin.logo.set",
                                LOGO_UPLOAD,
                                "image/png,image/jpeg,image/webp,image/svg+xml,.png,.jpg,.jpeg,.webp,.svg",
                                2,
                            ),
                        ),
                        (
                            "remove",
                            "Remove",
                            command("admin.logo.remove", json!({}), "Take the server's own picture away?"),
                        ),
                    ],
                ),
                with_control(
                    item("uiLanguage", "Language", "What the server and its apps speak, for everyone who uses them"),
                    select("uiLanguage", &s.ui_language, &languages),
                ),
                with_control(
                    item("ratingCountry", "Age ratings from", "Whose age certificates titles use"),
                    select("ratingCountry", &s.rating_country, &countries),
                ),
                with_control(
                    item("updateCheck", "Look for new releases", "Check twice a day for a new version of the server"),
                    switch("updateCheck", s.update_check),
                ),
                with_control(
                    item(
                        "lanDiscovery",
                        "Let apps find this server",
                        "Apps on your home network see its name and version, so nobody has to type its address",
                    ),
                    switch("lanDiscovery", s.lan_discovery),
                ),
            ]
        }
        "people" => vec![
            with_control(
                item("signInScreen", "Sign-in screen", "Pictures to pick from, or a name and password"),
                select(
                    "signInScreen",
                    &word(&s.sign_in_screen),
                    &[("profiles", "Pictures to pick from"), ("names", "A name and password")],
                ),
            ),
            with_control(
                item("profilesAway", "Show profiles away from home", "Away from home every profile needs its password"),
                switch("profilesAway", s.profiles_away),
            ),
            with_control(
                item("adultsManageKids", "Adults look after kids' accounts", "Off: only administrators do"),
                switch("adultsManageKids", s.adults_manage_kids),
            ),
            with_control(
                item(
                    "pairingPin",
                    "Devices show a PIN",
                    "A device signing in shows one that keeps changing, and letting it in takes it",
                ),
                switch("pairingPin", s.pairing_pin),
            ),
            with_control(
                item(
                    "parentsPin",
                    "Parents' PIN",
                    if s.parents_pin_set {
                        "A PIN is set. Type four to twelve digits to change it, or leave it as it is."
                    } else {
                        "No PIN is set. Type four to twelve digits to set one."
                    },
                ),
                pin("parentsPin", s.parents_pin_set, "new-password"),
            ),
        ],
        "playback" => vec![
            with_control(
                item(
                    "hwEncoders",
                    "Hardware encoders",
                    "auto uses every working one; or list the encoders to use, separated by commas; or leave empty for none",
                ),
                field("hwEncoders", &s.hw_encoders, "text", "auto"),
            ),
            with_control(
                item("remoteStreaming", "Streaming away from home", "Robust copes better with a poor connection"),
                select(
                    "remoteStreaming",
                    &word(&s.remote_streaming),
                    &[("standard", "Standard"), ("robust", "Robust")],
                ),
            ),
            with_control(
                item("remoteControl", "Remote control", "Let this server play on and steer other devices"),
                switch("remoteControl", s.remote_control),
            ),
            with_control(
                item("syncplayCreate", "Who may start a watch party", "Anyone signed in may join with a code"),
                select(
                    "syncplayCreate",
                    &word(&s.syncplay_create),
                    &[
                        ("everyone", "Every profile"),
                        ("adults", "Adults and administrators"),
                        ("admins", "Administrators only"),
                    ],
                ),
            ),
        ],
        other => values::section(other).map(|section| values::items(section, &s)).unwrap_or_default(),
    };
    Ok(rows.into())
}
