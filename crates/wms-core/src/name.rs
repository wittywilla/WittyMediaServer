// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's name, as it's drawn: which parts are in which colour, and the badge beside it. Every app draws the
//! parts the server sends, so a name looks the same everywhere. The web app's brandName.ts colours a name being typed
//! by the same rule; both are tested against testdata/name-colouring.json.

use serde::{Deserialize, Serialize};
use unicode_general_category::{GeneralCategory, get_general_category};

use crate::Error;

/// The longest name, in characters. No colouring reaches further.
pub const MAX_NAME: usize = 80;
/// The most coloured runs one name may have.
pub const MAX_SPANS: usize = 40;

/// How a part of the name is coloured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Colour {
    /// The theme's text colour.
    Fg,
    /// The theme's accent: changes with the theme.
    Accent,
    /// Any colour token of the theme, such as `ok` or `accentText`: changes with the theme.
    Token {
        /// The token's name.
        token: String,
    },
    /// A fixed `#rrggbb`, the same in every theme.
    Static {
        /// The colour.
        hex: String,
    },
    /// Two to four fixed stops across the part.
    Gradient {
        /// The colours, `#rrggbb`.
        stops: Vec<String>,
        /// The direction in degrees: 90 is left to right.
        #[serde(default)]
        angle: u16,
    },
}

/// A coloured run of the name: characters `from` to `to`, `to` not included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    /// Where it starts.
    pub from: usize,
    /// Where it ends.
    pub to: usize,
    /// Its colour.
    pub color: Colour,
    /// Bold.
    #[serde(default)]
    pub bold: bool,
}

/// A part of the name as it's drawn. Joined, the parts give the name back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its letters.
    pub text: String,
    /// Its colour.
    pub color: Colour,
    /// Bold.
    pub bold: bool,
}

/// What the square badge beside the name holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    /// The name's first letter.
    Letter,
    /// The first letter of each word, up to three.
    Initials,
    /// One or two characters of the owner's own.
    Text,
    /// The uploaded logo, or the app's own: what a server that never chose shows.
    #[default]
    Image,
}

