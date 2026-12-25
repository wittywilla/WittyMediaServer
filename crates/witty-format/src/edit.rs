// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an editor does to a file: its pictures, its subtitle files and who saved it.

use serde_json::{Map, Value, json};

use crate::fit::HEADTAIL;
use crate::{Document, Error, Package, VERSION, WITTYAUDIO, time};

/// The roles a picture can be for.
pub const PICTURE_ROLES: [&str; 18] = [
    "poster", "backdrop", "logo", "thumb", "banner", "clearart", "disc", "square", "front", "back", "artist", "label",
    "sleeve", "booklet", "person", "chapter", "title", "map",
];
/// Pictures one role may hold.
pub const MAX_PICTURES_PER_ROLE: usize = 32;
/// What subtitle files end in.
pub const SUBTITLE_EXTS: [&str; 4] = [".srt", ".vtt", ".ass", ".ssa"];

/// The extension a picture's bytes say: JPEG, PNG or WebP, with its dot.
pub fn picture_ext(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(".jpg")
    } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(".png")
    } else if data.len() > 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some(".webp")
    } else {
        None
    }
}

/// A cut for a file of media: how long it is and, for one that was looked at, its fingerprint.
pub fn cut(id: &str, duration: f64, fingerprint: Option<&str>) -> Value {
    let mut c = json!({"id": id, "duration": time::number(duration)});
    if let Some(value) = fingerprint {
        c["fingerprints"] = json!([{"kind": HEADTAIL, "value": value}]);
    }
    c
}

impl Document {
    /// What the file is for: `item` or `song` when it doesn't say.
    pub fn scope(&self) -> &str {
        let default = if self.format == &WITTYAUDIO { "song" } else { "item" };
        self.manifest.get("scope").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(default)
    }

    /// Whether this is a `.wittyaudio`.
    pub fn is_audio(&self) -> bool {
        self.format == &WITTYAUDIO
    }
}

