// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Editing one title's details: `admin/title/<id>`, a form over what the metadata editor's routes read and save.
//! Pictures are chosen in the app's artwork picker, so they are not fields here.

use serde_json::{Value, json};
use witty_screens::{Item, Page, PropsExt};
use wms_screens::Ask;

use crate::parts::{document, field, form, item, list, with_control};
use crate::{Backend, Fault, Listing, Read, backend::get, fault_page};

const TITLE: &str = "Edit details";
const PICTURES: [&str; 4] = ["poster", "backdrop", "banner", "logo"];

/// The page of the title with this id. There is none for an id that isn't a number.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask, id: &str) -> Option<Page> {
    let number: i64 = id.parse().ok()?;
    let page = format!("admin/title/{number}");
    if let Err(fault) = get::<Value>(backend, &ask.viewer, Read::Title(number)).await {
        return Some(fault_page(&page, TITLE, "info", &fault, "This title can't be edited."));
    }
    let fields = list("fields", "", "server.editFields", json!({"title": number.to_string()}), "");
    Some(document(&page, TITLE, "info", vec![form("edit", "", "admin.title.save", id, "Save", vec![fields])]))
}

/// A row with a box for each detail, holding what is kept now.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, source: &witty_screens::Props) -> Result<Listing, Fault> {
    let number: i64 = source.text("title").parse().map_err(|_| Fault::Failed("There's no such title.".into()))?;
    let editor: Value = get(backend, &ask.viewer, Read::Title(number)).await?;
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let rows: Vec<Item> = editor["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let name = text(f, "name");
            if name.is_empty() || PICTURES.contains(&name.as_str()) {
                return None;
            }
            let value = text(f, "value");
            let mut control = field(&name, &value, "text", "");
            control.multiline = matches!(name.as_str(), "overview" | "tagline");
            // Never shorter than what is there: a cut value would be saved as a change.
            let longest = if control.multiline { 8000 } else { 1000 };
            control.max_length = i64::try_from(value.chars().count()).unwrap_or(0).max(longest) as _;
            Some(with_control(item(&name, &text(f, "label"), ""), control))
        })
        .collect();
    Ok(rows.into())
}
