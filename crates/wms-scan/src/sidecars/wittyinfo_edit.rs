// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changing and writing a `.wittyinfo` (LIB-057): the manifest is kept as the JSON it is, so everything a file says that
//! this server doesn't know of stays as it was, with the pictures and subtitles that go with it. Written as a ZIP
//! archive: `manifest.json` first and stored, so it can be read without unpacking, then the other members in name order.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};

use flate2::Crc;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use serde_json::{Map, Value, json};

use super::wittyinfo::{
    InfoError, MAX_FILE, MAX_MANIFEST, MAX_MEMBERS, MAX_RATIO, VERSION, parse, parse_clock, parse_manifest,
};
use super::wittyinfo_check::{Problem, check};

/// One picture, unpacked.
pub const MAX_IMAGE: usize = 16 << 20;
/// One subtitle file, unpacked.
pub const MAX_SUBTITLE: usize = 2 << 20;
/// Any other member, unpacked.
pub const MAX_OTHER: usize = 8 << 20;
/// Pictures one role may hold.
pub const MAX_PICTURES_PER_ROLE: usize = 32;
/// The roles a picture can be for.
pub const ARTWORK_ROLES: [&str; 8] = ["poster", "backdrop", "logo", "thumb", "banner", "clearart", "disc", "square"];
/// What subtitle files end in.
pub const SUBTITLE_EXTS: [&str; 4] = [".srt", ".vtt", ".ass", ".ssa"];

fn bad(s: impl Into<String>) -> InfoError {
    InfoError(s.into())
}

/// Every problem, in one error: the first few, then how many more.
pub fn problems_error(problems: &[Problem]) -> InfoError {
    let shown: Vec<String> = problems.iter().take(5).map(Problem::to_string).collect();
    let more = problems.len().saturating_sub(5);
    let tail = if more > 0 { format!("; and {more} more") } else { String::new() };
    InfoError(format!(
        "{} problem{}: {}{tail}",
        problems.len(),
        if problems.len() == 1 { "" } else { "s" },
        shown.join("; ")
    ))
}

/// Whether a name is a safe archive member name: letters, digits, dot, dash, underscore and space, in at most three
/// folders, nothing that climbs out.
pub fn valid_member_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    if parts.is_empty() || parts.len() > 4 || name.contains("..") {
        return false;
    }
    parts.iter().all(|p| {
        let mut chars = p.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            && p.chars().count() <= 100
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-'))
    })
}

fn member_kind(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low == "manifest.json" {
        "manifest"
    } else if low.starts_with("images/") {
        "image"
    } else if low.starts_with("subtitles/") {
        "subtitle"
    } else {
        "other"
    }
}

fn limit_of(kind: &str) -> usize {
    match kind {
        "manifest" => MAX_MANIFEST as usize,
        "image" => MAX_IMAGE,
        "subtitle" => MAX_SUBTITLE,
        _ => MAX_OTHER,
    }
}

/// What a request does to one role's pictures.
#[derive(Debug, Clone, Default)]
pub struct ImageChange {
    /// A picture to put, with its extension (".jpg", ".png" or ".webp"); empty when only reordering or removing.
    pub picture: Vec<u8>,
    /// The extension of the picture.
    pub ext: String,
    /// Put it after the role's other pictures instead of in place of the one shown.
    pub add: bool,
    /// A picture to show first.
    pub first: String,
    /// Take pictures out.
    pub remove: bool,
    /// With `remove`: the one to take out; empty for every one.
    pub name: String,
}

/// A `.wittyinfo` as a manifest and the members beside it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Archive {
    /// The manifest, as JSON.
    pub manifest: Map<String, Value>,
    /// The other members: pictures, subtitles and whatever else the file holds.
    pub files: BTreeMap<String, Vec<u8>>,
}

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}
fn le32(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)))
}

