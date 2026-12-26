// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Checking a manifest: the schema's table, then what a table can't say (an end before its start, an id used twice, a
//! member that is missing, a reference to nothing).

use std::collections::{BTreeSet, HashSet};

use serde_json::{Map, Value};

use crate::limits::MAX_PROBLEMS;
use crate::schema::{Finding, Step, Walker, Weight, pointer};
use crate::{Error, Format, Problem, names, time};

/// What a check found in a manifest that was not refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Why entries were set aside.
    pub problems: Vec<Problem>,
    /// Unknown keys and words, and other things worth saying.
    pub hints: Vec<Problem>,
    /// The entries set aside, by JSON Pointer. They are kept in the manifest and read by nothing.
    pub set_aside: BTreeSet<String>,
    /// What has to be said where it matters: filters, safety marks or hidden titles that can't be read.
    pub warnings: Vec<String>,
}

impl Report {
    /// Whether the place, or anything it is inside, is set aside.
    pub fn is_aside(&self, place: &str) -> bool {
        self.set_aside.iter().any(|a| place == a || place.strip_prefix(a.as_str()).is_some_and(|r| r.starts_with('/')))
    }
}

/// The entry a finding belongs to: the nearest item of a list, else the field itself. A syllable or a blur box takes
/// its whole line or filter with it, for what is left would say something else.
fn entry_of(at: &[Step]) -> &[Step] {
    let mut end = at.iter().rposition(|s| matches!(s, Step::Index(_))).map(|i| i + 1);
    if let Some(e) = end
        && e >= 2
        && matches!(&at[e - 2], Step::Key(k) if k == "syllables" || k == "areas" || k == "pieces")
    {
        end = at[..e - 2].iter().rposition(|s| matches!(s, Step::Index(_))).map(|i| i + 1).or(end);
    }
    match end {
        Some(e) => &at[..e],
        None => at,
    }
}

struct Deep<'a> {
    members: &'a HashSet<&'a str>,
    ids: HashSet<String>,
    refs: Vec<(Vec<Step>, String)>,
    at: Vec<Step>,
    found: Vec<Finding>,
}

/// The kinds of disc title that are never shown.
pub const HIDDEN_TITLES: [&str; 4] = ["menu", "decoy", "duplicate", "stub"];

/// Fields that name another entry by its id.
const REFS: [&str; 9] = ["picture", "person", "of", "by", "source", "cut", "style", "still", "version"];

impl Deep<'_> {
    fn say(&mut self, weight: Weight, what: impl Into<String>) {
        self.found.push(Finding { at: self.at.clone(), weight, what: what.into() });
    }

    fn object(&mut self, o: &Map<String, Value>) {
        let in_list = matches!(self.at.last(), Some(Step::Index(_)));
        let top = match self.at.first() {
            Some(Step::Key(k)) => k.clone(),
            _ => String::new(),
        };
        let history =
            top == "record" && matches!(self.at.get(1), Some(Step::Key(k)) if k == "removed" || k == "changes");
        if in_list
            && !history
            && let Some(id) = o.get("id").and_then(Value::as_str)
            && !self.ids.insert(id.to_owned())
        {
            self.say(Weight::Wrong, format!("the id \"{id}\" is used twice"));
        }
        // A programme's times are times of day, and one that ends before it starts runs over midnight.
        if top != "station"
            && let (Some(start), Some(end)) =
                (o.get("start").and_then(time::seconds), o.get("end").and_then(time::seconds))
            && end <= start
        {
            self.say(Weight::Wrong, "it ends before it starts");
        }
        for (key, v) in o {
            self.at.push(Step::Key(key.clone()));
            match v.as_str() {
                Some(s) if key == "file" && !self.members.contains(s) => {
                    self.say(Weight::Wrong, format!("\"{s}\" is not in the file"));
                }
                Some(s) if matches!(key.as_str(), "beside" | "vocals" | "instrumental") && !names::valid_beside(s) => {
                    self.say(Weight::Wrong, "has to be the plain name of a file in the same folder");
                }
                // A checksum's `of` says what it was taken of; it names no entry.
                Some(s) if REFS.contains(&key.as_str()) && !history && !(key == "of" && o.contains_key("kind")) => {
                    self.refs.push((self.at.clone(), s.to_owned()));
                }
                _ => {}
            }
            if key == "pieces" && self.at.len() > 1 {
                self.pieces(v);
            }
            // A tool's own data is its own business.
            if !(self.at.len() == 1 && key == "extensions") {
                self.value(v);
            }
            self.at.pop();
        }
    }

    /// A cut's pieces are in order and don't overlap, or a moment would be in two places.
    fn pieces(&mut self, v: &Value) {
        let at = |p: &Value, key: &str| p.get(key).and_then(time::seconds);
        for (i, w) in v.as_array().into_iter().flatten().collect::<Vec<_>>().windows(2).enumerate() {
            if at(w[0], "end").zip(at(w[1], "start")).is_some_and(|(end, next)| next < end) {
                self.at.push(Step::Index(i + 1));
                self.say(Weight::Wrong, "it starts before the piece before it ends");
                self.at.pop();
            }
        }
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Object(o) => self.object(o),
            Value::Array(a) => {
                for (i, v) in a.iter().enumerate() {
                    self.at.push(Step::Index(i));
                    self.value(v);
                    self.at.pop();
                }
            }
            _ => {}
        }
    }
}

