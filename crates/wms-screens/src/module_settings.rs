// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages of installed modules' settings, drawn from each module's settings schema: `module-settings` lists the
//! modules with settings this person can change, `module-settings/<module>` is a module's first page of them and
//! `module-settings/<module>/<page>` another. The server's settings are shown to administrators only. Each is saved as
//! soon as it is changed, with `settings.save`.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use witty_screens as ws;
use witty_screens::PropsExt;

use crate::{Ask, BoxFuture, Error, SERVER, Screens};

/// The id of the list, and the start of every other page's.
pub(crate) const PREFIX: &str = "module-settings";
/// The data source of the rows.
pub(crate) const SOURCE: &str = "server.moduleSettings";
/// The data source of the pages modules put in one place of the settings: `place` is `you.games` or `people.profile`,
/// and `item` the profile the second is about.
pub(crate) const PLACE: &str = "server.settingsPlace";
/// The longest text a setting's field takes, when its schema doesn't say.
const LONGEST: i64 = 2000;

/// One half of a module's settings: the server's, or one person's own.
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    /// The schema of this half.
    pub schema: Value,
    /// The pages the module lays them out on.
    pub pages: Vec<SheetPage>,
    /// Every value, the defaults included. No secrets.
    pub values: BTreeMap<String, Value>,
    /// The names of those that were set, secrets too.
    pub set: Vec<String>,
}

/// A page of a module's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetPage {
    /// Its id.
    pub id: String,
    /// Its title.
    pub title: String,
    /// What is said at its top: a label and a text each.
    pub notes: Vec<(String, String)>,
}

/// What the pages need to know of the installed modules' settings.
pub trait Settings: Send + Sync {
    /// The modules that are on and that the asker isn't kept from: each one's id and name.
    fn named(&self, ask: &Ask) -> Vec<(String, String)>;
    /// A module's settings, the asker's `own` or the server's.
    fn sheet<'a>(&'a self, ask: &'a Ask, module: &'a str, own: bool) -> BoxFuture<'a, Result<Sheet, String>>;
}

/// The data source, declared as the server's areas declare theirs.
pub(crate) fn declaration() -> ws::ModuleUi {
    let ui = json!({"sdui": ws::VERSION, "module": SERVER, "sources": [
        {"type": SOURCE, "label": "A module's settings", "yields": ["view"], "cardStyle": "tile"},
        {"type": PLACE, "label": "Pages of modules in the settings", "yields": ["view"], "cardStyle": "tile"}]});
    serde_json::from_value(ui).unwrap_or_default()
}

/// The module a settings page is about.
pub(crate) fn module_of(id: &str) -> Option<&str> {
    let rest = id.strip_prefix(PREFIX)?.strip_prefix('/')?;
    Some(rest.split('/').next().unwrap_or(rest)).filter(|m| !m.is_empty())
}

fn properties(schema: &Value) -> impl Iterator<Item = (&String, &Value)> {
    schema["properties"].as_object().into_iter().flatten()
}

impl Sheet {
    /// The page a setting is on: the one it names, or the first.
    fn page_of<'a>(&'a self, property: &'a Value) -> &'a str {
        let first = self.pages.first().map_or("", |p| p.id.as_str());
        property["x-witty-page"].as_str().unwrap_or(first)
    }

    /// The settings of a page that can be drawn, by name.
    fn on<'a>(&'a self, page: &'a str) -> impl Iterator<Item = (&'a String, &'a Value)> {
        properties(&self.schema).filter(move |(_, p)| self.page_of(p) == page && kind(p).is_some())
    }

    /// The titles of a page's groups, in the order they first appear.
    fn groups(&self, page: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (_, p) in self.on(page) {
            let group = p.text("x-witty-group");
            if !out.iter().any(|g| g == group) {
                out.push(group.to_owned());
            }
        }
        out
    }
}

trait Text {
    fn text(&self, key: &str) -> &str;
}

impl Text for Value {
    fn text(&self, key: &str) -> &str {
        self[key].as_str().unwrap_or_default()
    }
}

/// How a setting is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Switch,
    Choice,
    Number,
    Text,
    Secret,
    Folder,
    /// A list of texts, one a line.
    Lines,
}

