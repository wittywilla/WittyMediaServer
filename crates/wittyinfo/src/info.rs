// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A whole file: its manifest and the other members of its archive.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde_json::{Map, Value};

use crate::{MANIFEST, MAX_FILE, MAX_MANIFEST, VERSION, archive, check, lang, time};

/// One thing wrong with a file: where (a JSON path such as "segments[2].end", or a member) and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where it is; empty for the file as a whole.
    pub place: String,
    /// What is wrong.
    pub what: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.place.is_empty() { f.write_str(&self.what) } else { write!(f, "{}: {}", self.place, self.what) }
    }
}

/// Why a file can't be used: everything wrong with it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct Error {
    /// The problems, 100 at most.
    pub problems: Vec<Problem>,
}

impl Error {
    pub(crate) fn one(place: impl Into<String>, what: impl Into<String>) -> Error {
        Error { problems: vec![Problem { place: place.into(), what: what.into() }] }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a usable .wittyinfo")?;
        if self.problems.len() > 1 {
            write!(f, " ({} problems)", self.problems.len())?;
        }
        for (i, p) in self.problems.iter().take(5).enumerate() {
            write!(f, "{} {p}", if i == 0 { ":" } else { ";" })?;
        }
        if self.problems.len() > 5 {
            write!(f, "; and {} more", self.problems.len() - 5)?;
        }
        Ok(())
    }
}

/// A `.wittyinfo` or `.wittyaudio`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    /// The manifest, fields this version doesn't know included.
    pub manifest: Map<String, Value>,
    /// The archive's other members by name ("images/poster.jpg").
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Reads the manifest's JSON: an object, nested 16 deep at most.
fn parse_manifest(bytes: &[u8]) -> Result<Map<String, Value>, Error> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| Error::one(MANIFEST, "the manifest is not UTF-8 text"))?;
    if !text.trim_start().starts_with('{') {
        return Err(Error::one(MANIFEST, "the manifest has to be a JSON object"));
    }
    let (mut depth, mut in_string, mut escaped) = (0i32, false, false);
    for c in text.bytes() {
        match c {
            _ if escaped => escaped = false,
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            b'{' | b'[' if !in_string => {
                depth += 1;
                if depth > 16 {
                    return Err(Error::one(MANIFEST, "the manifest is nested more than 16 deep"));
                }
            }
            b'}' | b']' if !in_string => depth -= 1,
            _ => {}
        }
    }
    serde_json::from_str(text).map_err(|e| Error::one(MANIFEST, e.to_string()))
}

impl Info {
    /// A new file: a `.wittyinfo` of an item, season or show, or a `.wittyaudio` of a song, album or artist.
    pub fn new(scope: &str) -> Info {
        let format = if matches!(scope, "song" | "album" | "artist") { "wittyaudio" } else { "wittyinfo" };
        let mut manifest = Map::new();
        manifest.insert("format".into(), format.into());
        manifest.insert("version".into(), VERSION.into());
        manifest.insert("scope".into(), scope.into());
        Info { manifest, files: BTreeMap::new() }
    }

    /// Reads a file, archive or bare manifest, and checks all of it.
    pub fn parse(data: &[u8]) -> Result<Info, Error> {
        if data.len() as u64 > MAX_FILE {
            return Err(Error::one("", format!("the file is larger than {} MB", MAX_FILE >> 20)));
        }
        let (manifest, files) = if data.starts_with(b"PK\x03\x04") {
            archive::read(data)?
        } else {
            if data.len() as u64 > MAX_MANIFEST {
                return Err(Error::one(MANIFEST, format!("the manifest is larger than {} KB", MAX_MANIFEST >> 10)));
            }
            (data.to_vec(), BTreeMap::new())
        };
        let info = Info { manifest: parse_manifest(&manifest)?, files };
        info.check()?;
        Ok(info)
    }

    /// A manifest on its own, not yet checked (for packing a folder).
    pub fn from_manifest(bytes: &[u8]) -> Result<Info, Error> {
        if bytes.len() as u64 > MAX_MANIFEST {
            return Err(Error::one(MANIFEST, format!("the manifest is larger than {} KB", MAX_MANIFEST >> 10)));
        }
        Ok(Info { manifest: parse_manifest(bytes)?, files: BTreeMap::new() })
    }

    /// Checks everything in the manifest, and that each member it names is there.
    pub fn check(&self) -> Result<(), Error> {
        check::check(self)
    }

    /// The manifest as it is written into the archive.
    pub fn manifest_json(&self) -> Vec<u8> {
        // A map of JSON values always writes.
        let mut out = serde_json::to_vec_pretty(&self.manifest).unwrap_or_default();
        out.push(b'\n');
        out
    }

    /// A text field of the manifest, "" when it has none.
    pub fn text(&self, key: &str) -> &str {
        self.manifest.get(key).and_then(Value::as_str).unwrap_or("")
    }

