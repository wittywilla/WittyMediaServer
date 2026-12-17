// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A library's naming rules (LIB-030, LIB-031, LIB-053): a pattern for folders with their own
//! naming, such as `Studio/{year} - {title}`, says how to read a path.
//!
//! A pattern is plain words with `{title}`, `{year}`, `{edition}`, `{tmdb}`, `{imdb}`, `{tvdb}`,
//! `{any}`, and `*` for anything within a folder name. Nothing else is special, and the regular
//! expression it becomes can't take long however it is fed. Rules run in position order and the
//! first that fits wins.

use super::extras::ExtraType;
use super::ids::MatchRef;
use super::title::{ext_of, parse_name, strip_ext};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A library has at most this many rules: each is tested on each file of a scan.
pub const MAX_RULES: usize = 100;
/// The longest pattern.
pub const MAX_PATTERN: usize = 300;

/// Why a rule can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    /// The pattern is empty or longer than 300 characters.
    #[error("a pattern needs from 1 to 300 characters")]
    PatternLength,
    /// The pattern names a word that doesn't exist.
    #[error(
        "a pattern can't use {{{0}}}. It can use {{title}}, {{year}}, {{edition}}, {{tmdb}}, {{imdb}}, {{tvdb}} and {{any}}"
    )]
    UnknownWord(String),
    /// A lookup source that doesn't exist.
    #[error("a rule can look in auto, none, tmdb, tvdb, tvmaze, wikidata or anilist")]
    UnknownLookup,
    /// An extra type that doesn't exist.
    #[error("unknown kind of bonus feature: {0}")]
    UnknownExtra(String),
    /// More than 100 rules.
    #[error("a library can have at most 100 rules")]
    TooMany,
}

/// One rule of a library.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MatchRule {
    /// The rule's id, handed back in results.
    #[serde(default)]
    pub id: i64,
    /// Where it runs among the rules (lower first).
    #[serde(default)]
    pub position: i32,
    /// The pattern.
    pub pattern: String,
    /// Where to look the title up: `auto` (or empty), `none`, or one source.
    #[serde(default)]
    pub lookup: String,
    /// Tags to add to what it matches.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Marks what it matches as a bonus feature of this kind (a film's extra).
    #[serde(default)]
    pub extra: Option<ExtraType>,
    /// Whether the rule runs.
    #[serde(default)]
    pub enabled: bool,
}

const WORDS: [(&str, &str); 7] = [
    ("title", ".+?"),
    ("year", r"(?:19|20)\d{2}"),
    ("edition", ".+?"),
    ("tmdb", r"\d+"),
    ("imdb", r"tt\d+"),
    ("tvdb", r"\d+"),
    ("any", ".*?"),
];

/// A pattern turned into something to test a path with.
#[derive(Debug, Clone)]
pub struct CompiledRule {
    re: Regex,
    names: Vec<String>,
}

/// Turns a pattern into something to test a path with. Backslashes read as slashes.
pub fn compile_rule(pattern: &str) -> Result<CompiledRule, RuleError> {
    let p = pattern.replace('\\', "/");
    let p = p.trim();
    if p.is_empty() || p.chars().count() > MAX_PATTERN {
        return Err(RuleError::PatternLength);
    }
    let mut b = String::from("(?i)^(?:.*/)?");
    let mut seen: Vec<&str> = Vec::new();
    let mut names = Vec::new();
    let write = |b: &mut String, lit: &str| {
        for (i, part) in lit.split('*').enumerate() {
            if i > 0 {
                b.push_str("[^/]*");
            }
            b.push_str(&regex_lite::escape(part));
        }
    };
    let mut last = 0;
    let bytes = p.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(len) = p[i + 1..].find('}')
        {
            let word = &p[i + 1..i + 1 + len];
            if !word.is_empty() && word.bytes().all(|c| c.is_ascii_lowercase()) {
                write(&mut b, &p[last..i]);
                let Some((_, re)) = WORDS.iter().find(|(w, _)| *w == word) else {
                    return Err(RuleError::UnknownWord(word.to_string()));
                };
                if word == "any" || seen.contains(&word) {
                    b.push_str(&format!("(?:{re})"));
                } else {
                    seen.push(word);
                    names.push(word.to_string());
                    b.push_str(&format!("(?P<{word}>{re})"));
                }
                i += len + 2;
                last = i;
                continue;
            }
        }
        i += 1;
    }
    write(&mut b, &p[last..]);
    b.push('$');
    let re = Regex::new(&b).map_err(|_| RuleError::PatternLength)?;
    Ok(CompiledRule { re, names })
}

