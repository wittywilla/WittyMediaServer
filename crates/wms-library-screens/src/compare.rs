// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Two copies of one film side by side: the same moment of each, and what is in their files, so that an administrator
//! sees which one to keep.

use std::collections::BTreeSet;

use serde_json::json;
use witty_screens::{self as ws, PropsExt};
use wms_core::Viewer;
use wms_library::{Item, ItemFile, RoomTitle};
use wms_media::{StreamInfo, StreamKind, audio_format_name, dynamic_range_name, language_name, picture_range};
use wms_screens::{Ask, SourceError};
use wms_words::{counted, isolate};

use crate::about::with_fields;
use crate::sofa::{asks, page, section, side_by_side};
use crate::{LibrarySources, failed};

/// Where in the film the pictures are taken, in hundredths of it, one after another.
const MOMENTS: [u32; 5] = [20, 35, 50, 65, 80];

/// The page of these two copies.
pub(crate) fn link(a: i64, b: i64) -> String {
    format!("/page/room%2Fcompare%2F{a}%2F{b}")
}

/// With each of these copies of films, sorted by film, the one it is compared with: the first of its film, and for that
/// the second.
pub(crate) fn partners(list: &[RoomTitle]) -> Vec<Option<i64>> {
    let same = |a: &RoomTitle, b: &RoomTitle| {
        a.year == b.year && a.title.trim().to_lowercase() == b.title.trim().to_lowercase()
    };
    let first = |at: usize| (0..at).rev().take_while(|n| same(&list[*n], &list[at])).last();
    let of = |at: usize| first(at).or_else(|| list.get(at + 1).filter(|next| same(next, &list[at])).map(|_| at + 1));
    (0..list.len()).map(|at| of(at).map(|n| list[n].id)).collect()
}

fn codec(name: &str) -> String {
    match name {
        "h264" => "H.264".into(),
        "hevc" => "H.265".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "mpeg2video" => "MPEG-2".into(),
        "mpeg4" => "MPEG-4".into(),
        "vc1" => "VC-1".into(),
        other => other.to_uppercase(),
    }
}

fn size(bytes: u64) -> String {
    let (gb, mb) = (bytes as f64 / f64::from(1u32 << 30), bytes as f64 / f64::from(1u32 << 20));
    if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{mb:.0} MB") }
}

fn length(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// The languages of some streams, each once, in the order of the file.
fn languages<'a>(streams: impl Iterator<Item = &'a StreamInfo>) -> String {
    let mut seen = BTreeSet::new();
    let name = |s: &StreamInfo| s.language.as_deref().and_then(language_name).unwrap_or("Unknown language");
    streams.map(name).filter(|n| seen.insert(*n)).collect::<Vec<_>>().join(", ")
}

/// What is in a copy's file, in the same rows for each copy, so that they stand beside each other.
fn facts(file: &ItemFile) -> Vec<(&'static str, &'static str, String)> {
    let none = || "None".to_owned();
    let streams = file.info.as_ref().map(|i| i.streams.as_slice()).unwrap_or_default();
    let of = |kind: StreamKind| streams.iter().filter(move |s| s.kind == kind);
    let picture = of(StreamKind::Video).find(|s| s.video.as_ref().is_some_and(|v| !v.still));
    let mut out = Vec::new();
    if let Some((s, v)) = picture.and_then(|s| Some((s, s.video.as_ref()?))) {
        out.push(("picture", "Picture", format!("{} \u{d7} {} \u{b7} {}", v.width, v.height, codec(&s.codec))));
        let range =
            dynamic_range_name(s).unwrap_or_else(|| if picture_range(s).is_hdr() { "HDR" } else { "Standard" }.into());
        out.push(("range", "Colour range", range));
        if let Some((n, d)) = v.frame_rate.filter(|(n, d)| *n > 0 && *d > 0) {
            let rate = f64::from(n) / f64::from(d);
            let rate = format!("{rate:.3}").trim_end_matches('0').trim_end_matches('.').to_owned();
            out.push(("frames", "Pictures a second", rate));
        }
    }
    let seconds = file.runtime_sec;
    if seconds > 0.0 {
        // Of the whole file: what one second of it takes.
        out.push(("rate", "Data a second", format!("{:.1} Mbit", file.size as f64 * 8.0 / seconds / 1e6)));
    }
    if file.info.is_some() {
        let formats: Vec<String> = of(StreamKind::Audio).map(audio_format_name).filter(|n| !n.is_empty()).collect();
        let mut once = BTreeSet::new();
        let formats: Vec<String> = formats.into_iter().filter(|n| once.insert(n.clone())).collect();
        out.push(("sound", "Sound", if formats.is_empty() { none() } else { formats.join(", ") }));
        let spoken = languages(of(StreamKind::Audio));
        out.push(("spoken", "Languages", if spoken.is_empty() { none() } else { spoken }));
        let read = languages(of(StreamKind::Subtitle));
        out.push(("subtitles", "Subtitles in the file", if read.is_empty() { none() } else { read }));
    }
    if seconds > 0.0 {
        out.push(("length", "Length", length(seconds)));
    }
    out.push(("size", "Size", size(file.size)));
    out
}

