// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules write to the log. A module's process writes lines to its output: JSON, as log libraries write it, with
//! a level and maybe one of the topics its manifest names; or plain text, which is information.

use std::{
    collections::BTreeMap,
    sync::{Arc, PoisonError},
    time::Duration,
};

use serde_json::{Map, Value};
use witty_api::module::{LogTopics, ModuleClient};

use crate::{Inner, Modules, Running, State};

/// How long a process may take to hear which topics are on.
const TELL: Duration = Duration::from_secs(10);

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

    /// Turns the modules' log topics on, by module: what isn't named is off. Processes that run are told at once, and
    /// one that starts later hears it as it starts.
    pub fn set_log_topics(&self, on: BTreeMap<String, Vec<String>>) {
        let before = std::mem::replace(&mut *self.0.topics.write().unwrap_or_else(PoisonError::into_inner), on);
        let running: Vec<(String, Arc<Running>)> = {
            let all = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            all.iter().map(|(id, m)| (id.clone(), m.clone())).collect()
        };
        for (id, m) in running {
            let declared: Vec<String> = m.manifest.declares.log_topics.iter().map(|t| t.id.clone()).collect();
            let on = self.0.topics_on(&id, &declared);
            if on == those_on(before.get(&id), &declared) {
                continue;
            }
            let modules = self.clone();
            self.0.tasks.spawn(async move { modules.tell_topics(&id, &m, on).await });
        }
    }

    async fn tell_topics(&self, id: &str, m: &Arc<Running>, on: Vec<String>) {
        for (name, p) in m.processes.iter().filter(|(_, p)| p.state() == State::Running) {
            let told = async {
                let lease = p.acquire().await?;
                let asked = crate::asked(&self.0, id, m, None, None, name, TELL);
                ModuleClient(lease.client(&asked)?.0.within(TELL)).set_log_topics(&LogTopics { on: on.clone() }).await
            };
            match told.await {
                // One that doesn't take the call hears it when it next starts.
                Ok(()) => {}
                Err(e) if e.code == "WM3001" || e.status == 404 => {}
                Err(e) => tracing::warn!(
                    module = id,
                    process = name,
                    code = e.code,
                    why = e.detail,
                    "a module couldn't be told which log topics are on"
                ),
            }
        }
    }
}

impl Inner {
    /// Which of the topics a module declares are on.
    pub(crate) fn topics_on(&self, module: &str, declared: &[String]) -> Vec<String> {
        those_on(self.topics.read().unwrap_or_else(PoisonError::into_inner).get(module), declared)
    }
}

fn those_on(on: Option<&Vec<String>>, declared: &[String]) -> Vec<String> {
    let is_on = |t: &&String| on.is_some_and(|on| on.iter().any(|o| o.eq_ignore_ascii_case(t)));
    declared.iter().filter(is_on).cloned().collect()
}

/// Whether a line is kept: warnings and errors always, and what is on a topic the module declares only while it is on.
fn kept(level: Level, topic: Option<&str>, declared: &[String], on: &[String]) -> bool {
    matches!(level, Level::Warn | Level::Error)
        || topic.is_none_or(|t| !declared.iter().any(|d| d == t) || on.iter().any(|o| o == t))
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

/// Puts a line of a module's process in the server's log. `declared` are the module's topics, and `on` gives those that
/// are on.
pub(crate) fn log(module: &str, process: &str, line: &str, declared: &[String], on: impl Fn() -> Vec<String>) {
    let Line { level, topic, text } = read(line);
    if text.is_empty() || !kept(level, topic.as_deref(), declared, &on()) {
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

    #[test]
    fn a_topic_is_off_until_it_is_turned_on() {
        let declared = ["scan".to_owned(), "tuner".to_owned()];
        let on = those_on(Some(&vec!["SCAN".into(), "nope".into()]), &declared);
        assert_eq!(on, ["scan"], "only what it declares, by its own name");
        assert!(those_on(None, &declared).is_empty());
        assert!(kept(Level::Info, Some("scan"), &declared, &on) && kept(Level::Debug, Some("scan"), &declared, &on));
        assert!(!kept(Level::Info, Some("tuner"), &declared, &on));
        assert!(kept(Level::Warn, Some("tuner"), &declared, &on), "what goes wrong is always written");
        assert!(kept(Level::Info, None, &declared, &on) && kept(Level::Info, Some("other"), &declared, &on));
    }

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
