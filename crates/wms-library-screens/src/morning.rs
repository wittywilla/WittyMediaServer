// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The page where a person sets the music that wakes them: when, on what device, and what plays.

use std::sync::Arc;

use serde_json::json;
use witty_screens as ws;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use wms_library::may_have_morning;
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::isolate;

use crate::sofa::{asks, page, row, section, select};
use crate::{Answer, LibrarySources, failed};

/// The page's id.
const PAGE: &str = "morning/music";
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.morning"];

/// The devices a person is signed in on that music can be started on, which only remote control knows.
pub trait Players: std::fmt::Debug + Send + Sync {
    /// Each with its id and its name.
    fn players(&self, account: i64) -> Vec<(String, String)>;
}

pub(crate) struct MorningPages(pub(crate) Arc<LibrarySources>);

impl Pages for MorningPages {
    fn prefix(&self) -> &str {
        PAGE
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            if id != PAGE || !may_have_morning(&ask.viewer) {
                return Ok(None);
            }
            let about = "Music that starts by itself and slowly grows louder. The app has to be open on the device at \
                         that time, or this server open in its browser.";
            let mut s = vec![section("about", "Text", json!({"text": about, "role": "body", "format": "plain"}))];
            let songs = self.0.library.morning_choices(&ask.viewer).await.unwrap_or_default();
            if songs.is_empty() {
                let none = json!({"tone": "info", "title": "No music here yet",
                    "text": "Like a song, make a playlist or add an album, and it can wake you."});
                s.push(section("none", "Notice", none));
                return Ok(Some(page(id, "Morning music", "music", s)));
            }
            let mut form = section("morning", "Form", json!({"op": "morning.keep", "submitLabel": "Save"}));
            let rows = section("morning-rows", "List", json!({"headingStyle": "plain"}));
            form.children = vec![asks(rows, "server.morning", json!({}))];
            s.push(form);
            Ok(Some(page(id, "Morning music", "music", s)))
        })
    }
}

fn pairs(all: &[(String, String)]) -> Vec<(&str, &str)> {
    all.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect()
}

impl LibrarySources {
    /// The devices this person could be woken on.
    pub(crate) fn players_of(&self, account: i64) -> Vec<(String, String)> {
        self.players.as_ref().map(|p| p.players(account)).unwrap_or_default()
    }

    pub(crate) fn morning_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            if !may_have_morning(&ask.viewer) {
                return Err(SourceError::NotFound);
            }
            let kept = self.library.morning(&ask.viewer).await.map_err(failed)?;
            let songs = self.library.morning_choices(&ask.viewer).await.map_err(failed)?;
            let songs: Vec<_> = songs.into_iter().map(|(v, name)| (v, isolate(&name))).collect();
            let mut devices: Vec<_> =
                self.players_of(ask.viewer.account.id).into_iter().map(|(id, name)| (id, isolate(&name))).collect();
            // The one picked before stays a choice while it is off.
            if !kept.device.is_empty() && !devices.iter().any(|(id, _)| *id == kept.device) {
                devices.push((kept.device.clone(), format!("{} (not open now)", isolate(&kept.device_name))));
            }
            let help = if devices.is_empty() {
                "None is open now. Open the app on the device that should wake you, then come back here."
            } else {
                "The devices you're signed in on that are open now."
            };
            // With nothing to pick from, the picker says so instead of being blank.
            if devices.is_empty() {
                devices.push((String::new(), "None open".into()));
            }
            let device = if kept.device.is_empty() {
                devices.first().map(|(id, _)| id.clone()).unwrap_or_default()
            } else {
                kept.device.clone()
            };
            let play = if songs.iter().any(|(v, _)| *v == kept.play) {
                kept.play.clone()
            } else {
                songs.first().map(|(v, _)| v.clone()).unwrap_or_default()
            };
            let on = ws::Control {
                kind: "switch".into(),
                name: "on".into(),
                value: Some(kept.on.into()),
                ..ws::Control::default()
            };
            let at = ws::Control {
                kind: "field".into(),
                name: "at".into(),
                input: "time".into(),
                value: Some(format!("{:02}:{:02}", kept.at / 60, kept.at % 60).into()),
                ..ws::Control::default()
            };
            let slider = |name: &str, value: i64, min: i64, max: i64, step: i64, unit: &str| ws::Control {
                kind: "slider".into(),
                name: name.into(),
                value: Some(value.into()),
                min: Some(min as f64),
                max: Some(max as f64),
                step: step as f64,
                unit: unit.into(),
                ..ws::Control::default()
            };
            let days = [("every", "Every day"), ("week", "Monday to Friday"), ("weekend", "Saturday and Sunday")];
            let rows = vec![
                row("on", "Wake me with music", "", on),
                row("at", "Time", "On the server's clock.", at),
                row("days", "Days", "", select("days", kept.days.as_str(), &days)),
                row("device", "Device", help, select("device", &device, &pairs(&devices))),
                row("play", "Music", "", select("play", &play, &pairs(&songs))),
                row("loud", "How loud it gets", "", slider("loud", kept.loud, 5, 100, 5, "%")),
                row(
                    "grows",
                    "Growing louder for",
                    "0 starts at full loudness.",
                    slider("grows", kept.grows, 0, 60, 5, "min"),
                ),
            ];
            Ok(crate::sources::cut(rows, &req))
        })
    }
}

/// The page's data source and command.
pub(crate) fn declaration() -> ws::ModuleUi {
    ws::ModuleUi {
        sdui: ws::VERSION,
        module: wms_screens::SERVER.into(),
        sources: vec![SourceSpec {
            kind: "server.morning".into(),
            label: "Morning music".into(),
            yields: vec!["view".into()],
            card_style: "tile".into(),
            ..SourceSpec::default()
        }],
        commands: vec![CommandSpec {
            op: "morning.keep".into(),
            label: "Save".into(),
            description: "Keeps a person's morning music (on, at, days, device, play, loud, grows).".into(),
            ..CommandSpec::default()
        }],
        ..ws::ModuleUi::default()
    }
}
