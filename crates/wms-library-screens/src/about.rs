// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sources about one title: its facts, a note about it, pictures from along it, and what is being done to it.
//! A title the person can't open is not found, never an empty answer. Their words are the server's own.

use std::sync::Arc;

use serde_json::json;
use witty_screens::{self as ws, PropsExt};
use wms_library::{Item, ItemKind};
use wms_screens::{Ask, Source, SourceError, SourceRequest, SourceResult};

use crate::sources::{cut, size_words, title_id};
use crate::{Answer, LibrarySources, encode, failed};

/// The source types this answers.
pub(crate) const TYPES: &[&str] = &["facts", "notes", "scenes", "itemTask", "server.titleLinks"];

/// How soon a page that shows work going on asks again.
const AGAIN_SEC: i64 = 3;
/// The most pictures from along a title, and how many when the page doesn't say.
const MOST_SCENES: i64 = 60;
const USUAL_SCENES: i64 = 24;

/// What answers them.
#[derive(Debug)]
pub(crate) struct TitleSources(pub(crate) Arc<LibrarySources>);

impl Source for TitleSources {
    fn types(&self) -> &[&'static str] {
        TYPES
    }

    fn own_words(&self) -> bool {
        true
    }

    fn items<'a>(&'a self, ask: &'a Ask, req: SourceRequest) -> Answer<'a> {
        Box::pin(self.0.about(ask, req))
    }
}

/// An item with fields set by their names on the wire (`cells`, `tone`).
fn with_fields(item: ws::Item, more: serde_json::Value) -> ws::Item {
    let Ok(mut whole) = serde_json::to_value(&item) else { return item };
    if let (Some(into), serde_json::Value::Object(more)) = (whole.as_object_mut(), more) {
        into.extend(more);
    }
    serde_json::from_value(whole).unwrap_or(item)
}

/// A day as people read it.
fn day(written: &str) -> String {
    written.parse::<jiff::civil::Date>().map_or_else(|_| written.to_owned(), |d| d.strftime("%-d %b %Y").to_string())
}

