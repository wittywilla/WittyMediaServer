// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The whole check of a `.wittyinfo` or `.wittyaudio` manifest (LIB-057): every field's kind, size and range, every id,
//! every name that points at another member of the archive, the language tags and the music details. It reads the
//! manifest as JSON, so a field this version doesn't know is never an error, and says every problem with where it is
//! (a JSON path such as `segments[2].end`), up to a hundred of them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use super::wittyinfo::parse_clock;
use super::wittyinfo_edit::{ARTWORK_ROLES, MAX_PICTURES_PER_ROLE, valid_member_name};

const MAX_LIST_ITEMS: usize = 50;
const MAX_SHORT: usize = 200;
const MAX_LONG: usize = 20_000;
const MAX_TIME: f64 = 7.0 * 24.0 * 3600.0;
const MAX_SCENES: usize = 1000;
const MAX_FILTERS: usize = 5000;
const MAX_SEGMENTS: usize = 1000;
const MAX_TRANSLATIONS: usize = 200;
const MAX_LYRIC_LINES: usize = 5000;
const MAX_LYRIC_WORDS: usize = 200;

/// The segment types.
pub const SEGMENT_TYPES: [&str; 7] = ["intro", "recap", "credits", "preview", "postcredits", "commercial", "custom"];
const ACTIONS: [&str; 3] = ["button", "auto", "mark"];
const FILTER_CATEGORIES: [&str; 9] =
    ["violence", "language", "nudity", "sex", "drugs", "frightening", "flashing", "discrimination", "other"];
const FILTER_ACTIONS: [&str; 3] = ["skip", "mute", "warn"];
const EPISODE_KINDS: [&str; 4] = ["canon", "filler", "mixed", "recap"];
const AUDIO_ROLES: [&str; 2] = ["back", "artist"];

/// One thing wrong with a file: where, and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// A JSON path, or an archive member.
    pub at: String,
    /// What is wrong.
    pub what: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.at.is_empty() { write!(f, "{}", self.what) } else { write!(f, "{}: {}", self.at, self.what) }
    }
}

/// The scopes each format has.
pub fn scopes_of(format: &str) -> &'static [&'static str] {
    if format == "wittyaudio" { &["song", "album", "artist"] } else { &["item", "season", "show"] }
}

struct Check<'a> {
    problems: Vec<Problem>,
    has: &'a dyn Fn(&str) -> bool,
    ids: BTreeSet<String>,
}

