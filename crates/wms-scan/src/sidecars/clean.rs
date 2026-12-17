// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Cleaning text read from a file someone else can edit (LIB-060). Everything that leaves here is plain text of a
//! bounded length, a web address, or the name of a file with nothing in its way to anywhere else. No file is
//! believed: markup, hidden characters and look-alike tricks are taken out.

use std::collections::HashSet;

/// Longest web address kept.
pub const MAX_URL: usize = 2000;
/// Longest name made for a file or folder, in bytes.
pub const MAX_NAME: usize = 120;

/// Whether a character changes how text looks or reads without being seen: controls, text-direction overrides and
/// isolates, the invisible tag characters and byte order marks.
pub fn hidden_rune(c: char) -> bool {
    match c {
        '\n' | '\t' | '\r' => false,
        c if c.is_control() => true,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => true,
        '\u{FEFF}' | '\u{FFFE}' | '\u{FFFF}' | '\u{FFFD}' => true,
        '\u{E0000}'..='\u{E0FFF}' => true,
        _ => false,
    }
}

fn drop_hidden(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\u{2028}' | '\u{2029}' => Some('\n'),
            c if hidden_rune(c) => None,
            c => Some(c),
        })
        .collect()
}

/// Elements whose content is code or isn't text: all of it goes, not only the tags.
const DROP_CONTENT: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "noscript", "template", "svg", "math", "xmp", "noembed",
    "noframes", "applet", "frameset",
];
/// Tags that end a line, where a plot with some markup still reads as paragraphs.
const BREAK_TAGS: &[&str] = &["br", "p", "div", "li", "tr"];

fn is_tag_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?')
}

/// Finds the '>' closing a tag that opened at s[0], stepping over quoted attribute values.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = 0u8;
    for (i, &c) in s.as_bytes().iter().enumerate().skip(1) {
        match c {
            _ if quote != 0 && c == quote => {
                quote = 0;
            }
            b'"' | b'\'' => quote = c,
            b'>' => return Some(i),
            _ => {}
        }
    }
    s.find('>')
}

fn tag_name(s: &str) -> String {
    let b = s.as_bytes();
    let mut i = 1;
    if i < b.len() && matches!(b[i], b'/' | b'!' | b'?') {
        i += 1;
    }
    let mut j = i;
    while j < b.len() && b[j].is_ascii_alphanumeric() {
        j += 1;
    }
    s[i..j].to_ascii_lowercase()
}

/// Turns markup into text. "<3" and "a < b" aren't tags, and stay.
fn strip_tags(input: &str) -> String {
    if !input.contains('<') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut s = input;
    while !s.is_empty() {
        let Some(i) = s.find('<') else {
            out.push_str(s);
            break;
        };
        out.push_str(&s[..i]);
        s = &s[i..];
        if s.len() < 2 || !is_tag_start(s.as_bytes()[1]) {
            out.push('<');
            s = &s[1..];
            continue;
        }
        if s.starts_with("<!--") {
            s = s.find("-->").map_or("", |j| &s[j + 3..]);
            continue;
        }
        let name = tag_name(s);
        let Some(end) = tag_end(s) else {
            // A tag that never closes: not text anyone meant if it carries attributes or names something dangerous.
            if DROP_CONTENT.contains(&name.as_str()) || s.contains('=') {
                break;
            }
            out.push('<');
            s = &s[1..];
            continue;
        };
        let closing = s.as_bytes()[1] == b'/';
        let mut rest = &s[end + 1..];
        if DROP_CONTENT.contains(&name.as_str()) && !closing {
            let low = rest.to_ascii_lowercase();
            rest = match low.find(&format!("</{name}")) {
                Some(j) => {
                    let r = &rest[j..];
                    r.find('>').map_or("", |k| &r[k + 1..])
                }
                None => "",
            };
        } else if BREAK_TAGS.contains(&name.as_str()) {
            out.push('\n');
        }
        s = rest;
    }
    out
}

