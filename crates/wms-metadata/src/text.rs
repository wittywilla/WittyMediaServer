// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Cleaning what a service sends (LIB-042): lengths, markup, control characters, addresses.

use std::sync::LazyLock;

use regex_lite::Regex;

static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").expect("a fixed pattern"));
/// A wiki's template or link brackets, or a line of an information box.
static WIKI_CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)\{\{|\}\}|\[\[|^\s*\|\s*[a-z][a-z0-9_ ]{0,30}=|\|\s*(?:name|image|image_size|alt|caption|director|starring)\s*=")
        .expect("a fixed pattern")
});

/// Whether a description still holds wiki code, so it isn't words for a person to read: it is refused, whoever sent
/// it, and the next source is asked.
pub fn is_wiki_code(s: &str) -> bool {
    WIKI_CODE.is_match(s)
}

/// Whether a source gave words that can be shown: something, and no wiki code.
pub fn readable(s: &str) -> bool {
    !s.is_empty() && !is_wiki_code(s)
}

/// At most `n` characters (not bytes) of `s`.
pub fn clip(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

/// Text from outside with control characters taken out (line breaks stay where a field may have
/// them, elsewhere they become spaces), trimmed and limited to `n` characters.
pub fn clean_text(s: &str, n: usize, lines: bool) -> String {
    let t: String = s
        .chars()
        .filter_map(|r| {
            if r == '\n' && lines {
                return Some(r);
            }
            if r.is_control() || r == '\u{2028}' || r == '\u{2029}' {
                return if matches!(r, '\t' | '\n' | '\r') { Some(' ') } else { None };
            }
            Some(r)
        })
        .collect();
    clip(t.trim(), n)
}

/// Tidies a list: no empties, no repeats (whatever the case), `|` made `/` (it separates a list
/// where it is stored), bounded in count and length.
pub fn clean_list(items: &[String], max_items: usize, max_len: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in items {
        let v = clean_text(v, max_len, false).replace('|', "/");
        if v.is_empty() || out.iter().any(|o| o.to_lowercase() == v.to_lowercase()) {
            continue;
        }
        out.push(v);
        if out.len() == max_items {
            break;
        }
    }
    out
}

/// Turns the little markup services send (TVmaze's summaries, AniList's line breaks) into text.
pub fn plain(s: &str) -> String {
    let s = s.replace("</p><p>", "\n\n");
    unescape_html(&TAGS.replace_all(&s, "")).trim().to_string()
}

/// Reads the character references that matter in plain text: the named ones services use and
/// numbers, decimal or hexadecimal.
pub fn unescape_html(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|&(_, c)| c == ';').map(|(j, _)| j);
        let Some(j) = end else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..j];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            "ndash" => Some('\u{2013}'),
            "mdash" => Some('\u{2014}'),
            "hellip" => Some('\u{2026}'),
            "rsquo" => Some('\u{2019}'),
            "lsquo" => Some('\u{2018}'),
            "rdquo" => Some('\u{201d}'),
            "ldquo" => Some('\u{201c}'),
            _ => name
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.parse().ok(),
                })
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[j + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The address if it is a web address (http or https), otherwise nothing: a picture can never
/// point the server at a file on this machine.
pub fn web_url(s: &str) -> String {
    let s = s.trim();
    let l = s.to_ascii_lowercase();
    if l.starts_with("https://") || l.starts_with("http://") { s.to_string() } else { String::new() }
}

/// The year at the start of a date such as "2004-06-01", when it is a believable one.
pub fn year_of(s: &str) -> Option<i32> {
    let head = s.get(..4)?;
    head.parse::<i32>().ok().filter(|y| *y > 1800)
}

/// Upper-cases the first letter of every word.
pub fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `s` holds any of the words.
pub fn contains_any(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

/// The first `n` bytes of `s` (callers pass ASCII such as dates).
pub fn first_n(s: &str, n: usize) -> &str {
    s.get(..n).unwrap_or(s)
}

/// Joins a list the way fields hold it: with `|`.
pub fn join_list(l: &[String]) -> String {
    l.join("|")
}

/// Splits a field held as `|`-joined text; empty parts go.
pub fn split_list(s: &str) -> Vec<String> {
    s.split('|').map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// A name for sorting: leading articles taken off.
pub fn sort_title(t: &str) -> String {
    let l = t.to_lowercase();
    for a in ["the ", "a ", "an "] {
        if l.starts_with(a) {
            return t[a.len()..].trim().to_string();
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_becomes_text() {
        assert_eq!(plain("<p>One &amp; two.</p><p>Three&#39;s &#x41;.</p>"), "One & two.\n\nThree's A.");
        assert_eq!(plain("a &unknown; b & c"), "a &unknown; b & c");
    }

    #[test]
    fn clean_text_drops_control_characters_and_limits() {
        assert_eq!(clean_text("Bad\u{0} Film\n", 300, false), "Bad Film");
        assert_eq!(clean_text("a\nb", 300, true), "a\nb");
        assert_eq!(clean_text("a\nb", 300, false), "a b");
        assert_eq!(clip("héllo", 2), "hé");
    }

    #[test]
    fn lists_are_tidied() {
        let l: Vec<String> = ["Drama", "drama", "", "A|B"].iter().map(|s| s.to_string()).collect();
        assert_eq!(clean_list(&l, 10, 60), vec!["Drama", "A/B"]);
        assert_eq!(clean_list(&vec!["x".to_string(); 500], 30, 60).len(), 1);
    }

    #[test]
    fn only_web_addresses_survive() {
        assert_eq!(web_url("https://a.example/x.jpg"), "https://a.example/x.jpg");
        for bad in ["C:\\Windows\\win.ini", "file:///etc/passwd", "javascript:alert(1)", "/etc/passwd"] {
            assert_eq!(web_url(bad), "");
        }
    }

    #[test]
    fn sort_titles_lose_articles() {
        assert_eq!(sort_title("The Paper Lantern"), "Paper Lantern");
        assert_eq!(sort_title("Theory"), "Theory");
        assert_eq!(year_of("2004-06-01"), Some(2004));
        assert_eq!(year_of("1000-01-01"), None);
    }
}
