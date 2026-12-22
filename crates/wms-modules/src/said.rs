// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules write to the log. A module's process writes lines to its output: JSON, as log libraries write it, with
//! a level and maybe one of the topics its manifest names; or plain text, which is information.

use serde_json::{Map, Value};
use std::sync::PoisonError;

use crate::Modules;

/// The longest line kept, in characters.
const LONGEST: usize = 8000;

/// Something a module can log in more detail, when an administrator turns it on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topic {
    /// Its name in the module, and on its lines.
    pub id: String,
    /// What a person calls it.
    pub label: String,
    /// What it's for; may be empty.
    pub description: String,
}

/// The modules in use and what each can log in more detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Talks {
    /// The module.
    pub module: String,
    /// Its name.
    pub name: String,
    /// Its topics.
    pub topics: Vec<Topic>,
}

impl Modules {
    /// The modules that are on, with the topics each can log.
    pub fn log_topics(&self) -> Vec<Talks> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        running
            .iter()
            .map(|(id, m)| Talks {
                module: id.clone(),
                name: m.manifest.name.clone(),
                topics: m
                    .manifest
                    .declares
                    .log_topics
                    .iter()
                    .map(|t| Topic { id: t.id.clone(), label: t.label.clone(), description: t.description.clone() })
                    .collect(),
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, PartialEq, Eq)]
struct Line {
    level: Level,
    topic: Option<String>,
    text: String,
}

/// Takes the first of `names` that is there, as text.
fn take(from: &mut Map<String, Value>, names: &[&str]) -> Option<String> {
    let value = names.iter().find_map(|n| from.remove(*n))?;
    Some(if let Value::String(s) = value { s } else { value.to_string() })
}

fn read(line: &str) -> Line {
    let line = line.trim_end();
    let Some(mut all) = line.starts_with('{').then(|| serde_json::from_str::<Map<String, Value>>(line).ok()).flatten()
    else {
        let level = if line.contains("panicked at") { Level::Error } else { Level::Info };
        return Line { level, topic: None, text: line.chars().take(LONGEST).collect() };
    };
    // Some libraries keep what was logged apart from what is known of the line.
    if let Some(Value::Object(fields)) = all.remove("fields") {
        all.extend(fields);
    }
    let level = match take(&mut all, &["level"]).unwrap_or_default().to_ascii_lowercase().as_str() {
        "trace" | "debug" => Level::Debug,
        "warn" | "warning" => Level::Warn,
        "error" | "fatal" | "panic" => Level::Error,
        _ => Level::Info,
    };
    let topic = take(&mut all, &["topic"]).filter(|t| !t.is_empty());
    let mut text = take(&mut all, &["message", "msg"]).unwrap_or_default();
    // The log has its own time, and knows the module.
    for known in ["timestamp", "time", "ts", "target", "span", "spans"] {
        all.remove(known);
    }
    for (name, value) in all {
        let value = if let Value::String(s) = value { s } else { value.to_string() };
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(&format!("{name}={value}"));
    }
    Line { level, topic, text: text.chars().take(LONGEST).collect() }
}

/// Puts a line of a module's process in the server's log.
pub(crate) fn log(module: &str, process: &str, line: &str) {
    let Line { level, topic, text } = read(line);
    if text.is_empty() {
        return;
    }
    macro_rules! put {
        ($level:ident) => {
            match &topic {
                Some(topic) => tracing::$level!(target: "modules", module, process, topic, "{text}"),
                None => tracing::$level!(target: "modules", module, process, "{text}"),
            }
        };
    }
    match level {
        Level::Debug => put!(debug),
        Level::Info => put!(info),
        Level::Warn => put!(warn),
        Level::Error => put!(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(level: Level, topic: Option<&str>, text: &str) -> Line {
        Line { level, topic: topic.map(Into::into), text: text.into() }
    }

    #[test]
    fn a_modules_lines_keep_their_level_and_topic() {
        assert_eq!(
            read(r#"{"level":"ERROR","message":"the module stopped"}"#),
            line(Level::Error, None, "the module stopped")
        );
        assert_eq!(
            read(
                r#"{"timestamp":"2026-06-10T12:00:00Z","level":"DEBUG","fields":{"message":"a page","topic":"scan","n":3},"target":"m"}"#
            ),
            line(Level::Debug, Some("scan"), "a page n=3")
        );
        assert_eq!(read(r#"{"level":"warning","msg":"slow"}"#), line(Level::Warn, None, "slow"));
        assert_eq!(read("just words\n"), line(Level::Info, None, "just words"));
        assert_eq!(read("{not json"), line(Level::Info, None, "{not json"));
        assert_eq!(read("thread 'main' panicked at src/main.rs:1:1:").level, Level::Error);
        assert_eq!(read(&"é".repeat(LONGEST + 5)).text.chars().count(), LONGEST);
    }
}
