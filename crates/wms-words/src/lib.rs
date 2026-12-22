// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's own texts, in the language of whoever asks.
//!
//! The server writes English, and the English is the key: the web app's catalogues (`web/src/i18n/locales`) say what
//! it is in each language, and a text nobody translated yet still shows, in English. So English needs nothing at all,
//! and any other language is unpacked when somebody first needs it and forgotten once nobody does.
//!
//! [`Words::say`] knows a text exactly, or filled in ("Welcome, Ana" from `Welcome, {user}`), or as a count
//! ("3 albums"). What people typed and what media is called is not the server's to translate: a text that puts such a
//! name in a sentence wraps it with [`isolate`], and what is wrapped is never looked at.
//!
//! `cargo run -p wms-words-scan` finds the texts in the sources and keeps the list of them.

mod catalogue;
mod kept;
mod language;
mod pattern;

use std::{borrow::Cow, sync::Arc};

use catalogue::Catalogue;

pub use kept::loaded;
pub use language::{LANGUAGES, accepted, chosen, language_for};

/// First strong isolate: from here to [`PDI`] a text keeps its own direction, whatever the sentence around it.
pub const FSI: char = '\u{2068}';
/// Pop directional isolate, the end of what [`FSI`] starts.
pub const PDI: char = '\u{2069}';

/// How the server speaks one language.
#[derive(Debug, Clone)]
pub struct Words {
    language: &'static str,
    /// Nothing for English, which is what the server writes.
    catalogue: Option<Arc<Catalogue>>,
}

impl Words {
    /// The words of a language, by its code in [`LANGUAGES`]; any other code is English.
    pub fn of(language: &str) -> Words {
        let language = LANGUAGES.iter().map(|(code, _)| *code).find(|code| *code == language).unwrap_or("en");
        match kept::catalogue(language) {
            None => Words { language: "en", catalogue: None },
            catalogue => Words { language, catalogue },
        }
    }

    /// The code of the language, for `Content-Language`.
    pub fn language(&self) -> &'static str {
        self.language
    }

    /// Whether the language is English, so that there is nothing to do but [`plain`].
    pub fn is_english(&self) -> bool {
        self.catalogue.is_none()
    }

    /// Whether it is written right to left, so that names in its sentences have to be [`isolate`]d.
    pub fn right_to_left(&self) -> bool {
        self.catalogue.as_ref().is_some_and(|c| c.right_to_left())
    }

    /// One of the server's texts in this language, or as it is when there's no translation.
    pub fn say<'a>(&self, text: &'a str) -> Cow<'a, str> {
        let Some(catalogue) = &self.catalogue else { return plain(text) };
        if let Some(alone) = only_isolated(text) {
            return Cow::Borrowed(alone);
        }
        let said = catalogue.say(text);
        if catalogue.right_to_left() {
            return said;
        }
        match said {
            Cow::Borrowed(s) => Cow::Owned(plain(s).into_owned()),
            Cow::Owned(s) => Cow::Owned(plain(&s).into_owned()),
        }
    }

    /// Says a text in place.
    pub fn put(&self, text: &mut String) {
        if let Cow::Owned(said) = self.say(text) {
            *text = said;
        } else if let Some(alone) = only_isolated(text) {
            *text = alone.to_owned();
        }
    }
}

/// Marks a name, a path or anything else that isn't the server's own words inside one of its sentences: it is never
/// translated, and in Arabic and Hebrew it keeps its own direction. [`Words::say`] takes the marks away again wherever
/// they aren't needed, so a text with one must go through it (or [`plain`]) on its way out.
pub fn isolate(data: &str) -> String {
    if data.is_empty() || data.starts_with(FSI) { data.to_owned() } else { format!("{FSI}{data}{PDI}") }
}

/// A text without the marks of [`isolate`].
pub fn plain(text: &str) -> Cow<'_, str> {
    if text.contains([FSI, PDI]) { Cow::Owned(text.replace([FSI, PDI], "")) } else { Cow::Borrowed(text) }
}

/// The English for a count: `one` for 1, else `many`, with the number in place of its `{count}`. Languages with more
/// forms than two (Polish, Arabic) find theirs from it.
pub fn counted(one: &str, many: &str, count: u64) -> String {
    (if count == 1 { one } else { many }).replace("{count}", &count.to_string())
}

/// What is inside a text that is one isolated name and nothing else: beside no other words it needs no marks.
fn only_isolated(text: &str) -> Option<&str> {
    let inside = text.strip_prefix(FSI)?.strip_suffix(PDI)?;
    (!inside.contains([FSI, PDI])).then_some(inside)
}