impl Check<'_> {
    fn bad(&mut self, at: impl Into<String>, what: impl Into<String>) {
        if self.problems.len() < 100 {
            self.problems.push(Problem { at: at.into(), what: what.into() });
        }
    }

    fn text(&mut self, at: &str, s: &str, max: usize) {
        if s.chars().count() > max {
            self.bad(at, format!("longer than {max} characters"));
        }
        if s.chars().any(|c| (c < ' ' && c != '\n' && c != '\t') || c == '\u{7f}') {
            self.bad(at, "holds control characters");
        }
    }

    /// A text field: absent is fine, another kind of value is not.
    fn str_field(&mut self, at: &str, m: &Map<String, Value>, key: &str, max: usize) -> Option<String> {
        match m.get(key) {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => {
                self.text(&format!("{at}{key}"), s, max);
                Some(s.clone())
            }
            Some(_) => {
                self.bad(format!("{at}{key}"), "has to be text");
                None
            }
        }
    }

    fn list(&mut self, at: &str, v: Option<&Value>, max: usize) {
        let Some(v) = v else { return };
        let Value::Array(a) = v else {
            self.bad(at, "has to be a list");
            return;
        };
        if a.len() > MAX_LIST_ITEMS {
            self.bad(at, format!("more than {MAX_LIST_ITEMS} entries"));
        }
        for (i, s) in a.iter().enumerate() {
            match s {
                Value::String(s) => self.text(&format!("{at}[{i}]"), s, max),
                _ => self.bad(format!("{at}[{i}]"), "has to be text"),
            }
        }
    }

    /// A time field; the value if it is one.
    fn time(&mut self, at: &str, v: Option<&Value>) -> Option<f64> {
        let v = v?;
        let t = match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => parse_clock(s),
            _ => None,
        };
        match t {
            Some(t) if t.is_finite() && (0.0..=MAX_TIME).contains(&t) => Some(t),
            Some(_) => {
                self.bad(at, "a time has to be between 0 and 7 days");
                None
            }
            None => {
                self.bad(at, "a time has to be a number of seconds");
                None
            }
        }
    }

    fn one_of(&mut self, at: &str, v: &str, allowed: &[&str]) {
        if !allowed.contains(&v) {
            self.bad(at, format!("{v:?} is not one of {}", allowed.join(", ")));
        }
    }

    fn member(&mut self, at: &str, name: &str, prefix: &str) {
        if name.is_empty() {
            return;
        }
        if name.contains(':') || name.starts_with('/') || name.contains('\\') || !valid_member_name(name) {
            self.bad(at, format!("has to name a file inside the .wittyinfo, such as {prefix}poster.jpg"));
        } else if !name.to_ascii_lowercase().starts_with(prefix) {
            self.bad(at, format!("has to be in the {} folder of the .wittyinfo", prefix.trim_end_matches('/')));
        } else if !(self.has)(name) {
            self.bad(at, format!("names {name}, which isn't in the .wittyinfo"));
        }
    }

    fn id(&mut self, at: &str, m: &Map<String, Value>) {
        let Some(Value::String(id)) = m.get("id") else { return };
        if id.is_empty() {
            return;
        }
        if id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-')) {
            self.bad(format!("{at}.id"), "an id is up to 64 letters, digits and _ . : -");
        } else if !self.ids.insert(id.clone()) {
            self.bad(format!("{at}.id"), format!("the id {id:?} is used twice"));
        }
    }

    fn lang(&mut self, at: &str, v: &str) {
        if !v.is_empty() && !language_tag(v) {
            self.bad(at, format!("{v:?} is not a language code (use one such as en, deu, pt-BR or zh-Hant)"));
        }
    }

    /// The members of a list that have to be objects.
    fn objects<'v>(&mut self, at: &str, v: Option<&'v Value>, max: usize) -> Vec<&'v Map<String, Value>> {
        let Some(v) = v else { return Vec::new() };
        let Value::Array(a) = v else {
            self.bad(at, "has to be a list");
            return Vec::new();
        };
        if a.len() > max {
            self.bad(at, format!("more than {max} entries"));
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, x) in a.iter().enumerate() {
            match x {
                Value::Object(o) => out.push(o),
                _ => self.bad(format!("{at}[{i}]"), "has to be an object"),
            }
        }
        out
    }
}

/// Whether a language tag is one that can be read: two or three letters, then subtags of two to eight.
pub fn language_tag(s: &str) -> bool {
    if s.len() > 35 || s.is_empty() {
        return false;
    }
    let mut parts = s.split(['-', '_']);
    let first = parts.next().unwrap_or("");
    (2..=3).contains(&first.len())
        && first.chars().all(|c| c.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Whether a text is a date and time as RFC 3339 writes one.
fn rfc3339(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    if b.len() < 20
        || !(digits(0..4) && digits(5..7) && digits(8..10) && digits(11..13) && digits(14..16) && digits(17..19))
    {
        return false;
    }
    if !(b[4] == b'-' && b[7] == b'-' && matches!(b[10], b'T' | b't' | b' ') && b[13] == b':' && b[16] == b':') {
        return false;
    }
    let (month, day, hour, min, sec) = (
        s[5..7].parse::<u32>().unwrap_or(0),
        s[8..10].parse::<u32>().unwrap_or(0),
        s[11..13].parse::<u32>().unwrap_or(99),
        s[14..16].parse::<u32>().unwrap_or(99),
        s[17..19].parse::<u32>().unwrap_or(99),
    );
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return false;
    }
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let n = frac.chars().take_while(char::is_ascii_digit).count();
        if n == 0 {
            return false;
        }
        rest = &frac[n..];
    }
    match rest {
        "Z" | "z" => true,
        z => {
            let zb = z.as_bytes();
            zb.len() == 6
                && matches!(zb[0], b'+' | b'-')
                && zb[3] == b':'
                && z[1..3].chars().all(|c| c.is_ascii_digit())
                && z[4..6].chars().all(|c| c.is_ascii_digit())
        }
    }
}

