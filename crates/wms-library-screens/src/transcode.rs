// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The page for the connection to a separately installed transcode manager (RT2-032 to RT2-035): its address, its
//! key (a secret that is never sent back), which of its libraries each of ours goes to, a Test and a way to send
//! files. The page's rows come from here; the commands they run are the server's.

use serde_json::{Map, Value, json};
use witty_screens as ws;
use wms_core::LibraryKind;
use wms_play::convert::manager::{Link, Mapping};
use wms_screens::{Ask, BoxFuture, Error, Pages};

use crate::{Answer, LibrarySources, failed};

/// The page's id.
pub const PAGE: &str = "transcode-manager";

/// The command that saves the form.
pub const SAVE: &str = "library.transcodeManager.save";
/// The command that looks at the transcode manager.
pub const TEST: &str = "library.transcodeManager.test";
/// The command that sends files, or asks the transcode manager to look through a library.
pub const SEND: &str = "library.transcodeManager.send";

/// The source types of the page's two lists.
pub(crate) const TYPES: &[&str] = &["transcodeManagerSettings", "transcodeManagerActions"];

/// Whether a library's files can be converted, and so sent.
fn sendable(kind: LibraryKind) -> bool {
    matches!(
        kind,
        LibraryKind::Movies
            | LibraryKind::Shows
            | LibraryKind::Anime
            | LibraryKind::Videos
            | LibraryKind::Commercials
            | LibraryKind::Shorts
            | LibraryKind::Channels
            | LibraryKind::MusicVideos
    )
}

fn row(id: &str, title: &str, subtitle: &str, icon: &str, control: ws::Control) -> ws::Item {
    ws::Item {
        id: id.into(),
        kind: "view".into(),
        title: title.into(),
        subtitle: subtitle.into(),
        icon: icon.into(),
        control: Some(control),
        ..ws::Item::default()
    }
}

fn field(name: &str, value: &str, placeholder: &str, input: &str, max: i64) -> ws::Control {
    ws::Control {
        kind: "field".into(),
        name: name.into(),
        value: Some(Value::from(value)),
        placeholder: placeholder.into(),
        input: input.into(),
        max_length: max,
        ..ws::Control::default()
    }
}

/// The rows of the form: on or off, the address, the key and where each library goes. The key is never in a row: only
/// whether one is saved.
pub fn settings_rows(link: &Link, libraries: &[(i64, String)]) -> Vec<ws::Item> {
    let mut rows = vec![
        row(
            "enabled",
            "Use the transcode manager",
            "Follow its work and send it files",
            "settings",
            ws::Control {
                kind: "switch".into(),
                name: "enabled".into(),
                value: Some(Value::Bool(link.enabled)),
                ..ws::Control::default()
            },
        ),
        row("url", "Address", "Where it runs, such as http://machine:8266", "link", {
            let mut c = field("url", &link.url, "http://machine:8266", "url", 2048);
            c.show_if = Some(ws::ControlCondition { name: "enabled".into(), ..ws::ControlCondition::default() });
            c
        }),
        row(
            "apiKey",
            "API key",
            "Kept here, used only for this address, and never shown again",
            "lock",
            ws::Control {
                kind: "secret".into(),
                name: "apiKey".into(),
                input: "password".into(),
                autocomplete: "new-password".into(),
                has_value: link.key_set,
                max_length: 512,
                show_if: Some(ws::ControlCondition { name: "enabled".into(), ..ws::ControlCondition::default() }),
                ..ws::Control::default()
            },
        ),
    ];
    if link.key_set {
        rows.push(row(
            "clearKey",
            "Forget the saved key",
            "Takes the key away; a new address forgets it too",
            "trash",
            ws::Control {
                kind: "switch".into(),
                name: "clearKey".into(),
                value: Some(Value::Bool(false)),
                show_if: Some(ws::ControlCondition { name: "enabled".into(), ..ws::ControlCondition::default() }),
                ..ws::Control::default()
            },
        ));
    }
    for (id, name) in libraries {
        let at = link.mappings.iter().rev().find(|m| m.library_id == *id);
        let (manager, from, to) = at.map_or(("", "", ""), |m| (m.manager_id.as_str(), m.from.as_str(), m.to.as_str()));
        let hide = Some(ws::ControlCondition { name: "enabled".into(), ..ws::ControlCondition::default() });
        for (key, label, value, hint) in [
            ("manager", "its library", manager, "The transcode manager's id for it"),
            ("from", "folder here", from, "As this server sees the folder"),
            ("to", "folder there", to, "What the transcode manager calls it"),
        ] {
            let mut c = field(&format!("{key}-{id}"), value, hint, "text", 2048);
            c.show_if.clone_from(&hide);
            rows.push(row(&format!("{key}-{id}"), &format!("{name}: {label}"), hint, "folder", c));
        }
    }
    rows
}