/// The badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    /// What it holds.
    pub kind: MarkKind,
    /// The owner's own characters, for [`MarkKind::Text`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Colour {
    fn check(&self) -> Result<(), &'static str> {
        let hex = |h: &str| h.len() == 7 && h.starts_with('#') && h[1..].bytes().all(|b| b.is_ascii_hexdigit());
        match self {
            Colour::Fg | Colour::Accent => Ok(()),
            Colour::Token { token } => {
                let ok = (1..=25).contains(&token.len())
                    && token.starts_with(|c: char| c.is_ascii_alphabetic())
                    && token.bytes().all(|b| b.is_ascii_alphanumeric());
                if ok { Ok(()) } else { Err("A theme colour is named by its token, such as accentText.") }
            }
            Colour::Static { hex: h } => {
                if hex(h) {
                    Ok(())
                } else {
                    Err("A fixed colour is #rrggbb.")
                }
            }
            Colour::Gradient { stops, angle } => {
                if !(2..=4).contains(&stops.len()) {
                    Err("A gradient has two to four colours.")
                } else if !stops.iter().all(|s| hex(s)) {
                    Err("A gradient's colours are #rrggbb.")
                } else if *angle > 360 {
                    Err("A gradient's direction is 0 to 360 degrees.")
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// Checks a name's spans: in order, not overlapping, inside the name, with colours that are allowed.
pub fn check_spans(spans: &[Span], name: &str, field: &str) -> Result<(), Error> {
    if spans.len() > MAX_SPANS {
        return Err(Error::invalid(field, format!("A name has at most {MAX_SPANS} coloured parts.")));
    }
    let length = name.chars().count();
    let mut end = 0;
    for s in spans {
        if s.from < end || s.to <= s.from || s.to > length {
            return Err(Error::invalid(
                field,
                "The coloured parts are in order, don't overlap, and stay inside the name.",
            ));
        }
        s.color.check().map_err(|m| Error::invalid(field, m))?;
        end = s.to;
    }
    Ok(())
}

/// Checks a badge: one or two characters of one's own, or nothing to add.
pub(crate) fn check_mark(mark: Mark, field: &str) -> Result<Mark, Error> {
    match mark.kind {
        MarkKind::Text => {
            let text = mark.text.as_deref().unwrap_or("").trim().to_owned();
            if !(1..=2).contains(&text.chars().count()) {
                return Err(Error::invalid(field, "Your own badge is one or two characters."));
            }
            Ok(Mark { kind: MarkKind::Text, text: Some(text) })
        }
        kind => Ok(Mark { kind, text: None }),
    }
}

/// Whether a quick colouring is one the settings take: `auto`, `one`, or `pick:` and ranges such as `pick:5-10,16-22`.
pub(crate) fn valid_colouring(colouring: &str) -> bool {
    matches!(colouring, "" | "auto" | "one") || pick(colouring).is_some()
}

/// Reads `pick:5-10,16-22`: ranges in order, not overlapping, within the longest name.
fn pick(colouring: &str) -> Option<Vec<(usize, usize)>> {
    let body = colouring.strip_prefix("pick:")?;
    if body.is_empty() {
        return Some(Vec::new());
    }
    let mut ranges = Vec::new();
    let mut end = 0;
    for range in body.split(',') {
        let (a, b) = range.split_once('-')?;
        if a.is_empty() || b.is_empty() || a.len() > 2 || b.len() > 2 {
            return None;
        }
        let (x, y): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
        if x < end || y <= x || y > MAX_NAME {
            return None;
        }
        ranges.push((x, y));
        end = y;
    }
    Some(ranges)
}

fn is_mark(c: char) -> bool {
    matches!(
        get_general_category(c),
        GeneralCategory::NonspacingMark | GeneralCategory::SpacingMark | GeneralCategory::EnclosingMark
    )
}

fn is_upper(c: char) -> bool {
    matches!(get_general_category(c), GeneralCategory::UppercaseLetter | GeneralCategory::TitlecaseLetter)
        || (c.is_uppercase() && !c.is_lowercase())
}

fn is_lower(c: char) -> bool {
    get_general_category(c) == GeneralCategory::LowercaseLetter
}

fn is_digit(c: char) -> bool {
    get_general_category(c) == GeneralCategory::DecimalNumber
}

fn is_letter(c: char) -> bool {
    matches!(
        get_general_category(c),
        GeneralCategory::UppercaseLetter
            | GeneralCategory::LowercaseLetter
            | GeneralCategory::TitlecaseLetter
            | GeneralCategory::ModifierLetter
            | GeneralCategory::OtherLetter
    )
}

/// The marks that join two words into one, where a capital after them starts the next word. Apostrophes and full
/// stops don't (O'Brien, J.R.).
fn joiner(c: char) -> bool {
    get_general_category(c) == GeneralCategory::DashPunctuation || "_/&+|·:".contains(c)
}

/// Whether a new word starts at `r[i]`, in a word that began at `start`.
fn breaks_before(r: &[char], start: usize, i: usize) -> bool {
    let c = r[i];
    // Accents written as separate marks belong to the letter before them.
    let Some(p) = (start..i).rev().find(|&j| !is_mark(r[j])) else { return false };
    if is_mark(c) {
        return false;
    }
    let prev = r[p];
    if is_upper(c) {
        if is_lower(prev) {
            return true;
        }
        if is_upper(prev) || is_digit(prev) {
            // The last capital of a run starts the next word when two small letters follow: TVRoom, not TVs.
            return i + 2 < r.len() && is_lower(r[i + 1]) && is_lower(r[i + 2]);
        }
        if joiner(prev) {
            // After a dash or the like, when a letter or digit came before it: not -Home.
            return r[start..p].iter().any(|&c| is_letter(c) || is_digit(c));
        }
        return false;
    }
    is_digit(c) && is_lower(prev)
}

/// The words of a name, as character offsets, the end not included: split at spaces, and inside joined words before
/// a capital after a small letter (MyHome), before the last capital of a run that starts a word (TVRoom), between
/// small letters and digits (Movies4K), and before a capital after a dash or the like (Witty-Media).
pub fn words(name: &str) -> Vec<(usize, usize)> {
    let r: Vec<char> = name.chars().collect();
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, &c) in r.iter().enumerate() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                out.push((s, i));
            }
            continue;
        }
        match start {
            None => start = Some(i),
            Some(s) if breaks_before(&r, s, i) => {
                out.push((s, i));
                start = Some(i);
            }
            Some(_) => {}
        }
    }
    if let Some(s) = start {
        out.push((s, r.len()));
    }
    out
}