/// What a rule says about a path.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RuleResult {
    /// The rule fitted.
    pub matched: bool,
    /// Which rule (its id).
    pub rule: i64,
    /// The title read.
    pub title: Option<String>,
    /// The year read.
    pub year: Option<i32>,
    /// The edition read.
    pub edition: Vec<String>,
    /// An id read from the path (`{tmdb}`, `{imdb}`, `{tvdb}`).
    pub id: Option<MatchRef>,
    /// Where to look: `auto`, `none` or a source.
    pub lookup: String,
    /// Tags to add.
    pub tags: Vec<String>,
    /// Marked as an extra of this kind.
    pub extra: Option<ExtraType>,
}

/// Control characters out, tabs and line breaks as spaces, trimmed and cut to `n` characters.
pub fn clean_text(s: &str, n: usize) -> String {
    let t: String = s
        .chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\r' => Some(' '),
            c if c.is_control() || c == '\u{00a0}' => None,
            c => Some(c),
        })
        .collect();
    t.trim().chars().take(n).collect()
}

/// Tests one compiled rule on a path relative to its library's folder, without the extension,
/// with `/` between folders.
pub fn apply_rule(rule: &MatchRule, re: &CompiledRule, rel: &str) -> Option<RuleResult> {
    let m = re.re.captures(rel)?;
    let mut out = RuleResult {
        matched: true,
        rule: rule.id,
        lookup: rule.lookup.clone(),
        tags: rule.tags.clone(),
        extra: rule.extra,
        ..RuleResult::default()
    };
    for name in &re.names {
        let Some(g) = m.name(name) else { continue };
        let v = g.as_str().trim();
        if v.is_empty() {
            continue;
        }
        match name.as_str() {
            "title" => out.title = Some(parse_name(v).0),
            "year" => out.year = v.parse().ok(),
            "edition" => out.edition = vec![clean_text(&v.replace(['.', '_'], " "), 60)],
            "tmdb" => out.id = Some(MatchRef { source: "tmdb".into(), id: v.to_string() }),
            "imdb" => out.id = Some(MatchRef { source: "imdb".into(), id: v.to_ascii_lowercase() }),
            "tvdb" => out.id = Some(MatchRef { source: "tvdb".into(), id: v.to_string() }),
            _ => {}
        }
    }
    Some(out)
}

fn check_rule(r: &mut MatchRule) -> Result<CompiledRule, RuleError> {
    let c = compile_rule(&r.pattern)?;
    match r.lookup.as_str() {
        "" | "auto" => r.lookup = "auto".into(),
        "none" | "tmdb" | "tvdb" | "tvmaze" | "wikidata" | "anilist" => {}
        _ => return Err(RuleError::UnknownLookup),
    }
    r.pattern = r.pattern.trim().to_string();
    let mut seen = std::collections::HashSet::new();
    r.tags = r
        .tags
        .iter()
        .map(|t| clean_text(&t.replace('|', "/"), 60))
        .filter(|t| !t.is_empty() && seen.insert(t.to_lowercase()))
        .take(20)
        .collect();
    Ok(c)
}

/// A library's rules, ready to test.
#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    rules: Vec<(MatchRule, CompiledRule)>,
    roots: Vec<PathBuf>,
}

impl RuleSet {
    /// Checks every rule the way saving does: all must compile, name a real lookup and a real
    /// extra, and there may be at most 100. Cleans tags and fills in `auto`. Disabled rules are
    /// kept in the result of [`RuleSet::rules`] but don't run.
    pub fn new(roots: Vec<PathBuf>, mut rules: Vec<MatchRule>) -> Result<RuleSet, RuleError> {
        if rules.len() > MAX_RULES {
            return Err(RuleError::TooMany);
        }
        rules.sort_by_key(|r| r.position);
        let mut out = Vec::with_capacity(rules.len());
        for mut r in rules {
            let c = check_rule(&mut r)?;
            out.push((r, c));
        }
        Ok(RuleSet { rules: out, roots })
    }