/// Every member of a ZIP archive, within the limits.
fn read_members(data: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, InfoError> {
    let tail_from = data.len().saturating_sub(22 + 65_535);
    let eocd = (tail_from..data.len().saturating_sub(21))
        .rev()
        .find(|&i| data[i..].starts_with(b"PK\x05\x06"))
        .ok_or_else(|| bad("the archive has no directory"))?;
    let count = le16(data, eocd + 10).ok_or_else(|| bad("the archive is cut short"))?;
    let mut at = usize::try_from(le32(data, eocd + 16).ok_or_else(|| bad("the archive is cut short"))?)
        .map_err(|_| bad("the archive is too large"))?;
    if count > MAX_MEMBERS {
        return Err(bad(format!("more than {MAX_MEMBERS} members")));
    }
    let mut out = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for _ in 0..count {
        let h = data
            .get(at..at + 46)
            .filter(|h| h.starts_with(b"PK\x01\x02"))
            .ok_or_else(|| bad("the archive's directory is damaged"))?;
        let flags = le16(h, 8).unwrap_or(0);
        let method = le16(h, 10).unwrap_or(99);
        let packed = le32(h, 20).unwrap_or(0);
        let unpacked = le32(h, 24).unwrap_or(0);
        let (nlen, xlen, clen) = (le16(h, 28).unwrap_or(0), le16(h, 30).unwrap_or(0), le16(h, 32).unwrap_or(0));
        let local = usize::try_from(le32(h, 42).unwrap_or(0)).unwrap_or(usize::MAX);
        let name =
            String::from_utf8_lossy(data.get(at + 46..at + 46 + nlen).ok_or_else(|| bad("the directory is damaged"))?)
                .into_owned();
        at += 46 + nlen + xlen + clen;
        if name.ends_with('/') && unpacked == 0 {
            continue; // a folder
        }
        if !valid_member_name(&name) {
            return Err(bad(format!("{name}: a member's name has to be a plain relative name")));
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(bad(format!("{name}: the archive holds this name twice")));
        }
        if flags & 1 != 0 {
            return Err(bad(format!("{name}: encrypted members are not allowed")));
        }
        let limit = limit_of(member_kind(&name));
        total += unpacked;
        if unpacked as usize > limit || total > 128 << 20 {
            return Err(bad(format!("{name} is larger than a file of this kind may hold")));
        }
        if unpacked > 1 << 20 && unpacked > packed.max(1) * MAX_RATIO {
            return Err(bad(format!("{name} unpacks far larger than it is packed")));
        }
        let lh = data
            .get(local..local + 30)
            .filter(|h| h.starts_with(b"PK\x03\x04"))
            .ok_or_else(|| bad("a member's place is damaged"))?;
        let start = local + 30 + le16(lh, 26).unwrap_or(0) + le16(lh, 28).unwrap_or(0);
        let raw = data
            .get(start..start + usize::try_from(packed).unwrap_or(usize::MAX))
            .ok_or_else(|| bad("a member is cut short"))?;
        let mut body = Vec::new();
        match method {
            0 => body.extend_from_slice(raw),
            8 => {
                DeflateDecoder::new(raw)
                    .take(limit as u64 + 1)
                    .read_to_end(&mut body)
                    .map_err(|e| bad(format!("{name} can't be unpacked: {e}")))?;
            }
            _ => return Err(bad(format!("{name}: only stored and deflated members are allowed"))),
        }
        if body.len() > limit {
            return Err(bad(format!("{name} is larger than a file of this kind may hold")));
        }
        out.insert(name, body);
    }
    Ok(out)
}

fn secs(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => parse_clock(s).unwrap_or(0.0),
        _ => 0.0,
    }
}

fn new_id(prefix: &str) -> String {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u8(1);
    format!("{prefix}-{:08x}", h.finish() as u32)
}

fn names_of(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    }
}

impl Archive {
    /// A new file of a scope: item, season or show.
    pub fn new(scope: &str) -> Archive {
        let mut manifest = Map::new();
        let audio = matches!(scope, "song" | "album" | "artist");
        manifest.insert("format".into(), json!(if audio { "wittyaudio" } else { "wittyinfo" }));
        manifest.insert("version".into(), json!(VERSION));
        manifest.insert("scope".into(), json!(scope));
        Archive { manifest, files: BTreeMap::new() }
    }

