// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What one file of the metadata folder says, read and checked (LIB-061, LIB-064). A file is one title's fields as
//! plain JSON, one a line, that anyone can edit in a text editor; a hand-written NFO is read too. Everything treats a
//! file as hostile: a value that leaves here is plain text of a bounded length, a web address, or the name of a file
//! with nothing in its way to anywhere else. Every problem names its line.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::sidecars::xml::{self, Element};
use crate::sidecars::{Problem, Severity, clean, has_errors, size_words};

/// The version of the folder's files.
pub const FORMAT: i64 = 1;
/// A JSON file is read up to this size.
pub const MAX_JSON: u64 = 256 << 10;
/// An NFO is read up to this size.
pub const MAX_NFO: u64 = 1 << 20;
/// A JSON file may nest this deep.
pub const MAX_DEPTH: usize = 8;
/// An XML file may have this many nodes.
pub const MAX_NODES: usize = xml::MAX_NODES;

/// What a file describes: one film or episode, or one show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Target {
    /// A film or an episode.
    Item,
    /// A show.
    Show,
}

impl Target {
    /// "item" or "show".
    pub fn as_str(self) -> &'static str {
        match self {
            Target::Item => "item",
            Target::Show => "show",
        }
    }
    /// The target a word names.
    pub fn parse(s: &str) -> Option<Target> {
        match s {
            "item" => Some(Target::Item),
            "show" => Some(Target::Show),
            _ => None,
        }
    }
}

/// A reference to a picture: a web address, a file beside this one, or nothing, which takes the picture away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Art {
    /// A web address.
    pub url: String,
    /// A plain file name beside the file.
    pub file: String,
}

/// What a file says, cleaned and checked. Fields hold text in the form a title's fields take it: a number as digits,
/// a list joined with "|". Only what the file mentions is there, so a file can be cut down to the one thing it
/// changes. Art is apart because a picture has to be checked and copied, not just written down.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    /// The file, from the folder.
    pub file: String,
    /// "json" or "nfo".
    pub kind: String,
    /// What it describes.
    pub target: Option<Target>,
    /// Which title (0: not said).
    pub id: i64,
    /// What it was exported for, to catch a mix-up.
    pub path: String,
    /// Field to value.
    pub fields: BTreeMap<String, String>,
    /// Pictures by field.
    pub art: BTreeMap<String, Art>,
    /// The line each field is on.
    pub lines: HashMap<String, usize>,
    /// Fields the owner locked.
    pub locked: Vec<String>,
    /// Whether the file has a "locked" line at all.
    pub has_locked: bool,
    /// A service to match to.
    pub provider: String,
    /// Its id.
    pub provider_id: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Line,
    Text,
    List,
    Int,
    Float,
    Art,
}

struct Spec {
    name: &'static str,
    kind: Kind,
    max: usize,
    each: usize,
    lo: f64,
    hi: f64,
    required: bool,
    hint: &'static str,
}

const fn sp(name: &'static str, kind: Kind, max: usize, each: usize) -> Spec {
    Spec { name, kind, max, each, lo: 0.0, hi: 0.0, required: false, hint: "" }
}
const fn num(name: &'static str, kind: Kind, lo: f64, hi: f64, hint: &'static str) -> Spec {
    Spec { name, kind, max: 0, each: 0, lo, hi, required: false, hint }
}

/// The fields a file may set, in the order a file shows them. These are the limits a title's fields have when a
/// person types into them.
static FIELDS: &[Spec] = &[
    Spec { required: true, ..sp("title", Kind::Line, 300, 0) },
    sp("sortTitle", Kind::Line, 300, 0),
    num("year", Kind::Int, 1800.0, 3000.0, "a year such as 2001"),
    sp("overview", Kind::Text, 20000, 0),
    sp("tagline", Kind::Line, 500, 0),
    sp("genres", Kind::List, 30, 60),
    sp("tags", Kind::List, 50, 60),
    sp("contentRating", Kind::Line, 20, 0),
    num("rating", Kind::Float, 0.0, 10.0, "a number from 0 to 10"),
    sp("studios", Kind::List, 12, 120),
    sp("network", Kind::Line, 120, 0),
    sp("status", Kind::Line, 40, 0),
    sp("director", Kind::Line, 300, 0),
    sp("edition", Kind::List, 8, 60),
    sp("aired", Kind::Line, 20, 0),
    num("season", Kind::Int, 0.0, 9999.0, "a season number"),
    num("episode", Kind::Int, 0.0, 99999.0, "an episode number"),
    num("episodeEnd", Kind::Int, 0.0, 99999.0, "an episode number"),
    num("introStart", Kind::Float, 0.0, 86400.0, "a time in seconds"),
    num("introEnd", Kind::Float, 0.0, 86400.0, "a time in seconds"),
    sp("poster", Kind::Art, 0, 0),
    sp("backdrop", Kind::Art, 0, 0),
    sp("banner", Kind::Art, 0, 0),
    sp("logo", Kind::Art, 0, 0),
];

