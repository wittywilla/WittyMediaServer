// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a word in a file name as a language: a code in any of the usual forms, or the language's English name.
//! The table is shared with the rest of the server (`wms_media`).

use wms_media::{language_base, language_from_name};

/// The shortest code a language tag stands for ("pt-BR" and "por" are "pt"); None when it is not a known language.
pub fn normalize_language(tag: &str) -> Option<&'static str> {
    language_base(tag)
}

/// Reads a word in a file name as a language: any ISO 639 code the table knows, or a language's English name. Codes
/// are taken only as two or three letters or with a region ("pt-BR"); a word such as "sub" or "dub" is no language.
pub fn language_from_word(word: &str) -> Option<String> {
    let w = word.trim().to_lowercase();
    if w.chars().count() < 2 {
        return None;
    }
    let code_shaped = w.len() == 2 || w.len() == 3 || w.contains(['-', '_']);
    if code_shaped
        && let Some(code) = language_base(&w)
        && !matches!(code, "und" | "mis")
    {
        return Some(code.to_owned());
    }
    language_from_name(&w).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_languages() {
        for (w, want) in [
            ("en", "en"),
            ("eng", "en"),
            ("Dutch", "nl"),
            ("pt-BR", "pt"),
            ("GER", "de"),
            ("german", "de"),
            ("zh_TW", "zh"),
            ("geo", "ka"),
            ("kat", "ka"),
            ("Georgian", "ka"),
            ("fil", "fil"),
            ("tlh", "tlh"),
        ] {
            assert_eq!(language_from_word(w).as_deref(), Some(want), "{w}");
        }
        for w in ["sub", "dub", "x", "commentary", "", "und"] {
            assert_eq!(language_from_word(w), None, "{w}");
        }
    }
}
