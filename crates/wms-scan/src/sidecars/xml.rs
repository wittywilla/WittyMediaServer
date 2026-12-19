// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! XML read without believing any of it (LIB-060). A file may not declare anything (no DOCTYPE, no ENTITY, so nothing
//! can be made to read another file or blow up in size), and has limits on how deep and how large it goes. What comes
//! out is a small tree of text.

use quick_xml::Reader;
use quick_xml::events::Event;

/// An element: its own text (not its children's), its attributes and its children.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    /// The name without any namespace prefix, as written.
    pub name: String,
    /// Attributes in file order, names without prefix.
    pub attrs: Vec<(String, String)>,
    /// The text directly inside the element (what's inside its children is theirs).
    pub text: String,
    /// Child elements in file order.
    pub children: Vec<Element>,
    /// The line it starts on, from 1.
    pub line: usize,
}

impl Element {
    /// The first child with this name.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }
    /// Every child with this name, in order.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |c| c.name == name)
    }
    /// The text of the first child with this name, trimmed; empty when there is none.
    pub fn child_text(&self, name: &str) -> &str {
        self.child(name).map_or("", |c| c.text.trim())
    }
    /// The texts of every child with this name.
    pub fn texts(&self, name: &str) -> Vec<String> {
        self.all(name).map(|c| c.text.clone()).collect()
    }
    /// An attribute's value.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// What is wrong with an XML file, in words, and where (line 0: the whole file).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{msg}")]
pub struct XmlError {
    /// The line, or 0 when it is about the whole file.
    pub line: usize,
    /// What is wrong, for someone who has never read XML.
    pub msg: String,
}

/// The largest file looked at at all.
pub const MAX_BYTES: usize = 32 << 20;
/// The most nodes (tags and text) in one file.
pub const MAX_NODES: usize = 200_000;
/// The deepest nesting.
pub const MAX_DEPTH: usize = 64;

fn line_at(data: &[u8], off: usize) -> usize {
    1 + data[..off.min(data.len())].iter().filter(|&&b| b == b'\n').count()
}

/// Counts lines as the reader moves forward, so a big file isn't rescanned from the start for every tag.
struct Lines<'a> {
    data: &'a [u8],
    at: usize,
    line: usize,
}

impl Lines<'_> {
    fn of(&mut self, off: usize) -> usize {
        let off = off.min(self.data.len());
        if off < self.at {
            self.at = 0;
            self.line = 1;
        }
        self.line += self.data[self.at..off].iter().filter(|&&b| b == b'\n').count();
        self.at = off;
        self.line
    }
}

fn err(line: usize, msg: impl Into<String>) -> XmlError {
    XmlError { line, msg: msg.into() }
}