/// What the form said, as the connection: its libraries' rows gathered, and what to do with the key. A key typed is
/// new; "forget" clears it. A library with nothing filled in has no mapping.
pub fn link_from_form(values: &Map<String, Value>, libraries: &[i64]) -> (Link, String, bool) {
    let text = |k: &str| values.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_owned();
    let flag = |k: &str| values.get(k).and_then(Value::as_bool).unwrap_or(false);
    let mappings = libraries
        .iter()
        .filter_map(|id| {
            let m = Mapping {
                library_id: *id,
                manager_id: text(&format!("manager-{id}")),
                from: text(&format!("from-{id}")),
                to: text(&format!("to-{id}")),
            };
            (!m.manager_id.is_empty() || !m.from.is_empty() || !m.to.is_empty()).then_some(m)
        })
        .collect();
    let link = Link { enabled: flag("enabled"), url: text("url"), key_set: false, mappings };
    // A key is a secret: it is as typed, not trimmed.
    let key = values.get("apiKey").and_then(Value::as_str).unwrap_or_default().to_owned();
    (link, key, flag("clearKey"))
}

/// The buttons of the page: test it, and ask it to look through each library that has a place there.
pub fn action_rows(link: &Link, libraries: &[(i64, String)]) -> Vec<ws::Item> {
    let mut rows = Vec::new();
    if link.enabled && !link.url.is_empty() {
        rows.push(ws::Item {
            id: "test".into(),
            kind: "view".into(),
            title: "Test the connection".into(),
            subtitle: "Looks at the saved address with the saved key".into(),
            icon: "refresh".into(),
            action: Some(ws::Action::command(TEST, "")),
            ..ws::Item::default()
        });
        for (id, name) in libraries {
            if link.mappings.iter().any(|m| m.library_id == *id && !m.manager_id.is_empty()) {
                rows.push(ws::Item {
                    id: format!("send-{id}"),
                    kind: "view".into(),
                    title: format!("Ask it to look through {name}"),
                    subtitle: "It finds the files it has not seen".into(),
                    icon: "upload".into(),
                    action: Some(ws::Action::command(SEND, format!("library-{id}"))),
                    ..ws::Item::default()
                });
            }
        }
    }
    rows
}

/// The page.
fn page() -> Result<ws::Page, Error> {
    serde_json::from_value(json!({
        "id": PAGE,
        "kind": "custom",
        "title": "Transcode manager",
        "description": "The connection to a separately installed transcode manager. Administrators only.",
        "sections": [
            {
                "id": "connection",
                "component": "Form",
                "props": {"op": SAVE, "title": "Connection", "submitLabel": "Save"},
                "children": [{"id": "settings", "component": "List", "source": {"type": "transcodeManagerSettings"}}]
            },
            {
                "id": "check",
                "component": "List",
                "props": {"title": "Check and send"},
                "source": {"type": "transcodeManagerActions"}
            }
        ]
    }))
    .map_err(|e| Error::Failed(e.to_string()))
}

impl Pages for LibrarySources {
    fn prefix(&self) -> &str {
        PAGE
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, Error>> {
        Box::pin(async move {
            // Only an administrator sees it, and what isn't theirs is the same as nothing.
            if id != PAGE || !ask.viewer.is_admin() {
                return Ok(None);
            }
            page().map(Some)
        })
    }
}

impl LibrarySources {
    /// The libraries that can be sent, as (number, name).
    async fn sendable_libraries(&self) -> Result<Vec<(i64, String)>, ws::SourceError> {
        let all = self.core.libraries_for_server().await.map_err(|e| {
            tracing::warn!(%e, "the libraries couldn't be listed for the transcode manager page");
            ws::SourceError::Failed("The libraries couldn't be listed just now.".into())
        })?;
        Ok(all.into_iter().filter(|l| sendable(l.kind)).map(|l| (l.id, l.name)).collect())
    }

    pub(crate) fn transcode_manager<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest, actions: bool) -> Answer<'a> {
        Box::pin(async move {
            if !ask.viewer.is_admin() {
                return Err(ws::SourceError::NotFound);
            }
            let link = self.library.manager_link().await.map_err(failed)?;
            let libraries = self.sendable_libraries().await?;
            let items = if actions { action_rows(&link, &libraries) } else { settings_rows(&link, &libraries) };
            let total = items.len();
            let _ = req;
            Ok(ws::SourceResult { items, total, ..Default::default() })
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_form_becomes_the_connection_and_the_key_stays_as_typed() {
        let v = json!({"enabled": true, "url": " http://m:8266 ", "apiKey": " k ", "clearKey": false,
            "manager-1": "L1", "from-1": "/a", "to-1": "/b", "manager-2": "", "from-2": "", "to-2": ""});
        let (link, key, clear) = link_from_form(v.as_object().unwrap(), &[1, 2]);
        assert!(link.enabled && link.url == "http://m:8266");
        assert_eq!(link.mappings.len(), 1, "a library with nothing filled in has no mapping");
        assert_eq!((link.mappings[0].library_id, link.mappings[0].manager_id.as_str()), (1, "L1"));
        assert_eq!((key.as_str(), clear), (" k ", false));
        // Untouched, a secret is not sent at all.
        let (_, key, clear) = link_from_form(json!({"clearKey": true}).as_object().unwrap(), &[]);
        assert!(key.is_empty() && clear);
    }
}
