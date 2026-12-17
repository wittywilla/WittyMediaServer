// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a word in a file name as a language: a code in any of the usual forms, or the language's English name.

/// (two-letter code, ISO 639-2/B, ISO 639-2/T, English name).
const LANGUAGES: &[(&str, &str, &str, &str)] = &[
    ("en", "eng", "eng", "english"), ("nl", "dut", "nld", "dutch"), ("fr", "fre", "fra", "french"),
    ("de", "ger", "deu", "german"), ("es", "spa", "spa", "spanish"), ("it", "ita", "ita", "italian"),
    ("pt", "por", "por", "portuguese"), ("ja", "jpn", "jpn", "japanese"), ("zh", "chi", "zho", "chinese"),
    ("ko", "kor", "kor", "korean"), ("ru", "rus", "rus", "russian"), ("sv", "swe", "swe", "swedish"),
    ("da", "dan", "dan", "danish"), ("no", "nor", "nor", "norwegian"), ("fi", "fin", "fin", "finnish"),
    ("pl", "pol", "pol", "polish"), ("cs", "cze", "ces", "czech"), ("hu", "hun", "hun", "hungarian"),
    ("el", "gre", "ell", "greek"), ("tr", "tur", "tur", "turkish"), ("he", "heb", "heb", "hebrew"),
    ("ar", "ara", "ara", "arabic"), ("hi", "hin", "hin", "hindi"), ("th", "tha", "tha", "thai"),
    ("ro", "rum", "ron", "romanian"), ("uk", "ukr", "ukr", "ukrainian"), ("vi", "vie", "vie", "vietnamese"),
    ("id", "ind", "ind", "indonesian"), ("ca", "cat", "cat", "catalan"), ("bg", "bul", "bul", "bulgarian"),
    ("hr", "hrv", "hrv", "croatian"), ("sr", "srp", "srp", "serbian"), ("sk", "slo", "slk", "slovak"),
    ("sl", "slv", "slv", "slovenian"), ("lt", "lit", "lit", "lithuanian"), ("lv", "lav", "lav", "latvian"),
    ("et", "est", "est", "estonian"), ("is", "ice", "isl", "icelandic"), ("ga", "gle", "gle", "irish"),
    ("ms", "may", "msa", "malay"), ("fa", "per", "fas", "persian"), ("bn", "ben", "ben", "bengali"),
    ("ta", "tam", "tam", "tamil"), ("te", "tel", "tel", "telugu"), ("ur", "urd", "urd", "urdu"),
    ("af", "afr", "afr", "afrikaans"), ("sq", "alb", "sqi", "albanian"), ("hy", "arm", "hye", "armenian"),
    ("ka", "geo", "kat", "georgian"), ("eu", "baq", "eus", "basque"), ("gl", "glg", "glg", "galician"),
    ("la", "lat", "lat", "latin"), ("mk", "mac", "mkd", "macedonian"), ("mt", "mlt", "mlt", "maltese"),
    ("tl", "tgl", "tgl", "tagalog"), ("sw", "swa", "swa", "swahili"), ("cy", "wel", "cym", "welsh"),
    ("nb", "nob", "nob", "bokmal"), ("nn", "nno", "nno", "nynorsk"), ("az", "aze", "aze", "azerbaijani"),
    ("kk", "kaz", "kaz", "kazakh"), ("mn", "mon", "mon", "mongolian"), ("ne", "nep", "nep", "nepali"),
    ("si", "sin", "sin", "sinhala"), ("km", "khm", "khm", "khmer"), ("my", "bur", "mya", "burmese"),
];

/// The two-letter code a language tag stands for ("pt-BR" and "por" are "pt"); None when it is not a known language.
pub fn normalize_language(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().to_lowercase();
    let base = tag.split(['-', '_']).next().unwrap_or("");
    LANGUAGES.iter().find(|(a, b, c, _)| *a == base || *b == base || *c == base).map(|(a, ..)| *a)
}

/// Reads a word in a file name as a language: a code, or a language's English name. Codes are taken only as two or
/// three letters or with a region ("pt-BR"); a word such as "sub" or "dub" is no language.
pub fn language_from_word(word: &str) -> Option<String> {
    let w = word.trim().to_lowercase();
    if w.chars().count() < 2 {
        return None;
    }
    let code_shaped = w.len() == 2 || w.len() == 3 || w.contains(['-', '_']);
    if code_shaped && let Some(code) = normalize_language(&w) {
        return Some(code.to_owned());
    }
    LANGUAGES.iter().find(|(.., name)| *name == w).map(|(a, ..)| (*a).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_languages() {
        for (w, want) in [("en", "en"), ("eng", "en"), ("Dutch", "nl"), ("pt-BR", "pt"), ("GER", "de"), ("german", "de"), ("zh_TW", "zh")] {
            assert_eq!(language_from_word(w).as_deref(), Some(want), "{w}");
        }
        for w in ["sub", "dub", "x", "commentary", ""] {
            assert_eq!(language_from_word(w), None, "{w}");
        }
    }
}
