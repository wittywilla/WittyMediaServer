// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Opening, changing and saving a file.

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read, Seek};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::archive::{self, Archive, DosTime, Kind, kind_of};
use crate::check::{self, Report};
use crate::limits::MAX_MANIFEST;
use crate::{Error, FORMATS, Format, MANIFEST, VERSION, json, record};

/// What a file from before version 2 is told.
pub const TOO_OLD: &str = "This file is from an older test version.";

/// A manifest that was read: the JSON map as it came, and what checking it said.
#[derive(Debug, Clone)]
pub struct Document {
    /// Which format it is.
    pub format: &'static Format,
    /// The manifest, in its order, unknown things included.
    pub manifest: Map<String, Value>,
    /// What was set aside, and the hints.
    pub report: Report,
    /// The names of the archive's members.
    pub members: Vec<String>,
}

fn format_of(manifest: &Map<String, Value>) -> Result<&'static Format, Error> {
    let Some(name) = manifest.get("format").and_then(Value::as_str) else {
        // Version 1 said what it was in other words; anything without `format` is refused all the same.
        return Err(Error::one(
            "format",
            "This isn't a .wittyinfo, .wittyaudio or .wittyplay file of version 2: it doesn't say what it is (\"format\" is missing).",
        ));
    };
    match manifest.get("version").and_then(Value::as_u64) {
        Some(0 | 1) => Err(Error::one("version", TOO_OLD)),
        Some(_) => FORMATS.into_iter().find(|f| f.name == name).ok_or_else(|| {
            let shown: String = name.chars().take(40).collect();
            Error::one("format", format!("\"{shown}\" is not a kind of file this program reads"))
        }),
        None => Err(Error::one("version", "\"version\" is missing or is not a whole number")),
    }
}

/// The manifest with `format` and `version` first, as writers have them.
fn ordered(manifest: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for key in ["format", "version"] {
        if let Some(v) = manifest.get(key) {
            out.insert(key.to_owned(), v.clone());
        }
    }
    for (k, v) in manifest {
        if !out.contains_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn manifest_bytes(manifest: &Map<String, Value>) -> Result<Vec<u8>, Error> {
    let mut out = serde_json::to_vec_pretty(&ordered(manifest)).map_err(|e| Error::one(MANIFEST, e.to_string()))?;
    out.push(b'\n');
    Ok(out)
}

impl Document {
    fn from_bytes(data: &[u8], members: Vec<String>) -> Result<Document, Error> {
        if data.len() as u64 > MAX_MANIFEST {
            return Err(Error::one("", format!("the manifest is larger than {} MB", MAX_MANIFEST >> 20)));
        }
        let value = json::parse(data).map_err(|e| Error::one(MANIFEST, e))?;
        let Value::Object(manifest) = value else { return Err(Error::one(MANIFEST, "it has to be one JSON object")) };
        let format = format_of(&manifest)?;
        for name in &members {
            let kind = kind_of(name);
            if (kind == Kind::Other && !format.other_members) || (kind == Kind::Save && !format.saves) {
                return Err(Error::one(name.clone(), format!("a {} file can't hold this", format.extension)));
            }
        }
        let names: HashSet<&str> = members.iter().map(String::as_str).filter(|n| *n != MANIFEST).collect();
        let report = check::check(format, &manifest, &names)?;
        Ok(Document { format, manifest, report, members })
    }

    /// Reads a bare manifest: JSON without a ZIP, which can name no members.
    pub fn bare(data: &[u8]) -> Result<Document, Error> {
        Document::from_bytes(data, Vec::new())
    }

    /// Reads a file's manifest and no other member. The archive is there for members asked for later; none for a bare
    /// manifest, which is read whole.
    pub fn open<R: Read + Seek>(mut reader: R) -> Result<(Document, Option<Archive<R>>), Error> {
        let io = |e: std::io::Error| Error::one("", format!("can't be read: {e}"));
        reader.rewind().map_err(io)?;
        let mut head = Vec::new();
        reader.by_ref().take(2).read_to_end(&mut head).map_err(io)?;
        reader.rewind().map_err(io)?;
        if head != b"PK" {
            let mut data = Vec::new();
            reader.take(MAX_MANIFEST + 1).read_to_end(&mut data).map_err(io)?;
            return Ok((Document::bare(&data)?, None));
        }
        let mut archive = Archive::open(reader)?;
        let manifest = archive.read(MANIFEST)?;
        let members = archive.names().map(str::to_owned).collect();
        Ok((Document::from_bytes(&manifest, members)?, Some(archive)))
    }

    /// Whether the file is of a newer version than this program knows. It is read for what is known.
    pub fn newer(&self) -> bool {
        self.manifest.get("version").and_then(Value::as_u64).is_some_and(|v| v > VERSION)
    }

    /// The entry at a JSON Pointer, unless it is set aside.
    pub fn get(&self, place: &str) -> Option<&Value> {
        if self.report.is_aside(place) {
            return None;
        }
        let rest = place.strip_prefix('/')?;
        let (first, rest) = rest.split_once('/').map_or((rest, None), |(a, b)| (a, Some(b)));
        let v = self.manifest.get(first)?;
        match rest {
            Some(rest) => v.pointer(&format!("/{rest}")),
            None => Some(v),
        }
    }

    /// The entries of a list that can be read, each with its JSON Pointer.
    pub fn entries<'a>(&'a self, place: &str) -> Vec<(String, &'a Map<String, Value>)> {
        let Some(list) = self.get(place).and_then(Value::as_array) else { return Vec::new() };
        list.iter()
            .enumerate()
            .filter_map(|(i, v)| {
                let at = format!("{place}/{i}");
                if self.report.is_aside(&at) { None } else { v.as_object().map(|o| (at, o)) }
            })
            .collect()
    }
}

/// Every text in a value.
pub(crate) fn strings<'a>(v: &'a Value, out: &mut HashSet<&'a str>) {
    match v {
        Value::Object(o) => o.values().for_each(|v| strings(v, out)),
        Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        Value::String(s) => {
            out.insert(s);
        }
        _ => {}
    }
}