    /// An object of the manifest.
    pub fn object(&self, key: &str) -> Option<&Map<String, Value>> {
        self.manifest.get(key).and_then(Value::as_object)
    }

    /// The objects of one of the manifest's lists.
    pub fn list(&self, key: &str) -> Vec<&Map<String, Value>> {
        self.manifest.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object).collect()
    }

    /// "wittyaudio"?
    pub fn is_audio(&self) -> bool {
        self.text("format") == "wittyaudio"
    }

    /// The file's scope, "item" (or "song" for music) when it doesn't say.
    pub fn scope(&self) -> &str {
        match self.text("scope") {
            "" if self.is_audio() => "song",
            "" => "item",
            s => s,
        }
    }

    /// Whether the file is for one video or one song, rather than defaults.
    pub fn single(&self) -> bool {
        matches!(self.scope(), "item" | "song")
    }

    /// The version of the format the file follows.
    pub fn version(&self) -> u64 {
        self.manifest.get("version").and_then(Value::as_u64).unwrap_or(0)
    }

    /// The pictures for a role, the one shown first.
    pub fn pictures(&self, role: &str) -> Vec<String> {
        match self.object("artwork").and_then(|a| a.get(role)) {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn set_pictures(&mut self, role: &str, names: Vec<String>) {
        let art = self.manifest.entry("artwork").or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(art) = art {
            match names.len() {
                0 => {
                    art.shift_remove(role);
                }
                1 => {
                    art.insert(role.into(), names.into_iter().next().unwrap_or_default().into());
                }
                _ => {
                    art.insert(role.into(), names.into());
                }
            }
        }
        if self.object("artwork").is_some_and(Map::is_empty) {
            self.manifest.shift_remove("artwork");
        }
    }

    /// Records who saved the file and with what, now.
    pub fn stamp(&mut self, author: Option<&str>, tool_version: &str) {
        let now = jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
        let a = self.manifest.entry("authorship").or_insert_with(|| Value::Object(Map::new()));
        if !a.is_object() {
            *a = Value::Object(Map::new());
        }
        let Value::Object(a) = a else { return };
        a.entry("created").or_insert_with(|| now.clone().into());
        a.insert("updated".into(), now.into());
        if let Some(author) = author.filter(|s| !s.is_empty()) {
            a.insert("author".into(), author.into());
        }
        let tool = a.entry("tool").or_insert_with(|| Value::Object(Map::new()));
        if !tool.is_object() {
            *tool = Value::Object(Map::new());
        }
        if let Value::Object(t) = tool {
            t.insert("name".into(), "wittyinfo".into());
            t.insert("version".into(), tool_version.into());
        }
    }

    /// The author the file names, "" when none.
    pub fn author(&self) -> &str {
        self.object("authorship").and_then(|a| a.get("author")).and_then(Value::as_str).unwrap_or("")
    }

    /// Puts the file in the order it is written: times as seconds, segments, scenes and filters by start, each with an
    /// id, format and scope filled in, language tags in their usual form, and pictures and subtitles that nothing names
    /// any more dropped (other members are kept, unused).
    pub fn tidy(&mut self) {
        if !self.is_audio() {
            self.manifest.insert("format".into(), "wittyinfo".into());
        }
        if self.version() < VERSION {
            self.manifest.insert("version".into(), VERSION.into());
        }
        let scope = self.scope().to_owned();
        self.manifest.insert("scope".into(), scope.into());
        drop_nulls(&mut self.manifest);
        for key in ["identity", "authorship", "metadata", "playback", "audio"] {
            if let Some(Value::Object(o)) = self.manifest.get_mut(key) {
                drop_nulls(o);
            }
        }
        if let Some(Value::Object(o)) = self.manifest.get_mut("identity") {
            set_time(o, "durationSec");
        }
        if let Some(Value::Object(o)) = self.manifest.get_mut("playback") {
            set_time(o, "startAt");
        }
        if let Some(Value::Object(o)) = self.manifest.get_mut("audio") {
            for k in ["trimStart", "trimEnd", "fadeIn", "fadeOut"] {
                set_time(o, k);
            }
            tidy_lyrics(o.get_mut("lyrics"));
        }
        for (key, prefix, times) in [
            ("segments", "seg", &["start", "end"][..]),
            ("scenes", "scene", &["start", "thumbnailAt"]),
            ("filters", "filter", &["start", "end"]),
            ("subtitles", "", &[]),
        ] {
            let Some(Value::Array(list)) = self.manifest.get_mut(key) else { continue };
            for item in list.iter_mut().filter_map(Value::as_object_mut) {
                drop_nulls(item);
                for t in times {
                    set_time(item, t);
                }
                if !prefix.is_empty() && item.get("id").and_then(Value::as_str).unwrap_or("").is_empty() {
                    item.insert("id".into(), new_id(prefix).into());
                }
            }
            if !prefix.is_empty() {
                list.sort_by(|a, b| start_of(a).total_cmp(&start_of(b)));
            }
        }
        for role in crate::ROLES {
            if self.object("artwork").is_some_and(|a| a.contains_key(role)) {
                let names = self.pictures(role);
                if !names.is_empty() {
                    self.set_pictures(role, names);
                }
            }
        }
        self.drop_unnamed();
        self.tidy_languages();
        for key in ["segments", "absent", "scenes", "filters", "subtitles"] {
            if self.manifest.get(key).and_then(Value::as_array).is_some_and(Vec::is_empty) {
                self.manifest.shift_remove(key);
            }
        }
        for key in ["metadata", "playback", "artwork", "translations"] {
            if self.object(key).is_some_and(Map::is_empty) {
                self.manifest.shift_remove(key);
            }
        }
        for key in ["notes", "language"] {
            if self.manifest.get(key).and_then(Value::as_str) == Some("") {
                self.manifest.shift_remove(key);
            }
        }
    }

    fn drop_unnamed(&mut self) {
        let mut used: BTreeSet<String> = crate::ROLES.iter().flat_map(|r| self.pictures(r)).collect();
        for (list, key) in [("scenes", "image"), ("subtitles", "file")] {
            used.extend(self.list(list).iter().filter_map(|o| o.get(key)?.as_str().map(str::to_owned)));
        }
        self.files.retain(|name, _| {
            let low = name.to_ascii_lowercase();
            !(low.starts_with("images/") || low.starts_with("subtitles/")) || used.contains(name)
        });
    }

    fn tidy_languages(&mut self) {
        let m = &mut self.manifest;
        fix_tag(m.get_mut("language"));
        if let Some(Value::Object(p)) = m.get_mut("playback") {
            fix_tag(p.get_mut("audioLanguage"));
            fix_tag(p.get_mut("subtitleLanguage"));
        }
        if let Some(Value::Array(subs)) = m.get_mut("subtitles") {
            for s in subs.iter_mut().filter_map(Value::as_object_mut) {
                fix_tag(s.get_mut("language"));
            }
        }
        if let Some(Value::Object(meta)) = m.get_mut("metadata")
            && let Some(Value::Array(l)) = meta.get_mut("languages")
        {
            for v in l {
                fix_tag(Some(v));
            }
        }
        if let Some(Value::Object(all)) = m.get_mut("translations") {
            let mut keys: Vec<String> = all.keys().cloned().collect();
            keys.sort();
            let mut out = Map::new();
            for k in keys {
                let Some(mut tr) = all.shift_remove(&k) else { continue };
                if let Value::Object(o) = &mut tr {
                    tidy_lyrics(o.get_mut("lyrics"));
                }
                if tr.is_null() || tr.as_object().is_some_and(Map::is_empty) {
                    continue;
                }
                out.insert(lang::canonical(&k).unwrap_or(k), tr);
            }
            *all = out;
        }
    }

    /// Checks the file and writes it as an archive: the manifest first and stored, then the other members by name.
    pub fn encode(&mut self) -> Result<Vec<u8>, Error> {
        self.tidy();
        self.check()?;
        archive::write(self)
    }
}

fn start_of(v: &Value) -> f64 {
    v.get("start").and_then(time::seconds).unwrap_or(0.0)
}

fn new_id(prefix: &str) -> String {
    let mut b = [0u8; 4];
    // Ids only have to differ within one file; without randomness the check would catch a repeat.
    let _ = getrandom::fill(&mut b);
    format!("{prefix}-{:08x}", u32::from_be_bytes(b))
}

fn drop_nulls(o: &mut Map<String, Value>) {
    o.retain(|_, v| !v.is_null());
}

/// Writes a time that reads as seconds; anything else is left for the check to report.
fn set_time(o: &mut Map<String, Value>, key: &str) {
    if let Some(v) = o.get_mut(key)
        && let Some(s) = time::seconds(v).filter(|s| *s >= 0.0)
    {
        *v = time::number(s);
    }
}

fn tidy_lyrics(v: Option<&mut Value>) {
    let Some(Value::Object(l)) = v else { return };
    drop_nulls(l);
    let Some(Value::Array(lines)) = l.get_mut("lines") else { return };
    for line in lines.iter_mut().filter_map(Value::as_object_mut) {
        drop_nulls(line);
        set_time(line, "start");
        set_time(line, "end");
        if let Some(Value::Array(words)) = line.get_mut("words") {
            for w in words.iter_mut().filter_map(Value::as_object_mut) {
                set_time(w, "start");
                set_time(w, "end");
            }
        }
    }
}

fn fix_tag(v: Option<&mut Value>) {
    if let Some(Value::String(s)) = v
        && let Some(c) = lang::canonical(s)
    {
        *s = c;
    }
}
