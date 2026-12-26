// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::path::Path;

use serde_json::{Map, Value};

/// Reads `openapi.yaml` in `dir` and adds the `paths` and `components.schemas` of every other YAML file beside it.
/// The result is one complete OpenAPI document.
pub fn load(dir: &Path) -> Result<Value, String> {
    let mut document = read(&dir.join("openapi.yaml"))?;
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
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
        let part = part.as_object().ok_or_else(|| format!("{name}: isn't a mapping"))?;
        if let Some(key) = part.keys().find(|k| !matches!(k.as_str(), "paths" | "components")) {
            return Err(format!("{name}: `{key}` belongs in openapi.yaml"));
        }
        merge(&mut document, "/paths", part.get("paths"), &name)?;
        merge(&mut document, "/components/schemas", part.get("components").and_then(|c| c.get("schemas")), &name)?;
    }
    Ok(document)
}

fn read(path: &Path) -> Result<Value, String> {
    let name = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    parse(&text).map_err(|e| format!("{name}: {e}"))
}

/// Only `true` and `false` are booleans: a contract names fields and words such as `on`, `off` and `no`.
fn parse(text: &str) -> Result<Value, serde_saphyr::Error> {
    let mut options = serde_saphyr::Options::default();
    options.strict_booleans = true;
    serde_saphyr::from_str_with_options(text, options)
}

fn merge(document: &mut Value, pointer: &str, part: Option<&Value>, file: &str) -> Result<(), String> {
    let Some(part) = part else { return Ok(()) };
    let part = part.as_object().ok_or_else(|| format!("{file}: {pointer} isn't a mapping"))?;
    let into: &mut Map<String, Value> = document
        .pointer_mut(pointer)
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("openapi.yaml: {pointer} is missing"))?;
    for (key, value) in part {
        if into.insert(key.clone(), value.clone()).is_some() {
            return Err(format!("{file}: {pointer}/{key} is already in another file"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn words_that_older_yaml_read_as_booleans_stay_words() {
        let read = super::parse("required: [on, off, yes, no]\nreal: [true, false]").expect("valid YAML");
        assert_eq!(read, serde_json::json!({"required": ["on", "off", "yes", "no"], "real": [true, false]}));
    }
}