/// The type of a setting that may also be null.
fn type_of(p: &Value) -> &str {
    match &p["type"] {
        Value::Array(types) => types.iter().filter_map(Value::as_str).find(|t| *t != "null").unwrap_or_default(),
        one => one.as_str().unwrap_or_default(),
    }
}

/// The values a setting may have, each with its title.
fn choices(p: &Value) -> Vec<(&Value, &str)> {
    if let Some(all) = p["enum"].as_array() {
        return all.iter().map(|v| (v, "")).collect();
    }
    let titled = p["oneOf"].as_array().into_iter().flatten().filter(|o| o.get("const").is_some());
    titled.map(|o| (&o["const"], o.text("title"))).collect()
}

/// How a setting is drawn, or None for one no control can hold (an object, a list of objects). Its module has a page
/// of its own for that.
fn kind(p: &Value) -> Option<Kind> {
    if p["x-witty-secret"] == true || p["writeOnly"] == true {
        return Some(Kind::Secret);
    }
    if !choices(p).is_empty() {
        return Some(Kind::Choice);
    }
    match type_of(p) {
        "boolean" => Some(Kind::Switch),
        "integer" | "number" => Some(Kind::Number),
        "string" if p.text("format") == "folder" => Some(Kind::Folder),
        "string" => Some(Kind::Text),
        "array" if type_of(&p["items"]) == "string" => Some(Kind::Lines),
        _ => None,
    }
}

/// A value as a control writes it.
fn written(v: &Value) -> String {
    v.as_str().map_or_else(|| if v.is_null() { String::new() } else { v.to_string() }, str::to_owned)
}

fn control(name: &str, p: &Value, kind: Kind, value: &Value, stored: bool) -> ws::Control {
    let mut c = ws::Control { name: name.into(), ..ws::Control::default() };
    let field = |c: &mut ws::Control, input: &str| {
        c.kind = "field".into();
        c.input = input.into();
        c.value = Some(written(value).into());
        c.max_length = p["maxLength"].as_i64().unwrap_or(LONGEST).clamp(1, LONGEST);
        c.min_length = p["minLength"].as_i64().unwrap_or(0);
        c.pattern = p.text("pattern").to_owned();
        c.placeholder = p["examples"][0].as_str().unwrap_or_default().to_owned();
    };
    match kind {
        Kind::Switch => {
            c.kind = "switch".into();
            c.value = Some((*value == true).into());
        }
        Kind::Choice => {
            c.kind = "select".into();
            c.value = Some(written(value).into());
            let option = |(v, title): (&Value, &str)| {
                let value = written(v);
                let label = if title.is_empty() { value.clone() } else { title.to_owned() };
                ws::EnumOption { value, label, ..ws::EnumOption::default() }
            };
            c.options = choices(p).into_iter().map(option).collect();
        }
        Kind::Number => {
            c.kind = "field".into();
            c.input = "number".into();
            c.value = Some(value.clone()).filter(|v| !v.is_null());
            (c.min, c.max) = (p["minimum"].as_f64(), p["maximum"].as_f64());
        }
        Kind::Secret => {
            c.kind = "secret".into();
            c.has_value = stored;
        }
        Kind::Folder => {
            c.kind = "path".into();
            c.pick = "folder".into();
            c.value = Some(written(value).into());
        }
        Kind::Lines => {
            field(&mut c, "text");
            c.multiline = true;
            (c.max_length, c.min_length, c.pattern) = (LONGEST, 0, String::new());
            let lines = value.as_array().into_iter().flatten().filter_map(Value::as_str);
            c.value = Some(lines.collect::<Vec<_>>().join("\n").into());
        }
        Kind::Text => field(
            &mut c,
            match p.text("format") {
                "uri" => "url",
                "email" => "email",
                "date" => "date",
                "time" => "time",
                _ => "text",
            },
        ),
    }
    c
}

