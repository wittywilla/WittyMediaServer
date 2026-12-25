// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The small pieces every admin page is made of: sections, rows and controls.

use serde_json::{Value, json};
use witty_screens::{Action, Control, EnumOption, Item, Page, Props, Section};
use wms_words::isolate;

/// Properties from a JSON object.
pub(crate) fn props(v: Value) -> Props {
    match v {
        Value::Object(m) => m,
        _ => Props::new(),
    }
}

/// A section of a component.
pub(crate) fn section(id: &str, component: &str, p: Value) -> Section {
    Section { id: id.into(), component: component.into(), props: props(p), ..Section::default() }
}

/// A section that holds others.
pub(crate) fn holding(id: &str, component: &str, p: Value, children: Vec<Section>) -> Section {
    Section { children, ..section(id, component, p) }
}

/// A page of the administrator's screens: always a page of its own (kind `custom`).
pub(crate) fn document(id: &str, title: &str, icon: &str, sections: Vec<Section>) -> Page {
    Page {
        id: id.into(),
        kind: "custom".into(),
        title: title.into(),
        icon: icon.into(),
        description: "An administrator's screen".into(),
        sections,
        ..Page::default()
    }
}

/// A line of plain text.
pub(crate) fn text(id: &str, role: &str, words: &str) -> Section {
    section(id, "Text", json!({"text": words, "role": role, "format": "plain"}))
}

/// Text with **bold**, links and bullets.
pub(crate) fn markdown(id: &str, words: &str) -> Section {
    section(id, "Text", json!({"text": words, "role": "body", "format": "markdown"}))
}

/// A heading above a group of sections.
pub(crate) fn heading(id: &str, words: &str) -> Section {
    text(id, "heading", words)
}

/// A note. `tone` is info, success, warning or danger.
pub(crate) fn notice(id: &str, tone: &str, title: &str, words: &str) -> Section {
    section(id, "Notice", json!({"tone": tone, "title": title, "text": words}))
}

/// A button that runs a command.
pub(crate) fn button(id: &str, label: &str, op: &str, params: Value, confirm: &str, variant: &str) -> Section {
    let mut p = json!({"label": label, "variant": variant, "op": op});
    if params.as_object().is_some_and(|m| !m.is_empty()) {
        p["params"] = params;
    }
    if !confirm.is_empty() {
        p["confirm"] = confirm.into();
    }
    section(id, "Button", p)
}

/// Buttons side by side.
pub(crate) fn row(id: &str, buttons: Vec<Section>) -> Section {
    holding(id, "Stack", json!({"direction": "row", "gap": "s", "wrap": true}), buttons)
}

/// A list filled from one of the admin sources. `source` is the source's own parameters besides its type.
pub(crate) fn list(id: &str, title: &str, kind: &str, params: Value, empty: &str) -> Section {
    let mut source = props(params);
    source.insert("type".into(), kind.into());
    let mut p = json!({"headingStyle": "plain"});
    if !title.is_empty() {
        p["title"] = title.into();
    }
    if !empty.is_empty() {
        p["empty"] = "message".into();
        p["emptyText"] = empty.into();
    } else {
        p["empty"] = "hide".into();
    }
    Section { source, ..section(id, "List", p) }
}

/// A form that saves the controls of its lists in one command.
pub(crate) fn form(id: &str, title: &str, op: &str, item: &str, submit: &str, children: Vec<Section>) -> Section {
    let mut p = json!({"submitLabel": submit, "op": op});
    if !title.is_empty() {
        p["title"] = title.into();
    }
    if !item.is_empty() {
        p["item"] = item.into();
    }
    holding(id, "Form", p, children)
}

/// Parts of a page as tabs: (id, label, what's in it). Only the open one is drawn, and only its buttons are offered;
/// the page is asked for again with `tab=<id>` when another is chosen. The first is open until then.
pub(crate) fn tabs(id: &str, parts: Vec<(&str, &str, Vec<Section>)>) -> Section {
    let children =
        parts.into_iter().map(|(tab, label, inside)| holding(tab, "Tab", json!({"label": label}), inside)).collect();
    holding(id, "Tabs", json!({}), children)
}

