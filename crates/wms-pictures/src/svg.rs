// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! SVG is a picture that can hold a program. A file is sent only after this has been through it: every element and
//! attribute not on the lists goes, and with them scripts, event handlers, outside references, styles that can
//! fetch, and foreign content. The response is sandboxed as well ([`SVG_CSP`]). Two locks, on purpose.

use std::io::Read;

use flate2::read::GzDecoder;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// The `Content-Security-Policy` an SVG is sent with, beside `X-Content-Type-Options: nosniff` and the type
/// `image/svg+xml`.
pub const SVG_CSP: &str = "default-src 'none'; sandbox";

const MAX_INPUT: usize = 16 << 20;
const MAX_OUT: usize = 64 << 20; // an svgz is a ZIP bomb's natural home
const MAX_DEPTH: usize = 256;

/// Why an SVG was refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SvgError {
    /// Too large, before or after unzipping.
    #[error("this picture is too large")]
    TooLarge,
    /// Elements nested more deeply than any picture needs.
    #[error("this picture is nested too deeply")]
    TooDeep,
    /// Not an SVG: no `svg` element, or something else at the top.
    #[error("this isn't an SVG picture")]
    NotSvg,
    /// Not readable at all.
    #[error("this picture couldn't be read: {0}")]
    Unreadable(String),
}

// Element and attribute names, in the case SVG needs: the lookup ignores case (a file in a loose mood still draws),
// the output uses these, because an SVG sent as XML is case-sensitive (viewBox, linearGradient).
const ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "defs",
    "symbol",
    "use",
    "title",
    "desc",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "linearGradient",
    "radialGradient",
    "stop",
    "pattern",
    "clipPath",
    "mask",
    "marker",
    "filter",
    "feGaussianBlur",
    "feOffset",
    "feBlend",
    "feColorMatrix",
    "feComposite",
    "feFlood",
    "feMerge",
    "feMergeNode",
    "switch",
    "view",
];

const ATTRIBUTES: &[&str] = &[
    "id",
    "width",
    "height",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "fx",
    "fy",
    "d",
    "points",
    "viewBox",
    "preserveAspectRatio",
    "transform",
    "gradientTransform",
    "gradientUnits",
    "patternUnits",
    "patternTransform",
    "patternContentUnits",
    "maskUnits",
    "maskContentUnits",
    "clipPathUnits",
    "clip-path",
    "clip-rule",
    "mask",
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-width",
    "stroke-opacity",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-miterlimit",
    "opacity",
    "offset",
    "stop-color",
    "stop-opacity",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "text-anchor",
    "letter-spacing",
    "dominant-baseline",
    "dx",
    "dy",
    "rotate",
    "textLength",
    "version",
    "href",
    "markerWidth",
    "markerHeight",
    "refX",
    "refY",
    "orient",
    "markerUnits",
    "stdDeviation",
    "in",
    "in2",
    "result",
    "mode",
    "type",
    "values",
    "operator",
    "flood-color",
    "flood-opacity",
    "display",
    "visibility",
    "marker-start",
    "marker-mid",
    "marker-end",
    "filter",
    "vector-effect",
    "shape-rendering",
    "color",
];

fn canonical(list: &'static [&'static str], name: &str) -> Option<&'static str> {
    list.iter().copied().find(|c| c.eq_ignore_ascii_case(name))
}

/// A value that reaches outside: script or data links, anything with a scheme, and anything that is not a reference
/// to something in this file.
fn unsafe_value(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    if l.contains('<') || l.contains("@import") || l.contains("http:") || l.contains("https:") || l.contains("//") {
        return true;
    }
    for word in ["javascript", "vbscript", "data"] {
        let mut from = 0;
        while let Some(i) = l[from..].find(word) {
            let after = &l[from + i + word.len()..];
            if after.trim_start().starts_with(':') {
                return true;
            }
            from += i + word.len();
        }
    }
    let mut from = 0;
    while let Some(i) = l[from..].find("expression") {
        if l[from + i + 10..].trim_start().starts_with('(') {
            return true;
        }
        from += i + 10;
    }
    false
}

