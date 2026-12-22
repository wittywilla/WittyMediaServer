// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One language's catalogue: the unpacked text as it is, and two lists of numbers to find things in it.

use std::{
    borrow::Cow,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
};

use icu_decimal::{DecimalFormatter, input::Decimal};
use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralRules};

use crate::{
    FSI, PDI,
    pattern::{Piece, filled, landmark, letters, pieces, words},
};

/// A language as `build.rs` packed it.
struct Packed {
    language: &'static str,
    /// How long it is unpacked.
    length: usize,
    bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/packed.rs"));

/// The longest text that is compared with texts that have names in them: the server fills in sentences, not pages.
const LONGEST: usize = 2000;
/// The names of a text with fewer letters of its own than this ("{m} min"), or than `FEWEST_FOR_EACH` for each of its
/// names, stand only for numbers, or it would match just anything. One with none ("{kind} {number}") matches nothing.
const FEWEST_LETTERS: usize = 4;
const FEWEST_FOR_EACH: usize = 3;
/// What the server puts between two texts: paragraphs, and parts of one line. Each part is said on its own.
const BETWEEN: [&str; 2] = ["\n\n", " · "];

/// What a text is in this language.
enum Said<'a> {
    Text(&'a str),
    /// Pairs of a plural form's name and its text.
    Forms(&'a str),
    /// The English for many, whose forms this English for one has too.
    SeeMany(&'a str),
}

#[derive(Debug)]
pub struct Catalogue {
    text: String,
    /// Where each entry starts, sorted by its English.
    starts: Box<[u32]>,
    /// The entries with names in them by their landmark's hash, sorted; 0 for those without one.
    templates: Box<[(u32, u32)]>,
    plurals: PluralRules,
    numbers: DecimalFormatter,
    right_to_left: bool,
}

impl Catalogue {
    /// Unpacks a language; nothing for one there is no catalogue of.
    pub fn unpack(language: &str) -> Option<Catalogue> {
        let packed = PACKED.iter().find(|p| p.language == language)?;
        let mut text = String::with_capacity(packed.length);
        flate2::read::DeflateDecoder::new(packed.bytes).read_to_string(&mut text).ok()?;
        Catalogue::new(language, text)
    }

    fn new(language: &str, text: String) -> Option<Catalogue> {
        let locale: Locale = language.parse().ok()?;
        let (mut starts, mut templates, mut at) = (Vec::new(), Vec::new(), 0);
        for entry in text.split_terminator('\u{1e}') {
            let start = u32::try_from(at).ok()?;
            at += entry.len() + 1;
            starts.push(start);
            let (english, _) = entry.split_once('\u{1f}')?;
            let parts = pieces(english);
            if parts.iter().any(|p| matches!(p, Piece::Name(_))) && letters(&parts) > 0 {
                templates.push((hash(landmark(&parts)), start));
            }
        }
        templates.sort_unstable();
        Some(Catalogue {
            starts: starts.into(),
            templates: templates.into(),
            plurals: PluralRules::try_new_cardinal((&locale).into()).ok()?,
            numbers: DecimalFormatter::try_new((&locale).into(), Default::default()).ok()?,
            right_to_left: matches!(language, "ar" | "he"),
            text,
        })
    }

    pub fn right_to_left(&self) -> bool {
        self.right_to_left
    }

    /// The bytes this takes, for measuring.
    #[cfg(test)]
    fn size(&self) -> usize {
        self.text.capacity() + self.starts.len() * 4 + self.templates.len() * 8 + size_of::<Catalogue>()
    }

    /// A text in this language, or as it is.
    pub fn say<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if text.is_empty() {
            return Cow::Borrowed(text);
        }
        if let Some(said) = self.exact(text) {
            return Cow::Owned(said.to_owned());
        }
        for between in BETWEEN {
            let parts: Vec<&str> = split(text, between).collect();
            if parts.len() > 1 {
                return Cow::Owned(parts.into_iter().map(|part| self.say(part)).collect::<Vec<_>>().join(between));
            }
        }
        self.template(text, 1).map_or(Cow::Borrowed(text), Cow::Owned)
    }

    fn entry(&self, start: u32) -> (&str, Said<'_>) {
        let entry = self.text[start as usize..].split('\u{1e}').next().unwrap_or_default();
        let (english, said) = entry.split_once('\u{1f}').unwrap_or((entry, entry));
        let said = match said.strip_prefix('\u{1f}') {
            Some(many) => Said::SeeMany(many),
            None if said.contains('\u{1f}') => Said::Forms(said),
            None => Said::Text(said),
        };
        (english, said)
    }

    fn find(&self, english: &str) -> Option<Said<'_>> {
        let at = self.starts.binary_search_by(|start| self.entry(*start).0.cmp(english)).ok()?;
        Some(self.entry(self.starts[at]).1)
    }

    fn exact(&self, text: &str) -> Option<&str> {
        match self.find(text)? {
            Said::Text(said) => Some(said),
            Said::Forms(forms) => form(forms, "other"),
            Said::SeeMany(_) => None,
        }
    }

    /// A text the server filled in, from the longest English that it can have been made from. What a name stood for may
    /// be one of the server's texts too ("… {why}" with the reason), so it is said as well, `deeper` levels down.
    fn template(&self, text: &str, deeper: u8) -> Option<String> {
        if text.len() > LONGEST {
            return None;
        }
        let mut hashes: Vec<u32> = words(text).map(hash).chain([hash("")]).collect();
        hashes.sort_unstable();
        hashes.dedup();
        let mut candidates: Vec<u32> = Vec::new();
        for h in hashes {
            let from = self.templates.partition_point(|(word, _)| *word < h);
            candidates.extend(self.templates[from..].iter().take_while(|(word, _)| *word == h).map(|(_, start)| start));
        }
        candidates.sort_by_key(|start| (std::cmp::Reverse(self.entry(*start).0.len()), *start));
        candidates.into_iter().find_map(|start| {
            let (english, said) = self.entry(start);
            let parts = pieces(english);
            let names = parts.iter().filter(|p| matches!(p, Piece::Name(_))).count();
            let few = letters(&parts) < FEWEST_LETTERS.max(FEWEST_FOR_EACH * names);
            let counted = !matches!(said, Said::Text(_));
            let found = filled(&parts, text, &|name| few || (counted && name == "count"))?;
            let forms = match said {
                Said::Text(said) => return Some(self.fill(said, &found, None, deeper)),
                Said::Forms(forms) => forms,
                Said::SeeMany(many) => match self.find(many)? {
                    Said::Forms(forms) => forms,
                    // A language with one form for every count may give just the text.
                    Said::Text(said) => return Some(self.fill(said, &found, count(&found), deeper)),
                    Said::SeeMany(_) => return None,
                },
            };
            let count = count(&found)?;
            let said = form(forms, category(self.plurals.category_for(count))).or_else(|| form(forms, "other"))?;
            Some(self.fill(said, &found, Some(count), deeper))
        })
    }

    /// Puts what the names stood for into a translation.
    fn fill(&self, said: &str, found: &[(&str, &str)], count: Option<u64>, deeper: u8) -> String {
        let mut out = String::with_capacity(said.len() + 16);
        for piece in pieces(said) {
            match piece {
                Piece::Words(words) => out.push_str(words),
                Piece::Name(name) => match (count, found.iter().rev().find(|(n, _)| *n == name)) {
                    (Some(count), _) if name == "count" => {
                        out.push_str(&self.isolated(&self.numbers.format(&Decimal::from(count)).to_string()));
                    }
                    (_, Some((_, value))) => out.push_str(&self.isolated(&self.inner(value, deeper))),
                    (_, None) => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                },
            }
        }
        out
    }

    fn inner<'a>(&self, value: &'a str, deeper: u8) -> Cow<'a, str> {
        if value.starts_with(FSI) {
            return Cow::Borrowed(value);
        }
        match self.exact(value).filter(|_| !may_be_a_name(value)) {
            Some(said) => Cow::Owned(said.to_owned()),
            None if deeper > 0 => self.template(value, deeper - 1).map_or(Cow::Borrowed(value), Cow::Owned),
            None => Cow::Borrowed(value),
        }
    }

    /// In a language written right to left, a value the direction rules would tear apart keeps its own order.
    fn isolated<'a>(&self, value: &'a str) -> Cow<'a, str> {
        if self.right_to_left && !value.starts_with(FSI) && needs_isolating(value) {
            Cow::Owned(format!("{FSI}{value}{PDI}"))
        } else {
            Cow::Borrowed(value)
        }
    }
}

