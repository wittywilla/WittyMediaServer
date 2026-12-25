// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The language of descriptions and posters. Everything is asked for in English first, as before; in another language
//! the sources are asked a second time and what they have is laid over the English, so a text that is missing there
//! stays in English. Titles of films and shows are left alone: they are what files are matched by.

/// The language before any region: `pt` of `pt-BR`.
pub(crate) fn short(tag: &str) -> &str {
    tag.split(['-', '_']).next().unwrap_or(tag)
}

/// What TMDB calls it.
pub(crate) fn tmdb(tag: &str) -> &str {
    if tag == "zh" { "zh-CN" } else { tag }
}

/// What TheTVDB calls it: three letters, except Brazil's Portuguese. A language not listed is left to English.
pub(crate) fn tvdb(tag: &str) -> Option<&'static str> {
    if tag == "pt-BR" {
        return Some("pt");
    }
    const CODES: [(&str, &str); 26] = [
        ("ar", "ara"),
        ("cs", "ces"),
        ("da", "dan"),
        ("de", "deu"),
        ("el", "ell"),
        ("es", "spa"),
        ("fi", "fin"),
        ("fr", "fra"),
        ("he", "heb"),
        ("hi", "hin"),
        ("hu", "hun"),
        ("it", "ita"),
        ("ja", "jpn"),
        ("ko", "kor"),
        ("nl", "nld"),
        ("no", "nor"),
        ("pl", "pol"),
        ("pt", "por"),
        ("ru", "rus"),
        ("sv", "swe"),
        ("th", "tha"),
        ("tr", "tur"),
        ("uk", "ukr"),
        ("vi", "vie"),
        ("zh", "zho"),
        ("ca", "cat"),
    ];
    CODES.iter().find(|(two, _)| *two == short(tag)).map(|(_, three)| *three)
}

/// Whether an episode's name is only the number in words ("Folge 3"), which a source gives when it has no translation.
pub(crate) fn placeholder(name: &str, number: i32, english: &str) -> bool {
    let number = number.to_string();
    name.split_whitespace().count() <= 3 && name.contains(&number) && !english.contains(&number)
}