/// `url(#name)` and nothing else: a reference to something in this file.
fn local_url(v: &str) -> bool {
    let t = v.trim();
    let Some(inner) = t.strip_prefix("url(").or_else(|| t.strip_prefix("URL(")) else { return false };
    let Some(inner) = inner.strip_suffix(')') else { return false };
    let inner = inner.trim().trim_matches(['"', '\'']);
    inner
        .strip_prefix('#')
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '-')))
}

fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && !matches!(c, '\n' | '\r' | '\t') => {}
            c => out.push(c),
        }
    }
}

/// Splits a name at its prefix.
fn split(name: &str) -> (&str, &str) {
    name.split_once(':').unwrap_or(("", name))
}

/// Writes the element's opening tag if it may stay. `None` when it must go with all it holds.
fn open(e: &BytesStart<'_>, first: bool) -> Option<(String, &'static str)> {
    let full = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    let (prefix, local) = split(&full);
    if !prefix.is_empty() && !prefix.eq_ignore_ascii_case("svg") {
        return None;
    }
    let name = canonical(ELEMENTS, local)?;
    let mut tag = format!("<{name}");
    if first {
        tag.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
    }
    // A namespace the element declares for itself that is not SVG's makes it foreign.
    let mut seen_attr = Vec::<&'static str>::new();
    for a in e.html_attributes().flatten() {
        let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let value = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default();
        if key == "xmlns" {
            if !value.is_empty() && !value.to_ascii_lowercase().contains("svg") {
                return None;
            }
            continue;
        }
        if key.starts_with("xmlns:") {
            continue;
        }
        let (p, l) = split(&key);
        if !p.is_empty() && !p.eq_ignore_ascii_case("xlink") {
            continue; // xml:space, foreign attributes
        }
        let Some(k) = canonical(ATTRIBUTES, l) else { continue };
        if seen_attr.contains(&k) {
            continue;
        }
        if k == "href" && !value.trim().starts_with('#') {
            continue;
        }
        if value.trim().to_ascii_lowercase().starts_with("url(") && !local_url(&value) {
            continue;
        }
        if unsafe_value(&value) {
            continue;
        }
        seen_attr.push(k);
        tag.push(' ');
        tag.push_str(k);
        tag.push_str("=\"");
        escape(&mut tag, &value);
        tag.push('"');
    }
    tag.push('>');
    Some((tag, name))
}

