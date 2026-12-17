// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions, and the three channels they come on.
//!
//! `0.10.0-alpha` comes before `0.10.0-beta`, which comes before `0.10.0`. A server follows its own channel
//! (RELEASE-CHANNELS.md): alpha sees alpha, beta and stable releases, beta sees beta and stable, stable sees stable
//! only. Nobody is ever offered a step back to an older version.

use std::cmp::Ordering;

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

    /// The channel this version belongs to.
    pub fn channel(&self) -> Channel {
        match self.pre.first().map(String::as_str) {
            None => Channel::Stable,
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

/// Whether `text` is a version this crate can compare.
pub fn valid(text: &str) -> bool {
    Version::parse(text).is_some()
}

/// How steady a release is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    /// Where all work lands.
    Alpha,
    /// Ready to recommend to testers.
    Beta,
    /// Ready for everyone.
    Stable,
}

impl Channel {
    /// Whether someone on this channel is offered a release of channel `release`: alpha takes every channel, beta
    /// takes beta and stable, stable takes stable only.
    pub fn offers(self, release: Channel) -> bool {
        release >= self
    }
}

/// The channel of a running version, `Stable` when it can't be read.
pub fn channel_of(version: &str) -> Channel {
    Version::parse(version).map_or(Channel::Stable, |v| v.channel())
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
}
