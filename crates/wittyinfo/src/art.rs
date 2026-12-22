// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changing the pictures and subtitle files a file holds.

use serde_json::{Map, Value};

use crate::info::{Error, Info};
use crate::{MAX_PICTURES, ROLES, check_member};

/// What to do with a role's pictures.
#[derive(Debug, Clone)]
pub enum ImageChange {
    /// Put a picture: as the one shown, in place of the one shown before, or (`add`) after the others.
    Put {
        /// The picture.
        data: Vec<u8>,
        /// Add it after the ones there.
        add: bool,
    },
    /// Show one of the role's pictures first.
    First(String),
    /// Take one picture out, or every one.
    Remove(Option<String>),
}

/// The extension for a picture's bytes, if it is a JPEG, PNG or WebP.
pub fn picture_ext(data: &[u8]) -> Option<&'static str> {
    match image::guess_format(data).ok()? {
        image::ImageFormat::Jpeg => Some("jpg"),
        image::ImageFormat::Png => Some("png"),
        image::ImageFormat::WebP => Some("webp"),
        _ => None,
    }
}

impl Info {
    fn name_in_use(&self, name: &str) -> bool {
        self.files.keys().any(|k| k.eq_ignore_ascii_case(name))
            || ROLES.iter().any(|r| self.pictures(r).iter().any(|n| n == name))
    }

    /// images/<role>.<ext> for the first picture, else images/<role>-<n>.<ext> with the lowest free n.
    fn free_picture_name(&self, role: &str, ext: &str, first: bool) -> String {
        let base = format!("images/{role}.{ext}");
        if first && (self.pictures(role).first() == Some(&base) || !self.name_in_use(&base)) {
            return base;
        }
        let mut n = 2u32;
        loop {
            let name = format!("images/{role}-{n}.{ext}");
            if !self.name_in_use(&name) {
                return name;
            }
            n += 1;
        }
    }

    /// Changes a role's pictures.
    pub fn change_images(&mut self, role: &str, change: ImageChange) -> Result<(), Error> {
        if !ROLES.contains(&role) {
            return Err(Error::one("", format!("{role:?} is not an artwork role: use {}", ROLES.join(", "))));
        }
        let mut names = self.pictures(role);
        match change {
            ImageChange::Put { data, add } => {
                if add && names.len() >= MAX_PICTURES {
                    return Err(Error::one(
                        "",
                        format!("{role} already has {MAX_PICTURES} pictures, the most a file holds"),
                    ));
                }
                let ext =
                    picture_ext(&data).ok_or_else(|| Error::one("", "the picture has to be a JPEG, PNG or WebP"))?;
                let name = self.free_picture_name(role, ext, !add);
                check_member(&name, &data)?;
                if add || names.is_empty() {
                    names.push(name.clone());
                } else {
                    let old = std::mem::replace(&mut names[0], name.clone());
                    self.files.remove(&old);
                }
                self.files.insert(name, data);
            }
            ImageChange::First(name) => {
                let Some(i) = names.iter().position(|n| *n == name) else {
                    return Err(Error::one("", format!("{role} has no picture {name:?}")));
                };
                let first = names.remove(i);
                names.insert(0, first);
            }
            ImageChange::Remove(which) => {
                if let Some(w) = &which
                    && !names.contains(w)
                {
                    return Err(Error::one("", format!("{role} has no picture {w:?}")));
                }
                names.retain(|n| {
                    let gone = which.as_ref().is_none_or(|w| w == n);
                    if gone {
                        self.files.remove(n);
                    }
                    !gone
                });
            }
        }
        self.set_pictures(role, names);
        Ok(())
    }

    /// Puts a subtitle file in, as subtitles/<name>.
    pub fn put_subtitle(
        &mut self,
        name: &str,
        data: Vec<u8>,
        language: &str,
        forced: bool,
        sdh: bool,
    ) -> Result<(), Error> {
        let member = format!("subtitles/{name}");
        if name.contains('/') {
            return Err(Error::one(member, "a subtitle's name is a plain file name"));
        }
        check_member(&member, &data)?;
        let mut entry = Map::new();
        entry.insert("file".into(), member.clone().into());
        if !language.is_empty() {
            entry.insert("language".into(), language.into());
        }
        if forced {
            entry.insert("forced".into(), true.into());
        }
        if sdh {
            entry.insert("sdh".into(), true.into());
        }
        self.remove_subtitle(name);
        match self.manifest.entry("subtitles").or_insert_with(|| Value::Array(Vec::new())) {
            Value::Array(a) => a.push(entry.into()),
            _ => return Err(Error::one("subtitles", "has to be a list")),
        }
        self.files.insert(member, data);
        Ok(())
    }

    /// Takes a subtitle file out.
    pub fn remove_subtitle(&mut self, name: &str) {
        let member = format!("subtitles/{name}");
        self.files.remove(&member);
        if let Some(Value::Array(a)) = self.manifest.get_mut("subtitles") {
            a.retain(|s| s.get("file").and_then(Value::as_str) != Some(member.as_str()));
        }
    }
}