/// Returns a picture that keeps its shapes and loses anything active. Gzipped (`.svgz`) input is unzipped, with a
/// limit on what it may grow to. Case is normalised to what SVG needs.
pub fn sanitize_svg(src: &[u8]) -> Result<String, SvgError> {
    if src.len() > MAX_INPUT {
        return Err(SvgError::TooLarge);
    }
    let unzipped;
    let src = if src.starts_with(&[0x1F, 0x8B]) {
        let mut b = Vec::new();
        GzDecoder::new(src)
            .take(MAX_OUT as u64 + 1)
            .read_to_end(&mut b)
            .map_err(|e| SvgError::Unreadable(e.to_string()))?;
        if b.len() > MAX_OUT {
            return Err(SvgError::TooLarge);
        }
        unzipped = b;
        &unzipped[..]
    } else {
        src
    };
    let mut reader = Reader::from_reader(src);
    {
        let c = reader.config_mut();
        c.check_end_names = false;
        c.allow_unmatched_ends = true;
        c.trim_text(false);
    }
    let mut out = String::new();
    let mut stack: Vec<&'static str> = Vec::new();
    let mut skip = 0usize;
    let mut seen = false;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let ev = match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(ev) => ev,
            Err(e) => {
                if seen {
                    break; // what was read so far is still a picture
                }
                return Err(SvgError::Unreadable(e.to_string()));
            }
        };
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(ev, Event::Empty(_));
                if skip > 0 {
                    if !empty {
                        skip += 1;
                    }
                    continue;
                }
                let local = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if local.eq_ignore_ascii_case("a") {
                    // A link goes; what it wraps is still the picture. Its end is dropped with it.
                    if !empty {
                        stack.push("");
                    }
                    continue;
                }
                let Some((tag, name)) = open(e, stack.iter().all(|s| s.is_empty())) else {
                    if !empty {
                        skip = 1;
                    }
                    continue;
                };
                let depth = stack.iter().filter(|s| !s.is_empty()).count();
                if depth >= MAX_DEPTH {
                    return Err(SvgError::TooDeep);
                }
                if depth == 0 && name != "svg" {
                    return Err(SvgError::NotSvg);
                }
                seen = true;
                out.push_str(&tag);
                if empty {
                    out.push_str(&format!("</{name}>"));
                } else {
                    stack.push(name);
                }
            }
            Event::End(_) => {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                match stack.pop() {
                    Some("") | None => {}
                    Some(name) => out.push_str(&format!("</{name}>")),
                }
            }
            Event::Text(t) if skip == 0 && stack.iter().any(|s| !s.is_empty()) => {
                if let Ok(raw) = t.decode() {
                    escape(&mut out, &raw);
                }
            }
            Event::CData(t) if skip == 0 && stack.iter().any(|s| !s.is_empty()) => {
                if let Ok(raw) = t.decode() {
                    escape(&mut out, &raw);
                }
            }
            Event::GeneralRef(r) if skip == 0 && stack.iter().any(|s| !s.is_empty()) => {
                // &amp; and the like, and numbers. A name the file declared itself (an entity that reads another
                // file) is not known here and is dropped.
                {
                    let c = match r.as_ref() {
                        b"amp" => Some('&'),
                        b"lt" => Some('<'),
                        b"gt" => Some('>'),
                        b"quot" => Some('"'),
                        b"apos" => Some('\''),
                        _ => r.resolve_char_ref().ok().flatten(),
                    };
                    if let Some(c) = c {
                        escape(&mut out, c.encode_utf8(&mut [0; 4]));
                    }
                }
            }
            _ => {} // the declaration, comments, processing instructions, and the DOCTYPE with its entities
        }
        if out.len() > MAX_OUT {
            return Err(SvgError::TooLarge);
        }
    }
    if !seen {
        return Err(SvgError::NotSvg);
    }
    for name in stack.iter().rev().filter(|s| !s.is_empty()) {
        out.push_str(&format!("</{name}>"));
    }
    Ok(out)
}

fn leading_number(v: &str) -> u32 {
    let t = v.trim_start();
    let end = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    t[..end].parse::<f64>().map(|f| f as u32).unwrap_or(0)
}

