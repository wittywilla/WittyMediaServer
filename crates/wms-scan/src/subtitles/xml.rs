// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A small forgiving XML reader, enough for TTML, DFXP, XSPF, ASX and WPL files. It never expands DOCTYPE entities (so
//! no "billion laughs"), never fetches anything, ignores namespaces (only the part after the colon is kept) and carries
//! on past mistakes: what was read so far still counts.

/// One piece of a document.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    /// An opening tag: its local name (as written) and its attributes (local name lower-cased as written? no: as written).
    Start { name: String, attrs: Vec<(String, String)> },
    /// A closing tag, or the end of an empty tag.
    End { name: String },
    /// Text between tags, with character references decoded.
    Text(String),
}

/// Reads the next tokens of `src` into a list, stopping after `max_tokens`.
pub(crate) fn tokenize(src: &str, max_tokens: usize) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() && out.len() < max_tokens {
        if b[i] != b'<' {
            let end = src[i..].find('<').map_or(b.len(), |p| i + p);
            out.push(Token::Text(decode_entities(&src[i..end])));
            i = end;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(b.len(), |p| i + p + 3);
        } else if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").map_or(b.len(), |p| i + p);
            out.push(Token::Text(src[i + 9..end.max(i + 9)].to_owned()));
            i = (end + 3).min(b.len());
        } else if rest.starts_with("<?") {
            i = rest.find("?>").map_or(b.len(), |p| i + p + 2);
        } else if rest.starts_with("<!") {
            i = skip_declaration(src, i);
        } else if rest.starts_with("</") {
            let end = rest.find('>').map_or(b.len(), |p| i + p + 1);
            let name = local_name(src[i + 2..end.saturating_sub(1).max(i + 2)].trim());
            out.push(Token::End { name });
            i = end;
        } else {
            let Some((end, name, attrs, empty)) = read_start(src, i) else {
                // A "<" that starts nothing: it is text.
                out.push(Token::Text("<".into()));
                i += 1;
                continue;
            };
            out.push(Token::Start { name: name.clone(), attrs });
            if empty {
                out.push(Token::End { name });
            }
            i = end;
        }
    }
    out
}

/// Skips a `<!DOCTYPE ... [ ... ]>` or any other `<!...>`, brackets and quotes included.
fn skip_declaration(src: &str, start: usize) -> usize {
    let b = src.as_bytes();
    let mut depth = 0usize;
    let mut quote = 0u8;
    let mut i = start + 2;
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = c,
                b'[' => depth += 1,
                b']' => depth = depth.saturating_sub(1),
                b'>' if depth == 0 => return i + 1,
                _ => {}
            }
        }
        i += 1;
    }
    b.len()
}

fn local_name(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_owned()
}

/// Reads `<name attr="v" ...>` or `<name .../>` at `start`: where it ends, the name, the attributes, and whether it is
/// an empty tag. None when `<` is not followed by a name.
#[allow(clippy::type_complexity)]
fn read_start(src: &str, start: usize) -> Option<(usize, String, Vec<(String, String)>, bool)> {
    let b = src.as_bytes();
    let mut i = start + 1;
    let name_start = i;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    if i == name_start || !(b[name_start].is_ascii_alphabetic() || b[name_start] == b'_') {
        return None;
    }
    let name = local_name(&src[name_start..i]);
    let mut attrs = Vec::new();
    let mut empty = false;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        match b[i] {
            b'>' => {
                i += 1;
                break;
            }
            b'/' => {
                empty = true;
                i += 1;
            }
            _ => {
                let k = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
                    i += 1;
                }
                let key = local_name(&src[k..i]);
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                let mut value = String::new();
                if i < b.len() && b[i] == b'=' {
                    i += 1;
                    while i < b.len() && b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                        let q = b[i];
                        let v = i + 1;
                        let e = b[v..].iter().position(|&c| c == q).map_or(b.len(), |p| v + p);
                        value = decode_entities(&src[v..e]);
                        i = (e + 1).min(b.len());
                    } else {
                        let v = i;
                        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                            i += 1;
                        }
                        value = decode_entities(&src[v..i]);
                    }
                }
                if i == k {
                    i += 1; // never stand still
                }
                if attrs.len() < 64 {
                    attrs.push((key, value));
                }
            }
        }
    }
    Some((i, name, attrs, empty))
}

/// The named references that turn up in subtitles and playlists. Others stay as written.
const NAMED: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{A0}"),
    ("copy", "\u{A9}"),
    ("reg", "\u{AE}"),
    ("hellip", "\u{2026}"),
    ("ndash", "\u{2013}"),
    ("mdash", "\u{2014}"),
    ("lsquo", "\u{2018}"),
    ("rsquo", "\u{2019}"),
    ("ldquo", "\u{201C}"),
    ("rdquo", "\u{201D}"),
    ("bull", "\u{2022}"),
    ("middot", "\u{B7}"),
    ("laquo", "\u{AB}"),
    ("raquo", "\u{BB}"),
    ("eacute", "\u{E9}"),
    ("egrave", "\u{E8}"),
    ("agrave", "\u{E0}"),
    ("aacute", "\u{E1}"),
    ("iacute", "\u{ED}"),
    ("oacute", "\u{F3}"),
    ("uacute", "\u{FA}"),
    ("ntilde", "\u{F1}"),
    ("uuml", "\u{FC}"),
    ("ouml", "\u{F6}"),
    ("auml", "\u{E4}"),
    ("ccedil", "\u{E7}"),
    ("szlig", "\u{DF}"),
];

/// Character references and the named ones above, decoded.
pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let decoded = rest[1..].find(';').filter(|&e| e <= 10).and_then(|e| {
            let name = &rest[1..1 + e];
            let ch = if let Some(num) = name.strip_prefix('#') {
                let code = match num.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => num.parse().ok(),
                };
                code.and_then(char::from_u32).map(String::from)
            } else {
                NAMED.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned())
            };
            ch.map(|c| (c, e + 2))
        });
        match decoded {
            Some((c, used)) => {
                out.push_str(&c);
                rest = &rest[used..];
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tags_and_text() {
        let t = tokenize("<?xml version=\"1.0\"?><a:b x=\"1 &amp; 2\"><c/>hi &lt;&#65;&bogus;</a:b>", 100);
        assert_eq!(t[0], Token::Start { name: "b".into(), attrs: vec![("x".into(), "1 & 2".into())] });
        assert_eq!(t[1], Token::Start { name: "c".into(), attrs: vec![] });
        assert_eq!(t[2], Token::End { name: "c".into() });
        assert_eq!(t[3], Token::Text("hi <A&bogus;".into()));
    }

    #[test]
    fn doctype_entities_are_never_expanded() {
        let t = tokenize("<!DOCTYPE a [<!ENTITY x \"xxxxxxxx\"><!ENTITY y \"&x;&x;\">]><p>&y;</p>", 100);
        assert_eq!(t[1], Token::Text("&y;".into()));
    }

    #[test]
    fn cut_short_documents_still_read() {
        let t = tokenize("<p begin=\"1s", 100);
        assert!(matches!(t[0], Token::Start { .. }));
        let _ = tokenize("<", 10);
        let _ = tokenize("<!--", 10);
        let _ = tokenize("</", 10);
    }
}