fn pictures_in(m: &Map<String, Value>) -> Vec<Value> {
    m.get("pictures").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn set_list(m: &mut Map<String, Value>, key: &str, list: Vec<Value>) {
    if list.is_empty() {
        m.shift_remove(key);
    } else {
        m.insert(key.to_owned(), Value::Array(list));
    }
}

fn said(what: impl Into<String>) -> Error {
    Error::one("", what)
}

impl Package {
    /// The members holding a role's pictures, the one shown first.
    pub fn pictures_of(&self, role: &str) -> Vec<String> {
        pictures_in(&self.doc.manifest)
            .iter()
            .filter(|p| field(p, "role") == role)
            .map(|p| field(p, "file").to_owned())
            .filter(|f| !f.is_empty())
            .collect()
    }

    /// Takes out members nothing lists any more.
    fn let_go(&mut self, names: &[String]) {
        let text = Value::Object(self.doc.manifest.clone()).to_string();
        for n in names {
            if !text.contains(&Value::from(n.as_str()).to_string()) {
                self.files.remove(n);
            }
        }
    }

    fn check_role(role: &str) -> Result<(), Error> {
        if PICTURE_ROLES.contains(&role) {
            Ok(())
        } else {
            Err(said(format!("{role:?} is not a picture role: use {}", PICTURE_ROLES.join(", "))))
        }
    }

    /// Puts a picture in place of the one shown for a role, or with `add` after the others. Gives the member's name.
    pub fn put_picture(&mut self, role: &str, data: Vec<u8>, add: bool) -> Result<String, Error> {
        Package::check_role(role)?;
        let ext = picture_ext(&data).ok_or_else(|| said("send a JPEG, PNG or WebP picture"))?;
        let have = self.pictures_of(role);
        if add && have.len() >= MAX_PICTURES_PER_ROLE {
            return Err(said(format!("{role} already has {MAX_PICTURES_PER_ROLE} pictures, the most a file holds")));
        }
        let old = have.first().filter(|_| !add).cloned();
        let base = format!("images/{role}{ext}");
        let free = |n: &String| !self.files.contains_key(n) || Some(n) == old.as_ref();
        let name = std::iter::once(base.clone())
            .chain((2..1000).map(|n| format!("images/{role}-{n}{ext}")))
            .find(free)
            .unwrap_or(base);
        let before = self.files.get(&name).cloned();
        self.add_file(&name, data)?;
        let id = self.free_id("pictures");
        let (role, file, old2) = (role.to_owned(), name.clone(), old.clone());
        let changed = self.change(|m| {
            let mut list = pictures_in(m);
            match list.iter_mut().find(|p| field(p, "role") == role && Some(field(p, "file")) == old2.as_deref()) {
                Some(p) => p["file"] = file.into(),
                None => list.push(json!({"id": id, "role": role, "file": file})),
            }
            set_list(m, "pictures", list);
        });
        if let Err(e) = changed {
            match before {
                Some(b) => self.files.insert(name, b),
                None => self.files.remove(&name),
            };
            return Err(e);
        }
        if let Some(old) = old.filter(|o| *o != name) {
            self.let_go(&[old]);
        }
        Ok(name)
    }

    /// Shows one of a role's pictures first.
    pub fn first_picture(&mut self, role: &str, name: &str) -> Result<(), Error> {
        Package::check_role(role)?;
        if !self.pictures_of(role).iter().any(|n| n == name) {
            return Err(said(format!("{role} has no picture {name:?}")));
        }
        self.change(|m| {
            let mut list = pictures_in(m);
            let at = list.iter().position(|p| field(p, "role") == role && field(p, "file") == name);
            let first = list.iter().position(|p| field(p, "role") == role);
            if let (Some(at), Some(first)) = (at, first) {
                let p = list.remove(at);
                list.insert(first, p);
            }
            set_list(m, "pictures", list);
        })
    }

    /// Takes out one of a role's pictures, or with no name every one.
    pub fn remove_pictures(&mut self, role: &str, name: Option<&str>) -> Result<(), Error> {
        Package::check_role(role)?;
        let gone: Vec<String> =
            self.pictures_of(role).into_iter().filter(|n| name.is_none_or(|want| want == n)).collect();
        self.change(|m| {
            let mut list = pictures_in(m);
            list.retain(|p| field(p, "role") != role || !gone.iter().any(|g| g == field(p, "file")));
            set_list(m, "pictures", list);
        })?;
        self.let_go(&gone);
        Ok(())
    }

    /// Keeps a subtitle file and lists it with these fields, in place of one of the same name.
    pub fn put_subtitle(&mut self, member: &str, data: Vec<u8>, mut entry: Map<String, Value>) -> Result<(), Error> {
        let before = self.files.get(member).cloned();
        self.add_file(member, data)?;
        let list = self.doc.manifest.get("subtitles").and_then(Value::as_array);
        let id = list
            .into_iter()
            .flatten()
            .find(|s| field(s, "file") == member)
            .map(|s| field(s, "id").to_owned())
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| self.free_id("subtitles"));
        entry.shift_insert(0, "id".into(), id.into());
        entry.insert("file".into(), member.into());
        let changed = self.change(|m| {
            let mut list = m.get("subtitles").and_then(Value::as_array).cloned().unwrap_or_default();
            list.retain(|s| field(s, "file") != member);
            list.push(Value::Object(entry));
            set_list(m, "subtitles", list);
        });
        if changed.is_err() {
            match before {
                Some(b) => self.files.insert(member.to_owned(), b),
                None => self.files.remove(member),
            };
        }
        changed
    }

    /// Takes a subtitle file out.
    pub fn remove_subtitle(&mut self, member: &str) -> Result<(), Error> {
        self.change(|m| {
            let mut list = m.get("subtitles").and_then(Value::as_array).cloned().unwrap_or_default();
            list.retain(|s| field(s, "file") != member);
            set_list(m, "subtitles", list);
        })?;
        self.let_go(&[member.to_owned()]);
        Ok(())
    }

    /// Records who worked on the file, now (`at` is RFC 3339): the person, if named, and the program.
    pub fn stamp(&mut self, person: &str, program: &str, version: &str, at: &str) -> Result<(), Error> {
        let at = match at.parse::<jiff::Timestamp>() {
            Ok(t) => jiff::Timestamp::from_second(t.as_second()).map_or_else(|_| at.to_owned(), |t| t.to_string()),
            Err(_) => at.to_owned(),
        };
        let clip = |s: &str| s.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
        let (person, program) = (clip(person), clip(program));
        let mut makers = self
            .doc
            .manifest
            .get("record")
            .and_then(|r| r.get("makers"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let before = makers.len();
        for (kind, name, version) in [("person", &person, ""), ("program", &program, version)] {
            if name.is_empty()
                || makers.len() >= 100
                || makers.iter().any(|m| field(m, "kind") == kind && field(m, "name") == name)
            {
                continue;
            }
            let taken: Vec<&str> = makers.iter().map(|m| field(m, "id")).collect();
            let mut n = 1;
            while taken.contains(&format!("maker{n}").as_str()) {
                n += 1;
            }
            let mut maker = json!({"id": format!("maker{n}"), "kind": kind, "name": name});
            if !version.is_empty() {
                maker["version"] = version.into();
            }
            makers.push(maker);
        }
        let has_created = self.doc.manifest.get("record").is_some_and(|r| r.get("created").is_some());
        if has_created && makers.len() == before {
            return Ok(());
        }
        self.change(|m| {
            m.insert("version".into(), VERSION.max(m.get("version").and_then(Value::as_u64).unwrap_or(0)).into());
            if let Some(record) = m.entry("record").or_insert_with(|| json!({})).as_object_mut() {
                record.entry("created").or_insert_with(|| at.clone().into());
                if !makers.is_empty() {
                    record.insert("makers".into(), Value::Array(makers));
                }
            }
        })
    }
}