/// The rows of one group of a page.
fn rows(sheet: &Sheet, module: &str, page: &str, group: &str, own: bool) -> Vec<ws::Item> {
    let settings = sheet.on(page).filter(|(_, p)| p.text("x-witty-group") == group);
    let row = |(name, p): (&String, &Value)| {
        let mut c =
            control(name, p, kind(p)?, sheet.values.get(name).unwrap_or(&Value::Null), sheet.set.contains(name));
        let scope = if own { "profile" } else { "server" };
        c.save = Some(
            ws::Action::command("settings.save", "").with("module", module).with("page", page).with("scope", scope),
        );
        let title = Some(p.text("title")).filter(|t| !t.is_empty()).unwrap_or(name);
        Some(ws::Item {
            id: name.clone(),
            kind: "view".into(),
            title: title.into(),
            subtitle: p.text("description").into(),
            control: Some(c),
            ..ws::Item::default()
        })
    };
    settings.filter_map(row).collect()
}

/// What controls sent, as the module's schema has it: a choice or a number sent as text becomes what it stands for, a
/// field of lines a list, and an emptied field gives the setting back its default. The schema still judges the result.
pub fn read_back(schema: &Value, values: BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let one = |name: String, value: Value| {
        let p = &schema["properties"][&name];
        let Some(text) = value.as_str() else { return (name, value) };
        let read = match kind(p) {
            Some(Kind::Choice) => choices(p).into_iter().find(|(v, _)| written(v) == text).map(|(v, _)| v.clone()),
            Some(Kind::Number) if text.trim().is_empty() => Some(Value::Null),
            Some(Kind::Number) => serde_json::from_str::<serde_json::Number>(text.trim()).ok().map(Value::Number),
            Some(Kind::Lines) => {
                Some(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(Value::from).collect::<Vec<_>>().into())
            }
            Some(Kind::Text | Kind::Folder | Kind::Secret) if text.is_empty() => Some(Value::Null),
            _ => None,
        };
        (name, read.unwrap_or(value))
    };
    values.into_iter().map(|(name, value)| one(name, value)).collect()
}

pub(crate) fn section(id: String, component: &str, props: Value) -> ws::Section {
    let props = props.as_object().cloned().unwrap_or_default();
    ws::Section { id, component: component.into(), props, ..ws::Section::default() }
}

fn link(id: String, title: &str, to: &str) -> ws::Section {
    let to = format!("/page/{}", to.replace('/', "%2F"));
    section(id, "ListItem", json!({"title": title, "to": to}))
}

fn page(id: &str, title: &str, sections: Vec<ws::Section>) -> ws::Page {
    ws::Page {
        id: id.into(),
        kind: "custom".into(),
        title: title.into(),
        icon: "settings".into(),
        sections,
        ..ws::Page::default()
    }
}

impl Screens {
    /// The halves of a module's settings this person may change: the server's, and their own.
    async fn sheets(&self, ask: &Ask, module: &str) -> Result<Vec<(bool, Sheet)>, Error> {
        let Some(settings) = self.0.settings.get() else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for own in [false, true] {
            if own || ask.viewer.is_admin() {
                let sheet = settings.sheet(ask, module, own).await.map_err(Error::Failed)?;
                if properties(&sheet.schema).any(|(_, p)| kind(p).is_some()) {
                    out.push((own, sheet));
                }
            }
        }
        Ok(out)
    }