/// Whether what stood in a sentence may be what somebody called something ("Music", a library) and not the server's
/// words: it starts with a capital and doesn't end as a sentence does.
fn may_be_a_name(value: &str) -> bool {
    value.starts_with(char::is_uppercase) && !value.ends_with(['.', '!', '?'])
}

/// Whether a value has letters written left to right, or digits with something beside them that would be moved.
fn needs_isolating(value: &str) -> bool {
    let left_to_right = |c: char| {
        c.is_ascii_alphabetic() || matches!(c, '\u{c0}'..='\u{24f}' | '\u{370}'..='\u{3ff}' | '\u{400}'..='\u{4ff}')
    };
    let digits = value.chars().filter(char::is_ascii_digit).count();
    value.contains(left_to_right) || (digits > 0 && digits < value.chars().count())
}

/// The parts of a text that `between` is between, passing over those in what is isolated.
fn split<'a>(text: &'a str, between: &'static str) -> impl Iterator<Item = &'a str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        // Counted on from one place to the next: a long text that was sent here must not be gone over again for each.
        let (mut seen, mut opened, mut closed) = (0, 0, 0);
        let end = text.match_indices(between).map(|(at, _)| at).find(|at| {
            let since = &text[seen..*at];
            seen = *at;
            opened += since.matches(FSI).count();
            closed += since.matches(PDI).count();
            opened == closed
        });
        rest = end.map(|at| &text[at + between.len()..]);
        Some(end.map_or(text, |at| &text[..at]))
    })
}