/// In one sentence, what isn't the same in both files.
fn differences(a: &ItemFile, b: &ItemFile) -> String {
    let (a, b) = (facts(a), facts(b));
    let value = |of: &[(&str, &str, String)], id: &str| of.iter().find(|(i, ..)| *i == id).map(|(.., v)| v.clone());
    let mut names: Vec<&str> = Vec::new();
    for (id, name, _) in a.iter().chain(&b) {
        if value(&a, id) != value(&b, id) && !names.contains(name) {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] => "Both files hold the same: compare the pictures, or keep either one.".into(),
        names => format!("Not the same in both: {}.", names.join(", ")),
    }
}

fn fact_rows(file: &ItemFile) -> Vec<ws::Item> {
    facts(file)
        .into_iter()
        .map(|(id, title, value)| {
            let row = ws::Item { id: id.into(), kind: "view".into(), title: title.into(), ..ws::Item::default() };
            with_fields(row, json!({"cells": {"name": title, "value": value}}))
        })
        .collect()
}

impl LibrarySources {
    async fn copy(&self, viewer: &Viewer, id: i64) -> Option<(Item, ItemFile)> {
        let item = self.library.item(viewer, id).await.ok()?;
        Some((item, self.library.item_file(viewer, id).await.ok()??))
    }

    /// The page, from its address after `compare/`: two titles, and which moment of them.
    pub(crate) async fn compare(&self, ask: &Ask, id: &str, rest: &str) -> Option<ws::Page> {
        let mut parts = rest.split('/');
        let (a, b) = (parts.next()?.parse::<i64>().ok()?, parts.next()?.parse::<i64>().ok()?);
        let moment = parts.next().map_or(Some(0), |n| n.parse::<usize>().ok())?;
        if a == b || parts.next().is_some() {
            return None;
        }
        let at = f64::from(*MOMENTS.get(moment)?) / 100.0;
        let picked = self.library.room(&ask.viewer, wms_library::RoomView::Picked).await.ok()?;
        let (item, one) = self.copy(&ask.viewer, a).await?;
        let (_, two) = self.copy(&ask.viewer, b).await?;
        let differs = differences(&one, &two);
        let mut sides = Vec::new();
        for (side, id, file) in [("a", a, &one), ("b", b, &two)] {
            let path = std::path::Path::new(&file.path);
            let named =
                |part: Option<&std::ffi::OsStr>| part.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let name = isolate(&named(path.file_name()));
            let folder = isolate(&named(path.parent().and_then(|p| p.file_name())));
            let part = |what: &str| format!("{side}-{what}");
            // Each at the same share of its own length, as one may have a longer beginning.
            let second = file.runtime_sec * at;
            let frame = json!({"src": format!("/api/v2/items/{id}/frame?at={second:.1}"),
                "alt": format!("A moment of {name}"), "aspect": "16/9", "fit": "contain"});
            let is_picked = picked.iter().any(|t| t.id == id);
            let pick = if is_picked {
                json!({"label": "Picked to go. Keep it", "icon": "check", "op": "room.leave", "item": id.to_string(), "variant": "secondary"})
            } else {
                json!({"label": "Pick this one to go", "op": "room.pick", "item": id.to_string(), "variant": "secondary"})
            };
            let watch = json!({"label": "Open", "to": format!("/item/{id}"), "variant": "secondary"});
            let facts = section(
                &part("facts"),
                "Table",
                json!({"look": "facts", "columns": [{"key": "name", "label": "Fact"}, {"key": "value", "label": "What it is"}]}),
            );
            sides.push(ws::Section {
                children: vec![
                    section(&part("name"), "Text", json!({"text": name, "role": "heading", "format": "plain"})),
                    section(
                        &part("folder"),
                        "Text",
                        json!({"text": format!("In the folder {folder}"), "role": "caption", "format": "plain"}),
                    ),
                    section(&part("frame"), "Image", frame),
                    side_by_side(
                        &part("buttons"),
                        vec![section(&part("pick"), "Button", pick), section(&part("open"), "Button", watch)],
                    ),
                    asks(facts, "server.roomCopy", json!({"item": id.to_string()})),
                ],
                ..section(side, "Stack", json!({"gap": "m"}))
            });
        }
        let next = (moment + 1) % MOMENTS.len();
        let mut bar = vec![section(
            "moment",
            "Button",
            json!({"label": "Another moment", "icon": "photo", "to": format!("{}%2F{next}", link(a, b)), "variant": "secondary"}),
        )];
        if !picked.is_empty() {
            let words = counted("{count} picked", "{count} picked", picked.len() as u64);
            let go = json!({"label": format!("Make room \u{b7} {words}"), "to": "/page/room%2Fmake", "variant": "secondary"});
            bar.push(section("make", "Button", go));
        }
        let sections = vec![
            ws::Section {
                children: vec![
                    section("about", "Text", json!({"text": differs, "role": "body", "format": "plain"})),
                    side_by_side("compare-bar", bar),
                ],
                ..section("top", "Stack", json!({"gap": "m"}))
            },
            ws::Section { children: sides, ..section("copies", "Split", json!({"ratio": "1:1", "gap": "l"})) },
        ];
        Some(page(id, &format!("Two copies of {}", isolate(&item.title)), "folder", sections))
    }

    /// The rows of one copy's facts.
    pub(crate) async fn copy_rows(&self, ask: &Ask, source: &ws::Props) -> Result<Vec<ws::Item>, SourceError> {
        let id = source.id("item").parse::<i64>().map_err(|_| SourceError::NotFound)?;
        let file = self.library.item_file(&ask.viewer, id).await.map_err(failed)?;
        Ok(fact_rows(&file.ok_or(SourceError::NotFound)?))
    }
}
