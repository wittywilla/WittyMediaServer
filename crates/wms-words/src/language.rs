// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which of the server's languages somebody means.

/// The languages the server and its apps speak: each one's code and what it calls itself.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("ar", "العربية"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("es", "Español"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hu", "Magyar"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("nl", "Nederlands"),
    ("no", "Norsk"),
    ("pl", "Polski"),
    ("pt-BR", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"),
    ("ru", "Русский"),
    ("sv", "Svenska"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("vi", "Tiếng Việt"),
    ("zh", "中文"),
];

/// The code in [`LANGUAGES`] for any way of writing a language (`en-GB`, `pt_PT`, `nb`, `zh-Hant-TW`), or nothing for
/// one the server doesn't speak. Portuguese without a country is Brazil's; of every other country, Portugal's.
pub fn language_for(tag: &str) -> Option<&'static str> {
    let mut parts = tag.trim().split(['-', '_']);
    let base = parts.next().unwrap_or_default().to_ascii_lowercase();
    let known = match base.as_str() {
        "pt" => match parts.next() {
            Some(region) if !region.eq_ignore_ascii_case("BR") => "pt-PT",
            _ => "pt-BR",
        },
        // Both ways of writing Norwegian, and what old devices still call Hebrew.
        "nb" | "nn" => "no",
        "iw" => "he",
        other => other,
    };
    LANGUAGES.iter().map(|(code, _)| *code).find(|code| *code == known)
}

/// The best language of an `Accept-Language` header: the most wanted one the server speaks, else English.
pub fn accepted(header: &str) -> &'static str {
    let mut best: Option<(f32, &'static str)> = None;
    // A header is a handful of languages; one with hundreds is nobody's.
    for one in header.split(',').take(20) {
        let (tag, rest) = one.split_once(';').unwrap_or((one, ""));
        let wanted = match rest.trim().strip_prefix("q=") {
            Some(q) => q.trim().parse().unwrap_or(0.0),
            None => 1.0,
        };
        let Some(language) = language_for(tag) else { continue };
        if wanted > 0.0 && best.is_none_or(|(most, _)| wanted > most) {
            best = Some((wanted, language));
        }
    }
    best.map_or("en", |(_, language)| language)
}

/// The language to answer in: the one the server is set to, or when it is set to none, the one asked for (one tag, or
/// an `Accept-Language` header).
pub fn chosen(setting: &str, asked: &str) -> &'static str {
    language_for(setting).unwrap_or_else(|| accepted(asked))
}

/// The languages somebody reads, most wanted first: the server's setting alone when it has one, else those of the
/// request's `Accept-Language` (or one tag). These are tags as sent, not only the server's languages, so a title's own
/// words can be found in one the server's pages don't speak.
pub fn wanted(setting: &str, asked: &str) -> Vec<String> {
    if language_for(setting).is_some() {
        return vec![setting.to_owned()];
    }
    let mut tags: Vec<(f32, &str)> = asked
        .split(',')
        .take(20)
        .filter_map(|one| {
            let (tag, rest) = one.split_once(';').unwrap_or((one, ""));
            let q = match rest.trim().strip_prefix("q=") {
                Some(q) => q.trim().parse().unwrap_or(0.0),
                None => 1.0,
            };
            let tag = tag.trim();
            (q > 0.0 && !tag.is_empty() && tag != "*" && tag.len() <= 35).then_some((q, tag))
        })
        .collect();
    // A stable sort: equals stay in the order sent.
    tags.sort_by(|a, b| b.0.total_cmp(&a.0));
    tags.into_iter().map(|(_, tag)| tag.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_way_of_writing_a_language_finds_it() {
        for (tag, language) in [
            ("en-GB", "en"),
            ("de-AT", "de"),
            ("pt", "pt-BR"),
            ("pt-br", "pt-BR"),
            ("pt_PT", "pt-PT"),
            ("pt-AO", "pt-PT"),
            ("nb-NO", "no"),
            ("nn", "no"),
            ("zh-Hant-TW", "zh"),
            ("zh-CN", "zh"),
            ("iw", "he"),
            ("FR", "fr"),
        ] {
            assert_eq!(language_for(tag), Some(language), "{tag}");
        }
        for tag in ["xx", "", "tlh-DE", "*", "english"] {
            assert_eq!(language_for(tag), None, "{tag}");
        }
    }

    #[test]
    fn the_most_wanted_language_wins() {
        assert_eq!(accepted("de-DE,de;q=0.9,en;q=0.8"), "de");
        assert_eq!(accepted("en;q=0.4, fr;q=0.9"), "fr");
        assert_eq!(accepted("xx, es;q=0.5"), "es", "one it doesn't speak is passed over");
        assert_eq!(accepted("de;q=0, *"), "en", "not wanted at all");
        assert_eq!(accepted(""), "en");
        assert_eq!(chosen("de", "fr"), "de", "the server's setting wins");
        assert_eq!(chosen("", "fr"), "fr");
    }
}
