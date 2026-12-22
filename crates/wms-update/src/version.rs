// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions, and the five channels they come on.
//!
//! `0.10.0-alpha` comes before `0.10.0-beta`, which comes before `0.10.0`. A server follows its own channel
//! (RELEASE-CHANNELS.md): alpha sees alpha, beta and stable releases, beta sees beta and stable, stable sees stable
//! only. Nobody is ever offered a step back to an older version.
//!
//! Builds of work in progress carry a date and that day's number instead: `2026.12.22-testing.1`. They come on the
//! testing and nightly channels, each of which offers only its own, as a date can't be compared with a release.

use std::cmp::Ordering;

/// The release line this source is of: the first two numbers of the release it becomes. A build named by its date
/// doesn't say, and what it works with is told by its line.
pub const LINE: &str = "0.10";

/// A version such as `1.2.3` or `1.2.3-alpha.1`. A leading `v` and anything after `+` are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<String>,
}

impl Version {
    /// Reads a version, or says no. Versions become folder names, so nothing but letters, digits and `.-+` is read.
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        if text.is_empty() || !text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')) {
            return None;
        }
        let text = text.split('+').next().unwrap_or("");
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut numbers = [0u64; 3];
        let mut parts = core.split('.');
        for slot in &mut numbers {
            let part = parts.next()?;
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *slot = part.parse().ok()?;
        }
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some("") => return None,
            Some(pre) => {
                let ids: Vec<String> = pre.split('.').map(str::to_owned).collect();
                if ids.iter().any(String::is_empty) {
                    return None;
                }
                ids
            }
        };
        Some(Version { core: numbers, pre })
    }

    /// Whether this is a pre-release such as `0.4.0-alpha`.
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    /// The first two numbers: `(0, 10)` for 0.10.3.
    pub fn minor(&self) -> (u64, u64) {
        (self.core[0], self.core[1])
    }

    /// Whether this is newer than `other`. Nothing when the two can't be compared: a build named by its date is only
    /// newer or older than one of its own channel, and a release than another release.
    pub fn newer_than(&self, other: &Version) -> Option<bool> {
        let (mine, theirs) = (self.channel(), other.channel());
        let alike = if mine.is_dated() || theirs.is_dated() { mine == theirs } else { true };
        alike.then(|| self > other)
    }

    /// The channel this version belongs to.
    pub fn channel(&self) -> Channel {
        match self.pre.first().map(String::as_str) {
            None => Channel::Stable,
            Some(first) if first.eq_ignore_ascii_case("nightly") => Channel::Nightly,
            Some(first) if first.eq_ignore_ascii_case("testing") => Channel::Testing,
            Some(first) if first.eq_ignore_ascii_case("alpha") => Channel::Alpha,
            Some(_) => Channel::Beta,
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> Ordering {
        self.core.cmp(&other.core).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => compare_pre(&self.pre, &other.pre),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_pre(a: &[String], b: &[String]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            // Numbers sort before words.
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.cmp(y),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

/// Orders two versions. One that can't be read sorts before everything else.
pub fn compare(a: &str, b: &str) -> Ordering {
    match (Version::parse(a), Version::parse(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
    }
}

/// Whether `a` is newer than `b`. Nothing when they can't be compared, or read.
pub fn newer(a: &str, b: &str) -> Option<bool> {
    Version::parse(a)?.newer_than(&Version::parse(b)?)
}

/// Whether `text` is a version this crate can compare.
pub fn valid(text: &str) -> bool {
    Version::parse(text).is_some()
}

/// How steady a release is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    /// Built every night from work in progress.
    Nightly,
    /// Work in progress that is worth trying.
    Testing,
    /// Where all work lands.
    Alpha,
    /// Ready to recommend to testers.
    Beta,
    /// Ready for everyone.
    Stable,
}

impl Channel {
    /// Every one of them, the least steady first.
    pub const ALL: [Channel; 5] = [Channel::Nightly, Channel::Testing, Channel::Alpha, Channel::Beta, Channel::Stable];

    /// Its name, for programs.
    pub fn word(self) -> &'static str {
        match self {
            Channel::Nightly => "nightly",
            Channel::Testing => "testing",
            Channel::Alpha => "alpha",
            Channel::Beta => "beta",
            Channel::Stable => "stable",
        }
    }

    /// The channel with that name.
    pub fn named(word: &str) -> Option<Channel> {
        Channel::ALL.into_iter().find(|c| c.word() == word)
    }

    /// Whether someone on this channel is offered a release of channel `release`: alpha takes alpha, beta and stable,
    /// beta takes beta and stable, stable takes stable only. Nightly and testing each take only their own.
    pub fn offers(self, release: Channel) -> bool {
        release == self || (!self.is_dated() && release > self)
    }

    /// Whether its builds carry a date instead of a release's version.
    pub fn is_dated(self) -> bool {
        matches!(self, Channel::Nightly | Channel::Testing)
    }
}

/// The channel of a running version, `Stable` when it can't be read.
pub fn channel_of(version: &str) -> Channel {
    Version::parse(version).map_or(Channel::Stable, |v| v.channel())
}

/// A version as people read it: `Testing 2026.12.22.1` for `2026.12.22-testing.1`, and any other as it is.
pub fn shown(version: &str) -> String {
    let word = match channel_of(version) {
        Channel::Nightly => "Nightly",
        Channel::Testing => "Testing",
        _ => return version.to_owned(),
    };
    let Some(v) = Version::parse(version) else { return version.to_owned() };
    let numbers = v.core.iter().map(u64::to_string).chain(v.pre.iter().skip(1).cloned());
    format!("{word} {}", numbers.collect::<Vec<_>>().join("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered_as_people_expect() {
        let order =
            ["0.9.4-alpha", "0.9.5-alpha", "0.9.5-alpha.2", "0.9.5-beta", "0.9.5", "0.9.10", "0.10.0-alpha", "0.10.0"];
        for pair in order.windows(2) {
            assert_eq!(compare(pair[0], pair[1]), Ordering::Less, "{} < {}", pair[0], pair[1]);
            assert_eq!(compare(pair[1], pair[0]), Ordering::Greater);
        }
        assert_eq!(compare("v1.2.3+build5", "1.2.3"), Ordering::Equal);
        assert_eq!(compare("1.2.3-1", "1.2.3-alpha"), Ordering::Less);
    }

    #[test]
    fn unreadable_versions_sort_first() {
        assert_eq!(compare("dev", "0.0.1"), Ordering::Less);
        assert_eq!(compare("0.0.1", "dev"), Ordering::Greater);
        assert_eq!(compare("dev", "x"), Ordering::Equal);
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-", "1.2.3-a..b", "1.2.3/../x", "1.2.-3"] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn channels_follow_the_prerelease_word() {
        assert_eq!(channel_of("0.9.5-alpha"), Channel::Alpha);
        assert_eq!(channel_of("0.9.5-alpha.3"), Channel::Alpha);
        assert_eq!(channel_of("0.9.5-beta"), Channel::Beta);
        assert_eq!(channel_of("0.9.5-rc.1"), Channel::Beta);
        assert_eq!(channel_of("0.9.5"), Channel::Stable);
        assert!(Channel::Alpha.offers(Channel::Stable) && Channel::Alpha.offers(Channel::Beta));
        assert!(Channel::Beta.offers(Channel::Stable) && !Channel::Beta.offers(Channel::Alpha));
        assert!(Channel::Stable.offers(Channel::Stable) && !Channel::Stable.offers(Channel::Beta));
    }

    #[test]
    fn dated_builds_keep_to_their_own_channel() {
        assert_eq!(channel_of("2026.12.22-testing.1"), Channel::Testing);
        assert_eq!(channel_of("2026.12.22-nightly.2"), Channel::Nightly);
        let all = [Channel::Nightly, Channel::Testing, Channel::Alpha, Channel::Beta, Channel::Stable];
        for dated in [Channel::Nightly, Channel::Testing] {
            for other in all {
                assert_eq!(dated.offers(other), dated == other, "{dated:?} offered {other:?}");
                assert_eq!(other.offers(dated), dated == other, "{other:?} offered {dated:?}");
            }
        }
        for pair in ["2026.12.22-testing.2", "2026.12.22-testing.10", "2026.12.23-testing.1"].windows(2) {
            assert_eq!(compare(pair[0], pair[1]), Ordering::Less, "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(newer("2026.12.22-testing.10", "2026.12.22-testing.2"), Some(true));
        assert_eq!(newer("0.9.0", "0.10.0-alpha"), Some(false));
        for (a, b) in [("2026.12.22-testing.1", "0.10.0"), ("2026.12.22-testing.1", "2026.12.21-nightly.1")] {
            assert_eq!((newer(a, b), newer(b, a)), (None, None), "{a} and {b}");
        }
        assert_eq!(shown("2026.12.22-testing.1"), "Testing 2026.12.22.1");
        assert_eq!(shown("2026.12.3-nightly.2"), "Nightly 2026.12.3.2");
        assert_eq!(shown("0.10.0-alpha"), "0.10.0-alpha");
    }

    #[test]
    fn the_release_line_is_this_versions() {
        let this = Version::parse(env!("CARGO_PKG_VERSION")).expect("it is a version");
        if !this.channel().is_dated() {
            let (major, minor) = this.minor();
            assert_eq!(LINE, format!("{major}.{minor}"));
        }
        for channel in Channel::ALL {
            assert_eq!(Channel::named(channel.word()), Some(channel));
        }
        assert_eq!(Channel::named("canary"), None);
    }
}