    /// Reads a file: an archive, or a bare manifest.
    pub fn read(data: &[u8]) -> Result<Archive, InfoError> {
        if data.len() as u64 > MAX_FILE {
            return Err(bad(format!("the file is larger than {} MB", MAX_FILE >> 20)));
        }
        parse(data)?; // the format, and times that make sense
        let (manifest, files) = if data.starts_with(b"PK\x03\x04") {
            let mut files = read_members(data)?;
            let m = files.remove("manifest.json").ok_or_else(|| bad("the archive has no manifest.json"))?;
            (m, files)
        } else {
            (data.to_vec(), BTreeMap::new())
        };
        let m = manifest.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&manifest);
        match serde_json::from_slice::<Value>(m) {
            Ok(Value::Object(manifest)) => {
                let a = Archive { manifest, files };
                let problems = a.problems();
                if problems.is_empty() { Ok(a) } else { Err(problems_error(&problems)) }
            }
            Ok(_) => Err(bad("the manifest is not an object")),
            Err(e) => Err(bad(format!("line {}: {e}", e.line()))),
        }
    }

    /// What the manifest says, read as the library reads a file.
    pub fn info(&self) -> Result<super::wittyinfo::Info, InfoError> {
        let names: Vec<String> = self.files.keys().cloned().collect();
        let body = serde_json::to_vec(&Value::Object(self.manifest.clone())).map_err(|e| bad(e.to_string()))?;
        parse_manifest(&body, &names)
    }

    /// Makes the file a `.wittyaudio` (music) or a `.wittyinfo`.
    pub fn set_audio(&mut self, audio: bool) {
        self.manifest.insert("format".into(), json!(if audio { "wittyaudio" } else { "wittyinfo" }));
    }

    /// Whether this is a `.wittyaudio`.
    pub fn is_audio(&self) -> bool {
        self.manifest.get("format").and_then(Value::as_str) == Some("wittyaudio")
    }

    /// Everything wrong with the file: its manifest, and the names it gives.
    pub fn problems(&self) -> Vec<Problem> {
        check(&self.manifest, &self.files)
    }

    /// What the file is for: item, season or show.
    pub fn scope(&self) -> String {
        let default = if self.is_audio() { "song" } else { "item" };
        self.manifest.get("scope").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(default).to_owned()
    }

    /// Says what the file is for, and which season when it is for one.
    pub fn set_scope(&mut self, scope: &str, season: Option<u32>) {
        self.manifest.insert("scope".into(), json!(scope));
        match season {
            Some(n) => self.manifest.insert("season".into(), json!(n)),
            None => self.manifest.remove("season"),
        };
    }

    /// Records who saved the file and with what, now (`at` is RFC 3339).
    pub fn stamp(&mut self, author: &str, tool: &str, tool_version: &str, at: &str) {
        let entry = self.manifest.entry("authorship").or_insert_with(|| json!({}));
        let Some(a) = entry.as_object_mut() else { return };
        if a.get("created").and_then(Value::as_str).is_none_or(str::is_empty) {
            a.insert("created".into(), json!(at));
        }
        a.insert("updated".into(), json!(at));
        if !author.is_empty() {
            a.insert("author".into(), json!(author));
        }
        if !tool.is_empty() {
            a.insert("tool".into(), json!({"name": tool, "version": tool_version}));
        }
    }

    /// The pictures of each role, the one shown first first.
    pub fn artwork(&self) -> BTreeMap<String, Vec<String>> {
        match self.manifest.get("artwork") {
            Some(Value::Object(m)) => m.iter().map(|(k, v)| (k.clone(), names_of(Some(v)))).collect(),
            _ => BTreeMap::new(),
        }
    }

    fn set_artwork(&mut self, art: BTreeMap<String, Vec<String>>) {
        let m: Map<String, Value> = art
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k, if v.len() == 1 { json!(v[0]) } else { json!(v) }))
            .collect();
        if m.is_empty() {
            self.manifest.remove("artwork");
        } else {
            self.manifest.insert("artwork".into(), Value::Object(m));
        }
    }

    /// The subtitle files the manifest lists.
    pub fn subtitle_files(&self) -> Vec<String> {
        match self.manifest.get("subtitles") {
            Some(Value::Array(a)) => {
                a.iter().filter_map(|s| s.get("file").and_then(Value::as_str).map(str::to_owned)).collect()
            }
            _ => Vec::new(),
        }
    }

    fn in_use(&self, name: &str, art: &BTreeMap<String, Vec<String>>) -> bool {
        self.files.contains_key(name) || art.values().any(|v| v.iter().any(|n| n == name))
    }

    fn free_image_name(&self, art: &BTreeMap<String, Vec<String>>, role: &str, ext: &str, first: bool) -> String {
        let base = format!("images/{role}{ext}");
        if first && (art.get(role).and_then(|v| v.first()) == Some(&base) || !self.in_use(&base, art)) {
            return base;
        }
        (2..).map(|n| format!("images/{role}-{n}{ext}")).find(|c| !self.in_use(c, art)).unwrap_or(base)
    }

    /// Applies a change to a role's pictures.
    pub fn change_images(&mut self, role: &str, c: ImageChange) -> Result<(), String> {
        if !ARTWORK_ROLES.contains(&role) {
            return Err(format!("{role:?} is not an artwork role: use {}", ARTWORK_ROLES.join(", ")));
        }
        let mut art = self.artwork();
        if c.remove {
            let list = art.remove(role).unwrap_or_default();
            let mut keep = Vec::new();
            for n in list {
                if c.name.is_empty() || n == c.name {
                    self.files.remove(&n);
                } else {
                    keep.push(n);
                }
            }
            art.insert(role.to_owned(), keep);
        } else if !c.picture.is_empty() {
            if c.picture.len() > MAX_IMAGE {
                return Err("a picture can be 16 MB at most".into());
            }
            let ext = c.ext.to_ascii_lowercase();
            if ![".jpg", ".png", ".webp"].contains(&ext.as_str()) {
                return Err("send a JPEG, PNG or WebP picture".into());
            }
            let list = art.get(role).cloned().unwrap_or_default();
            if c.add && list.len() >= MAX_PICTURES_PER_ROLE {
                return Err(format!("{role} already has {MAX_PICTURES_PER_ROLE} pictures, the most a file holds"));
            }
            let name = self.free_image_name(&art, role, &ext, !c.add);
            self.files.insert(name.clone(), c.picture);
            let mut list = list;
            if c.add || list.is_empty() {
                list.push(name);
            } else {
                let old = std::mem::replace(&mut list[0], name.clone());
                if old != name {
                    self.files.remove(&old);
                }
            }
            art.insert(role.to_owned(), list);
        } else if !c.first.is_empty() {
            let list = art.entry(role.to_owned()).or_default();
            let Some(i) = list.iter().position(|n| *n == c.first) else {
                return Err(format!("{role} has no picture {:?}", c.first));
            };
            let n = list.remove(i);
            list.insert(0, n);
        } else {
            return Err("send a picture, or say which one to show first".into());
        }
        self.set_artwork(art);
        Ok(())
    }

    /// Keeps a subtitle file in the archive and lists it, in place of one of the same name.
    pub fn put_subtitle(&mut self, member: &str, body: Vec<u8>, entry: Value) {
        self.files.insert(member.to_owned(), body);
        let mut list = self.subtitle_list();
        list.retain(|s| s.get("file").and_then(Value::as_str) != Some(member));
        list.push(entry);
        self.manifest.insert("subtitles".into(), Value::Array(list));
    }

    /// Takes a subtitle file out.
    pub fn remove_subtitle(&mut self, member: &str) {
        let mut list = self.subtitle_list();
        list.retain(|s| s.get("file").and_then(Value::as_str) != Some(member));
        if list.is_empty() {
            self.manifest.remove("subtitles");
        } else {
            self.manifest.insert("subtitles".into(), Value::Array(list));
        }
        self.files.remove(member);
    }

    fn subtitle_list(&self) -> Vec<Value> {
        match self.manifest.get("subtitles") {
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        }
    }

    /// Puts the file in the order it is written: times in order, each with an id, the format and version filled in,
    /// and pictures and subtitles nothing names any more dropped.
    pub fn tidy(&mut self) {
        let m = &mut self.manifest;
        if m.get("format").and_then(Value::as_str) != Some("wittyaudio") {
            m.insert("format".into(), json!("wittyinfo"));
        }
        let version = m.get("version").and_then(Value::as_u64).unwrap_or(0).max(u64::from(VERSION));
        m.insert("version".into(), json!(version));
        let scope = self.scope();
        self.manifest.insert("scope".into(), json!(scope));
        for (key, prefix) in [("segments", "seg"), ("scenes", "scene"), ("filters", "filter")] {
            if let Some(Value::Array(list)) = self.manifest.get_mut(key) {
                list.sort_by(|a, b| secs(&a["start"]).total_cmp(&secs(&b["start"])));
                for item in list.iter_mut() {
                    if let Some(o) = item.as_object_mut()
                        && o.get("id").and_then(Value::as_str).is_none_or(str::is_empty)
                    {
                        o.insert("id".into(), json!(new_id(prefix)));
                    }
                }
                if list.is_empty() {
                    self.manifest.remove(key);
                }
            }
        }
        let mut used: BTreeSet<String> = self.artwork().into_values().flatten().collect();
        if let Some(Value::Array(scenes)) = self.manifest.get("scenes") {
            used.extend(scenes.iter().filter_map(|s| s.get("image").and_then(Value::as_str).map(str::to_owned)));
        }
        used.extend(self.subtitle_files());
        self.files.retain(|name, _| !matches!(member_kind(name), "image" | "subtitle") || used.contains(name));
    }

    /// Checks the file and writes it as an archive.
    pub fn encode(&mut self) -> Result<Vec<u8>, InfoError> {
        self.tidy();
        let mut manifest =
            serde_json::to_vec_pretty(&Value::Object(self.manifest.clone())).map_err(|e| bad(e.to_string()))?;
        manifest.push(b'\n');
        if manifest.len() as u64 > MAX_MANIFEST {
            return Err(bad(format!("the manifest is larger than {} KB", MAX_MANIFEST >> 10)));
        }
        let names: Vec<String> = self.files.keys().cloned().collect();
        parse_manifest(&manifest, &names)?;
        let used: BTreeSet<String> = self.artwork().into_values().flatten().chain(self.subtitle_files()).collect();
        for name in used {
            if !self.files.contains_key(&name) {
                return Err(bad(format!("{name} is named in the manifest but isn't in the .wittyinfo")));
            }
        }
        let mut members: Vec<(&str, &[u8], bool)> = vec![("manifest.json", manifest.as_slice(), true)];
        for (name, body) in &self.files {
            if name.eq_ignore_ascii_case("manifest.json") || !valid_member_name(name) {
                continue;
            }
            members.push((name.as_str(), body.as_slice(), member_kind(name) == "image"));
        }
        let out = zip(&members).map_err(|e| bad(e.to_string()))?;
        if out.len() as u64 > MAX_FILE {
            return Err(bad(format!("the file would be larger than {} MB", MAX_FILE >> 20)));
        }
        Ok(out)
    }
}