/// Every problem in a manifest, given the other members of its archive.
pub fn check(manifest: &Map<String, Value>, files: &BTreeMap<String, Vec<u8>>) -> Vec<Problem> {
    check_names(manifest, &|n| files.contains_key(n))
}

/// Every problem in a manifest, given a way to ask whether the archive holds a member.
pub fn check_names(manifest: &Map<String, Value>, has: &dyn Fn(&str) -> bool) -> Vec<Problem> {
    let mut c = Check { problems: Vec::new(), has, ids: BTreeSet::new() };
    let m = manifest;
    let format = m.get("format").and_then(Value::as_str).unwrap_or("").to_owned();
    if format != "wittyinfo" && format != "wittyaudio" {
        c.bad("format", "has to be \"wittyinfo\" (or \"wittyaudio\" for music)");
    }
    match m.get("version").and_then(Value::as_u64) {
        Some(v) if v >= 1 => {}
        _ => c.bad("version", "has to be 1 or more"),
    }
    let audio = format == "wittyaudio";
    let scope = m
        .get("scope")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(if audio { "song" } else { "item" })
        .to_owned();
    c.one_of("scope", &scope, scopes_of(&format));
    let single = scope == "item" || scope == "song";
    if scope == "season" && m.get("season").and_then(Value::as_u64).is_none_or(|n| n > 9999) {
        c.bad("season", "a season file says which season it is for");
    }
    if !single {
        for key in ["scenes", "filters"] {
            if m.get(key).and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
                let what = if key == "scenes" { "scenes" } else { "content filters" };
                c.bad(key, format!("{what} belong to one video, not to a {scope}"));
            }
        }
        if m.contains_key("identity") {
            c.bad("identity", "only a file for one video says which video it is");
        }
    }
    if let Some(Value::Object(id)) = m.get("identity") {
        let d = c.time("identity.durationSec", id.get("durationSec"));
        if id.get("durationSec").is_none() || d.is_some_and(|d| d <= 0.0) {
            c.bad("identity.durationSec", "has to be the video's length");
        }
        if let Some(t) = id.get("toleranceSec")
            && !t.as_f64().is_some_and(|t| (0.0..=600.0).contains(&t))
        {
            c.bad("identity.toleranceSec", "has to be between 0 and 600 seconds");
        }
        c.str_field("identity.", id, "fileName", 255);
        c.str_field("identity.", id, "edition", MAX_SHORT);
        if id.get("fileSize").is_some_and(|v| v.as_i64().is_none_or(|n| n < 0)) {
            c.bad("identity.fileSize", "can't be negative");
        }
        if let Some(Value::Object(fp)) = id.get("fingerprint") {
            c.str_field("identity.fingerprint.", fp, "kind", 64);
            c.str_field("identity.fingerprint.", fp, "value", 512);
        }
    } else if m.get("identity").is_some_and(|v| !v.is_null()) {
        c.bad("identity", "has to be an object");
    }
    if let Some(Value::Object(a)) = m.get("authorship") {
        c.str_field("authorship.", a, "author", MAX_SHORT);
        c.str_field("authorship.", a, "license", 64);
        c.str_field("authorship.", a, "source", 2000);
        for key in ["created", "updated"] {
            if let Some(v) = c.str_field("authorship.", a, key, 64)
                && !v.is_empty()
                && !rfc3339(&v)
            {
                c.bad(format!("authorship.{key}"), "has to be a date and time such as 2026-11-18T20:15:00Z");
            }
        }
        if let Some(Value::Object(t)) = a.get("tool") {
            c.str_field("authorship.tool.", t, "name", MAX_SHORT);
            c.str_field("authorship.tool.", t, "version", 64);
        }
    }
    for (i, s) in c.objects("segments", m.get("segments"), MAX_SEGMENTS).into_iter().enumerate() {
        let w = format!("segments[{i}]");
        c.id(&w, s);
        match s.get("type").and_then(Value::as_str) {
            Some(t) => c.one_of(&format!("{w}.type"), t, &SEGMENT_TYPES),
            None => c.bad(format!("{w}.type"), format!("has to be one of {}", SEGMENT_TYPES.join(", "))),
        }
        if let Some(a) = s.get("action").and_then(Value::as_str).filter(|a| !a.is_empty()) {
            c.one_of(&format!("{w}.action"), a, &ACTIONS);
        }
        let start = c.time(&format!("{w}.start"), s.get("start"));
        if s.get("start").is_none() {
            c.bad(format!("{w}.start"), "a time has to be a number of seconds");
        }
        if let (Some(end), Some(start)) = (c.time(&format!("{w}.end"), s.get("end").filter(|v| !v.is_null())), start)
            && end <= start
        {
            c.bad(format!("{w}.end"), "has to come after the start");
        }
        c.str_field(&format!("{w}."), s, "label", MAX_SHORT);
        c.str_field(&format!("{w}."), s, "note", 2000);
    }
    if let Some(Value::Array(a)) = m.get("absent") {
        for (i, t) in a.iter().enumerate() {
            c.one_of(&format!("absent[{i}]"), t.as_str().unwrap_or(""), &SEGMENT_TYPES);
        }
    }
    for (i, s) in c.objects("scenes", m.get("scenes"), MAX_SCENES).into_iter().enumerate() {
        let w = format!("scenes[{i}]");
        c.id(&w, s);
        c.time(&format!("{w}.start"), s.get("start"));
        c.time(&format!("{w}.thumbnailAt"), s.get("thumbnailAt").filter(|v| !v.is_null()));
        c.str_field(&format!("{w}."), s, "title", MAX_SHORT);
        c.str_field(&format!("{w}."), s, "description", 2000);
        if let Some(Value::String(img)) = s.get("image") {
            c.member(&format!("{w}.image"), img, "images/");
        }
    }
    for (i, f) in c.objects("filters", m.get("filters"), MAX_FILTERS).into_iter().enumerate() {
        let w = format!("filters[{i}]");
        c.id(&w, f);
        c.one_of(&format!("{w}.category"), f.get("category").and_then(Value::as_str).unwrap_or(""), &FILTER_CATEGORIES);
        if f.get("severity").is_some_and(|v| !v.as_i64().is_some_and(|n| (0..=3).contains(&n))) {
            c.bad(format!("{w}.severity"), "has to be 1 (mild), 2 (moderate) or 3 (strong)");
        }
        if let Some(a) = f.get("action").and_then(Value::as_str).filter(|a| !a.is_empty()) {
            c.one_of(&format!("{w}.action"), a, &FILTER_ACTIONS);
        }
        let start = c.time(&format!("{w}.start"), f.get("start"));
        let end = c.time(&format!("{w}.end"), f.get("end"));
        if let (Some(s), Some(e)) = (start, end)
            && e <= s
        {
            c.bad(format!("{w}.end"), "has to come after the start");
        }
        c.str_field(&format!("{w}."), f, "label", MAX_SHORT);
    }
    if let Some(Value::Object(md)) = m.get("metadata") {
        check_metadata(&mut c, "metadata.", md, true);
    }
    if let Some(Value::Object(art)) = m.get("artwork") {
        for (role, v) in art {
            let at = format!("artwork.{role}");
            let known = ARTWORK_ROLES.contains(&role.as_str()) || (audio && AUDIO_ROLES.contains(&role.as_str()));
            if !known {
                c.one_of(&at, role, &ARTWORK_ROLES);
            }
            let names: Vec<&str> = match v {
                Value::String(s) => vec![s.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => {
                    c.bad(&at, "names no picture");
                    continue;
                }
            };
            if names.is_empty() {
                c.bad(&at, "names no picture");
            }
            if names.len() > MAX_PICTURES_PER_ROLE {
                c.bad(&at, format!("has {} pictures; {MAX_PICTURES_PER_ROLE} at most", names.len()));
            }
            let mut seen = BTreeSet::new();
            for (i, name) in names.iter().enumerate() {
                let place = if names.len() > 1 { format!("{at}[{i}]") } else { at.clone() };
                if !seen.insert(*name) {
                    c.bad(&place, format!("names {name:?} twice"));
                }
                c.member(&place, name, "images/");
            }
        }
    }
    if let Some(Value::Object(p)) = m.get("playback") {
        c.time("playback.startAt", p.get("startAt").filter(|v| !v.is_null()));
        for key in ["audioLanguage", "subtitleLanguage"] {
            if let Some(v) = c.str_field("playback.", p, key, 35) {
                c.lang(&format!("playback.{key}"), &v);
            }
        }
        if let Some(mode) = p.get("subtitleMode").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            c.one_of("playback.subtitleMode", mode, &["off", "forced", "always"]);
        }
        if p.get("volumeDb").is_some_and(|v| !v.as_f64().is_some_and(|d| (-30.0..=30.0).contains(&d))) {
            c.bad("playback.volumeDb", "has to be between -30 and 30");
        }
        if let Some(r) = p.get("aspectRatio").and_then(Value::as_str).filter(|s| !s.is_empty())
            && !aspect_ratio(r)
        {
            c.bad("playback.aspectRatio", "has to be written as 16:9 or 2.39:1");
        }
    }
    let subs = c.objects("subtitles", m.get("subtitles"), 100);
    for (i, s) in subs.into_iter().enumerate() {
        let w = format!("subtitles[{i}]");
        if let Some(Value::String(file)) = s.get("file") {
            c.member(&format!("{w}.file"), file, "subtitles/");
        }
        if let Some(l) = c.str_field(&format!("{w}."), s, "language", 35) {
            c.lang(&format!("{w}.language"), &l);
        }
        c.str_field(&format!("{w}."), s, "title", MAX_SHORT);
    }
    if let Some(Value::String(n)) = m.get("notes") {
        c.text("notes", n, MAX_LONG);
    }
    check_languages(&mut c, m);
    if audio {
        if let Some(Value::Object(a)) = m.get("audio") {
            check_audio(&mut c, a);
        }
    } else if m.get("audio").is_some_and(|v| !v.is_null()) {
        c.bad("audio", "music details belong in a .wittyaudio");
    }
    if m.get("extensions").and_then(Value::as_object).is_some_and(|e| e.len() > 100) {
        c.bad("extensions", "more than 100 extensions");
    }
    c.problems
}