    /// Like [`RuleSet::new`] for rules already saved: one that no longer compiles is left out
    /// rather than stopping the scan.
    pub fn lenient(roots: Vec<PathBuf>, mut rules: Vec<MatchRule>) -> RuleSet {
        rules.sort_by_key(|r| r.position);
        let rules =
            rules.into_iter().take(MAX_RULES).filter_map(|mut r| check_rule(&mut r).ok().map(|c| (r, c))).collect();
        RuleSet { rules, roots }
    }

    /// The rules, in the order they run.
    pub fn rules(&self) -> impl Iterator<Item = &MatchRule> {
        self.rules.iter().map(|(r, _)| r)
    }

    /// Finds the first enabled rule that fits a file.
    pub fn test(&self, path: &Path) -> Option<RuleResult> {
        if self.rules.is_empty() {
            return None;
        }
        let root = root_for(&self.roots, path);
        let rel = path.strip_prefix(&root).ok()?;
        let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        let rel = &rel[..rel.len() - ext_of(&rel).len()];
        self.rules.iter().filter(|(r, _)| r.enabled).find_map(|(r, c)| apply_rule(r, c, rel))
    }

    /// Tries the rules on sample paths, without changing anything, so a pattern can be got right
    /// before it is saved. Disabled rules are tried too: it is the pattern being tested. Paths
    /// are relative to the library's folder (with or without an extension). Only the paths some
    /// rule fits are returned.
    pub fn try_paths(&self, samples: &[&str]) -> Vec<RuleTry> {
        let mut out = Vec::new();
        for s in samples {
            let s = s.replace('\\', "/");
            let rel = if is_media_ext(ext_of(&s)) { strip_ext(&s).to_string() } else { s.clone() };
            if let Some(result) = self.rules.iter().find_map(|(r, c)| apply_rule(r, c, &rel)) {
                out.push(RuleTry { file: s, result });
            }
        }
        out
    }
}

/// An extension a sample path may end in, so "A Quiet Pier.mkv" and "A Quiet Pier" test alike.
fn is_media_ext(ext: &str) -> bool {
    super::title::is_file_ext(ext)
        || (ext.len() >= 2
            && ext.len() <= 5
            && ext[1..].bytes().all(|b| b.is_ascii_alphanumeric())
            && ext[1..].bytes().any(|b| b.is_ascii_alphabetic()))
}

/// One sample path in a try of some rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleTry {
    /// The path as given.
    pub file: String,
    /// What the rule read from it.
    pub result: RuleResult,
}

