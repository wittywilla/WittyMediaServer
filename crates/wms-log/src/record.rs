// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One log entry, as it is kept in memory and written as a line of JSON.

use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Map, Value};

use crate::level::Level;

/// One entry of the log.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// When it happened (UTC).
    pub time: Timestamp,
    /// How serious.
    pub level: Level,
    /// The area.
    pub cat: String,
    /// What was said.
    pub msg: String,
    /// The rest of what was recorded, in order.
    pub attrs: Vec<(String, String)>,
    /// The session this belongs to (a game, a watch party, a pairing), if any.
    pub session: Option<String>,
    /// The module that wrote it, if any.
    pub module: Option<String>,
    /// The request that was being handled, if any.
    pub request: Option<String>,
    /// Whether it is an audit record, which no level silences.
    pub audit: bool,
    /// A number that grows with each record kept in memory, so a viewer can ask for "what came after". Zero for a
    /// record read from a file.
    pub seq: u64,
}

impl Record {
    /// A record made now.
    pub fn new(level: Level, cat: &str, msg: impl Into<String>) -> Record {
        Record {
            time: Timestamp::now(),
            level,
            cat: cat.into(),
            msg: msg.into(),
            attrs: Vec::new(),
            session: None,
            module: None,
            request: None,
            audit: false,
            seq: 0,
        }
    }

    /// The value of an attribute.
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// About how many bytes this takes in memory.
    pub fn size(&self) -> usize {
        120 + self.msg.len()
            + self.cat.len()
            + self.request.as_ref().map_or(0, String::len)
            + self.attrs.iter().map(|(k, v)| k.len() + v.len() + 48).sum::<usize>()
    }

    /// The line written to a log file (no line break at the end).
    pub fn to_line(&self) -> String {
        let mut m = Map::new();
        m.insert("time".into(), self.time.to_string().into());
        m.insert("level".into(), self.level.name().into());
        m.insert("cat".into(), self.cat.clone().into());
        m.insert("msg".into(), self.msg.clone().into());
        if let Some(s) = &self.session {
            m.insert("session".into(), s.clone().into());
        }
        if let Some(s) = &self.module {
            m.insert("module".into(), s.clone().into());
        }
        if let Some(s) = &self.request {
            m.insert("request".into(), s.clone().into());
        }
        if self.audit {
            m.insert("audit".into(), true.into());
        }
        for (k, v) in &self.attrs {
            m.entry(k.clone()).or_insert_with(|| v.clone().into());
        }
        Value::Object(m).to_string()
    }

    /// Reads a line written by [`Record::to_line`]. `None` when it isn't one.
    pub fn parse(line: &str) -> Option<Record> {
        let Value::Object(m) = serde_json::from_str::<Value>(line.trim()).ok()? else { return None };
        let text = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
        let time = m.get("time")?.as_str()?.parse::<Timestamp>().ok()?;
        let level = Level::parse(m.get("level")?.as_str()?)
            .or_else(|| (m.get("level")?.as_str()? == "crash").then_some(Level::Crash))?;
        let mut attrs = Vec::new();
        for (k, v) in &m {
            if matches!(k.as_str(), "time" | "level" | "cat" | "msg" | "session" | "module" | "request" | "audit") {
                continue;
            }
            attrs.push((k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_string)));
        }
        Some(Record {
            time,
            level,
            cat: text("cat").unwrap_or_else(|| "server".into()),
            msg: text("msg").unwrap_or_default(),
            attrs,
            session: text("session"),
            module: text("module"),
            request: text("request"),
            audit: m.get("audit").and_then(Value::as_bool).unwrap_or(false),
            seq: 0,
        })
    }

    /// The line shown on a console: time, level, area, message and attributes.
    pub fn to_console(&self) -> String {
        let t = self.time.to_zoned_datetime(TimeZone::UTC);
        let mut s = format!(
            "{:02}:{:02}:{:02} {:<5} {} {}",
            t.hour(),
            t.minute(),
            t.second(),
            self.level.name().to_ascii_uppercase(),
            self.cat,
            self.msg
        );
        for (k, v) in &self.attrs {
            s.push(' ');
            s.push_str(k);
            s.push('=');
            s.push_str(v);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        let mut r = Record::new(Level::Warn, "auth", "locked out");
        r.attrs.push(("user".into(), "ann".into()));
        r.session = Some("game-1".into());
        r.request = Some("req-1".into());
        r.audit = true;
        r.time = Timestamp::new(1_800_000_000, 123_000_000).expect("time");
        let back = Record::parse(&r.to_line()).expect("parse");
        assert_eq!(back, r);
        assert!(Record::parse("not json").is_none());
        assert!(r.to_console().contains("user=ann"));
    }

    #[test]
    fn the_timestamp_text_is_pinned() {
        let mut r = Record::new(Level::Info, "server", "up");
        r.time = Timestamp::new(1_781_000_000, 123_000_000).expect("time");
        assert!(r.to_line().starts_with("{\"time\":\"2026-06-09T10:13:20.123Z\","), "{}", r.to_line());
        r.time = Timestamp::new(1_781_000_000, 0).expect("time");
        assert!(r.to_line().starts_with("{\"time\":\"2026-06-09T10:13:20Z\","), "{}", r.to_line());
        assert_eq!(r.to_console().get(..8), Some("10:13:20"));
    }
}
