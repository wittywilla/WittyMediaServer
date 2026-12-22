// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is wrong in a config file, all of it and with lines, for someone to put right. Reading the file for a start
//! ([`crate::Config::load`]) stops at the first mistake.

use std::path::Path;

use toml::de::DeTable;

use crate::{Error, File, MIN_CONNECTIONS, Size, TrustedProxy, parse_listen, parse_size};

/// The largest file that is read. A config file is a page of text.
const LARGEST: u64 = 1 << 20;

/// One thing that is wrong in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mistake {
    /// A name the server doesn't know.
    Unknown {
        /// The line, from 1.
        line: usize,
        /// The name.
        key: String,
    },
    /// A value the setting can't have.
    Value {
        /// The line, from 1.
        line: usize,
        /// The setting.
        key: String,
        /// What's wrong, in words.
        message: String,
    },
    /// The text isn't TOML, so nothing in it can be read.
    Syntax {
        /// The line, from 1, when it can be told.
        line: Option<usize>,
        /// What's wrong, in words.
        message: String,
    },
}

/// A config file, looked over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileCheck {
    /// Whether it's there.
    pub exists: bool,
    /// Why it can't be read, when it can't.
    pub unreadable: Option<String>,
    /// What's wrong in it, in the order of the file.
    pub mistakes: Vec<Mistake>,
}

/// Looks over the config file as it is on the disk now.
pub fn check_file(path: &Path) -> FileCheck {
    let there = FileCheck { exists: true, ..FileCheck::default() };
    let unreadable = |why: String| FileCheck { unreadable: Some(why), ..there.clone() };
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return FileCheck::default(),
        Err(e) => return unreadable(e.to_string()),
        Ok(found) if !found.is_file() => return unreadable("It isn't an ordinary file.".into()),
        Ok(found) if found.len() > LARGEST => return unreadable("It is far too large to be a settings file.".into()),
        Ok(_) => {}
    }
    match std::fs::read_to_string(path) {
        Ok(text) => FileCheck { mistakes: mistakes(&text), ..there },
        Err(e) => unreadable(e.to_string()),
    }
}

fn mistakes(text: &str) -> Vec<Mistake> {
    let line = |at: usize| text.as_bytes().iter().take(at).filter(|b| **b == b'\n').count() + 1;
    let syntax = |e: &toml::de::Error| {
        vec![Mistake::Syntax { line: e.span().map(|s| line(s.start)), message: e.message().into() }]
    };
    let spans = match DeTable::parse(text) {
        Ok(table) => table,
        Err(e) => return syntax(&e),
    };
    let mut values: toml::Table = match toml::from_str(text) {
        Ok(values) => values,
        Err(e) => return syntax(&e),
    };
    let mut found = Vec::new();
    for name in spans.get_ref().keys() {
        let (line, key) = (line(name.span().start), name.get_ref().to_string());
        let Some(value) = values.remove(&key) else { continue };
        // Each setting is read as if it were alone in the file, by the same rules as at a start.
        let alone = toml::Table::from_iter([(key.clone(), value)]);
        match toml::Value::Table(alone).try_into::<File>() {
            Ok(file) => {
                if let Some(message) = wrong_value(&file) {
                    found.push(Mistake::Value { line, key, message });
                }
            }
            Err(e) if e.message().starts_with("unknown field") => found.push(Mistake::Unknown { line, key }),
            Err(e) => {
                let message = wrong_type(&key, e.message()).into();
                found.push(Mistake::Value { line, key, message });
            }
        }
    }
    found.sort_by_key(|m| match m {
        Mistake::Unknown { line, .. } | Mistake::Value { line, .. } => *line,
        Mistake::Syntax { line, .. } => line.unwrap_or(0),
    });
    found
}

/// What a value of the wrong type should have been, from what the reader says it expected.
fn wrong_type(key: &str, said: &str) -> &'static str {
    let expected = said.rsplit("expected ").next().unwrap_or(said);
    if key == "memory-limit" {
        "It must be a size, such as \"512M\" or \"2G\"."
    } else if expected.starts_with("a boolean") {
        "It must be true or false."
    } else if expected.contains("string") {
        "It must be text in quotes."
    } else if expected.starts_with('i') {
        "It must be a whole number."
    } else {
        "This setting can't have that value."
    }
}

