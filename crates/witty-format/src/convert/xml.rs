// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! XML read without believing any of it: nothing may be declared (no DOCTYPE, no ENTITY), and there are limits on how
//! deep and how large it goes. What comes out is a small tree of text. What stands after the first document is left.

use quick_xml::Reader;
use quick_xml::events::Event;

const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Default)]
pub(crate) struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn child_text(&self, name: &str) -> &str {
        self.child(name).map_or("", |c| c.text.trim())
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

pub(crate) fn parse(data: &[u8]) -> Result<Element, String> {
    let mut reader = Reader::from_reader(data);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Element> = Vec::new();
    let mut nodes = 0usize;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let ev = reader.read_event_into(&mut buf).map_err(|e| format!("this isn't valid XML: {e}"))?;
        nodes += 1;
        if nodes > MAX_NODES {
            return Err("there is far too much in it".into());
        }
        let done = match ev {
            Event::Eof => return Err("the file ends too soon".into()),
            Event::DocType(_) => return Err("a DOCTYPE or ENTITY declaration isn't allowed".into()),
            Event::Start(ref e) | Event::Empty(ref e) => {
                let mut el = Element { name: e.local_name().as_ref().to_owned(), ..Element::default() };
                for a in e.attributes().flatten() {
                    let value = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map(|v| v.into_owned())
                        .unwrap_or_default();
                    el.attrs.push((a.key.local_name().as_ref().to_owned(), value));
                }
                if stack.len() >= MAX_DEPTH {
                    return Err("it has too many levels inside each other".into());
                }
                if matches!(ev, Event::Empty(_)) {
                    Some(el)
                } else {
                    stack.push(el);
                    None
                }
            }
            Event::End(_) => stack.pop(),
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t);
                }
                None
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t);
                }
                None
            }
            Event::GeneralRef(r) => {
                // The five named ones and numbers. A name the file declared itself is not known here.
                let c = match r.as_ref() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ => r.resolve_char_ref().ok().flatten(),
                };
                let c = c.ok_or("a & has to be written &amp;")?;
                if let Some(top) = stack.last_mut() {
                    top.text.push(c);
                }
                None
            }
            _ => None,
        };
        if let Some(el) = done {
            match stack.last_mut() {
                Some(parent) => parent.children.push(el),
                None => return Ok(el),
            }
        }
    }
}

/// Text for between tags or in an attribute.
pub(crate) fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            c => c.to_string(),
        })
        .collect()
}
