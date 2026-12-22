// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! From a text in the sources to the key it has in the catalogues.

use std::collections::HashMap;

/// The keys the catalogues have, by what is between their names. A name in a `format!` is what the variable happens to
/// be called: a text that only differs in that is the one that is translated already.
#[derive(Default)]
pub struct Shapes(HashMap<String, String>);

impl Shapes {
    /// The shapes of these keys.
    pub fn of<'k>(keys: impl Iterator<Item = &'k String>) -> Shapes {
        let mut all: HashMap<String, String> = HashMap::new();
        for key in keys.filter(|k| k.contains('{')) {
            let known = all.entry(shape(key)).or_insert_with(|| key.clone());
            // Two that differ only in their names: the same one is taken every time.
            if key < known {
                known.clone_from(key);
            }
        }
        Shapes(all)
    }

    /// The key a text has, or the text.
    pub fn key(&self, text: &str) -> String {
        // A count has rules of its own, so one never stands in for a text without.
        match self.0.get(&shape(text)) {
            Some(key) if key.contains("{count}") == text.contains("{count}") => key.clone(),
            _ => text.to_owned(),
        }
    }
}

/// A text with its names left out.
fn shape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, name, after)) = next_name(rest) {
        out.push_str(before);
        out.push_str(if name.is_empty() { "{}" } else { "{x}" });
        rest = after;
    }
    out + rest
}

/// What is before the next `{name}`, the name, and what is after it.
fn next_name(text: &str) -> Option<(&str, &str, &str)> {
    let start = text.find('{')?;
    let end = start + text[start..].find('}')?;
    Some((&text[..start], &text[start + 1..end], &text[end + 1..]))
}

/// The parts of a text that are said one by one, without those that are only a name, a sign, an address or what a
/// format or a unit is called (MP3, MB), which is the same in every language.
pub fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split("\n\n").flat_map(|p| p.split(" · ")).filter(|part| {
        let mut own = String::new();
        let mut rest = *part;
        while let Some((before, _, after)) = next_name(rest) {
            own.push_str(before);
            rest = after;
        }
        own.push_str(rest);
        own.contains(char::is_lowercase) && !own.starts_with(['/', '[']) && !own.starts_with("http")
    })
}

/// A `format!` template as a key: `{}` gets its argument's name, a way of writing it (`{x:.1}`) is left out, and a
/// doubled brace is one.
pub fn from_format(template: &str, arguments: &[String]) -> String {
    let (mut out, mut used, mut taken) = (String::new(), 0, Vec::<String>::new());
    let mut rest = template.chars().peekable();
    while let Some(c) = rest.next() {
        if (c == '{' || c == '}') && rest.peek() == Some(&c) {
            rest.next();
            out.push(c);
        } else if c == '{' {
            let inside: String = rest.by_ref().take_while(|c| *c != '}').collect();
            let name = inside.split(':').next().unwrap_or_default().trim();
            let argument = |n: usize| arguments.get(n).cloned().unwrap_or_else(|| "value".into());
            let mut name = if name.is_empty() {
                used += 1;
                argument(used - 1)
            } else {
                name.parse().map_or_else(|_| name.to_owned(), argument)
            };
            // Two different things of the same name are told apart; the same variable twice is one.
            if inside.is_empty() && taken.contains(&name) {
                name = format!("{name}{}", taken.iter().filter(|t| t.starts_with(&name)).count() + 1);
            }
            taken.push(name.clone());
            out.push('{');
            out.push_str(&name);
            out.push('}');
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a text reads as a sentence: a capital, then at least three words.
pub fn is_sentence(text: &str) -> bool {
    const SQL: [&str; 17] = [
        "ALTER ",
        "ANALYZE",
        "ATTACH ",
        "BEGIN",
        "CASE WHEN",
        "CREATE ",
        "DELETE ",
        "DETACH ",
        "DROP ",
        "INSERT ",
        "PRAGMA ",
        "REINDEX",
        "REPLACE ",
        "SELECT ",
        "UPDATE ",
        "VACUUM",
        "WITH ",
    ];
    // One that begins with a name has to end like a sentence too: "{name} is installed."
    (text.starts_with(char::is_uppercase) || (text.starts_with('{') && text.ends_with('.')))
        // What is sent to a program, such as a request, has these at the end of its lines.
        && !text.contains('\r')
        && text.split_whitespace().count() >= 3
        && text.contains(char::is_lowercase)
        && !SQL.iter().any(|word| text.starts_with(word))
        && !text.contains(['\\', '<', '>', '=', '|'])
        && !text.contains("://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_gets_names() {
        let name = |s: &str| s.to_owned();
        assert_eq!(from_format("{} of {}", &[name("used"), name("total")]), "{used} of {total}");
        assert_eq!(from_format("{} and {}", &[name("name"), name("name")]), "{name} and {name2}");
        assert_eq!(from_format("{n:.1} {{count}}", &[]), "{n} {count}");
        assert_eq!(from_format("{1} {0}", &[name("a"), name("b")]), "{b} {a}");
    }

    #[test]
    fn a_text_translated_under_other_names_is_the_same_text() {
        let known = [String::from("Remove {name}?"), String::from("{count} files")];
        let shapes = Shapes::of(known.iter());
        assert_eq!(shapes.key("Remove {device}?"), "Remove {name}?");
        assert_eq!(shapes.key("{n} files"), "{n} files", "a count is not just any number");
        assert_eq!(shapes.key("Add {device}?"), "Add {device}?");
    }

    #[test]
    fn a_line_is_as_many_texts_as_are_said_one_by_one() {
        assert_eq!(
            parts("{path} · {free} free of {total} · in use").collect::<Vec<_>>(),
            ["{free} free of {total}", "in use"]
        );
        assert!(parts("{a} ({b})").chain(parts("{n} MB · MP3")).chain(parts("/port")).next().is_none());
    }

    #[test]
    fn sentences_are_told_from_code() {
        assert!(is_sentence("The folder can't be read."));
        assert!(!is_sentence("SELECT Name FROM item"));
        assert!(!is_sentence("Content-Type"));
        assert!(!is_sentence("not one for people"));
    }
}