    /// A page of a module's settings, or the list of them.
    pub(crate) async fn settings_page(&self, ask: &Ask, id: &str) -> Result<Option<ws::Page>, Error> {
        let named = self.0.settings.get().map(|s| s.named(ask)).unwrap_or_default();
        if id == PREFIX {
            let mut links = Vec::new();
            for (module, name) in named {
                // One whose settings can't be read doesn't keep the others from being listed.
                if self.sheets(ask, &module).await.is_ok_and(|s| !s.is_empty()) {
                    links.push(link(format!("module-{module}"), &name, &format!("{PREFIX}/{module}")));
                }
            }
            let list = if links.is_empty() {
                section("none".into(), "Text", json!({"text": "No module has settings to change."}))
            } else {
                ws::Section { children: links, ..section("modules".into(), "List", json!({})) }
            };
            return Ok(Some(page(id, "Modules", vec![list])));
        }
        let Some((module, name)) = module_of(id).and_then(|m| named.into_iter().find(|(id, _)| id == m)) else {
            return Ok(None);
        };
        let sheets = self.sheets(ask, &module).await?;
        // The pages either half is on, in the module's order.
        let mut pages: Vec<&SheetPage> = Vec::new();
        for p in sheets.iter().flat_map(|(_, s)| &s.pages) {
            if !pages.iter().any(|o| o.id == p.id) {
                pages.push(p);
            }
        }
        let wanted = id[PREFIX.len() + 1 + module.len()..].strip_prefix('/');
        let shown = match wanted {
            Some(wanted) => Some(*pages.iter().find(|p| p.id == wanted).ok_or(Error::NotFound)?),
            None => pages.first().copied(),
        };
        let at = shown.map_or("", |p| p.id.as_str());
        let mut sections: Vec<ws::Section> = Vec::new();
        for (n, (label, text)) in shown.iter().flat_map(|p| &p.notes).enumerate() {
            sections.push(section(
                format!("note-{n}"),
                "Notice",
                json!({"tone": "info", "title": label, "text": text}),
            ));
        }
        let both = sheets.iter().filter(|(_, s)| s.on(at).next().is_some()).count() > 1;
        for (own, sheet) in &sheets {
            let (key, whose) = if *own { ("own", "Yours") } else { ("server", "For everyone") };
            let groups = sheet.groups(at);
            if both && !groups.is_empty() {
                sections.push(section(format!("{key}-heading"), "Text", json!({"text": whose, "role": "heading"})));
            }
            for (n, group) in groups.into_iter().enumerate() {
                let mut props = json!({"focusable": true});
                if !group.is_empty() {
                    props["title"] = group.clone().into();
                }
                let mut list = section(format!("{key}-{n}"), "List", props);
                let source = json!({"type": SOURCE, "module": module, "page": at, "group": group, "own": own});
                list.source = source.as_object().cloned().unwrap_or_default();
                sections.push(list);
            }
        }
        if sections.is_empty() {
            return Ok(None);
        }
        let others: Vec<ws::Section> = pages
            .iter()
            .filter(|p| p.id != at)
            .map(|p| link(format!("page-{}", p.id), &p.title, &format!("{PREFIX}/{module}/{}", p.id)))
            .collect();
        if !others.is_empty() {
            sections.push(ws::Section { children: others, ..section("more".into(), "List", json!({"title": "More"})) });
        }
        let title = match shown {
            Some(p) if wanted.is_some() && !p.title.is_empty() => format!("{name}: {}", p.title),
            _ => name,
        };
        Ok(Some(page(id, &title, sections)))
    }
}

/// Answers [`SOURCE`].
pub(crate) async fn items(
    settings: &dyn Settings,
    ask: &Ask,
    source: &Map<String, Value>,
) -> Result<ws::SourceResult, ws::SourceError> {
    let own = source.get("own") == Some(&Value::Bool(true));
    // Whatever page asked, the server's settings are an administrator's.
    if !own && !ask.viewer.is_admin() {
        return Err(ws::SourceError::NotFound);
    }
    let module = source.text("module");
    if !settings.named(ask).iter().any(|(id, _)| id == module) {
        return Err(ws::SourceError::NotFound);
    }
    let sheet = settings.sheet(ask, module, own).await.map_err(ws::SourceError::Failed)?;
    let items = rows(&sheet, module, source.text("page"), source.text("group"), own);
    Ok(ws::SourceResult { total: items.len(), items, ..ws::SourceResult::default() })
}

