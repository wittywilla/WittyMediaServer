// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A separator's command line. It is split into words the way a shell would (quotes keep spaces
//! together) but no shell runs it: a song called `$(rm -rf ~).flac` is one argument and nothing more.
//! `{input}` is the song and `{output}` an empty folder for the parts; both must be there.

use std::ffi::OsString;
use std::path::Path;

use crate::error::{Error, Result};

/// Splits a line into words. Single and double quotes group; there are no other shell features.
pub fn split_words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    let mut have = false;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                have = true;
            }
            None if c.is_whitespace() => {
                if have || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            None => cur.push(c),
        }
    }
    if have || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A program and its arguments, with the two places the song and the folder go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    words: Vec<String>,
}

impl CommandLine {
    /// A line the owner wrote.
    pub fn parse(line: &str) -> Result<CommandLine> {
        CommandLine::from_words(split_words(line))
    }

    /// Words already apart. The first is the program; `{input}` and `{output}` must be in the rest.
    pub fn from_words(words: Vec<String>) -> Result<CommandLine> {
        let program_ok = words.first().is_some_and(|w| !w.is_empty() && !w.contains('{'));
        let has = |p: &str| words.iter().skip(1).any(|w| w.contains(p));
        if !program_ok || !has("{input}") || !has("{output}") {
            return Err(Error::Command);
        }
        Ok(CommandLine { words })
    }

    /// The program that runs.
    pub fn program(&self) -> &Path {
        Path::new(self.words.first().map_or("", String::as_str))
    }

    /// The arguments for one song. A path goes in whole, whatever is in its name.
    pub fn args(&self, input: &Path, output: &Path) -> Vec<OsString> {
        self.words.iter().skip(1).map(|w| fill(w, input, output)).collect()
    }

    /// Whether it does its work on a graphics card (`-d cuda`, `--device mps`, `--provider dml`).
    pub fn on_graphics(&self) -> bool {
        self.words.windows(2).any(|w| matches!(w[0].as_str(), "-d" | "--device" | "--provider") && w[1] != "cpu")
    }

    /// The same command on the processor, for a song that failed on the card. None when it already
    /// was, or has no way to be told.
    pub fn on_processor(&self) -> Option<CommandLine> {
        let mut words = self.words.clone();
        let mut changed = false;
        for i in 0..words.len().saturating_sub(1) {
            if matches!(words[i].as_str(), "-d" | "--device" | "--provider") && words[i + 1] != "cpu" {
                words[i + 1] = "cpu".into();
                changed = true;
            }
        }
        changed.then_some(CommandLine { words })
    }
}

fn fill(word: &str, input: &Path, output: &Path) -> OsString {
    let mut out = OsString::new();
    let mut rest = word;
    loop {
        let next = [("{input}", input), ("{output}", output)]
            .into_iter()
            .filter_map(|(mark, path)| rest.find(mark).map(|at| (at, mark, path)))
            .min_by_key(|(at, ..)| *at);
        let Some((at, mark, path)) = next else {
            out.push(rest);
            return out;
        };
        out.push(&rest[..at]);
        out.push(path);
        rest = &rest[at + mark.len()..];
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn words_split_like_a_shell_and_nothing_else_happens() {
        assert_eq!(
            split_words(r#"  a "b c" 'd "e"' f"g h"i "" $(x);y  "#),
            ["a", "b c", "d \"e\"", "fg hi", "", "$(x);y"]
        );
        assert!(split_words(" \t\n").is_empty());
    }

    #[test]
    fn both_places_are_needed_and_the_program_is_fixed() {
        for bad in ["", "sep", "sep {input}", "sep {output}", "{input} {input} {output}", "sep-{input} {output}"] {
            assert!(matches!(CommandLine::parse(bad), Err(Error::Command)), "{bad}");
        }
        let c = CommandLine::parse(r#""/opt/my tools/sep" --in={input} -o {output}/x"#).unwrap();
        assert_eq!(c.program(), Path::new("/opt/my tools/sep"));
        let args = c.args(Path::new("/music/$(rm -rf ~) {output}.flac"), Path::new("/w"));
        assert_eq!(args, ["--in=/music/$(rm -rf ~) {output}.flac", "-o", "/w/x"].map(OsString::from));
    }

    #[test]
    fn the_card_can_be_swapped_for_the_processor() {
        let c = CommandLine::parse("sep -d cuda {input} {output}").unwrap();
        assert!(c.on_graphics());
        let p = c.on_processor().unwrap();
        assert!(!p.on_graphics() && p.on_processor().is_none());
        assert_eq!(p.args(Path::new("i"), Path::new("o")), ["-d", "cpu", "i", "o"].map(OsString::from));
        assert!(CommandLine::parse("sep {input} {output}").unwrap().on_processor().is_none());
    }
}
