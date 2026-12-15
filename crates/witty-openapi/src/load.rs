// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::Error;

/// Reads `openapi.yaml` in `dir` and adds the `paths` and `components.schemas` of every other YAML file beside it.
/// The result is one complete OpenAPI document.
pub fn load(dir: &Path) -> Result<Value, Error> {
    let mut document = read(&dir.join("openapi.yaml"))?;
    let io = |source| Error::Io { path: dir.display().to_string(), source };
    let mut parts = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(io)? {
        let path = entry.map_err(io)?.path();
        if path.extension().is_some_and(|e| e == "yaml") && path.file_name().is_some_and(|n| n != "openapi.yaml") {
            parts.push(path);
        }
    }
    // The order of the files decides the order of the code, and a folder is listed differently on each system.
    parts.sort();
    for path in parts {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let part = read(&path)?;
        let part = part.as_object().ok_or_else(|| Error::at(&name, "isn't a mapping"))?;
        if let Some(key) = part.keys().find(|k| !matches!(k.as_str(), "paths" | "components")) {
            return Err(Error::at(&name, format!("`{key}` belongs in openapi.yaml")));
        }
        merge(&mut document, "/paths", part.get("paths"), &name)?;
        merge(&mut document, "/components/schemas", part.get("components").and_then(|c| c.get("schemas")), &name)?;
    }
    Ok(document)
}

fn read(path: &Path) -> Result<Value, Error> {
    let name = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|source| Error::Io { path: name.clone(), source })?;
    serde_saphyr::from_str(&text).map_err(|e| Error::Yaml { path: name, message: e.to_string() })
}

fn merge(document: &mut Value, pointer: &str, part: Option<&Value>, file: &str) -> Result<(), Error> {
    let Some(part) = part else { return Ok(()) };
    let part = part.as_object().ok_or_else(|| Error::at(file, format!("{pointer} isn't a mapping")))?;
    let into: &mut Map<String, Value> = document
        .pointer_mut(pointer)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Error::at("openapi.yaml", format!("{pointer} is missing")))?;
    for (key, value) in part {
        if into.insert(key.clone(), value.clone()).is_some() {
            return Err(Error::at(file, format!("{pointer}/{key} is already in another file")));
        }
    }
    Ok(())
}

/// What an operation answers when it goes wrong: every one must say it the same way.
pub(crate) fn problem_response() -> Value {
    json!({ "$ref": "#/components/responses/Problem" })
}