fn warnings(manifest: &Map<String, Value>, aside: &BTreeSet<String>) -> Vec<String> {
    let count = |list: &str| {
        aside.iter().filter(|a| a.strip_prefix(list).is_some_and(|r| r.is_empty() || r.starts_with('/'))).count()
    };
    let mut out = Vec::new();
    let mut say = |n: usize, one: &str, many: &str| match n {
        0 => {}
        1 => out.push(format!("One {one} in this file can't be read.")),
        n => out.push(format!("{n} {many} in this file can't be read.")),
    };
    say(count("/filters"), "filter", "filters");
    say(count("/safety"), "safety mark", "safety marks");
    let titles = manifest.get("disc").and_then(|d| d.get("titles")).and_then(Value::as_array);
    let hidden = titles.map_or(0, |titles| {
        titles
            .iter()
            .enumerate()
            .filter(|(i, t)| {
                t.get("kind").and_then(Value::as_str).is_some_and(|k| HIDDEN_TITLES.contains(&k))
                    && aside.contains(&format!("/disc/titles/{i}"))
            })
            .count()
    });
    say(hidden, "hidden title", "hidden titles");
    out
}

/// Checks a manifest. `members` are the names in its archive; none for a bare manifest. A limit refuses the file.
pub fn check(format: &Format, manifest: &Map<String, Value>, members: &HashSet<&str>) -> Result<Report, Error> {
    let schema: Value = serde_json::from_str(format.schema).map_err(|e| Error::one("", format!("the schema: {e}")))?;
    let value = Value::Object(manifest.clone());
    let mut walker = Walker::new(&schema);
    walker.walk(&schema, &value);
    let mut deep = Deep { members, ids: HashSet::new(), refs: Vec::new(), at: Vec::new(), found: Vec::new() };
    deep.object(manifest);
    for (at, id) in std::mem::take(&mut deep.refs) {
        if !deep.ids.contains(&id) {
            deep.found.push(Finding { at, weight: Weight::Hint, what: format!("nothing has the id \"{id}\"") });
        }
    }
    let scope = manifest.get("scope").and_then(Value::as_str);
    if matches!(scope, Some("season" | "show")) && format.name == "wittyinfo" {
        for key in ["cuts", "chapters", "filters", "safety", "disc"] {
            if manifest.contains_key(key) {
                let what = "a season's or show's file holds none of this; it is not used";
                deep.found.push(Finding {
                    at: vec![Step::Key(key.to_owned())],
                    weight: Weight::Hint,
                    what: what.into(),
                });
            }
        }
    }

    let mut report = Report::default();
    let mut refused = Vec::new();
    for f in walker.found.into_iter().chain(deep.found) {
        let problem = Problem { place: pointer(&f.at), what: f.what };
        let list = match f.weight {
            Weight::Limit => &mut refused,
            Weight::Wrong => {
                report.set_aside.insert(pointer(entry_of(&f.at)));
                &mut report.problems
            }
            Weight::Hint => &mut report.hints,
        };
        if list.len() < MAX_PROBLEMS {
            list.push(problem);
        }
    }
    // A manifest that is wrong as a whole (not an entry of it) can't be read at all.
    if report.set_aside.contains("") {
        refused.append(&mut report.problems);
    }
    if !refused.is_empty() {
        return Err(Error(refused));
    }
    report.warnings = warnings(manifest, &report.set_aside);
    Ok(report)
}