fn spec(name: &str) -> Option<&'static Spec> {
    FIELDS.iter().find(|s| s.name == name)
}

/// Every field name, in a file's order.
pub fn field_names() -> impl Iterator<Item = &'static str> {
    FIELDS.iter().map(|s| s.name)
}

/// Whether a name is a field of a title.
pub fn is_field(name: &str) -> bool {
    spec(name).is_some()
}

/// A stored value as this module would have read it: a value that only differs from it by what cleaning removes hasn't
/// changed.
pub fn clean_field(field: &str, v: &str) -> String {
    let Some(s) = spec(field) else { return v.to_owned() };
    match s.kind {
        Kind::Line => clean::line(v, s.max),
        Kind::Text => clean::text(v, s.max),
        Kind::List => clean::list(&v.split('|').collect::<Vec<_>>(), s.max, s.each).join("|"),
        _ => v.to_owned(),
    }
}

/// A stored value as a file shows it: a number as a number, a list as a list, text cleaned. None for what a file leaves
/// out: a picture that isn't a web address (the server's own, which a file can't name) and times nobody has set.
pub fn value_for(field: &str, stored: &str) -> Option<Value> {
    let s = spec(field)?;
    match s.kind {
        Kind::Line | Kind::Text => Some(Value::String(clean_field(field, stored))),
        Kind::List => Some(Value::Array(
            clean::list(&stored.split('|').collect::<Vec<_>>(), s.max, s.each).into_iter().map(Value::String).collect(),
        )),
        Kind::Int | Kind::Float => {
            if stored.trim().is_empty() {
                return if field == "introStart" || field == "introEnd" { None } else { Some(Value::Null) };
            }
            let Ok(n) = stored.trim().parse::<f64>() else { return Some(Value::Null) };
            if s.kind == Kind::Int {
                Some(Value::from(n as i64))
            } else {
                Some(serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number))
            }
        }
        Kind::Art => clean::url(stored).map(Value::String),
    }
}

/// The services a match can name.
pub const PROVIDERS: &[&str] = &["tmdb", "tvdb", "tvmaze", "anilist", "wikidata", "imdb"];

/// Whether a file can name this service for a match.
pub fn known_provider(p: &str) -> bool {
    PROVIDERS.contains(&p)
}

const CONTROLS: &[&str] = &["wittyMetadata", "target", "id", "path", "locked", "provider", "providerId", "_note"];

/// The id in a file or folder's name: "My Film (2001) [item-123].json".
pub fn id_from_name(name: &str) -> Option<(Target, i64)> {
    let mut best = None;
    let mut rest = name;
    while let Some(i) = rest.find('[') {
        let tail = &rest[i + 1..];
        if let Some(end) = tail.find(']') {
            let inner = &tail[..end];
            if let Some((t, n)) = inner.split_once('-')
                && let (Some(t), true) =
                    (Target::parse(t), !n.is_empty() && n.len() <= 18 && n.bytes().all(|b| b.is_ascii_digit()))
                && let Ok(n) = n.parse::<i64>()
                && n > 0
            {
                best = Some((t, n));
            }
        }
        rest = &rest[i + 1..];
    }
    best
}

fn line_at(data: &[u8], off: usize) -> usize {
    1 + data[..off.min(data.len())].iter().filter(|&&b| b == b'\n').count()
}

/// How deeply a file nests, without trusting anything to parse it.
fn json_depth(b: &[u8]) -> usize {
    let (mut depth, mut most) = (0usize, 0usize);
    let (mut in_string, mut escaped) = (false, false);
    for &c in b {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                in_string = false;
            }
            continue;
        }
        match c {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                most = most.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    most
}

fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len() > 40 || b.len() > 40 {
        return 99;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let c = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = c.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The field someone probably meant.
fn close_name(name: &str) -> Option<&'static str> {
    let low = name.to_lowercase();
    let mut best = None;
    let mut best_d = 3;
    let mut names: Vec<&str> = field_names().collect();
    names.sort_unstable();
    for f in names {
        if f.to_lowercase() == low {
            return Some(f);
        }
        let d = edit_distance(&low, &f.to_lowercase());
        if d < best_d {
            best = Some(f);
            best_d = d;
        }
    }
    best
}

/// Says what a JSON problem means, for someone who has never read JSON.
fn plain_json_error(e: &serde_json::Error) -> String {
    crate::sidecars::json::plain_json_error(e)
}

