// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packs the web app's catalogues into the server: of each language only the texts the server says
//! (`web/src/i18n/server-keys.json`), sorted and deflated, so a language is one small block until somebody needs it.
//!
//! A packed catalogue is text: entries end with U+001E, and the fields of one with U+001F. The first field is the
//! English. Then comes the translation, or the plural forms as pairs of a form's name and its text, or an empty field
//! and the English for many, which is where the English for one leads.

use std::{collections::BTreeMap, env, error::Error, fmt::Write as _, fs, io::Write as _, path::Path};

use serde_json::Value;

type Json = serde_json::Map<String, Value>;

fn main() -> Result<(), Box<dyn Error>> {
    let web = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("../../web/src/i18n");
    let out = env::var("OUT_DIR")?;
    println!("cargo::rerun-if-changed={}", web.join("server-keys.json").display());
    println!("cargo::rerun-if-changed={}", web.join("server-plurals.json").display());
    println!("cargo::rerun-if-changed={}", web.join("locales").display());
    let keys: Vec<String> = serde_json::from_str(&fs::read_to_string(web.join("server-keys.json"))?)?;
    let plurals: BTreeMap<String, String> =
        serde_json::from_str(&fs::read_to_string(web.join("server-plurals.json"))?)?;
    let mut list = String::from("static PACKED: &[Packed] = &[\n");
    let mut languages: Vec<_> = fs::read_dir(web.join("locales"))?.collect::<Result<_, _>>()?;
    languages.sort_by_key(fs::DirEntry::file_name);
    for folder in languages {
        let language = folder.file_name().to_string_lossy().into_owned();
        let all = catalogue(&folder.path())?;
        let mut entries: BTreeMap<&str, String> = BTreeMap::new();
        for key in keys.iter().chain(plurals.values()) {
            if let Some(value) = all.get(key).and_then(fields) {
                entries.insert(key, value);
            }
        }
        for (one, many) in &plurals {
            if entries.contains_key(many.as_str()) {
                entries.insert(one, format!("\u{1f}{many}"));
            }
        }
        let mut text = String::new();
        for (key, value) in entries {
            write!(text, "{key}\u{1f}{value}\u{1e}")?;
        }
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(text.as_bytes())?;
        let file = Path::new(&out).join(format!("{language}.z"));
        fs::write(&file, z.finish()?)?;
        writeln!(
            list,
            "    Packed {{ language: {language:?}, length: {}, bytes: include_bytes!({:?}) }},",
            text.len(),
            file.display().to_string()
        )?;
    }
    list.push_str("];\n");
    fs::write(Path::new(&out).join("packed.rs"), list)?;
    Ok(())
}

/// A language's files as one catalogue, as the web app merges them.
fn catalogue(folder: &Path) -> Result<Json, Box<dyn Error>> {
    let mut files: Vec<_> = fs::read_dir(folder)?.collect::<Result<_, _>>()?;
    files.sort_by_key(fs::DirEntry::file_name);
    let mut all = Json::new();
    for file in files {
        let part: Json = serde_json::from_str(&fs::read_to_string(file.path())?)?;
        all.extend(part);
    }
    Ok(all)
}

/// A translation as the packed fields after its key; nothing for one that is empty.
fn fields(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Object(forms) => {
            let pairs: Vec<String> =
                forms.iter().filter_map(|(form, text)| Some(format!("{form}\u{1f}{}", text.as_str()?))).collect();
            (!pairs.is_empty()).then(|| pairs.join("\u{1f}"))
        }
        _ => None,
    }
}
