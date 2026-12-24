// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finds the English the server shows people and keeps the list of it, `web/src/i18n/server-keys.json`: what the web
//! app's catalogues translate, and what `wms-words` packs into the server.
//!
//! ```text
//! cargo run -p wms-words-scan                 checks that the list is what the sources say, and what each language lacks
//! cargo run -p wms-words-scan -- --write      writes the list
//! cargo run -p wms-words-scan -- --keys       prints every text with where it is
//! cargo run -p wms-words-scan -- --missing de prints what a language lacks, as JSON
//! cargo run -p wms-words-scan -- --strict     also fails when a language lacks anything (before a release)
//! ```
//!
//! Nothing has to be marked in the sources: a text is found by where it is written (see `find.rs`). What is English
//! for good, such as the command line and the reports for a bug, is in `LEFT_OUT`, each with its reason.

mod find;
mod key;

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::Parser;
use serde_json::{Value, json};

use crate::{find::Found, key::Shapes};

/// Files and folders under `crates` whose texts stay English, and why.
const LEFT_OUT: [(&str, &str); 17] = [
    ("witty-release/", "a tool for whoever makes a release"),
    ("wittyinfo/", "a tool for the people who write such files, in a terminal"),
    ("witty-client-api/", "generated; its checks say which field is wrong, and the app says the rest"),
    ("wittymediaserver-connect/", "a program of its own, not the server"),
    ("wittymediaserver-tray/", "a program of its own, not the server"),
    ("wittymediaserver-uninstall/", "a program of its own, not the server"),
    ("wms-api/src/contract.generated.rs", "generated"),
    ("wms-contract/", "a tool for developers"),
    ("wms-diag/src/doctor/cmd.rs", "said in a terminal"),
    ("wms-diag/src/doctor/report.rs", "the report for a bug, which whoever fixes it reads"),
    ("wms-instance/", "said in a terminal or by the system, before the server runs"),
    ("wms-server/", "the command line"),
    ("wms-screens/src/words.rs", "the scanner asks it for its texts"),
    ("wms-together/src/protocol.rs", "says to an app what it sent wrong"),
    ("wms-update/src/uninstall/", "said in a terminal"),
    ("wms-words-scan/", "this tool"),
    ("wms-words/", "says texts, and has none"),
];

/// The texts kept as data, and the names of what a person reads in them.
const DATA: [(&str, &[&str]); 2] = [
    ("wms-diag/data/legal.json", &["title", "body", "gets", "when", "control"]),
    ("wms-diag/data/notices.json", &["ack", "text", "linkText"]),
];

#[derive(Parser)]
#[command(about = "Finds the texts the server shows people and says what each language lacks")]
struct Asked {
    /// Write the list instead of checking it.
    #[arg(long)]
    write: bool,
    /// Print every text with where it is.
    #[arg(long)]
    keys: bool,
    /// Print what one language has no translation for, as JSON.
    #[arg(long, value_name = "LANGUAGE")]
    missing: Option<String>,
    /// Fail when a language has no translation for a text.
    #[arg(long)]
    strict: bool,
}