/// A time in a title: 0:20:00.
fn time_of(seconds: i64) -> String {
    format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

impl LibrarySources {
    /// What one of these sources answers.
    pub async fn about(&self, ask: &Ask, req: SourceRequest) -> Result<SourceResult, SourceError> {
        let id =
            title_id(&req.source, "item").or_else(|| title_id(&req.source, "show")).ok_or(SourceError::NotFound)?;
        // Within their limits, or nothing at all.
        let item = self.library.item(&ask.viewer, id).await.map_err(failed)?;
        let limit = req.source.int("limit", 0);
        match req.source.text("type") {
            "facts" => {
                let mut rows = self.facts(ask, &item).await?;
                if let Ok(most @ 1..) = usize::try_from(limit) {
                    rows.truncate(most);
                }
                Ok(cut(rows, &req))
            }
            "notes" => Ok(cut(self.notes(ask, &item).await?, &req)),
            "scenes" => {
                let most = if limit > 0 { limit.min(MOST_SCENES) } else { USUAL_SCENES };
                Ok(cut(self.scenes(ask, item, most).await?, &req))
            }
            "itemTask" => self.item_task(ask, &item, &req).await,
            "server.titleLinks" => Ok(cut(self.title_links(ask, &item).await?, &req)),
            other => Err(SourceError::Failed(format!("This server doesn't answer {other} yet."))),
        }
    }

    /// What is known about a title that its header doesn't say, a row for each fact.
    async fn facts(&self, ask: &Ask, item: &Item) -> Result<Vec<ws::Item>, SourceError> {
        let more = self.library.title_extras(&ask.viewer, item.id).await.map_err(failed)?;
        let library = item.library_id;
        let by = |part: &str, name: &str| Some(format!("/library/{library}?{part}={}", encode(name)));
        let released = if more.released.is_empty() {
            item.year.filter(|y| *y > 0).map(|y| y.to_string()).unwrap_or_default()
        } else {
            day(&more.released)
        };
        let picture = match (item.width, item.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => format!("{w} \u{d7} {h}"),
            _ => String::new(),
        };
        let network = item.network.clone().unwrap_or_default();
        let next = match item.kind {
            ItemKind::Show => self.library.next_of(&ask.viewer, item.id).await.map_err(failed)?,
            _ => None,
        };
        let next = next.map(|d| day(&d.to_string())).unwrap_or_default();
        let mut all: Vec<(&str, &str, String, Option<String>)> = vec![
            ("released", "Released", released, None),
            ("next", "Next episode", next, None),
            ("studio", "Studio", item.studios.join(", "), item.studios.first().and_then(|s| by("studio", s))),
            ("network", "Network", network.clone(), by("network", &network)),
            ("picture", "Picture", picture, None),
            ("sound", "Sound", more.sound, None),
            ("size", "Size", size_words(more.size).unwrap_or_default(), None),
        ];
        // Where a file is on the server is nobody else's business.
        if ask.viewer.is_admin() {
            all.push(("file", "File", more.file, None));
        }
        Ok(all
            .into_iter()
            .filter(|(_, _, value, _)| !value.is_empty())
            .map(|(id, name, value, route)| {
                let row = ws::Item {
                    id: id.into(),
                    kind: "view".into(),
                    title: name.into(),
                    action: route.clone().map(ws::Action::navigate),
                    route: route.unwrap_or_default(),
                    ..ws::Item::default()
                };
                with_fields(row, json!({"cells": {"name": name, "value": value}}))
            })
            .collect())
    }

    /// What a person should know before playing a title. Nothing when there is nothing to know.
    async fn notes(&self, ask: &Ask, item: &Item) -> Result<Vec<ws::Item>, SourceError> {
        let more = self.library.title_extras(&ask.viewer, item.id).await.map_err(failed)?;
        if more.missing == 0 {
            return Ok(Vec::new());
        }
        let note = ws::Item {
            id: "missing".into(),
            kind: "view".into(),
            title: "A file is missing".into(),
            overview: "Part of this title isn't where it was, so it may not play to the end.".into(),
            icon: "info".into(),
            ..ws::Item::default()
        };
        Ok(vec![with_fields(note, json!({"tone": "warning"}))])
    }

    /// One of its own scenes behind a title in the spotlight that has no backdrop, never an empty space.
    pub(crate) async fn scene_behind(&self, ask: &Ask, item: &Item, out: &mut ws::Item) -> Result<(), SourceError> {
        if out.images.contains_key("backdrop") {
            return Ok(());
        }
        // The middle one of three is well past the titles and well before the credits.
        let scenes = self.scenes(ask, item.clone(), 3).await?;
        if let Some(still) = scenes.get(scenes.len() / 2).and_then(|s| s.images.get("backdrop")) {
            out.images.insert("backdrop".into(), still.clone());
        }
        Ok(())
    }

    /// Stills from along a film, an episode or a video, each playing from there. None when the server can't take
    /// them: a picture that names a scene and shows none is never given.
    async fn scenes(&self, ask: &Ask, item: Item, most: i64) -> Result<Vec<ws::Item>, SourceError> {
        if !matches!(item.kind, ItemKind::Movie | ItemKind::Video | ItemKind::Episode)
            || !self.art.as_ref().is_some_and(|art| art.stills())
        {
            return Ok(Vec::new());
        }
        // A disc's folder or image isn't a file a still is taken from.
        if !self.library.item_source(item.id).await.is_ok_and(|s| s.source == "file")
            || self.library.item_file(&ask.viewer, item.id).await.map_err(failed)?.is_none()
        {
            return Ok(Vec::new());
        }
        let runtime = item.runtime_ms.unwrap_or(0) / 1000;
        // Never closer together than ten seconds.
        let count = most.min(runtime / 10 - 1).max(0);
        let id = item.id.to_string();
        let shown = self.shown(ask).item(item).await.map_err(failed)?;
        let plays = shown.can.iter().any(|c| c == "play");
        Ok((1..=count)
            .map(|k| {
                let at = runtime * k / (count + 1);
                ws::Item {
                    id: format!("scene-{at}"),
                    kind: "photo".into(),
                    title: time_of(at),
                    // `backdrop` is what a card draws; `still` is what a row that names stills draws.
                    images: ["backdrop", "still"]
                        .map(|kind| (kind.to_owned(), format!("/api/v2/pictures/{id}-scene-{at}")))
                        .into(),
                    action: plays.then(|| ws::Action::play(id.clone()).with("at", at)),
                    ..ws::Item::default()
                }
            })
            .collect())
    }

    /// Where a title leads besides its own page (a music video's song), and what a show offers once watched.
    async fn title_links(&self, ask: &Ask, item: &Item) -> Result<Vec<ws::Item>, SourceError> {
        let row = |id: &str, title: &str, subtitle: String, route: String| ws::Item {
            id: id.into(),
            kind: "view".into(),
            title: title.into(),
            subtitle,
            action: Some(ws::Action::navigate(route.clone())),
            route,
            ..ws::Item::default()
        };
        let mut rows = Vec::new();
        if item.kind == ItemKind::Video
            && let Some(song) = self.song_of(ask, item.id).await?
        {
            rows.push(row("song", "Go to the song", song.title, song.route));
        }
        // Offered only once there is something to start again from.
        if item.kind == ItemKind::Show && self.library.has_watched_in(&ask.viewer, item.id).await.map_err(failed)? {
            let mut does = ws::Action::command("watched.clear", item.id.to_string());
            does.confirm = "Every episode is marked unwatched, so the show starts from the beginning. Your history \
                            stays. Start again?"
                .into();
            rows.push(ws::Item {
                id: "again".into(),
                kind: "view".into(),
                title: "Start again".into(),
                subtitle: "Mark every episode unwatched".into(),
                icon: "history".into(),
                action: Some(does),
                ..ws::Item::default()
            });
        }
        // For a film, an episode or a show, when there is someone to leave it for.
        let sendable = matches!(item.kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::Show);
        if sendable && !self.library.note_people(&ask.viewer, item.id).await.map_err(failed)?.is_empty() {
            let page = format!("/page/note%2F{}", item.id);
            rows.push(row("note", "Send to someone here", "It shows on their Home".into(), page));
        }
        Ok(rows)
    }

    /// For administrators: the task running for a title, with a button that stops it.
    async fn item_task(&self, ask: &Ask, item: &Item, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        if !ask.viewer.is_admin() {
            return Ok(SourceResult::default());
        }
        let mut wanted = vec![("canvas", item.id)];
        match item.kind {
            ItemKind::Show => wanted.push(("intros", item.id)),
            ItemKind::Episode => {
                let homes = self.library.homes_of(&[item.id]).await.map_err(failed)?;
                wanted.extend(homes.get(&item.id).map(|home| ("intros", home.show)));
            }
            _ => {}
        }
        let Some(task) = wanted.into_iter().find_map(|(kind, key)| self.core.running_task(kind, &key.to_string()))
        else {
            return Ok(SourceResult::default());
        };
        let id = task.id.to_string();
        let row = ws::Item {
            id: id.clone(),
            kind: "view".into(),
            title: task.title,
            subtitle: task.detail.unwrap_or_default(),
            progress: task.percent.map_or(0.0, |p| f64::from(p) / 100.0),
            icon: "info".into(),
            actions: vec![ws::ItemAction {
                id: "stop".into(),
                label: "Stop".into(),
                action: Some(ws::Action::command("task.cancel", id)),
                ..ws::ItemAction::default()
            }],
            ..ws::Item::default()
        };
        let mut result = cut(vec![with_fields(row, json!({"tone": "info"}))], req);
        result.refresh_sec = AGAIN_SEC;
        Ok(result)
    }
}