/// Writes an archive: each member stored or deflated, with the same stamp so the same content gives the same bytes.
fn zip(members: &[(&str, &[u8], bool)]) -> std::io::Result<Vec<u8>> {
    const DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, body, stored) in members {
        let mut crc = Crc::new();
        crc.update(body);
        let packed: Vec<u8> = if *stored {
            body.to_vec()
        } else {
            let mut e = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(body)?;
            e.finish()?
        };
        let (method, packed) =
            if !*stored && packed.len() < body.len() { (8u16, packed) } else { (0u16, body.to_vec()) };
        let offset = u32::try_from(out.len()).map_err(|_| std::io::Error::other("too large"))?;
        let (csize, usize_) = (packed.len() as u32, body.len() as u32);
        let nlen = name.len() as u16;
        out.extend_from_slice(b"PK\x03\x04");
        for v in [20u16, 0, method, 0, DATE] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&crc.sum().to_le_bytes());
        out.extend_from_slice(&csize.to_le_bytes());
        out.extend_from_slice(&usize_.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        central.extend_from_slice(b"PK\x01\x02");
        for v in [20u16, 20, 0, method, 0, DATE] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&crc.sum().to_le_bytes());
        central.extend_from_slice(&csize.to_le_bytes());
        central.extend_from_slice(&usize_.to_le_bytes());
        central.extend_from_slice(&nlen.to_le_bytes());
        for v in [0u16, 0, 0, 0] {
            central.extend_from_slice(&v.to_le_bytes());
        }
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let dir_at = u32::try_from(out.len()).map_err(|_| std::io::Error::other("too large"))?;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0, 0, 0, 0]);
    let n = members.len() as u16;
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&dir_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_written_and_read_back_with_what_it_holds() {
        let mut a = Archive::new("item");
        a.manifest.insert(
            "segments".into(),
            json!([{"type": "credits", "start": "1:10:00"}, {"type": "intro", "start": 30, "end": "0:45"}]),
        );
        a.manifest.insert("unknownThing".into(), json!({"kept": true}));
        a.change_images("poster", ImageChange { picture: vec![1, 2, 3], ext: ".JPG".into(), ..Default::default() })
            .unwrap();
        a.change_images(
            "poster",
            ImageChange { picture: vec![4], ext: ".png".into(), add: true, ..Default::default() },
        )
        .unwrap();
        a.put_subtitle("subtitles/de.srt", b"1\n".to_vec(), json!({"file": "subtitles/de.srt", "language": "de"}));
        a.stamp("Wren", "WittyMediaServer", "1", "2026-01-02T03:04:05Z");
        let bytes = a.encode().unwrap();
        assert!(bytes.starts_with(b"PK\x03\x04"));
        let back = Archive::read(&bytes).unwrap();
        assert_eq!(back.manifest["unknownThing"], json!({"kept": true}), "what is not known stays");
        assert_eq!(back.manifest["segments"][0]["type"], "intro", "in order of start");
        assert!(back.manifest["segments"][1]["id"].as_str().unwrap().starts_with("seg-"));
        assert_eq!(back.artwork()["poster"], vec!["images/poster.jpg", "images/poster-2.png"]);
        assert_eq!(back.files["images/poster.jpg"], vec![1, 2, 3]);
        assert_eq!(back.files["subtitles/de.srt"], b"1\n");
        assert_eq!(back.manifest["authorship"]["author"], "Wren");
        assert_eq!(Archive::read(&back.clone().encode().unwrap()).unwrap().files, back.files);
    }

    #[test]
    fn pictures_are_replaced_reordered_and_removed_and_members_nothing_names_are_dropped() {
        let mut a = Archive::new("show");
        let put = |a: &mut Archive, b: u8, add: bool| {
            a.change_images(
                "backdrop",
                ImageChange { picture: vec![b], ext: ".webp".into(), add, ..Default::default() },
            )
            .unwrap();
        };
        put(&mut a, 1, false);
        put(&mut a, 2, true);
        put(&mut a, 9, false); // in place of the one shown
        assert_eq!(a.files["images/backdrop.webp"], vec![9]);
        a.change_images("backdrop", ImageChange { first: "images/backdrop-2.webp".into(), ..Default::default() })
            .unwrap();
        assert_eq!(a.artwork()["backdrop"][0], "images/backdrop-2.webp");
        assert!(a.change_images("backdrop", ImageChange { first: "nope".into(), ..Default::default() }).is_err());
        assert!(a.change_images("wallpaper", ImageChange::default()).is_err());
        a.files.insert("images/stray.png".into(), vec![0]);
        a.tidy();
        assert!(!a.files.contains_key("images/stray.png"));
        a.change_images("backdrop", ImageChange { remove: true, ..Default::default() }).unwrap();
        assert!(a.artwork().is_empty() && a.files.is_empty());
    }

    #[test]
    fn what_is_not_a_safe_file_is_refused() {
        assert!(valid_member_name("images/poster.jpg") && valid_member_name("subtitles/de forced.srt"));
        assert!(!valid_member_name("../x") && !valid_member_name("/x") && !valid_member_name("a/b/c/d/e"));
        assert!(Archive::read(b"{\"format\": \"other\"}").is_err());
        let mut a = Archive::new("item");
        a.manifest.insert("artwork".into(), json!({"poster": "images/missing.jpg"}));
        assert!(a.encode().is_err(), "a picture the manifest names has to be in the file");
    }
}