fn count(found: &[(&str, &str)]) -> Option<u64> {
    let (_, digits) = found.iter().find(|(name, _)| *name == "count")?;
    digits.replace([',', '.'], "").parse().ok()
}

fn form<'a>(forms: &'a str, wanted: &str) -> Option<&'a str> {
    let mut fields = forms.split('\u{1f}');
    while let (Some(name), Some(text)) = (fields.next(), fields.next()) {
        if name == wanted {
            return Some(text);
        }
    }
    None
}

fn category(category: PluralCategory) -> &'static str {
    match category {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

/// A word's place in the list of templates. Two words may share one: a template is always compared in full.
fn hash(word: &str) -> u32 {
    if word.is_empty() {
        return 0;
    }
    let mut hasher = DefaultHasher::new();
    word.hash(&mut hasher);
    hasher.finish() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A catalogue as `build.rs` would pack it.
    fn made(language: &str, entries: &[(&str, &str)]) -> Catalogue {
        let mut sorted = entries.to_vec();
        sorted.sort_unstable();
        let text =
            sorted.iter().map(|(key, said)| format!("{key}\u{1f}{}\u{1e}", said.replace('|', "\u{1f}"))).collect();
        Catalogue::new(language, text).expect("a language there is")
    }

    #[test]
    fn a_text_is_found_exactly() {
        let c = made("de", &[("Sign in", "Anmelden"), ("Save", "Sichern")]);
        assert_eq!(c.say("Sign in"), "Anmelden");
        assert_eq!(c.say("sign in"), "sign in", "only as it is written");
        assert_eq!(c.say("Something new"), "Something new");
        assert_eq!(c.say(""), "");
    }

    #[test]
    fn a_filled_in_text_is_found() {
        let c = made(
            "fr",
            &[
                ("Welcome, {user}", "Bienvenue, {user}"),
                ("New in {each}", "Nouveau dans {each}"),
                ("{kind} {number}", "{kind} n° {number}"),
                ("{h} hr {m} min", "{h} h {m} min."),
                ("{time} left", "encore {time}"),
                ("New in {each} today", "Nouveau dans {each} aujourd’hui"),
            ],
        );
        assert_eq!(c.say("Welcome, Ana"), "Bienvenue, Ana");
        assert_eq!(c.say("Movies 2"), "Movies 2", "a text with almost no words of its own matches nothing");
        assert_eq!(c.say("1 hr 58 min left"), "encore 1 h 58 min.");
        assert_eq!(c.say("One hr of min"), "One hr of min", "so few letters are only for numbers");
        assert_eq!(c.say("New in Films today"), "Nouveau dans Films aujourd’hui", "the longest wins");
        assert_eq!(c.say("Welcome, {user}"), "Bienvenue, {user}", "one that is still to be filled in");
    }

    #[test]
    fn a_reason_inside_a_sentence_is_said_too() {
        let c = made(
            "de",
            &[
                ("This backup can't be used: {why}", "Diese Sicherung ist nicht nutzbar: {why}"),
                ("The file is damaged.", "Die Datei ist beschädigt."),
                ("Disk {name} is full", "Datenträger {name} ist voll"),
                ("Music", "Musik"),
            ],
        );
        let said = |why: &str| c.say(&format!("This backup can't be used: {why}")).into_owned();
        assert_eq!(said("The file is damaged."), "Diese Sicherung ist nicht nutzbar: Die Datei ist beschädigt.");
        assert_eq!(said("Disk D: is full"), "Diese Sicherung ist nicht nutzbar: Datenträger D: ist voll");
        assert_eq!(c.say("Disk Music is full"), "Datenträger Music ist voll", "a name, even when it is a word too");
        assert_eq!(said("something new"), "Diese Sicherung ist nicht nutzbar: something new");
        assert_eq!(
            said(&crate::isolate("The file is damaged.")),
            format!("Diese Sicherung ist nicht nutzbar: {FSI}The file is damaged.{PDI}"),
            "somebody's own words"
        );
    }

    #[test]
    fn counts_take_the_languages_form() {
        let one = ("{count} album", "|{count} albums");
        let polish = made(
            "pl",
            &[
                one,
                ("{count} albums", "one|{count} album|few|{count} albumy|many|{count} albumów|other|{count} albumu"),
            ],
        );
        for (english, said) in [
            ("1 album", "1 album"),
            ("3 albums", "3 albumy"),
            ("5 albums", "5 albumów"),
            ("22 albums", "22 albumy"),
            ("12345 albums", "12\u{a0}345 albumów"),
        ] {
            assert_eq!(polish.say(english), said);
        }
        let arabic = made(
            "ar",
            &[
                one,
                ("{count} albums", "zero|لا ألبومات|one|ألبوم واحد|two|ألبومان|few|{count} ألبومات|other|{count} ألبوم"),
            ],
        );
        assert_eq!(arabic.say("0 albums"), "لا ألبومات");
        assert_eq!(arabic.say("1 album"), "ألبوم واحد");
        assert_eq!(arabic.say("2 albums"), "ألبومان");
        assert!(arabic.say("3 albums").ends_with(" ألبومات"));
        assert!(arabic.say("11 albums").ends_with(" ألبوم"), "a form it doesn't have is the other one");
        let german = made("de", &[one, ("{count} albums", "one|{count} Album|other|{count} Alben")]);
        assert_eq!(german.say("1234 albums"), "1.234 Alben");
        assert_eq!(german.say("Best albums"), "Best albums", "a count is a number");
        let japanese = made("ja", &[one, ("{count} albums", "アルバム{count}枚")]);
        assert_eq!(japanese.say("1 album"), "アルバム1枚");
    }

    #[test]
    fn what_is_filled_in_keeps_its_direction() {
        let c = made("ar", &[("Open {name}", "فتح {name}"), ("Hello, {name}", "أهلا {name}")]);
        assert_eq!(c.say("Open a-2019.flac"), format!("فتح {FSI}a-2019.flac{PDI}"));
        assert_eq!(c.say("Hello, دانة"), "أهلا دانة", "right to left already");
        assert_eq!(c.say("Hello, 7"), "أهلا 7");
        assert_eq!(c.say(&format!("Open {}", crate::isolate("x"))), format!("فتح {FSI}x{PDI}"), "marked once");
    }

    #[test]
    fn each_part_of_a_line_is_said() {
        let c = made("de", &[("On", "Ein"), ("Port {port}", "Port-Nr. {port}")]);
        let name = crate::isolate("On · Off");
        assert_eq!(c.say(&format!("On · {name} · Port 80")), format!("Ein · {name} · Port-Nr. 80"));
    }

    #[test]
    fn every_language_unpacks_and_is_small() {
        let mut most = 0;
        for (language, _) in crate::LANGUAGES.iter().filter(|(code, _)| *code != "en") {
            let c = Catalogue::unpack(language).unwrap_or_else(|| panic!("{language} has no catalogue"));
            assert!(c.starts.len() > 500, "{language}: {}", c.starts.len());
            assert!(c.starts.is_sorted_by(|a, b| c.entry(*a).0 < c.entry(*b).0), "{language}");
            let from = std::time::Instant::now();
            drop(Catalogue::unpack(language));
            let took = from.elapsed();
            println!("{language}: {} texts, {} KB, unpacked in {took:?}", c.starts.len(), c.size() / 1024);
            most = most.max(c.size());
        }
        let packed: usize = PACKED.iter().map(|p| p.bytes.len()).sum();
        println!("all packed: {} KB", packed / 1024);
        assert!(most < 1024 * 1024, "a language takes {most} bytes");
    }
}