/// Answers [`PLACE`]: a place only administrators see is empty for anyone else.
pub(crate) fn placed(
    ui: &ws::ModuleSet,
    ask: &Ask,
    source: &Map<String, Value>,
) -> Result<ws::SourceResult, ws::SourceError> {
    let place = source.text("place");
    let (_, admin) = ws::SETTINGS_SLOTS.iter().find(|(name, _)| *name == place).ok_or(ws::SourceError::NotFound)?;
    let about = Some(source.text("item")).filter(|i| !i.is_empty()).map_or(String::new(), |i| format!("?item={i}"));
    let row = |p: &ws::Page| ws::Item {
        id: p.id.clone(),
        kind: "view".into(),
        title: p.title.clone(),
        icon: p.icon.clone(),
        action: Some(ws::Action::navigate(format!("/page/{}{about}", p.id))),
        ..ws::Item::default()
    };
    let may = !admin || ask.viewer.is_admin();
    let items: Vec<ws::Item> = ui.pages().filter(|p| may && p.slot == place).map(row).collect();
    Ok(ws::SourceResult { total: items.len(), items, ..ws::SourceResult::default() })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn schema() -> Value {
        json!({"type": "object", "properties": {
            "on": {"type": "boolean", "default": true},
            "height": {"type": "integer", "title": "Picture size", "x-witty-group": "Picture",
                "oneOf": [{"const": 720, "title": "720p"}, {"const": 1080, "title": "1080p"}]},
            "mode": {"type": "string", "enum": ["fast", "slow"], "x-witty-group": "Picture"},
            "limit": {"type": ["integer", "null"], "minimum": 1, "maximum": 9},
            "address": {"type": "string", "format": "uri", "maxLength": 100},
            "key": {"type": "string", "x-witty-secret": true},
            "hosts": {"type": "array", "items": {"type": "string"}, "x-witty-page": "more"},
            "deep": {"type": "object"}}})
    }

    fn sheet() -> Sheet {
        let page = |id: &str| SheetPage { id: id.into(), title: id.into(), notes: Vec::new() };
        let values = json!({"on": true, "height": 1080, "hosts": ["a", "b"]});
        Sheet {
            schema: schema(),
            pages: vec![page("main"), page("more")],
            values: serde_json::from_value(values).unwrap(),
            set: vec!["key".into()],
        }
    }

    #[test]
    fn every_kind_of_setting_has_its_control() {
        let s = sheet();
        assert_eq!(s.groups("main"), ["", "Picture"]);
        let main = rows(&s, "m", "main", "", false);
        let of = |rows: &[ws::Item], id: &str| {
            let row = rows.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("no {id}"));
            serde_json::to_value(row.control.as_ref().unwrap()).unwrap()
        };
        assert_eq!(main.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["on", "limit", "address", "key"]);
        assert_eq!((&of(&main, "on")["type"], &of(&main, "on")["value"]), (&json!("switch"), &json!(true)));
        let limit = of(&main, "limit");
        assert_eq!((&limit["input"], &limit["min"], &limit["max"]), (&json!("number"), &json!(1), &json!(9)));
        assert_eq!(of(&main, "address")["input"], "url");
        let key = of(&main, "key");
        assert_eq!((&key["type"], &key["hasValue"], key.get("value")), (&json!("secret"), &json!(true), None));
        let picture = rows(&s, "m", "main", "Picture", true);
        let height = of(&picture, "height");
        assert_eq!((&height["value"], &height["options"][1]["label"]), (&json!("1080"), &json!("1080p")));
        assert_eq!(height["save"]["params"], json!({"module": "m", "page": "main", "scope": "profile"}));
        let hosts = of(&rows(&s, "m", "more", "", false), "hosts");
        assert_eq!((&hosts["value"], &hosts["multiline"]), (&json!("a\nb"), &json!(true)));
    }

    #[test]
    fn what_a_control_sends_is_read_back_as_the_schema_has_it() {
        let sent = json!({"on": false, "height": "720", "mode": "slow", "limit": "", "address": "", "key": "",
            "hosts": " a \n\nc", "deep": "x"});
        let got = read_back(&schema(), serde_json::from_value(sent).unwrap());
        let want = json!({"on": false, "height": 720, "mode": "slow", "limit": null, "address": null, "key": null,
            "hosts": ["a", "c"], "deep": "x"});
        assert_eq!(serde_json::to_value(got).unwrap(), want);
        // What stands for nothing is left for the schema to refuse.
        let odd = read_back(&schema(), [("height".to_owned(), json!("9")), ("limit".to_owned(), json!("many"))].into());
        assert_eq!((&odd["height"], &odd["limit"]), (&json!("9"), &json!("many")));
    }

    #[test]
    fn a_page_says_whose_settings_it_has() {
        assert_eq!(module_of("module-settings/echo"), Some("echo"));
        assert_eq!(module_of("module-settings/echo/more"), Some("echo"));
        for other in ["module-settings", "module-settings/", "module-settingsx/echo", "home"] {
            assert_eq!(module_of(other), None, "{other}");
        }
    }
}
