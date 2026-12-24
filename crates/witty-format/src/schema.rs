// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Walks a manifest beside its JSON Schema, which is the table of each format's fields. It knows the keywords our two
//! schemas use, and sorts what it finds: over a limit, a wrong value, or only worth a hint.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use regex_lite::Regex;
use serde_json::{Map, Value};

use crate::limits::MAX_TIME;
use crate::time;

/// One step into a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Key(String),
    Index(usize),
}

/// A JSON Pointer for a way into a document.
pub(crate) fn pointer(at: &[Step]) -> String {
    let mut out = String::new();
    for s in at {
        out.push('/');
        match s {
            Step::Key(k) => out.push_str(&k.replace('~', "~0").replace('/', "~1")),
            Step::Index(i) => out.push_str(&i.to_string()),
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Weight {
    /// A limit: the whole file is refused.
    Limit,
    /// The entry is set aside.
    Wrong,
    /// Kept and reported.
    Hint,
}

#[derive(Debug, Clone)]
pub(crate) struct Finding {
    pub at: Vec<Step>,
    pub weight: Weight,
    pub what: String,
}

fn matches(pattern: &str, s: &str) -> bool {
    static CACHE: Mutex<Option<HashMap<String, Option<Regex>>>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let cache = cache.get_or_insert_default();
    let re = cache.entry(pattern.to_owned()).or_insert_with(|| Regex::new(pattern).ok());
    // A pattern that can't be read accepts nothing; a test reads them all.
    re.as_ref().is_some_and(|re| re.is_match(s))
}

/// Whether every pattern under a schema can be read.
#[cfg(test)]
pub(crate) fn unreadable_patterns(node: &Value, out: &mut Vec<String>) {
    match node {
        Value::Object(o) => {
            if let Some(p) = o.get("pattern").and_then(Value::as_str)
                && Regex::new(p).is_err()
            {
                out.push(p.to_owned());
            }
            o.values().for_each(|v| unreadable_patterns(v, out));
        }
        Value::Array(a) => a.iter().for_each(|v| unreadable_patterns(v, out)),
        _ => {}
    }
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let here = (before + usize::from(ca != b[j])).min(row[j] + 1).min(row[j + 1] + 1);
            before = row[j + 1];
            row[j + 1] = here;
        }
    }
    row[b.len()]
}

/// The known word that a mistyped one is nearest to, if one is near.
pub(crate) fn nearest<'a>(word: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    if word.chars().count() > 40 {
        return None;
    }
    known
        .map(|k| (distance(word, k), k))
        .filter(|(d, k)| *d <= 2 && *d < k.len())
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

fn unknown<'a>(what: &str, word: &str, known: impl Iterator<Item = &'a str>) -> String {
    let shown: String = word.chars().take(60).collect();
    match nearest(word, known) {
        Some(k) => format!("\"{shown}\" is a {what} this version doesn't know; did you mean \"{k}\"?"),
        None => format!("\"{shown}\" is a {what} this version doesn't know; it is kept"),
    }
}

pub(crate) struct Walker<'s> {
    pub root: &'s Value,
    pub at: Vec<Step>,
    pub found: Vec<Finding>,
}

impl<'s> Walker<'s> {
    pub fn new(root: &'s Value) -> Self {
        Walker { root, at: Vec::new(), found: Vec::new() }
    }

    fn say(&mut self, weight: Weight, what: impl Into<String>) {
        // Far more than is ever listed; the rest of a file made to be all wrong changes nothing.
        if self.found.len() < 20_000 || weight == Weight::Limit {
            self.found.push(Finding { at: self.at.clone(), weight, what: what.into() });
        }
    }