/// One place to go, in a list of them.
pub(crate) struct Link {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub to: String,
    pub icon: String,
}

/// A link to one of these screens, by its id (`admin/backup`).
pub(crate) fn go(id: &str, title: &str, subtitle: &str, screen: &str, icon: &str) -> Link {
    Link { id: id.into(), title: title.into(), subtitle: subtitle.into(), to: to_page(screen), icon: icon.into() }
}

/// A list of places to go.
pub(crate) fn links(id: &str, title: &str, rows: Vec<Link>) -> Section {
    let children = rows
        .into_iter()
        .map(|l| {
            let mut p = json!({"title": l.title, "subtitle": l.subtitle, "to": l.to});
            if !l.icon.is_empty() {
                p["icon"] = l.icon.into();
            }
            section(&l.id, "ListItem", p)
        })
        .collect();
    let mut p = json!({"headingStyle": "plain"});
    if !title.is_empty() {
        p["title"] = title.into();
    }
    holding(id, "List", p, children)
}

/// The place in the app that opens one of these screens, written the way the routes table reads it.
pub(crate) fn to_page(screen: &str) -> String {
    format!("/page/{}", screen.replace('/', "%2F"))
}

/// The page that says an area isn't on this server.
pub(crate) fn unavailable(id: &str, title: &str, icon: &str, why: &str) -> Page {
    document(id, title, icon, vec![notice("unavailable", "warning", "Not available on this server", why)])
}

/// An item for a row: its id is kept short and plain, as the renderer needs. The renderer cuts long texts too, once
/// they are in the reader's language.
pub(crate) fn item(id: &str, title: &str, subtitle: &str) -> Item {
    Item {
        id: id.chars().take(40).collect(),
        kind: "view".into(),
        title: title.into(),
        subtitle: subtitle.into(),
        ..Item::default()
    }
}

/// An item that says one thing about the server, with how the thing stands at its end.
pub(crate) fn fact(id: &str, title: &str, value: &str) -> Item {
    Item { trailing: value.into(), ..item(id, title, "") }
}

/// A row with a control in it.
pub(crate) fn with_control(mut it: Item, control: Control) -> Item {
    it.control = Some(control);
    it
}

/// The last line of a page: which version this is. An early one says so itself, as in "0.10.0-alpha".
pub(crate) fn version() -> Section {
    text("version", "caption", &isolate(concat!("WittyMediaServer ", env!("CARGO_PKG_VERSION"))))
}

/// A row with buttons.
pub(crate) fn with_actions(mut it: Item, actions: Vec<(&str, &str, Action)>) -> Item {
    it.actions = actions
        .into_iter()
        .map(|(id, label, action)| witty_screens::ItemAction {
            id: id.into(),
            label: label.into(),
            action: Some(action),
            ..Default::default()
        })
        .collect();
    it
}

/// Saves a file of this server's, signed in: `url` is one of its routes, under `/api/v2`.
pub(crate) fn download(url: &str, filename: &str) -> Action {
    Action { kind: "download".into(), url: url.into(), ..Action::default() }.with("filename", filename)
}

/// Asks for a file of the kinds in `accept` (such as `application/zip,.zip`), sends it, then runs `op` with the upload in `params.upload`.
/// `name` is the upload's name on its page, by which the server knows its limit of `max_mb` megabytes.
pub(crate) fn upload(op: &str, name: &str, accept: &str, max_mb: u64) -> Action {
    // A list: WittyScreens leaves out an upload whose types are anything else.
    let kinds: Vec<&str> = accept.split(',').map(str::trim).filter(|kind| !kind.is_empty()).collect();
    let action = Action::command(op, "").with("name", name).with("accept", json!(kinds)).with("maxMb", max_mb);
    Action { kind: "upload".into(), ..action }
}