/// The top-level entries of a JSON object, with the line each is on, without parsing their values.
/// A top-level entry: its name, its line, and its value's bytes.
type Entry<'a> = (String, usize, &'a [u8]);

fn top_level(data: &[u8]) -> Result<Vec<Entry<'_>>, (usize, String)> {
    let mut i = 0;
    let skip_ws = |i: &mut usize| {
        while *i < data.len() && data[*i].is_ascii_whitespace() {
            *i += 1;
        }
    };
    skip_ws(&mut i);
    if data.get(i) != Some(&b'{') {
        return Err((line_at(data, i), "The whole file has to be one { ... } with names and values inside".into()));
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        skip_ws(&mut i);
        match data.get(i) {
            Some(b'}') => return Ok(out),
            Some(b',') => {
                i += 1;
                continue;
            }
            Some(b'"') => {}
            _ => return Err((line_at(data, i), "This line has something that isn't a name".into())),
        }
        let start = i;
        i += 1;
        while i < data.len() && data[i] != b'"' {
            i += if data[i] == b'\\' { 2 } else { 1 };
        }
        i += 1;
        let key: String = serde_json::from_slice(&data[start..i.min(data.len())]).unwrap_or_default();
        let line = line_at(data, i);
        skip_ws(&mut i);
        if data.get(i) != Some(&b':') {
            return Err((line, "A name has to be followed by a :".into()));
        }
        i += 1;
        skip_ws(&mut i);
        let vstart = i;
        let (mut depth, mut in_str) = (0i32, false);
        while i < data.len() {
            let c = data[i];
            if in_str {
                if c == b'\\' {
                    i += 1;
                } else if c == b'"' {
                    in_str = false;
                }
            } else {
                match c {
                    b'"' => in_str = true,
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' if depth > 0 => depth -= 1,
                    b',' | b'}' if depth == 0 => break,
                    _ => {}
                }
            }
            i += 1;
        }
        out.push((key, line, data[vstart..i.min(data.len())].trim_ascii()));
    }
}

struct Sink<'a> {
    name: &'a str,
    ps: Vec<Problem>,
}

impl Sink<'_> {
    fn fail(&mut self, line: usize, field: &str, msg: impl Into<String>) {
        self.ps.push(Problem {
            file: self.name.into(),
            line,
            field: field.into(),
            msg: msg.into(),
            severity: Severity::Error,
        });
    }
    fn warn(&mut self, line: usize, field: &str, msg: impl Into<String>) {
        self.ps.push(Problem {
            file: self.name.into(),
            line,
            field: field.into(),
            msg: msg.into(),
            severity: Severity::Warning,
        });
    }
}

fn new_doc(name: &str, kind: &str) -> Doc {
    Doc { file: name.into(), kind: kind.into(), ..Doc::default() }
}

/// Reads one JSON file of the folder. It always answers what it could read, and every problem with its line. The
/// name gives the id if the file doesn't.
pub fn parse_json(name: &str, data: &[u8]) -> (Doc, Vec<Problem>) {
    let mut s = Sink { name, ps: Vec::new() };
    let mut d = new_doc(name, "json");
    if data.len() as u64 > MAX_JSON {
        s.fail(
            0,
            "",
            format!("This file is too big to be one title's information: the limit is {}", size_words(MAX_JSON)),
        );
        return (d, s.ps);
    }
    if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]) {
        s.fail(1, "", "This file is saved as UTF-16. Save it as UTF-8 in your text editor");
        return (d, s.ps);
    }
    let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(data);
    if let Err(e) = std::str::from_utf8(data) {
        s.fail(
            line_at(data, e.valid_up_to()),
            "",
            "This line has characters that aren't UTF-8. Save the file as UTF-8 in your text editor",
        );
        return (d, s.ps);
    }
    if data.trim_ascii().is_empty() {
        s.fail(1, "", "This file is empty");
        return (d, s.ps);
    }
    if json_depth(data) > MAX_DEPTH {
        s.fail(0, "", "This file has more levels inside each other than a title's information ever needs");
        return (d, s.ps);
    }
    if let Err(e) = serde_json::from_slice::<Value>(data) {
        s.fail(e.line().max(1), "", plain_json_error(&e));
        return (d, s.ps);
    }
    let entries = match top_level(data) {
        Ok(e) => e,
        Err((line, msg)) => {
            s.fail(line, "", msg);
            return (d, s.ps);
        }
    };
    let mut seen = std::collections::HashSet::new();
    for (key, line, raw) in entries {
        if !seen.insert(key.clone()) {
            s.fail(line, &key, format!("\"{key}\" is here twice. Keep only one"));
            continue;
        }
        if seen.len() > 64 {
            s.fail(line, "", "This file has more entries than a title has fields");
            return (d, s.ps);
        }
        let value: Value = serde_json::from_slice(raw).unwrap_or(Value::Null);
        if CONTROLS.contains(&key.as_str()) {
            read_control(&mut d, &key, &value, line, &mut s);
            continue;
        }
        let Some(sp) = spec(&key) else {
            let shown = clean::line(&key, 60);
            let mut msg = format!("\"{shown}\" isn't something this file can set, so it was left out");
            if let Some(near) = close_name(&key) {
                msg.push_str(&format!(". Did you mean \"{near}\"?"));
            }
            s.warn(line, &shown, msg);
            continue;
        };
        d.lines.insert(key.clone(), line);
        read_field(&mut d, sp, &value, line, &mut s);
    }
    finish_doc(&mut d, name, seen.contains("id"), &mut s);
    (d, s.ps)
}

