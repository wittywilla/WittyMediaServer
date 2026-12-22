// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Texts with `{names}` in them, and finding which one a filled-in text came from.

use crate::{FSI, PDI};

/// A piece of a text: words, or a name to fill in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Words(&'a str),
    Name(&'a str),
}

/// A text's pieces, in order. A brace that isn't around a name is a word like any other.
pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(open) = text[at..].find('{').map(|n| at + n) {
        let name = text[open + 1..].split('}').next().unwrap_or_default();
        let end = open + 1 + name.len();
        if name.is_empty() || end == text.len() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            at = open + 1;
            continue;
        }
        if open > from {
            out.push(Piece::Words(&text[from..open]));
        }
        out.push(Piece::Name(name));
        (from, at) = (end + 1, end + 1);
    }
    if from < text.len() {
        out.push(Piece::Words(&text[from..]));
    }
    out
}

/// What each name stood for in a text that was made from these pieces, or nothing when it wasn't. A name takes as
/// little as it can, never nothing, and never a part of something [`crate::isolate`]d. The names that `numbers` holds
/// for are only ever numbers.
///
/// As with wildcards, the first place where what comes after a name fits is as good as any later one, so nothing is
/// ever tried again: the texts have parts in them that callers sent, and must not be able to keep the server busy.
pub fn filled<'p, 't>(
    pieces: &[Piece<'p>],
    text: &'t str,
    numbers: &dyn Fn(&str) -> bool,
) -> Option<Vec<(&'p str, &'t str)>> {
    let found = take_apart(pieces, text, numbers, &mut 0)?;
    let mut values = found.iter().map(|(_, value)| *value);
    let mut before = "";
    for piece in pieces {
        match piece {
            Piece::Words(words) => before = words,
            Piece::Name(_) if a_name_may_be(values.next()?, before) => before = "",
            Piece::Name(_) => return None,
        }
    }
    Some(found)
}

/// [`filled`] without looking at what the names stand for. `steps` counts the places looked at.
fn take_apart<'p, 't>(
    pieces: &[Piece<'p>],
    text: &'t str,
    numbers: &dyn Fn(&str) -> bool,
    steps: &mut usize,
) -> Option<Vec<(&'p str, &'t str)>> {
    // What comes before the first name that can be anything, and then each such name with what is behind it.
    let free = |p: &Piece<'_>| matches!(p, Piece::Name(name) if !numbers(name));
    let mut runs = pieces.chunk_by(|_, next| !free(next)).peekable();
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(run) = runs.next() {
        let last = runs.peek().is_none();
        let (name, fixed) = match run {
            [Piece::Name(name), fixed @ ..] if !numbers(name) => (Some(*name), fixed),
            fixed => (None, fixed),
        };
        let Some(name) = name else {
            rest = fits(fixed, rest, numbers, &mut found)?;
            continue;
        };
        if last && fixed.is_empty() {
            found.push((name, rest));
            return (!rest.is_empty()).then_some(found);
        }
        let (mut end, known) = (0, found.len());
        rest = loop {
            let c = rest[end..].chars().next()?;
            end += match rest[end..].find(PDI) {
                Some(close) if c == FSI => close + PDI.len_utf8(),
                _ => c.len_utf8(),
            };
            *steps += 1;
            found.push((name, &rest[..end]));
            match fits(fixed, &rest[end..], numbers, &mut found) {
                Some(after) if !last || after.is_empty() => break after,
                _ => found.truncate(known),
            }
        };
    }
    rest.is_empty().then_some(found)
}

/// Takes words and numbers off the start of a text, and gives what is behind them.
fn fits<'p, 't>(
    fixed: &[Piece<'p>],
    text: &'t str,
    numbers: &dyn Fn(&str) -> bool,
    found: &mut Vec<(&'p str, &'t str)>,
) -> Option<&'t str> {
    let mut rest = text;
    for piece in fixed {
        match piece {
            Piece::Words(words) => rest = rest.strip_prefix(words)?,
            Piece::Name(name) => {
                debug_assert!(numbers(name));
                let run = rest.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(rest.len());
                // A full stop behind a number ends the sentence.
                let number = rest[..run].trim_end_matches([',', '.']);
                if !number.starts_with(|c: char| c.is_ascii_digit()) {
                    return None;
                }
                found.push((name, number));
                rest = &rest[number.len()..];
            }
        }
    }
    Some(rest)
}

/// Whether a name can have stood for this after these words: whole sentences only come after a colon, a quote or the
/// end of a sentence. So `Remove "Ana"? This can't be undone.` isn't "Remove {name}" of something with a long name.
fn a_name_may_be(value: &str, before: &str) -> bool {
    const ENDS: [char; 3] = ['.', '!', '?'];
    if before.trim_end().ends_with([':', '"', '“', '(', '.', '!', '?', '\n']) {
        return true;
    }
    let own: String = unmarked(value).collect();
    ![". ", "! ", "? "].iter().any(|end| own.contains(end)) && (before.is_empty() || !own.ends_with(ENDS))
}

fn fits<'p, 't>(
    pieces: &[Piece<'p>],
    text: &'t str,
    numbers: &dyn Fn(&str) -> bool,
    found: &mut Vec<(&'p str, &'t str)>,
) -> bool {
    let Some((first, rest)) = pieces.split_first() else { return text.is_empty() };
    match first {
        Piece::Words(words) => text.strip_prefix(words).is_some_and(|text| fits(rest, text, numbers, found)),
        Piece::Name(name) if numbers(name) => {
            let end = text.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(text.len());
            if !text.starts_with(|c: char| c.is_ascii_digit()) {
                return false;
            }
            found.push((name, &text[..end]));
            let fine = fits(rest, &text[end..], numbers, found);
            if !fine {
                found.pop();
            }
            fine
        }
        // The last name takes all that's left, without trying every length first.
        Piece::Name(name) if rest.is_empty() => {
            found.push((name, text));
            !text.is_empty()
        }
        Piece::Name(name) => {
            let mut end = 0;
            while let Some(c) = text[end..].chars().next() {
                end += match text[end..].find(PDI) {
                    Some(close) if c == FSI => close + PDI.len_utf8(),
                    _ => c.len_utf8(),
                };
                found.push((name, &text[..end]));
                if fits(rest, &text[end..], numbers, found) {
                    return true;
                }
                found.pop();
            }
            false
        }
    }
}

/// The words of a text: its runs of letters and digits, outside what is [`crate::isolate`]d.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    unmarked(text).flat_map(|part| part.split(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty())
}

/// The parts of a text outside what is [`crate::isolate`]d.
fn unmarked(text: &str) -> impl Iterator<Item = &str> {
    let mut inside = false;
    text.split_inclusive([FSI, PDI]).filter(move |part| {
        let skip = inside;
        inside = part.ends_with(FSI);
        !skip
    })
}

/// How many letters and digits a text has of its own, besides its names.
pub fn letters(pieces: &[Piece<'_>]) -> usize {
    let own =
        |p: &Piece<'_>| if let Piece::Words(w) = p { w.chars().filter(|c| c.is_alphanumeric()).count() } else { 0 };
    pieces.iter().map(own).sum()
}

/// The longest word that a text made from these pieces must have: one that no name touches, since what a name stands
/// for could make it longer. Empty when there is none.
pub fn landmark<'p>(pieces: &[Piece<'p>]) -> &'p str {
    let mut best = "";
    for (n, piece) in pieces.iter().enumerate() {
        let Piece::Words(text) = piece else { continue };
        let mut at = 0;
        for word in text.split(|c: char| !c.is_alphanumeric()) {
            let (start, end) = (at, at + word.len());
            at = end + text[end..].chars().next().map_or(0, char::len_utf8);
            let touched = (start == 0 && n > 0) || (end == text.len() && n + 1 < pieces.len());
            if !touched && word.len() > best.len() {
                best = word;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isolate;

    #[test]
    fn a_text_is_taken_apart() {
        assert_eq!(pieces("Hi, {name}!"), [Piece::Words("Hi, "), Piece::Name("name"), Piece::Words("!")]);
        assert_eq!(pieces("{a}{b}"), [Piece::Name("a"), Piece::Name("b")]);
        assert_eq!(pieces("a { b } {"), [Piece::Words("a { b } {")]);
        assert_eq!(pieces("{{x}}"), [Piece::Words("{"), Piece::Name("x"), Piece::Words("}")]);
        assert!(pieces("").is_empty());
    }

    #[test]
    fn names_take_as_little_as_they_can() {
        let of = |key: &'static str, text: &'static str| filled(&pieces(key), text, &|_| false);
        assert_eq!(of("{a} from {b}", "x from y from z"), Some(vec![("a", "x"), ("b", "y from z")]));
        assert_eq!(of("Hi, {name}!", "Hi, !"), None, "a name is never nothing");
        assert_eq!(of("Hi, {name}!", "Hi, Zoë!"), Some(vec![("name", "Zoë")]));
        assert_eq!(of("Hi, {name}", "Bye, Zoë"), None);
    }

    #[test]
    fn what_is_isolated_is_whole() {
        let text = format!("Copied {} to {}", isolate("a to b"), isolate("c"));
        let found = filled(&pieces("Copied {from} to {to}"), &text, &|_| false).unwrap_or_default();
        assert_eq!(found, [("from", isolate("a to b").as_str()), ("to", isolate("c").as_str())]);
        assert_eq!(words(&text).collect::<Vec<_>>(), ["Copied", "to"]);
    }

    #[test]
    fn a_hostile_text_is_looked_at_once() {
        let four = pieces("Can't {a} the {b} of the {c} in the {d} now.");
        let anything = |_: &str| false;
        for text in ["Can't ".to_owned() + &"x the y of the z in the ".repeat(90), "Can't ".to_owned() + &" the ".repeat(400)] {
            let mut steps = 0;
            assert!(take_apart(&four, &text[..2000], &anything, &mut steps).is_none());
            assert!(steps <= 2000, "{steps} steps");
        }
        let mut steps = 0;
        let fine = "Can't x the y of the z in the w now. now.";
        assert!(take_apart(&four, fine, &anything, &mut steps).is_some_and(|f| f[3] == ("d", "w now.")));
        let counted = pieces("{who} has {n} left.");
        let count = |name: &str| name == "n";
        assert_eq!(filled(&counted, "He has it has 3 left.", &count), Some(vec![("who", "He has it"), ("n", "3")]));
        assert_eq!(filled(&pieces("Port {n}."), "Port 80.", &count), Some(vec![("n", "80")]));
    }

    #[test]
    fn a_name_is_not_the_rest_of_the_sentences() {
        let yes = |_: &str| false;
        let remove = pieces("Remove {name}");
        assert!(filled(&remove, "Remove Ana", &yes).is_some());
        assert!(filled(&remove, &format!("Remove {}", isolate("Who? Me! No.")), &yes).is_some());
        assert!(filled(&remove, "Remove \"Ana\"? This can't be undone.", &yes).is_none());
        assert!(filled(&remove, &format!("Remove {}?", isolate("Ana")), &yes).is_none());
        assert!(filled(&pieces("It failed: {why}"), "It failed: No room. Free some.", &yes).is_some());
    }

    #[test]
    fn a_landmark_is_a_whole_word() {
        assert_eq!(landmark(&pieces("{count} albums")), "albums");
        assert_eq!(landmark(&pieces("un{name}believable now")), "now");
        assert_eq!(landmark(&pieces("{a} · {b}")), "");
    }
}