/// A command a row's button runs.
pub(crate) fn command(op: &str, params: Value, confirm: &str) -> Action {
    let mut a = Action::command(op, "");
    a.params = props(params);
    a.confirm = confirm.into();
    a
}

/// An on/off control.
pub(crate) fn switch(name: &str, on: bool) -> Control {
    Control { kind: "switch".into(), name: name.into(), value: Some(on.into()), ..Control::default() }
}

/// A control that chooses one of `options` (value, label).
pub(crate) fn select(name: &str, value: &str, options: &[(&str, &str)]) -> Control {
    Control {
        kind: "select".into(),
        name: name.into(),
        value: Some(value.into()),
        options: options
            .iter()
            .map(|(v, l)| EnumOption { value: (*v).into(), label: (*l).into(), ..EnumOption::default() })
            .collect(),
        ..Control::default()
    }
}

/// A control for typed text. `input` is text, number, url or search.
pub(crate) fn field(name: &str, value: &str, input: &str, placeholder: &str) -> Control {
    Control {
        kind: "field".into(),
        name: name.into(),
        value: Some(value.into()),
        input: input.into(),
        placeholder: placeholder.into(),
        max_length: 400,
        ..Control::default()
    }
}

/// A password, or another secret typed like one. It is always masked, and its value never goes in a page: `stored`
/// says one is kept, and left empty it keeps that one. `autocomplete` is the platform's hint: `current-password` for
/// the person's own, `new-password` for one being chosen, or empty for a secret that is neither.
pub(crate) fn password(name: &str, stored: bool, autocomplete: &str) -> Control {
    Control {
        kind: "secret".into(),
        name: name.into(),
        has_value: stored,
        autocomplete: autocomplete.into(),
        ..Control::default()
    }
}

/// A PIN: digits, masked, typed on a number pad. As [`password`] otherwise.
pub(crate) fn pin(name: &str, stored: bool, autocomplete: &str) -> Control {
    Control { input: "pin".into(), ..password(name, stored, autocomplete) }
}

/// The six digits of a sign-in code, which the platform may fill in from a message.
pub(crate) fn sign_in_code(name: &str) -> Control {
    Control { autocomplete: "one-time-code".into(), max_length: 12, ..field(name, "", "text", "123456") }
}

/// A control for a whole number.
pub(crate) fn number(name: &str, value: i64, min: i64, max: i64, unit: &str) -> Control {
    Control {
        kind: "field".into(),
        name: name.into(),
        value: Some(value.into()),
        input: "number".into(),
        min: Some(min as f64),
        max: Some(max as f64),
        unit: unit.into(),
        ..Control::default()
    }
}

/// Bytes in words: 12 MB, 3.4 GB.
pub(crate) fn bytes(n: i64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = n.max(0) as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{} B", n.max(0)) } else { format!("{size:.1} {}", UNITS[unit]) }
}

/// A moment, as the contract gives it, in the server's own time zone and written so that it reads the same in every
/// language: "2026-12-18 14:05".
pub(crate) fn when(stamp: &str) -> String {
    match stamp.parse::<jiff::Timestamp>() {
        Ok(t) => isolate(&t.to_zoned_datetime(wms_settings::clock::zone()).strftime("%Y-%m-%d %H:%M").to_string()),
        Err(_) => isolate(stamp),
    }
}

/// A length of time in words: 2 days 3 hours.
pub(crate) fn span(seconds: i64) -> String {
    let (d, h, m) = (seconds / 86_400, seconds % 86_400 / 3600, seconds % 3600 / 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m} min"),
        _ => format!("{d} d {h} h"),
    }
}

/// Yes or no, in words.
pub(crate) fn yes(on: bool) -> &'static str {
    if on { "Yes" } else { "No" }
}

/// The word the contract writes for an enum: `weekly`, `good`.
pub(crate) fn word<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}
