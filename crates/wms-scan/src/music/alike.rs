// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Names of artists and albums that are the same name written two ways. Each name has one plain form, so names are
//! compared by looking them up, never each with every other.
//!
//! Only what can hardly tell two names apart is left out of the plain form. A sign that means something (`#`, `$`, `%`)
//! stays, and so do marks on letters that aren't Latin, where they make another letter.

use std::sync::LazyLock;

use regex_lite::Regex;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const LOOKS: &str = ".,'’‘ʼ\"“”„«»-‐‑‒–—―_!?:;/\\()[]{}…·•*`´|¡¿。、・「」『』（）！？～~";

fn is_mark(c: char) -> bool {
    LOOKS.contains(c)
}

/// A name in small letters, without spaces and punctuation, with "&" as "and" and, when `bare`, without accents.
fn plain(name: &str, bare: bool) -> String {
    let words = name.to_lowercase().replace('&', " and ");
    let words: Vec<&str> = words.split_whitespace().map(|w| if w == "+" { "and" } else { w }).collect();
    let mut out = String::new();
    let mut gap = false;
    for c in words.join(" ").nfd() {
        if is_combining_mark(c) {
            if !(bare && out.ends_with(|p: char| p.is_ascii_alphabetic())) {
                out.push(c);
            }
            continue;
        }
        if c.is_whitespace() || is_mark(c) {
            gap = true;
            continue;
        }
        // "1.5" is not "15".
        if gap && c.is_numeric() && out.ends_with(char::is_numeric) {
            out.push(' ');
        }
        gap = false;
        match c {
            'ø' if bare => out.push('o'),
            'ł' if bare => out.push('l'),
            'đ' | 'ð' if bare => out.push('d'),
            'æ' if bare => out.push_str("ae"),
            'œ' if bare => out.push_str("oe"),
            'ß' if bare => out.push_str("ss"),
            c => out.push(c),
        }
    }
    out
}

/// A name without the "The" before it, or after it ("Band, The"); and which of the two it had.
fn without_the(name: &str) -> (&str, u8) {
    let name = name.trim();
    if name.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("the ")) && !name[4..].trim().is_empty() {
        return (name[4..].trim(), 1);
    }
    let end = name.len().saturating_sub(5);
    if end > 0 && name.get(end..).is_some_and(|s| s.eq_ignore_ascii_case(", the")) {
        return (name[..end].trim(), 2);
    }
    (name, 0)
}

/// The plain form of an artist's name: the same for "The Tin Lanterns", "Tin Lanterns, The" and "tin-lanterns". Empty
/// for a name of nothing but signs.
pub fn artist_form(name: &str) -> String {
    plain(without_the(name).0, true)
}

/// The plain form of an album's name. "The" counts here: an album is told from another by less than an artist is.
pub fn album_form(name: &str) -> String {
    plain(name, true)
}

/// What is different between two ways of writing one name, as words for what they are: `the`, `and`, `accents`,
/// `punctuation`, `spaces` or `capitals`.
pub fn differences(a: &str, b: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    let ((a, the_a), (b, the_b)) = (without_the(a), without_the(b));
    if the_a != the_b {
        out.push("the");
    }
    let joined = |s: &str| s.contains('&') || s.split_whitespace().any(|w| w == "+");
    if joined(a) != joined(b) {
        out.push("and");
    }
    if plain(a, false) != plain(b, false) {
        out.push("accents");
    }
    let marks = |s: &str| s.chars().filter(|c| is_mark(*c)).collect::<String>();
    let words = |s: &str| s.split_whitespace().count();
    if marks(a) != marks(b) {
        out.push("punctuation");
    } else if words(a) != words(b) {
        out.push("spaces");
    }
    if out.is_empty() && a != b {
        out.push("capitals");
    }
    out
}

/// Whose name it is without the guests after "feat.", "ft." or "featuring". None for a name that names no guests.
pub fn without_guests(name: &str) -> Option<&str> {
    static GUESTS: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"(?i)^(.*?\S)\s*[\s(\[](?:feat\.?|ft\.?|featuring)\s+\S").ok());
    let host = GUESTS.as_ref()?.captures(name)?.get(1)?.as_str().trim();
    (!artist_form(host).is_empty()).then_some(host)
}