/// The manifest's bytes and the members to write.
type Saved<'a> = (Vec<u8>, BTreeMap<&'a str, &'a [u8]>);

/// A whole file in memory, for making and changing one. A server reads with [`Document::open`] instead.
#[derive(Debug, Clone)]
pub struct Package {
    /// The manifest and its report.
    pub doc: Document,
    /// The other members, by name.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The manifest as it was read, and the map it gave; none for a new file.
    original: Option<(Vec<u8>, Map<String, Value>)>,
    /// Inside [`Package::batch`]: changes are checked together at its end.
    batching: bool,
    /// Whether a member was put in that wasn't there as it is.
    members_changed: bool,
}

impl Package {
    /// An empty file of a format.
    pub fn new(format: &'static Format) -> Package {
        let mut manifest = Map::new();
        manifest.insert("format".into(), format.name.into());
        manifest.insert("version".into(), VERSION.into());
        let doc = Document { format, manifest, report: Report::default(), members: Vec::new() };
        Package { doc, files: BTreeMap::new(), original: None, batching: false, members_changed: false }
    }

    /// Reads a file, every member included.
    pub fn load(data: &[u8]) -> Result<Package, Error> {
        let (doc, archive) = Document::open(Cursor::new(data))?;
        let mut files = BTreeMap::new();
        let text = match archive {
            None => data.to_vec(),
            Some(mut archive) => {
                for name in doc.members.iter().filter(|n| *n != MANIFEST) {
                    files.insert(name.clone(), archive.read(name)?);
                }
                archive.read(MANIFEST)?
            }
        };
        let original = Some((text, doc.manifest.clone()));
        Ok(Package { doc, files, original, batching: false, members_changed: false })
    }

    pub(crate) fn recheck(&self, manifest: &Map<String, Value>) -> Result<Report, Error> {
        let names: HashSet<&str> = self.files.keys().map(String::as_str).collect();
        check::check(self.doc.format, manifest, &names)
    }

    /// Takes a changed manifest, unless it holds something newly wrong: a writer never writes a wrong entry.
    pub fn change(&mut self, change: impl FnOnce(&mut Map<String, Value>)) -> Result<(), Error> {
        if self.batching {
            change(&mut self.doc.manifest);
            return Ok(());
        }
        let mut manifest = self.doc.manifest.clone();
        change(&mut manifest);
        let report = self.recheck(&manifest)?;
        let new: Vec<_> = report.problems.iter().filter(|p| !self.doc.report.problems.contains(p)).cloned().collect();
        if !new.is_empty() {
            return Err(Error(new));
        }
        self.doc.manifest = manifest;
        self.doc.report = report;
        Ok(())
    }

    /// Many changes, checked once at the end: checking after each makes an import of thousands of lines take
    /// seconds. Nothing is taken when anything in them is wrong.
    pub(crate) fn batch<T>(&mut self, changes: impl FnOnce(&mut Package) -> Result<T, Error>) -> Result<T, Error> {
        let before = self.doc.manifest.clone();
        self.batching = true;
        let done = changes(self);
        self.batching = false;
        let after = std::mem::replace(&mut self.doc.manifest, before);
        let out = done?;
        self.change(|m| *m = after)?;
        Ok(out)
    }

    /// Adds a member, checked. An entry of the manifest has to name it, or it is dropped on saving. What a camera wrote
    /// into a picture (the place, the time) is taken out.
    pub fn add_file(&mut self, name: &str, data: Vec<u8>) -> Result<(), Error> {
        let data = archive::cleaned_member(name, data)?;
        if name.eq_ignore_ascii_case(MANIFEST) || self.files.keys().any(|n| n != name && n.eq_ignore_ascii_case(name)) {
            return Err(Error::one(name, "the file would hold this name twice"));
        }
        self.members_changed |= self.files.get(name) != Some(&data);
        self.files.insert(name.to_owned(), data);
        Ok(())
    }