/// Reads a document and gives its root element. The bytes may be UTF-8 or a legacy encoding.
pub fn parse(data: &[u8]) -> Result<Element, XmlError> {
    if data.len() > MAX_BYTES {
        return Err(err(0, "This file is far too big to be an NFO"));
    }
    let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(data);
    let decoded;
    let data = if std::str::from_utf8(data).is_ok() {
        data
    } else {
        decoded = crate::subtitles::text::decode_text(data);
        decoded.as_bytes()
    };
    let mut reader = Reader::from_reader(data);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let mut nodes = 0usize;
    let mut buf = Vec::new();
    let mut lines = Lines { data, at: 0, line: 1 };
    loop {
        buf.clear();
        let pos = usize::try_from(reader.buffer_position()).unwrap_or(0);
        let ev = reader.read_event_into(&mut buf).map_err(|e| {
            let at = usize::try_from(reader.error_position()).unwrap_or(0);
            err(line_at(data, at), plain_error(&e.to_string()))
        })?;
        nodes += 1;
        if nodes > MAX_NODES {
            return Err(err(0, "This file has far more in it than an NFO ever needs"));
        }
        match ev {
            Event::Eof => break,
            Event::DocType(_) => {
                return Err(err(
                    lines.of(pos),
                    "A DOCTYPE or ENTITY declaration isn't allowed in an NFO, because it can be used to read other files. Delete that line",
                ));
            }
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(ev, Event::Empty(_));
                let mut el = Element {
                    name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(),
                    line: lines.of(pos),
                    ..Element::default()
                };
                for a in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
                    let value = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map(|v| v.into_owned())
                        .unwrap_or_default();
                    el.attrs.push((key, value));
                }
                if stack.len() + 1 > MAX_DEPTH {
                    return Err(err(el.line, "This file has more levels inside each other than an NFO ever needs"));
                }
                if empty {
                    close(&mut stack, &mut root, el);
                } else {
                    stack.push(el);
                }
            }
            Event::End(_) => {
                if let Some(el) = stack.pop() {
                    close(&mut stack, &mut root, el);
                }
            }
            Event::Text(t) => {
                if let (Some(top), Ok(s)) = (stack.last_mut(), t.decode()) {
                    top.text.push_str(&s);
                }
            }
            Event::CData(t) => {
                if let (Some(top), Ok(s)) = (stack.last_mut(), t.decode()) {
                    top.text.push_str(&s);
                }
            }
            Event::GeneralRef(r) => {
                // The five named ones and numbers. A name the file declared itself is not known here.
                let c = match r.as_ref() {
                    b"amp" => Some('&'),
                    b"lt" => Some('<'),
                    b"gt" => Some('>'),
                    b"quot" => Some('"'),
                    b"apos" => Some('\''),
                    _ => r.resolve_char_ref().ok().flatten(),
                };
                match (c, stack.last_mut()) {
                    (Some(c), Some(top)) => top.text.push(c),
                    (None, _) => return Err(err(lines.of(pos), "A & has to be written &amp; in an NFO")),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(err(0, "The file ends too soon. A closing tag such as </movie> is probably missing"));
    }
    root.ok_or_else(|| err(1, "This file is empty"))
}

fn close(stack: &mut [Element], root: &mut Option<Element>, el: Element) {
    match stack.last_mut() {
        Some(parent) => parent.children.push(el),
        None => {
            if root.is_none() {
                *root = Some(el);
            }
        }
    }
}

fn plain_error(msg: &str) -> String {
    let m = msg.to_ascii_lowercase();
    if m.contains("mismatch") || m.contains("closed by") || m.contains("expected") && m.contains("end") {
        return format!("A closing tag doesn't match the tag it closes: {}", crate::sidecars::clean::line(msg, 200));
    }
    if m.contains("eof") || m.contains("unexpected end") {
        return "The file ends too soon. A closing tag such as </movie> is probably missing".into();
    }
    format!("This isn't valid XML: {}", crate::sidecars::clean::line(msg, 200))
}

/// Cuts a file after the last (or, with `first`, the first) closing tag of this name: tools often leave a web address
/// after the end of the document, and a file for several episodes holds one document after another.
pub fn cut_at_close<'a>(data: &'a [u8], closing: &str, first: bool) -> &'a [u8] {
    let pat = closing.as_bytes();
    let find = |from_end: bool| -> Option<usize> {
        if pat.is_empty() || data.len() < pat.len() {
            return None;
        }
        let mut hits = (0..=data.len() - pat.len()).filter(|&i| &data[i..i + pat.len()] == pat);
        if from_end { hits.next_back() } else { hits.next() }
    };
    match find(!first) {
        Some(at) if at > 0 => &data[..at + pat.len()],
        _ => data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_tree() {
        let e = parse(b"<?xml version=\"1.0\"?>\n<movie><title>A &amp; B</title><uniqueid type=\"tmdb\">42</uniqueid><empty/></movie>").unwrap();
        assert_eq!(e.name, "movie");
        assert_eq!(e.child_text("title"), "A & B");
        assert_eq!(e.child("uniqueid").and_then(|u| u.attr("type")), Some("tmdb"));
        assert!(e.child("empty").is_some());
    }

    #[test]
    fn refuses_doctypes_and_entities() {
        let bomb = b"<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY a \"aaaa\">]><movie><title>&a;</title></movie>";
        let e = parse(bomb).unwrap_err();
        assert!(e.msg.contains("DOCTYPE"), "{e}");
        assert_eq!(e.line, 1);
        let e = parse(b"<movie><title>&a;</title></movie>").unwrap_err();
        assert!(e.msg.contains('&'), "{e}");
    }

    #[test]
    fn limits_hold() {
        let deep = format!("{}{}", "<a>".repeat(70), "</a>".repeat(70));
        assert!(parse(deep.as_bytes()).unwrap_err().msg.contains("levels"));
        let wide = format!("<r>{}</r>", "<a/>".repeat(MAX_NODES + 1));
        assert!(parse(wide.as_bytes()).unwrap_err().msg.contains("far more"));
    }

    #[test]
    fn mistakes_are_reported_with_a_line() {
        assert!(parse(b"<movie>\n<title>x</movie>").is_err());
        assert!(parse(b"<movie><title>x</title>").unwrap_err().msg.contains("ends too soon"));
        assert!(parse(b"").is_err());
    }

    #[test]
    fn cutting_after_the_document() {
        let d = b"<movie><title>x</title></movie>\nhttps://example.org/x";
        assert_eq!(cut_at_close(d, "</movie>", false), &d[..31]);
        let two = b"<e>1</e><e>2</e>";
        assert_eq!(cut_at_close(two, "</e>", true), b"<e>1</e>");
    }
}