fn aspect_ratio(s: &str) -> bool {
    let part = |p: &str| {
        let (whole, frac) = p.split_once('.').map_or((p, None), |(w, f)| (w, Some(f)));
        (1..=2).contains(&whole.len())
            && whole.chars().all(|c| c.is_ascii_digit())
            && frac.is_none_or(|f| (1..=3).contains(&f.len()) && f.chars().all(|c| c.is_ascii_digit()))
    };
    s.split_once(':').is_some_and(|(a, b)| part(a) && part(b))
}

fn check_metadata(c: &mut Check<'_>, at: &str, m: &Map<String, Value>, whole: bool) {
    for key in ["title", "originalTitle", "sortTitle", "edition", "tagline", "contentRating", "collection"] {
        c.str_field(at, m, key, MAX_SHORT);
    }
    c.str_field(at, m, "overview", MAX_LONG);
    if !whole {
        for key in ["genres", "tags", "trivia"] {
            c.list(&format!("{at}{key}"), m.get(key), if key == "trivia" { 2000 } else { 64 });
        }
        return;
    }
    if m.get("year").is_some_and(|v| !v.as_i64().is_some_and(|y| (1800..=3000).contains(&y))) {
        c.bad(format!("{at}year"), "has to be a year");
    }
    if let Some(d) = c.str_field(at, m, "releaseDate", 10)
        && !d.is_empty()
        && !(d.len() == 10 && rfc3339(&format!("{d}T00:00:00Z")))
    {
        c.bad(format!("{at}releaseDate"), "has to be a date such as 2023-05-19");
    }
    if let Some(k) = m.get("episodeKind").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        c.one_of(&format!("{at}episodeKind"), k, &EPISODE_KINDS);
    }
    for (key, max) in
        [("genres", 64), ("tags", 64), ("studios", MAX_SHORT), ("countries", 64), ("languages", 64), ("trivia", 2000)]
    {
        c.list(&format!("{at}{key}"), m.get(key), max);
    }
    if let Some(Value::Array(l)) = m.get("languages") {
        for (i, v) in l.iter().enumerate() {
            if let Some(s) = v.as_str() {
                c.lang(&format!("{at}languages[{i}]"), s);
            }
        }
    }
    if let Some(Value::Object(ids)) = m.get("externalIds") {
        if ids.len() > MAX_LIST_ITEMS {
            c.bad(format!("{at}externalIds"), format!("more than {MAX_LIST_ITEMS} ids"));
        }
        for (k, v) in ids {
            if k.is_empty()
                || k.len() > 64
                || !k.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | ':' | '-'))
            {
                c.bad(format!("{at}externalIds"), format!("{k:?} isn't a plain name"));
            }
            match v {
                Value::String(s) => c.text(&format!("{at}externalIds.{k}"), s, 128),
                _ => c.bad(format!("{at}externalIds.{k}"), "has to be text"),
            }
        }
    }
}

