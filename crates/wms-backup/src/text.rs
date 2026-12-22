// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Text from an archive is shown to people, so markup and hidden characters are taken out of it.

/// Cleans a line of text: no markup, no hidden characters, one line, at most `max` characters.
pub(crate) fn line(s: &str, max: usize) -> String {
    let s = strip_tags(&drop_hidden(s));
    let s = drop_hidden(&s);
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(max).collect::<String>().trim().to_owned()
}

fn drop_hidden(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            c == '\n'
                || c == '\t'
                || !(c.is_control()
                    || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}' | '\u{fffd}' | '\u{e0000}'..='\u{e0fff}'))
        })
        .collect()
}

/// Turns markup into text. "<3" and "a < b" aren't tags, and stay. A tag that never closes is dropped with what
/// follows it.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let starts_tag = rest.chars().nth(1).is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'));
        if !starts_tag {
            out.push('<');
            rest = &rest[1..];
            continue;
        }
        match rest.find('>') {
            Some(end) => rest = &rest[end + 1..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_and_hidden_characters_go() {
        assert_eq!(line("<b>Hi</b>\u{202e} there\n you", 50), "Hi there you");
        assert_eq!(line("I <3 a < b", 50), "I <3 a < b");
        assert_eq!(line("<script src=x", 50), "");
        assert_eq!(line("abcdef", 3), "abc");
    }
}
