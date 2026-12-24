// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who made a file and who says so (docs/formats/container-2.md, part 3).

use serde_json::{Map, Value};

/// How an entry was found, the least trusted first, so that the greater wins a merge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// Not said.
    #[default]
    Unsaid,
    /// Found by a program.
    Program,
    /// Read from the disc.
    Disc,
    /// Set by a person.
    Person,
    /// Looked at again and confirmed by a person.
    Checked,
}

impl How {
    /// What an entry's `origin` says.
    pub fn of(entry: &Value) -> How {
        match entry.get("origin").and_then(|o| o.get("how")).and_then(Value::as_str) {
            Some("program") => How::Program,
            Some("disc") => How::Disc,
            Some("person") => How::Person,
            Some("checked") => How::Checked,
            _ => How::Unsaid,
        }
    }
}

/// The time now, as `record` writes it.
pub fn now() -> String {
    let t = jiff::Timestamp::now().as_second();
    jiff::Timestamp::from_second(t).map(|t| t.to_string()).unwrap_or_default()
}

/// The manifest's `record`, made if there is none; a `record` that isn't one is left as it is.
pub(crate) fn record_of(manifest: &mut Map<String, Value>) -> Option<&mut Map<String, Value>> {
    manifest.entry("record").or_insert_with(|| Value::Object(Map::new())).as_object_mut()
}