fn read_control(d: &mut Doc, key: &str, v: &Value, line: usize, s: &mut Sink<'_>) {
    match key {
        "wittyMetadata" => match v.as_i64() {
            None => s.fail(line, key, "\"wittyMetadata\" has to be a number. Leave it as it was exported"),
            Some(n) if n > FORMAT => s.fail(line, key, "This file was written by a newer version of WittyMediaServer. Update the server, or export the folder again"),
            _ => {}
        },
        "target" => match v.as_str().and_then(Target::parse) {
            Some(t) => d.target = Some(t),
            None => s.fail(line, key, "\"target\" has to be \"item\" or \"show\". Leave it as it was exported"),
        },
        "id" => match v.as_i64().filter(|n| *n > 0) {
            Some(n) => {
                d.id = n;
                d.lines.insert("id".into(), line);
            }
            None => s.fail(line, key, "\"id\" has to be a whole number. Leave it as it was exported"),
        },
        "path" => match v.as_str() {
            Some(p) => {
                d.path = clean::clip_chars(&clean::text(p, 0).replace('\n', " "), 4096);
                d.lines.insert("path".into(), line);
            }
            None => s.fail(line, key, "\"path\" has to be text in \"quotes\". Leave it as it was exported"),
        },
        "provider" => match v.as_str() {
            None => s.fail(line, key, "\"provider\" has to be text in \"quotes\""),
            Some(p) => {
                let p = p.trim().to_lowercase();
                if !p.is_empty() && !known_provider(&p) {
                    s.warn(line, key, format!("\"{}\" isn't a service this can name, so it was left out. Use tmdb, tvdb, tvmaze, anilist, wikidata or imdb", clean::line(&p, 30)));
                    return;
                }
                d.provider = p;
                d.lines.insert("provider".into(), line);
            }
        },
        "providerId" => {
            let text = match v {
                Value::String(x) => x.clone(),
                Value::Number(n) => n.to_string(),
                _ => {
                    s.fail(line, key, "\"providerId\" has to be text in \"quotes\"");
                    return;
                }
            };
            let t = text.trim();
            if !t.is_empty() && clean::provider_id(t).is_none() {
                s.fail(line, key, "That doesn't look like an id. An id has only letters, digits and - _ . :");
                return;
            }
            d.provider_id = t.to_owned();
            d.lines.insert("providerId".into(), line);
        }
        "locked" => {
            let Some(list) = v.as_array().map(|a| a.iter().map(|x| x.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>()).and_then(|x| x) else {
                s.fail(line, key, "\"locked\" has to be a list of field names, such as [\"title\", \"year\"]");
                return;
            };
            d.has_locked = true;
            d.lines.insert("locked".into(), line);
            for f in list {
                if is_field(&f) {
                    d.locked.push(f);
                } else {
                    s.warn(line, key, format!("\"{}\" isn't a field, so it can't be locked", clean::line(&f, 60)));
                }
            }
        }
        _ => {}
    }
}

fn read_field(d: &mut Doc, sp: &Spec, v: &Value, line: usize, s: &mut Sink<'_>) {
    let key = sp.name;
    let is_null = v.is_null();
    match sp.kind {
        Kind::Line | Kind::Text => {
            let raw = match v {
                Value::String(x) => x.as_str(),
                Value::Null => "",
                _ => {
                    s.fail(line, key, format!("\"{key}\" has to be text in \"quotes\""));
                    return;
                }
            };
            let cleaned = if sp.kind == Kind::Line { clean::line(raw, sp.max) } else { clean::text(raw, sp.max) };
            if raw.replace("\r\n", "\n").trim() != cleaned.trim() && raw.chars().count() <= sp.max {
                s.warn(line, key, format!("HTML or hidden characters were taken out of \"{key}\""));
            }
            if cleaned.is_empty() && sp.required {
                s.fail(line, key, "A title can't be empty");
                return;
            }
            d.fields.insert(key.into(), cleaned);
        }
        Kind::List => {
            let items: Vec<String> = match v {
                Value::Array(a) => match a.iter().map(|x| x.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>() {
                    Some(l) => l,
                    None => {
                        s.fail(
                            line,
                            key,
                            format!("\"{key}\" has to be a list in [square brackets], such as [\"Drama\", \"Comedy\"]"),
                        );
                        return;
                    }
                },
                Value::Null => Vec::new(),
                _ => {
                    s.fail(
                        line,
                        key,
                        format!("\"{key}\" has to be a list in [square brackets], such as [\"Drama\", \"Comedy\"]"),
                    );
                    return;
                }
            };
            if items.iter().any(|x| clean::line(x, sp.each) != x.trim() && x.chars().count() <= sp.each) {
                s.warn(line, key, format!("HTML or hidden characters were taken out of \"{key}\""));
            }
            d.fields.insert(key.into(), clean::list(&items, sp.max, sp.each).join("|"));
        }
        Kind::Int | Kind::Float => {
            if is_null {
                d.fields.insert(key.into(), String::new());
                return;
            }
            let Some(n) = v.as_f64().filter(|n| n.is_finite()) else {
                s.fail(line, key, format!("\"{key}\" has to be {}, with no \"quotes\"", sp.hint));
                return;
            };
            if n < sp.lo || n > sp.hi || (sp.kind == Kind::Int && n != n.trunc()) {
                s.fail(line, key, format!("\"{key}\" has to be {}", sp.hint));
                return;
            }
            d.fields.insert(key.into(), if sp.kind == Kind::Int { (n as i64).to_string() } else { format!("{n}") });
        }
        Kind::Art => {
            let text = match v {
                Value::String(x) => x.as_str(),
                Value::Null => "",
                _ => {
                    s.fail(line, key, format!("\"{key}\" has to be text in \"quotes\": a web address or a file name"));
                    return;
                }
            };
            match parse_art(text) {
                Ok(a) => {
                    d.art.insert(key.into(), a);
                }
                Err(m) => s.fail(line, key, format!("\"{key}\": {m}")),
            }
        }
    }
}

/// Reads a reference to a picture. The error says what's wrong.
pub fn parse_art(s: &str) -> Result<Art, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(Art::default());
    }
    let low = s.to_lowercase();
    if low.contains("://") || low.starts_with("javascript:") || low.starts_with("data:") || low.starts_with("file:") {
        return clean::url(s)
            .map(|url| Art { url, file: String::new() })
            .ok_or_else(|| "only http and https addresses are accepted, with no login in them".into());
    }
    clean::file_name(s)
        .map(|file| Art { url: String::new(), file })
        .ok_or_else(|| "a picture has to be a web address or the plain name of a file in the same folder as this file, with no folders or .. in it".into())
}