/// The library folder that holds `path`: the longest of `roots` it is under, or its own folder.
pub fn root_for(roots: &[PathBuf], path: &Path) -> PathBuf {
    roots
        .iter()
        .filter(|r| path.strip_prefix(r).is_ok())
        .max_by_key(|r| r.as_os_str().len())
        .cloned()
        .unwrap_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn rule(p: &str) -> MatchRule {
        MatchRule { pattern: p.into(), enabled: true, ..MatchRule::default() }
    }

    #[test]
    fn bad_patterns_are_refused() {
        assert_eq!(compile_rule("{nonsense}").unwrap_err(), RuleError::UnknownWord("nonsense".into()));
        assert_eq!(compile_rule(&"a".repeat(400)).unwrap_err(), RuleError::PatternLength);
        assert_eq!(compile_rule("   ").unwrap_err(), RuleError::PatternLength);
        let mut r = rule("x");
        r.lookup = "somewhere".into();
        assert_eq!(RuleSet::new(vec![], vec![r]).unwrap_err(), RuleError::UnknownLookup);
        assert_eq!(RuleSet::new(vec![], (0..101).map(|_| rule("x")).collect()).unwrap_err(), RuleError::TooMany);
        // Whatever is typed is literal, and takes no time to test.
        let set = RuleSet::new(vec![], vec![rule("(a+)+$[")]).unwrap();
        assert!(set.try_paths(&["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa!"]).is_empty());
    }

    #[test]
    fn studio_pattern_reads_year_and_title() {
        let root = PathBuf::from("/lib");
        let mut r = rule("Harbour Studio/{year} - {title}");
        r.id = 7;
        r.lookup = "none".into();
        r.tags = vec!["From the box".into()];
        let set = RuleSet::new(vec![root.clone()], vec![r]).unwrap();
        let got = set.test(&root.join("Harbour Studio").join("1987 - A Quiet Pier.mkv")).unwrap();
        assert_eq!(
            (got.title.as_deref(), got.year, got.rule, got.lookup.as_str()),
            (Some("A Quiet Pier"), Some(1987), 7, "none")
        );
        assert_eq!(got.tags, ["From the box"]);
        assert!(set.test(&root.join("Other Studio").join("1987 - A Quiet Pier.mkv")).is_none());
        // Anywhere below the library folder, whatever the case.
        assert!(set.test(&root.join("A").join("harbour studio").join("1987 - X.mkv")).is_some());
    }

    #[test]
    fn every_word_and_the_star() {
        let root = PathBuf::from("/lib");
        let set = RuleSet::new(
            vec![root.clone()],
            vec![
                MatchRule { position: 2, ..rule("{any}/{title} ({year}) {edition} [tmdb-{tmdb}]") },
                MatchRule { position: 1, ..rule("Box */{title} {imdb}") },
                rule("{tvdb}/{title}"),
            ],
        )
        .unwrap();
        let a = set.test(&root.join("Box Set 2/Quiet Pier tt0000123.mkv")).unwrap();
        assert_eq!(
            (a.title.as_deref(), a.id.clone()),
            (Some("Quiet Pier"), Some(MatchRef { source: "imdb".into(), id: "tt0000123".into() }))
        );
        let b = set.test(&root.join("Stuff/Quiet Pier (1999) Directors.Cut [tmdb-55].mkv")).unwrap();
        assert_eq!(
            (b.year, b.edition.as_slice(), b.id.clone().map(|i| i.id)),
            (Some(1999), ["Directors Cut".to_string()].as_slice(), Some("55".into()))
        );
        let c = set.test(&root.join("4242/Pier.mkv")).unwrap();
        assert_eq!(c.id.map(|i| (i.source, i.id)), Some(("tvdb".into(), "4242".into())));
    }

    #[test]
    fn rules_run_in_position_order_and_disabled_ones_do_not() {
        let root = PathBuf::from("/lib");
        let mut off = rule("{title}");
        off.enabled = false;
        off.position = 0;
        let mut first = rule("{title}");
        first.position = 1;
        first.id = 1;
        let mut second = rule("{title}");
        second.position = 2;
        second.id = 2;
        let set = RuleSet::new(vec![root.clone()], vec![second, off, first]).unwrap();
        assert_eq!(set.test(&root.join("A.mkv")).unwrap().rule, 1);
        assert_eq!(set.rules().count(), 3);
    }

    #[test]
    fn a_rule_can_mark_an_extra() {
        let root = PathBuf::from("/lib");
        let mut r = rule("{title}/Making Of");
        r.extra = Some(ExtraType::BehindTheScenes);
        let set = RuleSet::new(vec![root.clone()], vec![r]).unwrap();
        let got = set.test(&root.join("Film/Making Of.mkv")).unwrap();
        assert_eq!(got.extra, Some(ExtraType::BehindTheScenes));
    }

    #[test]
    fn testing_a_pattern_before_saving() {
        let set = RuleSet::new(vec![], vec![rule("Harbour Studio/{year} - {title}")]).unwrap();
        let t = set.try_paths(&[
            "Harbour Studio/1987 - A Quiet Pier.mkv",
            r"Harbour Studio\1990 - Bell Tower",
            "Nothing/else.mkv",
        ]);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].result.title.as_deref(), Some("A Quiet Pier"));
        assert_eq!(t[1].result.year, Some(1990));
        // A rule that is switched off can still be tried.
        let mut off = rule("{title}");
        off.enabled = false;
        assert_eq!(RuleSet::new(vec![], vec![off]).unwrap().try_paths(&["a.mkv"]).len(), 1);
    }

    #[test]
    fn lenient_set_skips_what_no_longer_compiles() {
        let set = RuleSet::lenient(vec![], vec![rule("{bad}"), rule("{title}")]);
        assert_eq!(set.rules().count(), 1);
    }
}
