// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Names: how two spellings of a studio or network are told to be the same, and what a channel list's name is
//! worth asking about.

use std::sync::LazyLock;

use regex_lite::Regex;

fn regex(pattern: &str) -> Regex {
    // The patterns are fixed in this file and tested; one that did not compile would fail the first test.
    #[allow(clippy::expect_used, reason = "a fixed pattern")]
    Regex::new(pattern).expect("a fixed pattern")
}

/// Words that end a company's name in a legal form and are not part of what it is called.
const LEGAL_FORMS: &[&str] = &["inc", "llc", "ltd", "limited", "corp", "corporation", "co", "gmbh", "sa", "plc"];

/// How two spellings of a name are told to be the same: lower case, only letters and digits with single spaces
/// between, and without a legal form (Inc, Ltd, GmbH...) at the end. `""` means there is no name in it.
pub fn brand_key(name: &str) -> String {
    let mut key = String::with_capacity(name.len());
    let mut gap = false;
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphabetic() || c.is_numeric() {
            if gap && !key.is_empty() {
                key.push(' ');
            }
            gap = false;
            key.push(c);
        } else {
            gap = true;
        }
    }
    if let Some((rest, last)) = key.rsplit_once(' ')
        && LEGAL_FORMS.contains(&last)
    {
        return rest.to_string();
    }
    key
}

/// Trims and bounds a name that came from a source or a person: no control characters, at most 120 characters.
pub fn clean_brand_name(name: &str) -> String {
    let kept: String = name.chars().filter(|c| (*c as u32) >= 32 && *c as u32 != 127).collect();
    kept.trim().chars().take(120).collect()
}

static CHANNEL_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    // What a channel list puts in front of a station's name: a country.
    regex(r"(?i)^\s*(?:\[[a-z]{2,3}\]|\([a-z]{2,3}\)|[a-z]{2,3}\s*[:|]|[a-z]{2,3}\s+-)\s*")
});
static CHANNEL_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    // And behind it: a picture quality, a country or a timeshift.
    regex(
        r"(?i)(?:\s+|\s*[-.@|]\s*)(?:hd|fhd|uhd|sd|hevc|h\.?26[45]|4k|8k|\d{3,4}[pi]|\+\s*\d{1,2}|\.?[a-z]{2}@\w+)\s*$|\s*(?:\([^()]*\)|\[[^\[\]]*\])\s*$|\.[a-z]{2}\s*$",
    )
});
static CALL_SIGN: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^[kw][a-z]{2,3}(?:-(?:tv|dt|hd|cd|ld))?$"));
static GENERIC_ONLY: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)^(?:(?:channel|ch|tv|television|station|stream|live|local|public|access|community|test|news|sports?|movies?|films?|music|kids|weather|shopping|radio|info|events?|adult|ppv|hd|sd|the|and|of|all|free|\d+)[\s/&+.-]*)+$",
    )
});

/// The name a tuner or playlist channel would have its logo under, or `""` if it is not one worth asking about.
/// What comes out goes to the logo service, which only takes a logo by itself when the name is exact, so this keeps
/// to removing what is plainly not part of the name, and leaves out what could only ever match the wrong thing.
pub fn channel_brand_name(name: &str) -> String {
    let mut n = clean_brand_name(name);
    n = CHANNEL_PREFIX.replace(&n, "").into_owned();
    for _ in 0..4 {
        let next = CHANNEL_SUFFIX.replace(&n, "").into_owned();
        if next == n {
            break;
        }
        n = next.trim().to_string();
    }
    // A station's number after its call sign: WABC-TV 7.
    let words: Vec<&str> = n.split_whitespace().collect();
    if let [sign, number] = words[..]
        && CALL_SIGN.is_match(sign)
        && number.trim_matches(|c: char| c.is_ascii_digit() || c == '.').is_empty()
    {
        n = sign.to_string();
    }
    if n.contains(['/', '\\', '@', ':']) || n.len() > 60 || GENERIC_ONLY.is_match(&n) {
        return String::new();
    }
    if brand_key(&n).chars().count() < 2 {
        return String::new();
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_a_name_are_alike() {
        assert_eq!(brand_key("Paper Lantern Co."), brand_key("paper  lantern"));
        assert_eq!(brand_key("Acme, Inc."), brand_key("ACME"));
        assert_eq!(brand_key("Acme, Inc."), "acme");
        assert_eq!(brand_key("  --  "), "");
        // A lone legal word is the name.
        assert_eq!(brand_key("Co"), "co");
        assert_eq!(brand_key("Ünïcode Straße"), "ünïcode straße");
    }

    #[test]
    fn channel_names_lose_what_is_not_the_name() {
        let cases = [
            ("QRT", "QRT"),
            ("Zeta HD", "Zeta"),
            ("Lantern One HD", "Lantern One"),
            ("Lantern One FHD", "Lantern One"),
            ("Meadow Channel", "Meadow Channel"),
            ("Meadow (US)", "Meadow"),
            ("Harbour [UK] 1080p", "Harbour"),
            ("US: Brook Network", "Brook Network"),
            ("UK | Tide Atlantic HD", "Tide Atlantic"),
            ("[FR] Alder", "Alder"),
            ("Harbour.us", "Harbour"),
            ("Laugh Central +1", "Laugh Central"),
            ("Vixen (East)", "Vixen"),
            ("Laugh Central", "Laugh Central"),
            ("WQXZ-TV 7", "WQXZ-TV"),
            ("KQXB 9.1", "KQXB"),
            ("Channel 4", ""),
            ("Channel 12 HD", ""),
            ("News", ""),
            ("Movies", ""),
            ("Movies HD", ""),
            ("Movies 24/7 (US)", ""),
            ("Local TV", ""),
            ("Community Access", ""),
            ("12", ""),
            ("", ""),
            ("http://evil.example/", ""),
            ("a", ""),
        ];
        for (input, want) in cases {
            assert_eq!(channel_brand_name(input), want, "{input:?}");
        }
        assert_eq!(channel_brand_name(&"Very Long Name ".repeat(20)), "", "too long for a station's name");
    }

    #[test]
    fn names_are_bounded_and_clean() {
        assert_eq!(clean_brand_name("  A\u{0}B\u{7f} "), "AB");
        assert_eq!(clean_brand_name(&"é".repeat(300)).chars().count(), 120);
    }
}