    /// Adds an entry to the list at these keys (`["disc", "titles"]`), with an id if it has none, and gives the id.
    pub fn add(&mut self, list: &[&str], mut entry: Map<String, Value>) -> Result<String, Error> {
        let id = match entry.get("id").and_then(Value::as_str) {
            Some(id) => id.to_owned(),
            None => {
                let id = self.free_id(list.last().copied().unwrap_or("e"));
                entry.shift_insert(0, "id".into(), id.clone().into());
                id
            }
        };
        let path = list.to_vec();
        self.change(|m| {
            let Some((last, parents)) = path.split_last() else { return };
            let mut at = m;
            for key in parents {
                let next = at.entry(*key).or_insert_with(|| Value::Object(Map::new()));
                let Some(next) = next.as_object_mut() else { return };
                at = next;
            }
            if let Some(list) = at.entry(*last).or_insert_with(|| Value::Array(Vec::new())).as_array_mut() {
                list.push(Value::Object(entry));
            }
        })?;
        Ok(id)
    }

    /// An id that nothing in the file has: the list's first letter and a number.
    pub fn free_id(&self, list: &str) -> String {
        fn ids<'a>(v: &'a Value, out: &mut HashSet<&'a str>) {
            match v {
                Value::Object(o) => o.iter().for_each(|(k, v)| match v.as_str() {
                    Some(s) if k == "id" => {
                        out.insert(s);
                    }
                    _ => ids(v, out),
                }),
                Value::Array(a) => a.iter().for_each(|v| ids(v, out)),
                _ => {}
            }
        }
        let mut taken = HashSet::new();
        self.doc.manifest.values().for_each(|v| ids(v, &mut taken));
        let letter = list.chars().next().filter(char::is_ascii_alphabetic).unwrap_or('e');
        let mut n = 1;
        loop {
            let id = format!("{letter}{n}");
            if !taken.contains(id.as_str()) {
                return id;
            }
            n += 1;
        }
    }

    /// Whether anything was changed since the file was read.
    pub fn changed(&self) -> bool {
        self.members_changed || self.original.as_ref().is_none_or(|(_, m)| *m != self.doc.manifest)
    }

    /// The manifest and members as they are saved at `now`. An unchanged file keeps its bytes and signature. A changed
    /// one is stamped, loses its signature and says in `record.basedOn` what it came from.
    fn saved(&self, now: &str) -> Result<Saved<'_>, Error> {
        let mut files: BTreeMap<&str, &[u8]> = self.files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        if let (false, Some((bytes, _))) = (self.changed(), &self.original) {
            return Ok((bytes.clone(), files));
        }
        let mut manifest = self.doc.manifest.clone();
        files.remove("signature.json");
        if let Some(record) = record::record_of(&mut manifest) {
            record.insert("updated".into(), now.into());
            if let Some((bytes, _)) = &self.original {
                let digest: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
                record.insert("basedOn".into(), digest.into());
            }
        }
        // A member nothing names is dropped, but only from our own folders, and only if every entry could be read.
        if self.doc.report.set_aside.is_empty() {
            let mut named = HashSet::new();
            manifest.values().for_each(|v| strings(v, &mut named));
            files.retain(|n, _| {
                !matches!(kind_of(n), Kind::Image | Kind::Clip | Kind::Subtitle | Kind::Data | Kind::Fingerprint)
                    || named.contains(n)
            });
        }
        Ok((manifest_bytes(&manifest)?, files))
    }

    /// The file as a ZIP. `now` is the time a changed file is stamped with.
    pub fn to_bytes_at(&self, now: &str) -> Result<Vec<u8>, Error> {
        let (manifest, files) = self.saved(now)?;
        // Members are stamped with `record.updated`, so that the same content gives the same bytes.
        let updated = json::parse(&manifest)
            .ok()
            .and_then(|m| m.pointer("/record/updated").and_then(Value::as_str).map(dos_time))
            .unwrap_or_default();
        // The signature goes last.
        let signature = files.get_key_value("signature.json").map(|(n, d)| (*n, *d));
        let ordered = files.iter().map(|(n, d)| (*n, *d)).filter(|(n, _)| *n != "signature.json").chain(signature);
        let out = archive::write(&manifest, ordered, updated)?;
        // What is written has to be readable.
        Document::open(Cursor::new(&out))?;
        Ok(out)
    }

    /// The file as a ZIP, stamped with the time now if it was changed.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        self.to_bytes_at(&record::now())
    }
}

fn dos_time(updated: &str) -> DosTime {
    let Ok(t) = updated.parse::<jiff::Timestamp>() else { return DosTime::default() };
    let t = t.to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let Ok(year) = u16::try_from(t.year() - 1980) else { return DosTime::default() };
    if year > 127 {
        return DosTime::default();
    }
    // All of these are small and not negative.
    DosTime {
        date: (year << 9) | ((t.month() as u16) << 5) | (t.day() as u16),
        time: ((t.hour() as u16) << 11) | ((t.minute() as u16) << 5) | (t.second() as u16 / 2),
    }
}