/// The name of an album without the disc it says it is, and that disc: "Harbour (Disc 2)" is disc 2 of "Harbour".
pub fn disc_in_title(title: &str) -> Option<(&str, u32)> {
    static DISC: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(r"(?i)^(.*?[^\s,;:\-–(\[])[\s,;:\-–]*[\s,;:\-–(\[](?:disc|disk|cd)[\s\-#.]*(\d{1,2})\s*[)\]]?\s*$")
            .ok()
    });
    let found = DISC.as_ref()?.captures(title)?;
    let base = found.get(1)?.as_str().trim();
    let disc: u32 = found.get(2)?.as_str().parse().ok()?;
    let whole = base.matches(['(', '[']).count() == base.matches([')', ']']).count();
    (disc > 0 && whole && !album_form(base).is_empty()).then_some((base, disc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_artist_written_two_ways_has_one_form() {
        for (a, b, why) in [
            ("The Tin Lanterns", "Tin Lanterns", vec!["the"]),
            ("Tin Lanterns, The", "The Tin Lanterns", vec!["the"]),
            ("Ada & Bram", "Ada and Bram", vec!["and"]),
            ("Ada + Bram", "Ada & Bram", vec![]),
            ("Zoë Fjord", "Zoe Fjord", vec!["accents"]),
            ("Søren", "Soren", vec!["accents"]),
            ("A.B.C.", "ABC", vec!["punctuation"]),
            ("Tin-Lantern", "Tin Lantern", vec!["punctuation"]),
            ("Tin Lantern", "TinLantern", vec!["spaces"]),
            ("Ada’s Band", "Ada's band", vec!["punctuation"]),
            ("ADA LOWE", "Ada Lowe", vec!["capitals"]),
        ] {
            assert_eq!(artist_form(a), artist_form(b), "{a} / {b}");
            if !why.is_empty() {
                assert_eq!(differences(a, b), why, "{a} / {b}");
            }
        }
    }

    #[test]
    fn different_names_keep_different_forms() {
        for (a, b) in [
            ("Ada Lowe", "Ada Love"),
            ("Route 1.5", "Route 15"),
            ("Key of C", "Key of C#"),
            ("Tin Lantern", "Tin Lantern Trio"),
            ("か", "が"),
            ("Harbour", "Harbour 2"),
        ] {
            assert_ne!(artist_form(a), artist_form(b), "{a} / {b}");
            assert_ne!(album_form(a), album_form(b), "{a} / {b}");
        }
        assert_ne!(album_form("The Harbour"), album_form("Harbour"));
        assert_ne!(album_form("Harbour (Live)"), album_form("Harbour"));
        assert_eq!(artist_form("!!!"), "");
        assert_eq!(artist_form("The"), "the");
    }

    #[test]
    fn guests_are_told_from_the_artist() {
        for (name, host) in [
            ("Ada Lowe feat. Bram", Some("Ada Lowe")),
            ("Ada Lowe (ft. Bram)", Some("Ada Lowe")),
            ("Ada Lowe [Featuring Bram & Co]", Some("Ada Lowe")),
            ("Ada Lowe FT Bram", Some("Ada Lowe")),
            ("Ada Lowe", None),
            ("Defeat Bram", None),
            ("Left Hand", None),
            ("feat. Bram", None),
            ("Feat of Strength", None),
        ] {
            assert_eq!(without_guests(name), host, "{name}");
        }
    }

    #[test]
    fn a_disc_in_the_name_of_an_album() {
        for (title, want) in [
            ("Harbour (Disc 2)", Some(("Harbour", 2))),
            ("Harbour [CD1]", Some(("Harbour", 1))),
            ("Harbour - Disc 1", Some(("Harbour", 1))),
            ("Harbour, disk 12", Some(("Harbour", 12))),
            ("Harbour CD 2", Some(("Harbour", 2))),
            ("Harbour (Live) (Disc 2)", Some(("Harbour (Live)", 2))),
            ("Harbour (Live, Disc 2)", None),
            ("CD 2", None),
            ("Harbour 2", None),
            ("Harbour ABCD 2", None),
            ("Harbour (Disc 0)", None),
        ] {
            assert_eq!(disc_in_title(title), want, "{title}");
        }
    }
}
