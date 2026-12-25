// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The names of the people in a photo, where a photo program wrote them into the file (XMP): the marked faces, and the
//! list of who is shown. No face is looked for here.

use std::io::{Read, Seek, SeekFrom};

use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};

/// How much of the head and of the tail of a file is looked through for its notes.
const HEAD: u64 = 1 << 20;
const TAIL: u64 = 256 << 10;
/// The most people kept for one photo.
const MOST: usize = 50;
/// The longest name kept, in characters.
const LONGEST: usize = 120;

/// A marked place in the picture.
#[derive(Default)]
struct Region {
    name: Option<String>,
    kind: Option<String>,
}

fn add(all: &mut Vec<String>, name: &str) {
    let name: String = name.chars().filter(|c| !c.is_control()).take(LONGEST).collect();
    let name = name.trim();
    let known = |n: &String| n.to_lowercase() == name.to_lowercase();
    if !name.is_empty() && all.len() < MOST && !all.iter().any(known) {
        all.push(name.to_owned());
    }
}

/// Pets, bar codes and what a camera focused on are marked in the same way: only people count.
fn close(all: &mut Vec<String>, region: Option<Region>) {
    if let Some(Region { name: Some(name), kind }) = region
        && kind.is_none_or(|k| k.eq_ignore_ascii_case("face"))
    {
        add(all, &name);
    }
}

fn said(e: &BytesStart<'_>, regions: &mut [Region], all: &mut Vec<String>) {
    for a in e.attributes().flatten() {
        let Ok(value) = a.normalized_value(XmlVersion::Implicit1_0) else { continue };
        tell(a.key.as_ref(), &value, regions, all);
    }
}

/// One thing said, as an attribute or as an element's words.
fn tell(what: &[u8], value: &str, regions: &mut [Region], all: &mut Vec<String>) {
    match (what, regions.last_mut()) {
        (b"mwg-rs:Name", Some(region)) => region.name = Some(value.to_owned()),
        (b"mwg-rs:Type", Some(region)) => region.kind = Some(value.to_owned()),
        (b"MPReg:PersonDisplayName", _) => add(all, value),
        _ => {}
    }
}

/// The people named in one block of notes. What can't be read ends it; the names before that stay.
fn in_notes(notes: &str, all: &mut Vec<String>) {
    let mut reader = Reader::from_str(notes);
    let (mut path, mut regions, mut words): (Vec<Vec<u8>>, Vec<Region>, String) = Default::default();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if e.name().as_ref() == b"rdf:li" {
                    regions.push(Region::default());
                }
                said(&e, &mut regions, all);
                path.push(e.name().as_ref().to_vec());
                words.clear();
            }
            Ok(Event::Empty(e)) => {
                let own = e.name().as_ref() == b"rdf:li";
                if own {
                    regions.push(Region::default());
                }
                said(&e, &mut regions, all);
                if own {
                    close(all, regions.pop());
                }
            }
            Ok(Event::Text(t)) => words.push_str(&t.decode().unwrap_or_default()),
            Ok(Event::GeneralRef(r)) => match (r.resolve_char_ref(), r.decode()) {
                (Ok(Some(c)), _) => words.push(c),
                (_, Ok(name)) => words.push_str(quick_xml::escape::resolve_predefined_entity(&name).unwrap_or(" ")),
                _ => {}
            },
            Ok(Event::End(e)) => {
                path.pop();
                let name = e.name();
                if name.as_ref() == b"rdf:li" {
                    if path.iter().rev().nth(1).is_some_and(|p| p == b"Iptc4xmpExt:PersonInImage") {
                        add(all, &words);
                    }
                    close(all, regions.pop());
                } else {
                    tell(name.as_ref(), &words, &mut regions, all);
                }
                words.clear();
            }
            Ok(Event::Eof) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn look_through(bytes: &[u8], all: &mut Vec<String>) {
    let find = |from: usize, what: &[u8]| {
        bytes.get(from..)?.windows(what.len()).position(|w| w == what).map(|at| from + at)
    };
    let mut from = 0;
    // A file has one block, and at most a second that a program added.
    for _ in 0..3 {
        let Some(start) = find(from, b"<x:xmpmeta") else { return };
        let Some(end) = find(start, b"</x:xmpmeta>") else { return };
        in_notes(&String::from_utf8_lossy(&bytes[start..end + b"</x:xmpmeta>".len()]), all);
        from = end;
    }
}

/// The people named in a photo's file.
pub(super) fn read(file: &mut (impl Read + Seek)) -> std::io::Result<Vec<String>> {
    let size = file.seek(SeekFrom::End(0))?;
    let mut all = Vec::new();
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.by_ref().take(HEAD).read_to_end(&mut bytes)?;
    look_through(&bytes, &mut all);
    if size > HEAD && all.is_empty() {
        file.seek(SeekFrom::Start(size.saturating_sub(TAIL).max(HEAD)))?;
        bytes.clear();
        file.by_ref().take(TAIL).read_to_end(&mut bytes)?;
        look_through(&bytes, &mut all);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn named(inside: &str) -> Vec<String> {
        let notes = format!("junk\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF>{inside}</rdf:RDF></x:xmpmeta>more");
        read(&mut std::io::Cursor::new(notes.into_bytes())).unwrap()
    }

    #[test]
    fn people_are_named_in_each_way_programs_write_them() {
        let regions = r#"<mwg-rs:RegionList><rdf:Bag>
            <rdf:li><rdf:Description mwg-rs:Name="Ada &amp; Co" mwg-rs:Type="Face"><mwg-rs:Area/></rdf:Description></rdf:li>
            <rdf:li rdf:parseType="Resource"><mwg-rs:Name>Bo</mwg-rs:Name><mwg-rs:Type>Face</mwg-rs:Type></rdf:li>
            <rdf:li mwg-rs:Name="Cy" mwg-rs:Type="Face"/>
            <rdf:li mwg-rs:Name="Rex" mwg-rs:Type="Pet"/><rdf:li mwg-rs:Type="Focus"/>
        </rdf:Bag></mwg-rs:RegionList>"#;
        assert_eq!(named(regions), ["Ada & Co", "Bo", "Cy"]);
        let older = r#"<MPRI:Regions><rdf:Bag><rdf:li MPReg:Rectangle="0,0,1,1" MPReg:PersonDisplayName="Dee"/></rdf:Bag></MPRI:Regions>"#;
        assert_eq!(named(older), ["Dee"]);
        let shown = "<Iptc4xmpExt:PersonInImage><rdf:Bag><rdf:li>Eve</rdf:li><rdf:li>eve</rdf:li><rdf:li> </rdf:li></rdf:Bag></Iptc4xmpExt:PersonInImage>\
                     <dc:subject><rdf:Bag><rdf:li>beach</rdf:li></rdf:Bag></dc:subject>";
        assert_eq!(named(shown), ["Eve"]);
    }

    #[test]
    fn what_cannot_be_read_names_nobody() {
        for odd in ["", "<rdf:li", "<rdf:li mwg-rs:Name=\"A", "</rdf:li></rdf:li>"] {
            assert!(named(odd).is_empty(), "{odd}");
        }
        assert!(read(&mut std::io::Cursor::new(b"<x:xmpmeta never closed".to_vec())).unwrap().is_empty());
        // In the tail of a large file.
        let mut large = vec![0_u8; 3 << 20];
        large.extend_from_slice(b"<x:xmpmeta><rdf:li MPReg:PersonDisplayName=\"Fay\"/></x:xmpmeta>");
        assert_eq!(read(&mut std::io::Cursor::new(large)).unwrap(), ["Fay"]);
    }
}