/// Reads a picture's size from its width and height, or its view box; (0, 0) when it says none or is refused.
pub fn svg_size(src: &[u8]) -> (u32, u32) {
    let Ok(clean) = sanitize_svg(src) else { return (0, 0) };
    let mut r = Reader::from_str(&clean);
    let Ok(Event::Start(e)) = r.read_event() else { return (0, 0) };
    let (mut w, mut h, mut view) = (0, 0, String::new());
    for a in e.attributes().flatten() {
        let v = a.normalized_value(quick_xml::XmlVersion::Implicit1_0).map(|v| v.into_owned()).unwrap_or_default();
        match a.key.as_ref() {
            b"width" => w = leading_number(&v),
            b"height" => h = leading_number(&v),
            b"viewBox" => view = v,
            _ => {}
        }
    }
    if (w == 0 || h == 0) && !view.is_empty() {
        let f: Vec<&str> = view.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
        if f.len() == 4 {
            (w, h) = (leading_number(f[2]), leading_number(f[3]));
        }
    }
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg""#;

    // Ported from the Go test, with the same hostile pictures.
    #[test]
    fn svg_is_defused() {
        let rect = r#"<rect width="1" height="1"/>"#;
        let attacks = [
            format!(r#"{OPEN} onload="alert(1)">{rect}</svg>"#),
            format!(r#"{OPEN}><script>alert(1)</script>{rect}</svg>"#),
            format!(r#"{OPEN}><a href="javascript:alert(1)">{rect}</a></svg>"#),
            format!(r#"{OPEN}><image href="http://evil.test/x.png"/>{rect}</svg>"#),
            format!(
                r#"{OPEN} xmlns:xlink="http://www.w3.org/1999/xlink"><use xlink:href="http://evil.test/x.svg#a"/>{rect}</svg>"#
            ),
            format!(r#"{OPEN}><foreignObject><iframe src="http://evil.test"></iframe></foreignObject>{rect}</svg>"#),
            format!(r#"{OPEN}><style>@import url(http://evil.test/x.css);</style>{rect}</svg>"#),
            format!(
                r#"{OPEN}><rect width="1" height="1" fill="url(http://evil.test/x)" style="background:url(http://evil.test)"/></svg>"#
            ),
            format!(
                r#"{OPEN}><animate attributeName="href" to="javascript:alert(1)"/><set attributeName="onmouseover" to="alert(1)"/>{rect}</svg>"#
            ),
            format!(r#"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]>{OPEN}><text>&x;</text>{rect}</svg>"#),
            // Beyond the Go list.
            format!(r#"{OPEN}><svg:script xmlns:svg="http://www.w3.org/2000/svg">alert(1)</svg:script>{rect}</svg>"#),
            format!(r#"{OPEN}><rect xmlns="http://evil.test/ns" onclick="x()"/>{rect}</svg>"#),
            format!(r#"{OPEN}><use href="data:image/svg+xml;base64,AAAA"/>{rect}</svg>"#),
            format!(r#"{OPEN}><rect fill="java&#115;cript:alert(1)" width="1" height="1"/>{rect}</svg>"#),
            format!(r#"{OPEN}><rect fill="  JaVaScRiPt : alert(1)"/>{rect}</svg>"#),
            format!(r#"{OPEN}><handler>x</handler><iframe/>{rect}</svg>"#),
        ];
        for a in attacks {
            let got = sanitize_svg(a.as_bytes()).unwrap_or_else(|e| panic!("{a}: {e}"));
            let l = got.to_ascii_lowercase();
            for bad in [
                "script",
                "onload",
                "onclick",
                "javascript",
                "evil.test",
                "iframe",
                "foreignobject",
                "<style",
                "<animate",
                "<set",
                "passwd",
                "style=",
                "data:",
                "<image",
                "handler",
                "cdata",
                "alert",
            ] {
                assert!(!l.contains(bad), "{bad:?} in {got} (from {a})");
            }
            assert!(got.contains("<rect"), "the picture is gone: {got}");
        }
    }

    #[test]
    fn what_is_safe_is_kept_in_the_case_svg_needs() {
        let keep = format!(
            r##"{OPEN} viewBox="0 0 10 10"><defs><linearGradient id="g"><stop offset="0" stop-color="red"/></linearGradient></defs><rect width="10" height="10" fill="url(#g)"/><use href="#g"/><text>a &amp; b &lt;</text></svg>"##
        );
        let got = sanitize_svg(keep.as_bytes()).unwrap();
        for want in [
            r##"fill="url(#g)""##,
            r#"viewBox="0 0 10 10""#,
            "<linearGradient",
            r##"href="#g""##,
            "a &amp; b &lt;",
            r#"xmlns="http://www.w3.org/2000/svg""#,
        ] {
            assert!(got.contains(want), "no {want:?} in {got}");
        }
        // A file in the wrong case still draws, in the right one.
        let loose = sanitize_svg(br#"<SVG VIEWBOX="0 0 4 4"><LINEARGRADIENT ID="a"/></SVG>"#).unwrap();
        assert!(loose.contains("viewBox=") && loose.contains("<linearGradient id=\"a\">"), "{loose}");
        // The output is itself an SVG that survives a second pass unchanged.
        assert_eq!(sanitize_svg(got.as_bytes()).unwrap(), got);
    }

    #[test]
    fn a_link_is_dropped_and_its_picture_stays() {
        let got = sanitize_svg(format!(r#"{OPEN}><a href="https://evil.test"><circle r="2"/></a></svg>"#).as_bytes())
            .unwrap();
        assert!(got.contains("<circle") && !got.contains("<a") && !got.contains("evil"), "{got}");
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert_eq!(sanitize_svg(b"<html><body>not a picture</body></html>"), Err(SvgError::NotSvg));
        assert!(sanitize_svg(b"").is_err());
        assert!(sanitize_svg(b"plain words").is_err());
        assert!(sanitize_svg(&[0u8; 100]).is_err());
        assert_eq!(sanitize_svg("<svg>".repeat(100_000).as_bytes()), Err(SvgError::TooDeep));
    }

    #[test]
    fn a_picture_cut_short_keeps_what_was_read() {
        let got = sanitize_svg(format!(r#"{OPEN}><rect width="1" height="1"/><g><circ"#).as_bytes()).unwrap();
        assert!(got.contains("<rect") && got.ends_with("</g></svg>"), "{got}");
    }

    #[test]
    fn a_zip_bomb_and_a_big_file_are_refused() {
        use flate2::{Compression, write::GzEncoder};
        use std::io::Write;
        let mut z = GzEncoder::new(Vec::new(), Compression::fast());
        let chunk = vec![b' '; 1 << 20];
        for _ in 0..70 {
            z.write_all(&chunk).unwrap();
        }
        let bomb = z.finish().unwrap();
        assert!(bomb.len() < MAX_INPUT);
        assert_eq!(sanitize_svg(&bomb), Err(SvgError::TooLarge));
        assert_eq!(sanitize_svg(&vec![b' '; MAX_INPUT + 1]), Err(SvgError::TooLarge));
        // A real svgz works.
        let mut z = GzEncoder::new(Vec::new(), Compression::fast());
        z.write_all(format!(r#"{OPEN}><rect width="1" height="1"/></svg>"#).as_bytes()).unwrap();
        assert!(sanitize_svg(&z.finish().unwrap()).unwrap().contains("<rect"));
    }

    #[test]
    fn its_size_comes_from_width_and_height_or_the_view_box() {
        assert_eq!(svg_size(br#"<svg width="120px" height="80.5"/>"#), (120, 80));
        assert_eq!(svg_size(br#"<svg viewBox="0 0 24,16"/>"#), (24, 16));
        assert_eq!(svg_size(b"<html/>"), (0, 0));
    }

    #[test]
    fn nothing_hostile_comes_out_of_noise() {
        // A small stand-in for the Go fuzz test: no input, however broken, brings a script through or panics.
        let seeds: [&[u8]; 6] = [
            br#"<svg><script>x</script><rect onload="x"/></svg>"#,
            b"\x1F\x8B\x08",
            b"<svg><<<>>>&&&;;;<![CDATA[",
            b"<svg><a><a><a></a>",
            b"<svg xmlns:x='a' x:onload='1'><SCRIPT>1</SCRIPT></svg>",
            b"<?xml version='1.0'?><!DOCTYPE svg [<!ENTITY a '&b;'><!ENTITY b '&a;'>]><svg>&a;</svg>",
        ];
        for s in seeds {
            for cut in 0..=s.len() {
                if let Ok(out) = sanitize_svg(&s[..cut]) {
                    assert!(!out.to_ascii_lowercase().contains("<script"), "{out}");
                }
            }
        }
    }
}