fn finish_doc(d: &mut Doc, name: &str, has_id: bool, s: &mut Sink<'_>) {
    let clean_name = name.replace('\\', "/");
    let base = clean_name.rsplit('/').next().unwrap_or("");
    let mut found = id_from_name(base);
    if found.is_none() && (base == "show.json" || base == "tvshow.nfo") {
        let dir = clean_name.rsplit_once('/').map_or("", |(a, _)| a).rsplit('/').next().unwrap_or("");
        found = id_from_name(dir);
    }
    let Some((target, id)) = found else { return };
    if d.id == 0 {
        d.id = id;
    } else if has_id && d.id != id {
        let line = d.lines.get("id").copied().unwrap_or(0);
        s.fail(
            line,
            "id",
            format!("This file's name says it's for {id}, but \"id\" says {}. Leave both as they were exported", d.id),
        );
    }
    match d.target {
        None => d.target = Some(target),
        Some(t) if t != target => {
            let line = d.lines.get("id").copied().unwrap_or(0);
            s.fail(line, "target", "This file's name and \"target\" don't agree on whether it's a movie or a show");
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- NFO

/// Reads a hand-written NFO, in the folder or beside media: `<movie>`, `<tvshow>`, `<episodedetails>` or
/// `<musicvideo>`. Pictures in one may only be web addresses.
pub fn parse_nfo(name: &str, data: &[u8]) -> (Doc, Vec<Problem>) {
    let mut s = Sink { name, ps: Vec::new() };
    let mut d = new_doc(name, "nfo");
    if data.len() as u64 > MAX_NFO {
        s.fail(0, "", format!("This file is too big to be an NFO: the limit is {}", size_words(MAX_NFO)));
        return (d, s.ps);
    }
    let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(data);
    // Many tools leave a web address after the closing tag; that's only noise.
    let data = cut_after_root(data);
    let root = match xml::parse(data) {
        Ok(r) => r,
        Err(e) => {
            s.fail(e.line, "", e.msg);
            return (d, s.ps);
        }
    };
    let is_show = root.name == "tvshow";
    if !matches!(root.name.as_str(), "movie" | "tvshow" | "episodedetails" | "musicvideo") {
        s.fail(1, "", format!("This NFO starts with <{}>. An NFO here has to be a <movie>, <tvshow>, <episodedetails> or <musicvideo>", clean::line(&root.name, 40)));
        return (d, s.ps);
    }
    d.target = Some(if is_show { Target::Show } else { Target::Item });
    let t = |n: &str| root.child_text(n).to_owned();
    let line_field = |s: &mut Sink<'_>, d: &mut Doc, f: &str, v: &str, max: usize| {
        if v.trim().is_empty() {
            return;
        }
        let c = clean::line(v, max);
        if c.is_empty() {
            s.warn(0, f, format!("\"{f}\" had nothing left once HTML and hidden characters were taken out"));
            return;
        }
        if c != v.trim() && v.chars().count() <= max {
            s.warn(0, f, format!("HTML or hidden characters were taken out of \"{f}\""));
        }
        d.fields.insert(f.into(), c);
    };
    line_field(&mut s, &mut d, "title", &t("title"), 300);
    line_field(&mut s, &mut d, "sortTitle", &t("sorttitle"), 300);
    line_field(&mut s, &mut d, "tagline", &t("tagline"), 500);
    line_field(&mut s, &mut d, "contentRating", &t("mpaa"), 20);
    line_field(&mut s, &mut d, "director", &t("director"), 300);
    line_field(&mut s, &mut d, "status", &t("status"), 40);
    let aired = if t("aired").trim().is_empty() { t("premiered") } else { t("aired") };
    line_field(&mut s, &mut d, "aired", &aired, 20);
    let plot = if t("plot").trim().is_empty() { t("outline") } else { t("plot") };
    if !plot.trim().is_empty() {
        d.fields.insert("overview".into(), clean::text(&plot, 20000));
    }
    let genres = clean::list(&root.texts("genre"), 30, 60);
    if !genres.is_empty() {
        d.fields.insert("genres".into(), genres.join("|"));
    }
    let tags = clean::list(&root.texts("tag"), 50, 60);
    if !tags.is_empty() {
        d.fields.insert("tags".into(), tags.join("|"));
    }
    let studios = clean::list(&root.texts("studio"), 12, 120);
    if !studios.is_empty() {
        if is_show {
            d.fields.insert("network".into(), studios[0].clone());
        } else {
            d.fields.insert("studios".into(), studios.join("|"));
        }
    }
    let number = |s: &mut Sink<'_>, d: &mut Doc, f: &str, v: &str| {
        let v = v.trim();
        if v.is_empty() {
            return;
        }
        let Some(sp) = spec(f) else { return };
        match v.parse::<f64>() {
            Ok(n) if n.is_finite() && n >= sp.lo && n <= sp.hi && !(sp.kind == Kind::Int && n != n.trunc()) => {
                d.fields.insert(f.into(), format!("{n}"));
            }
            _ => s.fail(0, f, format!("\"{f}\" has to be {}", sp.hint)),
        }
    };
    let mut year = t("year").trim().to_owned();
    if year.is_empty() && t("premiered").trim().len() >= 4 {
        year = t("premiered").trim().chars().take(4).collect();
    }
    number(&mut s, &mut d, "year", &year);
    number(&mut s, &mut d, "rating", &t("rating"));
    number(&mut s, &mut d, "season", &t("season"));
    number(&mut s, &mut d, "episode", &t("episode"));
    let pic = |s: &mut Sink<'_>, d: &mut Doc, f: &str, list: &[String]| {
        for x in list {
            if x.trim().is_empty() {
                continue;
            }
            if let Some(u) = clean::url(x) {
                d.art.insert(f.into(), Art { url: u, file: String::new() });
                return;
            }
            s.warn(
                0,
                f,
                format!(
                    "A picture in an NFO has to be an http or https address, so \"{}\" was left out",
                    clean::line(x, 80)
                ),
            );
        }
    };
    pic(&mut s, &mut d, "poster", &root.texts("thumb"));
    pic(&mut s, &mut d, "backdrop", &root.child("fanart").map(|f| f.texts("thumb")).unwrap_or_default());
    for u in root.all("uniqueid") {
        let ty = u.attr("type").unwrap_or("").trim().to_lowercase();
        let id = u.text.trim();
        if known_provider(&ty) && clean::provider_id(id).is_some() {
            d.provider = ty;
            d.provider_id = id.to_owned();
            break;
        }
    }
    finish_doc(&mut d, name, false, &mut s);
    (d, s.ps)
}