/// The named characters a plot or title may use. Others are left as written.
fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "hellip" => '\u{2026}',
        "ndash" => '\u{2013}',
        "mdash" => '\u{2014}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "eacute" => '\u{e9}',
        "egrave" => '\u{e8}',
        "agrave" => '\u{e0}',
        "aacute" => '\u{e1}',
        "ouml" => '\u{f6}',
        "uuml" => '\u{fc}',
        "auml" => '\u{e4}',
        "ntilde" => '\u{f1}',
        "ccedil" => '\u{e7}',
        "szlig" => '\u{df}',
        _ => return None,
    })
}

/// Reads character references: &amp; &#38; &#x26;.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|&(_, c)| c == ';').map(|(j, _)| j);
        let decoded = end.and_then(|j| {
            let body = &rest[1..j];
            let c = if let Some(num) = body.strip_prefix('#') {
                let n = match num.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => num.parse::<u32>().ok(),
                };
                n.and_then(char::from_u32)
            } else {
                named_entity(body)
            };
            c.map(|c| (c, j))
        });
        match decoded {
            Some((c, j)) => {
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

/// Takes markup out, then entities, then whatever they turned out to hide: "&lt;script&gt;" is the same thing one step
/// further on.
fn no_markup(input: &str) -> String {
    let mut s = input.to_owned();
    for _ in 0..3 {
        let mut next = strip_tags(&s);
        if next.contains('&') && next.contains(';') {
            next = unescape(&next);
        }
        if next == s {
            break;
        }
        s = next;
    }
    strip_tags(&s)
}

/// Cuts to at most `n` characters; 0 means no limit.
pub fn clip_chars(s: &str, n: usize) -> String {
    if n == 0 || s.len() <= n || s.chars().count() <= n {
        return s.to_owned();
    }
    s.chars().take(n).collect()
}

/// Cuts to at most `n` bytes without splitting a character: a file name's limit is in bytes on most systems.
pub fn clip_bytes(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_owned();
    }
    let mut cut = n;
    while cut > 0 && !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s[..cut].to_owned()
}

/// Cleans text that may run over several lines, such as a plot: no markup, no hidden characters, line breaks as "\n",
/// at most `max` characters (0: no limit).
pub fn text(s: &str, max: usize) -> String {
    let mut s = drop_hidden(&no_markup(&drop_hidden(s)));
    s = s.replace("\r\n", "\n").replace('\r', "\n").replace('\t', " ");
    while s.contains("\n\n\n") {
        s = s.replace("\n\n\n", "\n\n");
    }
    clip_chars(s.trim(), max).trim().to_owned()
}

/// Cleans text that has to stay on one line, such as a title.
pub fn line(s: &str, max: usize) -> String {
    let mut s = text(s, 0);
    if s.contains('\n') {
        s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    clip_chars(&s, max).trim().to_owned()
}

/// Cleans a list: no empties, no repeats whatever the case, at most `max_items` of at most `max_len` characters. "|"
/// separates a list where it's stored, so it can't be in one.
pub fn list<S: AsRef<str>>(items: &[S], max_items: usize, max_len: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(items.len().min(max_items.max(1)));
    let mut seen = HashSet::new();
    for v in items {
        let v = line(v.as_ref(), max_len).replace('|', "/");
        let k = v.to_lowercase();
        if v.is_empty() || !seen.insert(k) {
            continue;
        }
        out.push(v);
        if max_items > 0 && out.len() == max_items {
            break;
        }
    }
    out
}

/// Accepts only a web address: http or https, with a host and no login in it. Not javascript:, data:, file: or anything
/// else that's not somewhere on the web.
pub fn url(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.len() > MAX_URL {
        return None;
    }
    if s.chars().any(|c| c <= ' ' || c == '\\' || hidden_rune(c) || c == '\u{7f}') {
        return None;
    }
    let (scheme, rest) = s.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => authority.split(':').next().unwrap_or(""),
    };
    if host.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(s.to_owned())
}

/// Names Windows keeps for devices, with any extension.
fn reserved_name(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or(s).trim().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

/// Accepts a plain file name, the only thing a picture reference to a file may be: nothing that can lead out of its
/// folder, by any spelling on any system.
pub fn file_name(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.len() > 255 || s == "." || s == ".." || s.starts_with('.') {
        return None;
    }
    for c in s.chars() {
        if matches!(c, '/' | '\\' | ':') || c < ' ' || hidden_rune(c) || "<>\"|?*".contains(c) {
            return None;
        }
    }
    if s != s.trim_end_matches(['.', ' ']) || reserved_name(s) {
        return None;
    }
    Some(s.to_owned())
}

/// Makes a name for a file or folder from a title, legal on every system: no separators, nothing Windows refuses, no
/// trailing dots, not too long. It's for reading only, as the id in the name is what counts.
pub fn safe_name(s: &str) -> String {
    let mapped: String = line(s, 0)
        .chars()
        .filter_map(|c| match c {
            c if "<>:\"/\\|?*".contains(c) => Some(' '),
            c if c < ' ' || hidden_rune(c) => None,
            c => Some(c),
        })
        .collect();
    let joined = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = joined.trim_start_matches(['.', '-', ' ']);
    let clipped = clip_bytes(trimmed, MAX_NAME);
    let s = clipped.trim_end_matches(['.', ' ']);
    if s.is_empty() {
        return "Untitled".into();
    }
    if reserved_name(s) {
        return format!("_{s}");
    }
    s.to_owned()
}

/// Accepts an id from a file: it ends up in addresses, so it has few characters.
pub fn provider_id(s: &str) -> Option<String> {
    let s = s.trim();
    let ok = !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'));
    ok.then(|| s.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_and_hidden_characters_go() {
        assert_eq!(text("A <b>bold</b> plot<br/>second\u{202e} line", 0), "A bold plot\nsecond line");
        assert_eq!(text("x<script>alert(1)</script>y", 0), "xy");
        assert_eq!(text("&lt;script&gt;alert(1)&lt;/script&gt;ok", 0), "ok");
        assert_eq!(text("I <3 you, a < b", 0), "I <3 you, a < b");
        assert_eq!(text("<!-- c -->kept", 0), "kept");
        assert_eq!(line("One\n\nTwo   three", 0), "One Two three");
        assert_eq!(line("abcdef", 3), "abc");
    }

    #[test]
    fn lists_are_bounded_and_deduplicated() {
        assert_eq!(list(&["Drama", "drama", " ", "Comedy|Farce"], 10, 60), vec!["Drama", "Comedy/Farce"]);
        assert_eq!(list(&["a", "b", "c"], 2, 60), vec!["a", "b"]);
    }

    #[test]
    fn addresses_and_names() {
        assert!(url("https://example.org/a.jpg").is_some());
        assert!(url("http://user:pw@example.org/").is_none());
        for bad in [
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "file:///etc/passwd",
            "ftp://x.org/a",
            "https:///a",
            "https://a b.org",
        ] {
            assert!(url(bad).is_none(), "{bad}");
        }
        assert_eq!(file_name("poster.jpg").as_deref(), Some("poster.jpg"));
        for bad in ["../x.jpg", "a/b.jpg", "a\\b.jpg", ".hidden.jpg", "C:x.jpg", "CON.jpg", "x.jpg.", "a?.jpg", ""] {
            assert!(file_name(bad).is_none(), "{bad}");
        }
        assert_eq!(safe_name("A/B: C?"), "A B C");
        assert_eq!(safe_name("..."), "Untitled");
        assert_eq!(safe_name("con"), "_con");
        assert!(safe_name(&"é".repeat(200)).len() <= MAX_NAME);
        assert_eq!(provider_id(" tt123 ").as_deref(), Some("tt123"));
        assert!(provider_id("a b").is_none());
    }
}
