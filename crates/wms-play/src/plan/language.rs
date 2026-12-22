// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Language tags in the forms files carry: "eng", "en" and "en-US" are one language.

/// (two-letter, three-letter codes, English name).
const LANGUAGES: &[(&str, &[&str], &str)] = &[
    ("en", &["eng"], "English"),
    ("nl", &["dut", "nld"], "Dutch"),
    ("fr", &["fre", "fra"], "French"),
    ("de", &["ger", "deu"], "German"),
    ("es", &["spa"], "Spanish"),
    ("it", &["ita"], "Italian"),
    ("pt", &["por"], "Portuguese"),
    ("ja", &["jpn"], "Japanese"),
    ("zh", &["chi", "zho"], "Chinese"),
    ("ko", &["kor"], "Korean"),
    ("ru", &["rus"], "Russian"),
    ("sv", &["swe"], "Swedish"),
    ("da", &["dan"], "Danish"),
    ("no", &["nor", "nob", "nno", "nb", "nn"], "Norwegian"),
    ("fi", &["fin"], "Finnish"),
    ("pl", &["pol"], "Polish"),
    ("cs", &["cze", "ces"], "Czech"),
    ("hu", &["hun"], "Hungarian"),
    ("el", &["gre", "ell"], "Greek"),
    ("tr", &["tur"], "Turkish"),
    ("he", &["heb"], "Hebrew"),
    ("ar", &["ara"], "Arabic"),
    ("hi", &["hin"], "Hindi"),
    ("th", &["tha"], "Thai"),
    ("ro", &["rum", "ron"], "Romanian"),
    ("uk", &["ukr"], "Ukrainian"),
    ("vi", &["vie"], "Vietnamese"),
    ("id", &["ind"], "Indonesian"),
    ("ca", &["cat"], "Catalan"),
    ("bg", &["bul"], "Bulgarian"),
    ("hr", &["hrv"], "Croatian"),
    ("sr", &["srp"], "Serbian"),
    ("sk", &["slo", "slk"], "Slovak"),
    ("sl", &["slv"], "Slovenian"),
    ("lt", &["lit"], "Lithuanian"),
    ("lv", &["lav"], "Latvian"),
    ("et", &["est"], "Estonian"),
    ("is", &["ice", "isl"], "Icelandic"),
    ("fa", &["per", "fas"], "Persian"),
    ("ms", &["may", "msa"], "Malay"),
    ("ka", &["geo", "kat"], "Georgian"),
    ("hy", &["arm", "hye"], "Armenian"),
    ("ta", &["tam"], "Tamil"),
    ("bn", &["ben"], "Bengali"),
    ("af", &["afr"], "Afrikaans"),
    ("eu", &["baq", "eus"], "Basque"),
    ("gl", &["glg"], "Galician"),
    ("sq", &["alb", "sqi"], "Albanian"),
    ("mk", &["mac", "mkd"], "Macedonian"),
    ("ga", &["gle"], "Irish"),
    ("la", &["lat"], "Latin"),
];

/// A language tag reduced to its short base code: "pt-BR" is "pt", "ger" is "de".
pub fn normalize_language(tag: &str) -> String {
    let tag = tag.trim().to_lowercase();
    let base = match tag.find(['-', '_']) {
        Some(i) if i > 0 => &tag[..i],
        _ => tag.as_str(),
    };
    for (two, threes, _) in LANGUAGES {
        if base == *two || threes.contains(&base) {
            return (*two).to_string();
        }
    }
    base.to_string()
}

/// Whether two tags are the same language, in any of the usual forms. "und" and "" are never the same as anything.
pub fn same_language(a: &str, b: &str) -> bool {
    let (a, b) = (normalize_language(a), normalize_language(b));
    !a.is_empty() && a != "und" && a == b
}

/// Reads a word in a file name as a language: a code in any usual form, or the language's English name. None when it isn't one.
pub fn language_from_word(w: &str) -> Option<String> {
    let w = w.trim().to_lowercase();
    if w.len() < 2 {
        return None;
    }
    for (two, threes, name) in LANGUAGES {
        let code = w == *two || threes.contains(&w.as_str());
        let regional = w.contains(['-', '_']) && normalize_language(&w) == *two;
        if code || regional || w == name.to_lowercase() {
            return Some((*two).to_string());
        }
    }
    None
}

/// A language tag in English words; None when it isn't known.
pub fn language_name(tag: &str) -> Option<&'static str> {
    let n = normalize_language(tag);
    LANGUAGES.iter().find(|(two, _, _)| *two == n).map(|(_, _, name)| *name)
}