fn cut_after_root(b: &[u8]) -> &[u8] {
    for root in ["movie", "tvshow", "episodedetails", "musicvideo"] {
        let cut = xml::cut_at_close(b, &format!("</{root}>"), false);
        if cut.len() != b.len() {
            return cut;
        }
    }
    b
}

/// Reads an entry's bytes of either kind. A file that doesn't say what it's for is a problem here and not in the
/// parsers, which also read NFOs beside media that have no id.
pub fn parse_bytes(rel: &str, kind: &str, data: &[u8]) -> (Doc, Vec<Problem>) {
    let (d, mut ps) = if kind == "nfo" { parse_nfo(rel, data) } else { parse_json(rel, data) };
    if !has_errors(&ps) && (d.id == 0 || d.target.is_none()) {
        ps.push(Problem::error(rel, 0, "", "This file doesn't say which title it's for. Its name has to end in [item-123] or [show-22], or it needs \"target\" and \"id\" inside, as an export writes"));
    }
    (d, ps)
}

/// The element helper used by tests elsewhere.
#[allow(dead_code)]
pub(crate) fn root_of(data: &[u8]) -> Option<Element> {
    xml::parse(data).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(name: &str, body: &str) -> (Doc, Vec<Problem>) {
        parse_json(name, body.as_bytes())
    }

    #[test]
    fn a_good_file_reads_with_lines() {
        let (d, ps) = json(
            "Movies/My Film (2001) [item-123].json",
            "{\n  \"wittyMetadata\": 1,\n  \"target\": \"item\",\n  \"id\": 123,\n  \"title\": \"My <b>Film</b>\",\n  \"year\": 2001,\n  \"genres\": [\"Drama\", \"drama\", \"Comedy\"],\n  \"rating\": 7.5,\n  \"poster\": \"poster.jpg\",\n  \"locked\": [\"title\", \"bogus\"],\n  \"provider\": \"TMDB\",\n  \"providerId\": 808\n}\n",
        );
        assert_eq!(d.id, 123);
        assert_eq!(d.target, Some(Target::Item));
        assert_eq!(d.fields["title"], "My Film");
        assert_eq!(
            (d.fields["year"].as_str(), d.fields["genres"].as_str(), d.fields["rating"].as_str()),
            ("2001", "Drama|Comedy", "7.5")
        );
        assert_eq!(d.art["poster"].file, "poster.jpg");
        assert_eq!(d.lines["title"], 5);
        assert_eq!((d.provider.as_str(), d.provider_id.as_str()), ("tmdb", "808"));
        assert!(d.has_locked && d.locked == ["title"]);
        assert_eq!(ps.iter().filter(|p| p.severity == Severity::Warning).count(), 2, "{ps:?}"); // html taken out, bogus lock
        assert!(!has_errors(&ps));
    }

    #[test]
    fn mistakes_name_their_line_in_plain_words() {
        let (_, ps) = json("a [item-1].json", "{\n  \"title\": \"x\"\n  \"year\": 3\n}");
        assert_eq!(ps[0].line, 3);
        assert!(ps[0].msg.contains("comma"), "{}", ps[0].msg);
        let (_, ps) = json("a [item-1].json", "{\n  \"title\": \"x\",\n}");
        assert!(has_errors(&ps));
        let (_, ps) = json(
            "a [item-1].json",
            "{\n \"year\": \"2001\",\n \"titel\": \"x\",\n \"rating\": 11,\n \"title\": \"\"\n}",
        );
        let msgs: Vec<_> = ps.iter().map(|p| (p.line, p.msg.as_str())).collect();
        assert!(msgs.iter().any(|(l, m)| *l == 2 && m.contains("year") && m.contains("no \"quotes\"")), "{msgs:?}");
        assert!(msgs.iter().any(|(l, m)| *l == 3 && m.contains("Did you mean \"title\"")), "{msgs:?}");
        assert!(msgs.iter().any(|(l, m)| *l == 4 && m.contains("0 to 10")), "{msgs:?}");
        assert!(msgs.iter().any(|(l, m)| *l == 5 && m.contains("can't be empty")), "{msgs:?}");
        let (_, ps) = json("a [item-1].json", "{\"title\": \"a\", \"title\": \"b\"}");
        assert!(ps.iter().any(|p| p.msg.contains("twice")));
    }

    #[test]
    fn files_are_checked_before_they_are_believed() {
        assert!(has_errors(&parse_json("a.json", &vec![b' '; (MAX_JSON + 1) as usize]).1));
        assert!(parse_json("a.json", b"\xff\xfe{\0}\0").1[0].msg.contains("UTF-16"));
        assert!(parse_json("a.json", b"{\"title\": \"\xff\"}").1[0].msg.contains("UTF-8"));
        assert!(parse_json("a.json", b"  ").1[0].msg.contains("empty"));
        let deep = format!("{}1{}", "[".repeat(9), "]".repeat(9));
        assert!(parse_json("a.json", format!("{{\"title\": {deep}}}").as_bytes()).1[0].msg.contains("levels"));
        assert!(parse_json("a.json", b"[1]").1[0].msg.contains("one {"));
        // a BOM is allowed
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(b"{\"title\":\"x\"}");
        assert!(!has_errors(&parse_json("a [item-1].json", &bom).1));
    }

    #[test]
    fn the_name_gives_the_id_and_must_agree() {
        let (d, _) = json("Shows/A Show [show-22]/show.json", "{\"title\":\"A\"}");
        assert_eq!((d.target, d.id), (Some(Target::Show), 22));
        let (d, _) = json("x [item-5].json", "{\"id\": 5, \"target\": \"item\"}");
        assert_eq!(d.id, 5);
        let (_, ps) = json("x [item-5].json", "{\"id\": 6}");
        assert!(ps.iter().any(|p| p.msg.contains("name says it's for 5")));
        let (_, ps) = json("x [item-5].json", "{\"target\": \"show\", \"id\": 5}");
        assert!(ps.iter().any(|p| p.field == "target"));
        assert_eq!(id_from_name("A [item-1] B [show-22].json"), Some((Target::Show, 22)));
        assert_eq!(id_from_name("no id.json"), None);
        assert_eq!(id_from_name("x [item-0].json"), None);
        let (_, ps) = parse_bytes("x.json", "json", b"{\"title\":\"a\"}");
        assert!(ps[0].msg.contains("which title"));
    }

    #[test]
    fn pictures_name_a_file_beside_or_a_web_address() {
        assert_eq!(parse_art("https://example.org/p.jpg").unwrap().url, "https://example.org/p.jpg");
        assert_eq!(parse_art("p.jpg").unwrap().file, "p.jpg");
        assert_eq!(parse_art("").unwrap(), Art::default());
        for bad in [
            "../p.jpg",
            "javascript:alert(1)",
            "data:image/png;base64,AA",
            "file:///etc/passwd",
            "ftp://x/y.jpg",
            "sub/p.jpg",
            "C:\\p.jpg",
        ] {
            assert!(parse_art(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_nfo_in_the_folder_reads_too() {
        let (d, ps) = parse_nfo(
            "Shows/A [show-3]/tvshow.nfo",
            b"<tvshow><title>A</title><premiered>2002-02-02</premiered><studio>Net</studio><thumb>https://e.org/p.jpg</thumb><thumb>javascript:x</thumb><uniqueid type=\"tvdb\">99</uniqueid><rating>x</rating></tvshow>\nhttps://trailing",
        );
        assert_eq!((d.target, d.id), (Some(Target::Show), 3));
        assert_eq!(
            (d.fields["year"].as_str(), d.fields["network"].as_str(), d.fields["aired"].as_str()),
            ("2002", "Net", "2002-02-02")
        );
        assert_eq!(d.art["poster"].url, "https://e.org/p.jpg");
        assert_eq!((d.provider.as_str(), d.provider_id.as_str()), ("tvdb", "99"));
        assert!(ps.iter().any(|p| p.field == "rating" && p.severity == Severity::Error));
        let (_, ps) = parse_nfo("x.nfo", b"<!DOCTYPE x [<!ENTITY a \"b\">]><movie/>");
        assert!(ps[0].msg.contains("DOCTYPE"));
        let (_, ps) = parse_nfo("x.nfo", b"<html/>");
        assert!(ps[0].msg.contains("starts with <html>"));
    }

    #[test]
    fn an_nfo_over_a_megabyte_is_refused() {
        assert_eq!((MAX_JSON, MAX_NFO, MAX_DEPTH, MAX_NODES), (256 << 10, 1 << 20, 8, 200_000));
        let (_, ps) = parse_nfo("x.nfo", &vec![b' '; (MAX_NFO + 1) as usize]);
        assert!(ps[0].msg.contains("too big"), "{ps:?}");
    }

    #[test]
    fn values_round_trip_through_the_file_form() {
        assert_eq!(value_for("year", "2001"), Some(Value::from(2001)));
        assert_eq!(value_for("year", ""), Some(Value::Null));
        assert_eq!(value_for("introStart", ""), None);
        assert_eq!(value_for("poster", "cache:up-1.jpg"), None);
        assert_eq!(value_for("poster", "https://e.org/p.jpg"), Some(Value::String("https://e.org/p.jpg".into())));
        assert_eq!(value_for("genres", "A|B"), Some(serde_json::json!(["A", "B"])));
        assert_eq!(clean_field("title", " <i>A</i> "), "A");
        assert_eq!(clean_field("genres", "a|A|b"), "a|b");
        assert!(is_field("overview") && !is_field("locked"));
    }
}