fn check_languages(c: &mut Check<'_>, m: &Map<String, Value>) {
    if let Some(Value::String(l)) = m.get("language") {
        c.lang("language", l);
    }
    let Some(tr) = m.get("translations") else { return };
    let Value::Object(tr) = tr else {
        c.bad("translations", "has to be an object");
        return;
    };
    if tr.len() > MAX_TRANSLATIONS {
        c.bad("translations", format!("more than {MAX_TRANSLATIONS} languages"));
    }
    let ids = |key: &str| -> BTreeSet<String> {
        m.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.get("id").and_then(Value::as_str)).map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let (segs, scenes, filters) = (ids("segments"), ids("scenes"), ids("filters"));
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in tr {
        let w = format!("translations.{k}");
        if !language_tag(k) {
            c.bad(&w, format!("{k:?} is not a language code"));
            continue;
        }
        let canon = k.replace('_', "-").to_ascii_lowercase();
        if let Some(other) = seen.insert(canon, k.clone()) {
            c.bad(&w, format!("the same language as {other}"));
        }
        let Value::Object(t) = v else { continue };
        for (kind, known) in [("segments", &segs), ("scenes", &scenes), ("filters", &filters)] {
            let Some(Value::Object(parts)) = t.get(kind) else { continue };
            for (id, p) in parts {
                let pw = format!("{w}.{kind}.{id}");
                if !known.contains(id) {
                    c.bad(&pw, format!("names a {} that isn't in the file", kind.trim_end_matches('s')));
                }
                if let Value::Object(p) = p {
                    for (key, max) in
                        [("label", MAX_SHORT), ("title", MAX_SHORT), ("note", 2000), ("description", 2000)]
                    {
                        c.str_field(&format!("{pw}."), p, key, max);
                    }
                }
            }
        }
        if let Some(Value::Object(md)) = t.get("metadata") {
            check_metadata(c, &format!("{w}.metadata."), md, false);
        }
        if let Some(Value::String(n)) = t.get("notes") {
            c.text(&format!("{w}.notes"), n, MAX_LONG);
        }
        if let Some(Value::Object(l)) = t.get("lyrics") {
            check_lyrics(c, &format!("{w}.lyrics"), l);
        }
    }
}