/// The parts of a name: by its spans when it has any, or else by the quick colouring. `auto` (and anything not
/// understood) colours every second word in the accent; `one` colours nothing; `pick:` colours the ranges given.
pub fn parts(name: &str, colouring: &str, spans: &[Span]) -> Vec<Part> {
    let r: Vec<char> = name.chars().collect();
    let mut looks: Vec<(Colour, bool)> = vec![(Colour::Fg, false); r.len()];
    if !spans.is_empty() && check_spans(spans, name, "").is_ok() {
        for s in spans {
            for look in looks.iter_mut().take(s.to).skip(s.from) {
                *look = (s.color.clone(), s.bold);
            }
        }
    } else if colouring == "one" {
    } else if let Some(ranges) = pick(colouring) {
        for (a, b) in ranges {
            for look in looks.iter_mut().take(b).skip(a) {
                look.0 = Colour::Accent;
            }
        }
    } else {
        for (a, b) in words(name).into_iter().skip(1).step_by(2) {
            for look in &mut looks[a..b] {
                look.0 = Colour::Accent;
            }
        }
    }
    let mut out: Vec<Part> = Vec::new();
    for (c, (color, bold)) in r.into_iter().zip(looks) {
        match out.last_mut() {
            Some(last) if last.color == color && last.bold == bold => last.text.push(c),
            _ => out.push(Part { text: c.to_string(), color, bold }),
        }
    }
    out
}

impl Mark {
    /// What the badge shows when it holds letters: the name's first letter, its initials, or the owner's own.
    pub fn shown(&self, name: &str) -> String {
        match self.kind {
            MarkKind::Text => self.text.clone().unwrap_or_default(),
            MarkKind::Initials => {
                let mut out: String = words(name)
                    .iter()
                    .filter_map(|&(a, _)| name.chars().nth(a))
                    .filter(|c| is_letter(*c) || is_digit(*c))
                    .take(3)
                    .collect();
                if out.is_empty() {
                    out = name.chars().find(|c| c.is_alphanumeric()).map(String::from).unwrap_or_default();
                }
                out.to_uppercase()
            }
            MarkKind::Letter | MarkKind::Image => {
                name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts, with those in the accent in [brackets], as the shared table writes them.
    fn bracketed(name: &str, colouring: &str) -> String {
        parts(name, colouring, &[])
            .into_iter()
            .map(|p| if p.color == Colour::Accent { format!("[{}]", p.text) } else { p.text })
            .collect()
    }

    #[test]
    fn names_are_coloured_as_everywhere_else() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../testdata/name-colouring.json")).expect("the table");
        for case in table["cases"].as_array().expect("cases") {
            let name = case["name"].as_str().expect("name");
            let colouring = case["colouring"].as_str().unwrap_or("auto");
            assert_eq!(bracketed(name, colouring), case["want"].as_str().expect("want"), "{name:?} {colouring:?}");
        }
        for v in table["valid"].as_array().expect("valid") {
            assert!(valid_colouring(v.as_str().expect("text")), "{v}");
        }
        for v in table["invalid"].as_array().expect("invalid") {
            assert!(!valid_colouring(v.as_str().expect("text")), "{v}");
        }
    }

    #[test]
    fn spans_colour_any_part() {
        let teal = Colour::Static { hex: "#00aa88".into() };
        let spans = [Span { from: 5, to: 10, color: teal.clone(), bold: true }];
        check_spans(&spans, "WittyMediaServer", "/nameSpans").expect("fine");
        let got = parts("WittyMediaServer", "auto", &spans);
        assert_eq!(got.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["Witty", "Media", "Server"]);
        assert_eq!((got[1].color.clone(), got[1].bold), (teal, true));
        let overlapping = [spans[0].clone(), Span { from: 8, to: 12, color: Colour::Accent, bold: false }];
        assert!(check_spans(&overlapping, "WittyMediaServer", "/nameSpans").is_err());
        let bad =
            [Span { from: 0, to: 2, color: Colour::Gradient { stops: vec!["#fff".into()], angle: 90 }, bold: false }];
        assert!(check_spans(&bad, "Kim", "/nameSpans").is_err());
    }

    #[test]
    fn badges() {
        assert_eq!(Mark { kind: MarkKind::Letter, text: None }.shown("WittyMediaServer"), "W");
        assert_eq!(Mark { kind: MarkKind::Initials, text: None }.shown("WittyMediaServer"), "WMS");
        assert_eq!(Mark { kind: MarkKind::Initials, text: None }.shown("Kim's TV Room"), "KTR");
        assert!(check_mark(Mark { kind: MarkKind::Text, text: Some("ABC".into()) }, "/nameMark").is_err());
        let ok = check_mark(Mark { kind: MarkKind::Text, text: Some(" K ".into()) }, "/nameMark").expect("one letter");
        assert_eq!(ok.shown("x"), "K");
    }
}