/// What a start would say about the value of the one setting in `file`.
fn wrong_value(file: &File) -> Option<String> {
    let said = |e: Error| match e {
        Error::Invalid { message, .. } => sentence(&message),
        other => other.to_string(),
    };
    let text = |t: &Option<String>| t.clone().filter(|t| !t.is_empty());
    if let Some(listen) = text(&file.listen) {
        return parse_listen(&listen).err().map(said);
    }
    if let Some(list) = text(&file.trusted_proxies) {
        return TrustedProxy::parse_list(&list).err().map(said);
    }
    if let Some(Size::Text(size)) = &file.memory_limit {
        return Some(size).filter(|s| !s.is_empty()).and_then(|s| parse_size(s).err()).map(said);
    }
    if text(&file.public_url).is_some_and(|url| !url.contains("://")) {
        return Some("It must be an address with http:// or https:// in front.".into());
    }
    let at_least = |n: Option<i64>, least: u32| n.is_some_and(|n| n < least.into() || n > u32::MAX.into());
    if at_least(file.max_transcodes, 1) {
        return Some("It must be at least 1.".into());
    }
    if at_least(file.max_connections, MIN_CONNECTIONS) {
        return Some(format!("It must be at least {MIN_CONNECTIONS}: a single browser can use that many."));
    }
    if file.p2p_port.is_some_and(|p| p != 0 && !(1024..=65535).contains(&p)) {
        return Some("It must be 0, or between 1024 and 65535.".into());
    }
    None
}

/// `must be 1` as a sentence of its own; one that is a sentence already stays.
fn sentence(message: &str) -> String {
    if message.starts_with("must ") { format!("It {message}") } else { message.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(line: usize, key: &str, message: &str) -> Mistake {
        Mistake::Value { line, key: key.into(), message: message.into() }
    }

    #[test]
    fn every_mistake_is_found_with_its_line() {
        let text = "# mine\nlisten = \"[::]:9000\"\nlissten = \"x\"\n\nremote-access = \"maybe\"\nmax-transcodes = 0\n\
                    ffmpeg = 3\np2p-port = 80\npublic-url = \"media.example\"\nmax-connections = \"many\"\n[extra]\na = 1\n";
        assert_eq!(
            mistakes(text),
            [
                Mistake::Unknown { line: 3, key: "lissten".into() },
                value(5, "remote-access", "It must be true or false."),
                value(6, "max-transcodes", "It must be at least 1."),
                value(7, "ffmpeg", "It must be text in quotes."),
                value(8, "p2p-port", "It must be 0, or between 1024 and 65535."),
                value(9, "public-url", "It must be an address with http:// or https:// in front."),
                value(10, "max-connections", "It must be a whole number."),
                Mistake::Unknown { line: 11, key: "extra".into() },
            ]
        );
        for (line, key) in [("listen = \"here\"", "listen"), ("memory-limit = \"lots\"", "memory-limit")] {
            assert!(matches!(&mistakes(line)[..], [Mistake::Value { line: 1, key: k, .. }] if k == key), "{line}");
        }
        assert!(matches!(&mistakes("a = 1\nb = [\n")[..], [Mistake::Syntax { .. }]));
    }

    #[test]
    fn a_file_a_start_takes_has_no_mistakes() {
        let every: String = crate::starter(false)
            .lines()
            .filter_map(|l| l.strip_prefix("# ").filter(|l| l.contains(" = ")))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(toml::from_str::<File>(&every).is_ok());
        assert_eq!(mistakes(&every), []);
        assert_eq!(mistakes(&crate::starter(true)), []);
    }

    #[test]
    fn a_missing_file_and_one_that_is_no_file() {
        let dir = tempfile::tempdir().expect("folder");
        assert_eq!(check_file(&dir.path().join("config.toml")), FileCheck::default());
        let folder = check_file(dir.path());
        assert!(folder.exists && folder.unreadable.is_some());
    }
}