    /// Follows `$ref` within the schema.
    pub fn resolve(&self, mut node: &'s Value) -> &'s Value {
        let root: &'s Value = self.root;
        while let Some(to) = node.get("$ref").and_then(Value::as_str) {
            match root.pointer(to.trim_start_matches('#')) {
                Some(n) => node = n,
                None => break,
            }
        }
        node
    }

    pub fn walk(&mut self, node: &'s Value, value: &Value) {
        if node.get("$ref").and_then(Value::as_str) == Some("#/$defs/time") {
            match time::seconds(value) {
                Some(s) if (0.0..=MAX_TIME).contains(&s) => {}
                Some(_) => self.say(Weight::Limit, "a time has to be between 0 and 7 days"),
                None => self.say(Weight::Wrong, "is not a time: use seconds or h:mm:ss"),
            }
            return;
        }
        // Words beside a `$ref` (`x-known`) belong to this place; the rest to what it points at.
        let known = node.get("x-known").and_then(Value::as_array);
        let node = self.resolve(node);
        if let Some(c) = node.get("const") {
            if c != value {
                self.say(Weight::Wrong, format!("has to be {c}"));
            }
            return;
        }
        if let Some(any) = node.get("anyOf").and_then(Value::as_array) {
            let mut limit = None;
            for branch in any {
                let mut try_it = Walker { root: self.root, at: self.at.clone(), found: Vec::new() };
                try_it.walk(branch, value);
                if try_it.found.iter().all(|f| f.weight == Weight::Hint) {
                    self.found.extend(try_it.found);
                    return;
                }
                limit = limit.or_else(|| try_it.found.into_iter().find(|f| f.weight == Weight::Limit));
            }
            match limit {
                Some(f) => self.found.push(f),
                None => self.say(Weight::Wrong, "is the wrong kind of value"),
            }
            return;
        }
        let kind = node.get("type").and_then(Value::as_str);
        let fits = match kind {
            Some("object") => value.is_object(),
            Some("array") => value.is_array(),
            Some("string") => value.is_string(),
            Some("boolean") => value.is_boolean(),
            Some("integer") => value.is_i64() || value.is_u64(),
            Some("number") => value.is_number(),
            _ => true,
        };
        if !fits {
            let want = match kind {
                Some("object") => "a group of fields ({...})",
                Some("array") => "a list",
                Some("string") => "text",
                Some("boolean") => "true or false",
                Some("integer") => "a whole number",
                _ => "a number",
            };
            self.say(Weight::Wrong, format!("has to be {want}"));
            return;
        }
        match value {
            Value::String(s) => self.text(node, s, known),
            Value::Number(n) => {
                let n = n.as_f64().unwrap_or(f64::NAN);
                let low = node.get("minimum").and_then(Value::as_f64);
                let high = node.get("maximum").and_then(Value::as_f64);
                if low.is_some_and(|l| n < l) || high.is_some_and(|h| n > h) {
                    let text = |v: Option<f64>| v.map_or("any".to_owned(), |v| v.to_string());
                    self.say(Weight::Wrong, format!("has to be between {} and {}", text(low), text(high)));
                }
            }
            Value::Array(items) => self.list(node, items),
            Value::Object(o) => self.object(node, o),
            _ => {}
        }
    }

    fn text(&mut self, node: &Value, s: &str, known: Option<&Vec<Value>>) {
        let count = |key: &str| node.get(key).and_then(Value::as_u64).map(|n| n as usize);
        if let Some(max) = count("maxLength")
            && s.chars().nth(max).is_some()
        {
            self.say(Weight::Limit, format!("is longer than {max} characters"));
            return;
        }
        if count("minLength").is_some_and(|min| s.chars().count() < min) {
            self.say(Weight::Wrong, "is empty");
            return;
        }
        if let Some(p) = node.get("pattern").and_then(Value::as_str)
            && !matches(p, s)
        {
            self.say(Weight::Wrong, "is not written the way this field needs");
            return;
        }
        if let Some(known) = known.filter(|k| !k.is_empty())
            && !s.starts_with("x-")
            && !known.iter().any(|k| k.as_str() == Some(s))
        {
            self.say(Weight::Hint, unknown("word", s, known.iter().filter_map(Value::as_str)));
        }
    }

    fn list(&mut self, node: &'s Value, items: &[Value]) {
        if let Some(max) = node.get("maxItems").and_then(Value::as_u64)
            && items.len() as u64 > max
        {
            self.say(Weight::Limit, format!("has more than {max} entries"));
            return;
        }
        if node.get("minItems").and_then(Value::as_u64).is_some_and(|min| (items.len() as u64) < min) {
            self.say(Weight::Wrong, "has too few entries");
        }
        let Some(item) = node.get("items") else { return };
        for (i, v) in items.iter().enumerate() {
            self.at.push(Step::Index(i));
            self.walk(item, v);
            self.at.pop();
        }
    }

    fn object(&mut self, node: &'s Value, o: &Map<String, Value>) {
        if let Some(max) = node.get("maxProperties").and_then(Value::as_u64)
            && o.len() as u64 > max
        {
            self.say(Weight::Limit, format!("has more than {max} fields"));
            return;
        }
        let properties = node.get("properties").and_then(Value::as_object);
        // A field that is null is the same as one left out.
        for need in node.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if o.get(need).is_none_or(Value::is_null) {
                self.say(Weight::Wrong, format!("\"{need}\" is missing"));
            }
        }
        for (key, v) in o {
            if v.is_null() {
                continue;
            }
            self.at.push(Step::Key(key.clone()));
            if let Some(names) = node.get("propertyNames") {
                let mut name = Walker { root: self.root, at: self.at.clone(), found: Vec::new() };
                name.walk(names, &Value::String(key.clone()));
                self.found.extend(name.found);
            }
            if let Some(field) = properties.and_then(|p| p.get(key)) {
                self.walk(field, v);
            } else if let Some(other) = node.get("additionalProperties").filter(|a| a.is_object()) {
                self.walk(other, v);
            } else if let Some(p) = properties
                && !key.starts_with("x-")
            {
                self.say(Weight::Hint, unknown("field", key, p.keys().map(String::as_str)));
            }
            self.at.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_of_the_schemas_can_be_read() {
        for format in crate::FORMATS {
            let schema: Value = serde_json::from_str(format.schema).expect("a schema that is JSON");
            let mut bad = Vec::new();
            unreadable_patterns(&schema, &mut bad);
            assert!(bad.is_empty(), "{}: {bad:?}", format.name);
        }
    }
}