type Json = serde_json::Map<String, Value>;

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let asked = Asked::parse();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize()?;
    let i18n = root.join("web/src/i18n");
    let languages = languages(&i18n.join("locales"))?;
    let shapes = Shapes::of(languages.values().flat_map(Json::keys));
    let found = everything(&root, &shapes)?;

    if asked.keys {
        for (key, at) in &found.texts {
            println!("{at}\t{key:?}");
        }
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(language) = asked.missing {
        let all = languages.get(&language).ok_or_else(|| format!("there is no catalogue for {language}"))?;
        let gaps: Vec<Value> = lacks(&found, all).map(|(key, at)| json!({"key": key, "at": at})).collect();
        println!("{}", serde_json::to_string_pretty(&gaps)?);
        return Ok(ExitCode::SUCCESS);
    }

    let mut good = true;
    let keys: Vec<&String> = found.texts.keys().collect();
    for (name, wanted) in [
        ("server-keys.json", serde_json::to_string_pretty(&keys)? + "\n"),
        ("server-plurals.json", serde_json::to_string_pretty(&found.counts)? + "\n"),
    ] {
        let file = i18n.join(name);
        // Git may give the file other line ends.
        let now = fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n");
        if now == wanted {
            continue;
        }
        if asked.write {
            fs::write(&file, wanted)?;
            println!("web/src/i18n/{name} written");
        } else {
            println!("web/src/i18n/{name} isn't what the sources say: run  cargo run -p wms-words-scan -- --write");
            good = false;
        }
    }
    println!("{} texts, {} counts among them", found.texts.len(), found.counts.len());
    for (language, all) in &languages {
        let missing = lacks(&found, all).count();
        if missing > 0 {
            println!("{language}: {missing} have no translation yet");
            good &= !asked.strict;
        }
    }
    Ok(if good { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// What a language has no translation for, with where each is.
fn lacks<'a>(found: &'a Found<'_>, all: &'a Json) -> impl Iterator<Item = (&'a String, &'a String)> {
    found.texts.iter().filter(|(key, _)| !all.contains_key(*key))
}

/// Every language's catalogue, its files put together as the web app does.
fn languages(folder: &Path) -> Result<BTreeMap<String, Json>, Box<dyn Error>> {
    let mut all = BTreeMap::new();
    for language in fs::read_dir(folder)? {
        let language = language?;
        let mut catalogue = Json::new();
        for file in sorted(&language.path())? {
            let part: Json =
                serde_json::from_str(&fs::read_to_string(&file)?).map_err(|e| format!("{}: {e}", file.display()))?;
            catalogue.extend(part);
        }
        all.insert(language.file_name().to_string_lossy().into_owned(), catalogue);
    }
    Ok(all)
}

fn sorted(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(folder)?.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    Ok(paths)
}

/// The texts of every crate, of the data they carry and of the pages that come from WittyScreens.
fn everything<'s>(root: &Path, shapes: &'s Shapes) -> Result<Found<'s>, Box<dyn Error>> {
    let crates = root.join("crates");
    let mut found = Found::new(shapes);
    for folder in sorted(&crates)? {
        sources(&crates, &folder.join("src"), &mut found)?;
    }
    for (file, names) in DATA {
        let data: Value = serde_json::from_str(&fs::read_to_string(crates.join(file))?)?;
        let mut texts = BTreeSet::new();
        read(&data, names, false, &mut texts);
        texts.iter().for_each(|text| found.text(text, &format!("crates/{file}")));
    }
    for text in wms_screens::words::screens_texts() {
        found.text(&text, "WittyScreens");
    }
    for (one, many) in wms_screens::words::COUNTS {
        found.count(one, many, "WittyScreens");
    }
    Ok(found)
}

/// Looks through a folder of sources and those in it.
fn sources(crates: &Path, folder: &Path, found: &mut Found<'_>) -> Result<(), Box<dyn Error>> {
    if !folder.is_dir() {
        return Ok(());
    }
    for path in sorted(folder)? {
        let name = path.strip_prefix(crates)?.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            sources(crates, &path, found)?;
        } else if name.ends_with(".rs")
            && !name.ends_with(".generated.rs")
            && !name.ends_with("/tests.rs")
            && !LEFT_OUT.iter().any(|(left, _)| name.starts_with(left))
        {
            let source = fs::read_to_string(&path)?;
            found.source(&format!("crates/{name}"), &source).map_err(|e| format!("crates/{name}: {e}"))?;
        }
    }
    Ok(())
}

/// The texts under these names in a data file, wherever they are in it.
fn read(value: &Value, names: &[&str], named: bool, texts: &mut BTreeSet<String>) {
    match value {
        Value::String(s) if named => {
            texts.insert(s.clone());
        }
        Value::Array(all) => all.iter().for_each(|v| read(v, names, named, texts)),
        Value::Object(all) => all.iter().for_each(|(name, v)| read(v, names, names.contains(&name.as_str()), texts)),
        _ => {}
    }
}