fn check_audio(c: &mut Check<'_>, a: &Map<String, Value>) {
    for key in ["artists", "composers", "lyricists"] {
        c.list(&format!("audio.{key}"), a.get(key), MAX_SHORT);
    }
    c.list("audio.moods", a.get("moods"), 64);
    for key in ["album", "albumArtist", "label", "barcode"] {
        c.str_field("audio.", a, key, MAX_SHORT);
    }
    c.str_field("audio.", a, "biography", MAX_LONG);
    if let Some(isrc) = c.str_field("audio.", a, "isrc", 20)
        && !isrc.is_empty()
        && !isrc_ok(&isrc)
    {
        c.bad("audio.isrc", "has to be an ISRC such as GB-AAA-26-00001");
    }
    if let Some(k) = c.str_field("audio.", a, "key", 20)
        && !k.is_empty()
        && !key_ok(&k)
    {
        c.bad("audio.key", "has to be a key such as A minor or F#m");
    }
    for key in ["track", "trackTotal", "disc", "discTotal"] {
        if a.get(key).is_some_and(|v| !v.as_i64().is_some_and(|n| (0..=9999).contains(&n))) {
            c.bad(format!("audio.{key}"), "has to be between 0 and 9999");
        }
    }
    if a.get("bpm").is_some_and(|v| !v.as_f64().is_some_and(|b| b > 0.0 && b <= 1000.0)) {
        c.bad("audio.bpm", "has to be between 0 and 1000");
    }
    let ts = c.time("audio.trimStart", a.get("trimStart"));
    let te = c.time("audio.trimEnd", a.get("trimEnd"));
    c.time("audio.fadeIn", a.get("fadeIn"));
    c.time("audio.fadeOut", a.get("fadeOut"));
    if let (Some(s), Some(e)) = (ts, te)
        && e <= s
    {
        c.bad("audio.trimEnd", "has to come after the trim's start");
    }
    if let Some(Value::Object(g)) = a.get("loudness") {
        for key in ["trackGain", "albumGain"] {
            if g.get(key).is_some_and(|v| !v.as_f64().is_some_and(|x| (-60.0..=60.0).contains(&x))) {
                c.bad(format!("audio.loudness.{key}"), "has to be between -60 and 60 dB");
            }
        }
        for key in ["trackPeak", "albumPeak"] {
            if g.get(key).is_some_and(|v| !v.as_f64().is_some_and(|x| (0.0..=10.0).contains(&x))) {
                c.bad(format!("audio.loudness.{key}"), "has to be between 0 and 10");
            }
        }
    }
    if let Some(Value::Object(l)) = a.get("lyrics") {
        check_lyrics(c, "audio.lyrics", l);
    }
}

