// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What this server is made of and under which licenses, for Settings, About. Libraries come from
//! `data/libraries.json`, written from `cargo metadata` and the web app's lock file; the rest (programs the server
//! starts, bundled data, online services) is in `data/written.json`, because nothing can discover it.
//!
//! To refresh the library list after dependencies change, run the generator described in the licenses test.

use std::{collections::BTreeMap, io::Read, sync::LazyLock};

use flate2::read::GzDecoder;

use serde::{Deserialize, Serialize};

/// A heading on the list.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Group {
    /// The group's id.
    pub id: &'static str,
    /// Its heading.
    pub title: &'static str,
    /// What it means, in plain words.
    pub about: &'static str,
}

/// The groups, in the order they are shown.
pub const GROUPS: &[Group] = &[
    Group {
        id: "server",
        title: "Built into the server",
        about: "Libraries compiled into WittyMediaServer and its helper programs.",
    },
    Group {
        id: "web",
        title: "Built into this web app",
        about: "Libraries your browser runs as part of this interface.",
    },
    Group {
        id: "programs",
        title: "Separate programs",
        about: "Programs the server starts and talks to, but which aren't part of it, so their licenses don't reach it.",
    },
    Group { id: "data", title: "Bundled data", about: "Files that come with the server." },
    Group {
        id: "services",
        title: "Online services",
        about: "Where information comes from, and the terms it comes with. Each is only asked if it's turned on, or has a key.",
    },
];

/// One line on the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Component {
    /// Its place in the list.
    pub id: usize,
    /// Its group.
    pub group: String,
    /// Its name.
    pub name: String,
    /// Its version, when it has one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// Its license.
    pub license: String,
    /// Where to read more.
    pub url: String,
    /// Anything more a reader needs, such as an attribution a service asks for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Whether [`text`] has its full licence.
    #[serde(rename = "hasText")]
    pub has_text: bool,
}

/// The full licence texts, as each package ships them. Many share one, so each is kept once.
#[derive(Default, Deserialize)]
struct Texts {
    texts: Vec<String>,
    /// Which texts belong to each `group/name/version`.
    components: BTreeMap<String, Vec<usize>>,
}

/// Unpacked each time: it's asked for seldom, and isn't worth keeping in memory.
fn texts() -> Texts {
    let mut json = Vec::new();
    let packed: &[u8] = include_bytes!("../data/license-texts.json.gz");
    match GzDecoder::new(packed).read_to_end(&mut json) {
        Ok(_) => serde_json::from_slice(&json).unwrap_or_default(),
        Err(_) => Texts::default(),
    }
}

fn key(c: &Component) -> String {
    format!("{}/{}/{}", c.group, c.name, c.version)
}

/// A component's full licence text, when the server has it.
pub fn text(id: usize) -> Option<String> {
    let component = all().get(id)?;
    let all = texts();
    let parts: Vec<&str> =
        all.components.get(&key(component))?.iter().filter_map(|&i| all.texts.get(i)).map(String::as_str).collect();
    (!parts.is_empty()).then(|| parts.join("\n\n----------\n\n"))
}

#[derive(Deserialize)]
struct Lib {
    g: String,
    n: String,
    v: String,
    l: String,
    u: String,
}

#[derive(Deserialize)]
struct Written {
    group: String,
    name: String,
    #[serde(default)]
    license: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    note: String,
}

static LIST: LazyLock<Vec<Component>> = LazyLock::new(|| {
    let libs: Vec<Lib> = serde_json::from_str(include_str!("../data/libraries.json")).unwrap_or_default();
    let written: Vec<Written> = serde_json::from_str(include_str!("../data/written.json")).unwrap_or_default();
    let mut all: Vec<Component> = libs
        .into_iter()
        .map(|l| Component {
            id: 0,
            group: l.g,
            name: l.n,
            version: l.v,
            license: l.l,
            url: l.u,
            note: String::new(),
            has_text: false,
        })
        .chain(written.into_iter().map(|w| Component {
            id: 0,
            group: w.group,
            name: w.name,
            version: String::new(),
            license: w.license,
            url: w.url,
            note: w.note,
            has_text: false,
        }))
        .collect();
    // Stable: the order in the data is kept within a group.
    all.sort_by_key(|c| GROUPS.iter().position(|g| g.id == c.group).unwrap_or(GROUPS.len()));
    let texts = texts();
    for (i, c) in all.iter_mut().enumerate() {
        c.id = i;
        c.has_text = texts.components.contains_key(&key(c));
    }
    all
});

/// Every component, grouped, in the order [`GROUPS`] lists.
pub fn all() -> &'static [Component] {
    &LIST
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_component_says_what_it_is() {
        assert!(all().len() > 100);
        for c in all() {
            assert!(!c.name.is_empty() && !c.license.is_empty() && !c.url.is_empty(), "{c:?}");
            assert!(GROUPS.iter().any(|g| g.id == c.group), "{c:?}");
        }
        let mut last = 0;
        for c in all() {
            let at = GROUPS.iter().position(|g| g.id == c.group).unwrap_or(99);
            assert!(at >= last, "groups out of order at {}", c.name);
            last = at;
        }
        assert!(all().iter().enumerate().all(|(i, c)| c.id == i));
    }

    #[test]
    fn licence_texts_are_the_packages_own() {
        let of = |name: &str| all().iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}"));
        for name in ["serde", "tokio", "react", "witty-doc"] {
            assert!(of(name).has_text, "{name}");
        }
        assert!(text(of("tokio").id).is_some_and(|t| t.contains("Permission is hereby granted")));
        // A service has terms, not a licence text to show.
        assert!(!of("TheTVDB").has_text && text(of("TheTVDB").id).is_none());
        assert_eq!(text(all().len()), None);
    }

    /// Every package in Cargo.lock that isn't one of ours is on the list (run `scripts/rust/libraries.py` when this
    /// fails after a dependency changes).
    #[test]
    fn every_rust_library_is_listed() {
        let lock =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).expect("Cargo.lock");
        let mut missing = Vec::new();
        for block in lock.split("[[package]]").skip(1) {
            let field = |k: &str| {
                block
                    .lines()
                    .find_map(|l| l.strip_prefix(&format!("{k} = \"")).map(|v| v.trim_end_matches('"').to_string()))
            };
            let (Some(name), Some(version)) = (field("name"), field("version")) else { continue };
            if field("source").is_none() {
                continue; // ours
            }
            if !all().iter().any(|c| c.group == "server" && c.name == name && c.version == version) {
                missing.push(format!("{name} {version}"));
            }
        }
        assert!(missing.is_empty(), "not on the license list: {missing:?}");
    }

    #[test]
    fn web_packages_are_listed_when_the_web_app_is_here() {
        let lock = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/package-lock.json");
        let Ok(text) = std::fs::read_to_string(lock) else { return };
        let v: serde_json::Value = serde_json::from_str(&text).expect("lock file");
        for (path, info) in v["packages"].as_object().expect("packages") {
            if path.is_empty() || info["dev"] == true || info["devOptional"] == true {
                continue;
            }
            let name = path.rsplit("node_modules/").next().unwrap_or(path);
            assert!(all().iter().any(|c| c.group == "web" && c.name == name), "{name} isn't listed");
        }
    }
}