fn isrc_ok(s: &str) -> bool {
    let t: String = s.chars().filter(|c| *c != '-').collect();
    t.len() == 12
        && t[..2].chars().all(|c| c.is_ascii_uppercase())
        && t[2..5].chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && t[5..].chars().all(|c| c.is_ascii_digit())
}

fn key_ok(s: &str) -> bool {
    let mut chars = s.chars();
    if !chars.next().is_some_and(|c| matches!(c, 'A'..='G' | 'a'..='g')) {
        return false;
    }
    let rest: String = chars.collect();
    let rest = rest.trim_start_matches(['#', 'b', '♯', '♭']).trim_start();
    // "Bb" starts the rest with `b` that the flat sign took; what is left names the mode.
    matches!(rest, "" | "m" | "min" | "minor" | "maj" | "major")
}

fn check_lyrics(c: &mut Check<'_>, w: &str, l: &Map<String, Value>) {
    if let Some(Value::String(lang)) = l.get("language") {
        c.lang(&format!("{w}.language"), lang);
    }
    if let Some(Value::String(p)) = l.get("plain") {
        c.text(&format!("{w}.plain"), p, MAX_LONG * 5);
    }
    let lines = c.objects(&format!("{w}.lines"), l.get("lines"), MAX_LYRIC_LINES);
    let mut last = -1.0f64;
    for (i, ln) in lines.into_iter().enumerate() {
        let lw = format!("{w}.lines[{i}]");
        let start = c.time(&format!("{lw}.start"), ln.get("start"));
        if let Some(s) = start {
            if s < last {
                c.bad(format!("{lw}.start"), "lines have to be in time order");
            }
            last = s;
            if let Some(e) = c.time(&format!("{lw}.end"), ln.get("end").filter(|v| !v.is_null()))
                && e <= s
            {
                c.bad(format!("{lw}.end"), "has to come after the start");
            }
        }
        c.str_field(&format!("{lw}."), ln, "text", 1000);
        c.str_field(&format!("{lw}."), ln, "singer", MAX_SHORT);
        let words = c.objects(&format!("{lw}.words"), ln.get("words"), MAX_LYRIC_WORDS);
        for (j, wd) in words.into_iter().enumerate() {
            c.time(&format!("{lw}.words[{j}].start"), wd.get("start"));
            c.str_field(&format!("{lw}.words[{j}]."), wd, "text", MAX_SHORT);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    fn run(v: Value) -> Vec<Problem> {
        check(v.as_object().unwrap(), &BTreeMap::new())
    }

    #[test]
    fn a_good_file_has_no_problems_and_a_bad_one_is_told_everything_at_once() {
        let ok =
            json!({"format": "wittyinfo", "version": 1, "segments": [{"type": "intro", "start": "0:10", "end": 40}]});
        assert!(run(ok).is_empty());
        let bad = json!({
            "format": "wittyinfo", "version": 1,
            "segments": [{"type": "nope", "start": 5, "end": 2}],
            "scenes": [{"title": "x", "start": 1}],
            "filters": [{"category": "violence", "start": 1, "end": 1}],
            "playback": {"volumeDb": 99, "aspectRatio": "wide"},
            "metadata": {"year": 12, "releaseDate": "soon"},
            "artwork": {"poster": "images/missing.jpg"},
            "language": "not a tag"
        });
        let at: Vec<String> = run(bad).into_iter().map(|p| p.at).collect();
        for want in [
            "segments[0].type",
            "segments[0].end",
            "filters[0].end",
            "playback.volumeDb",
            "playback.aspectRatio",
            "metadata.year",
            "metadata.releaseDate",
            "artwork.poster",
            "language",
        ] {
            assert!(at.iter().any(|a| a == want), "{want} in {at:?}");
        }
    }

    #[test]
    fn a_season_or_show_file_holds_no_scenes_filters_or_identity_and_music_stays_in_its_own_format() {
        let p = run(
            json!({"format": "wittyinfo", "version": 1, "scope": "show", "scenes": [{"title": "a", "start": 1}], "identity": {"durationSec": 5}}),
        );
        assert!(p.iter().any(|p| p.at == "scenes") && p.iter().any(|p| p.at == "identity"));
        let p = run(json!({"format": "wittyinfo", "version": 1, "audio": {"album": "a"}}));
        assert!(p.iter().any(|p| p.at == "audio"));
        let p = run(
            json!({"format": "wittyaudio", "version": 1, "audio": {"isrc": "x", "key": "H", "bpm": 0, "trimStart": 9, "trimEnd": 3,
            "lyrics": {"lines": [{"start": 5, "text": "a"}, {"start": 2, "text": "b"}]}}}),
        );
        for want in ["audio.isrc", "audio.key", "audio.bpm", "audio.trimEnd", "audio.lyrics.lines[1].start"] {
            assert!(p.iter().any(|p| p.at == want), "{want} in {p:?}");
        }
        assert!(run(json!({"format": "wittyaudio", "version": 1, "audio": {"isrc": "GB-AAA-26-00001", "key": "F#m", "bpm": 120}})).is_empty());
    }

    #[test]
    fn dates_and_language_tags_are_read_as_they_are_written() {
        assert!(rfc3339("2026-11-18T20:15:00Z") && rfc3339("2026-11-18T20:15:00.5+01:00"));
        assert!(!rfc3339("2026-13-18T20:15:00Z") && !rfc3339("yesterday"));
        assert!(language_tag("pt-BR") && language_tag("deu") && language_tag("zh-Hant"));
        assert!(!language_tag("not a tag") && !language_tag("x"));
    }
}
