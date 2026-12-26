// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions, and the five channels they come on: the module system's own type, so a server, an app and a module mean
//! the same by both.
//!
//! `0.10.0-alpha` comes before `0.10.0-beta`, which comes before `0.10.0`. Alpha sees alpha, beta and stable releases,
//! beta sees beta and stable, stable sees stable only. Builds of work in progress carry a date and that day's number
//! instead, `2026.12.22-testing.1`, on the testing and nightly channels, each of which offers only its own. A date is
//! never compared with a number. A nightly build is a testing build that passed every check, made again from the same
//! commit under the same date and number (scripts/promote-nightly.py), so those two say which has the later code.
//!
//! What is here besides the type works on versions as they are kept: as text, which may not be one.

use std::cmp::Ordering;

pub use witty_manifest::release::{Channel, Line, Release as Version};

/// The release line this source is of: the first two numbers of the release it becomes. A build named by its date
/// doesn't say, and what it works with is told by its line.
pub const LINE: &str = "0.10";

/// Reads a version. The `v` a release's tag starts with is left out.
pub fn read(text: &str) -> Option<Version> {
    let text = text.trim();
    text.strip_prefix('v').unwrap_or(text).parse().ok()
}

/// The version a release of the server is tagged with: `v0.10.0-alpha`, or `build-2026.12.31-testing.1` for a build named
/// by its date. Nothing for any other tag, a date after `v` and a number after `build-` among them.
///
/// The last Go servers (0.8 and 0.9) take every tag that is `v` and three numbers for a release, and the highest for the
/// newest, so a date there would be offered to all of them. They skip `build-`, which they can't read.
pub fn of_tag(tag: &str) -> Option<&str> {
    let (dated, version) = match tag.strip_prefix("build-") {
        Some(version) => (true, version),
        None => (false, tag.strip_prefix('v')?),
    };
    version.parse::<Version>().is_ok_and(|v| v.in_progress() == dated).then_some(version)
}

/// The order of a list, oldest first: what can't be read, nightly builds, testing builds, then numbered versions. Only
/// between two of one kind does it say which is newer, for which there is [`newer`].
pub fn compare(a: &str, b: &str) -> Ordering {
    match (read(a), read(b)) {
        (Some(a), Some(b)) => a.listed(&b).reverse(),
        (a, b) => a.is_some().cmp(&b.is_some()),
    }
}

/// Whether `a` is newer than `b`. Nothing when they can't be compared, or read.
pub fn newer(a: &str, b: &str) -> Option<bool> {
    read(a)?.newer_than(&read(b)?)
}

/// The date and the day's number of a testing or nightly build: a later one has later code, whichever of the two it is.
/// Nothing for any other version.
pub fn made(version: &str) -> Option<(u16, u8, u8, u32)> {
    let text = read(version).filter(Version::in_progress)?.to_string();
    let (date, build) = text.split_once('-')?;
    let mut date = date.split('.');
    let build = build.rsplit('.').next()?.parse().ok()?;
    Some((date.next()?.parse().ok()?, date.next()?.parse().ok()?, date.next()?.parse().ok()?, build))
}

/// Whether `text` is a version.
pub fn valid(text: &str) -> bool {
    read(text).is_some()
}

/// The channel a version comes on, `Stable` when it can't be read.
pub fn channel_of(version: &str) -> Channel {
    read(version).map_or(Channel::Stable, |v| v.channel())
}

/// The channel with that name.
pub fn channel_named(word: &str) -> Option<Channel> {
    word.parse().ok()
}

/// Whether someone who follows a channel is offered what comes on channel `of`: [`Channel::offers`] when the version
/// itself isn't at hand, or says less than is known about it.
pub fn takes(follows: Channel, of: Channel) -> bool {
    of == follows || (!follows.in_progress() && of > follows)
}

/// A version as people read it: `Testing 2026.12.22.1` for `2026.12.22-testing.1`, and any other as it is.
pub fn shown(version: &str) -> String {
    read(version).map_or_else(|| version.to_owned(), |v| v.shown())
}

/// The release line a server of this version is on. One named by its date is taken to be of this source's, [`LINE`].
pub fn line_of(version: &str) -> Option<Line> {
    let v = read(version)?;
    v.line(Some(LINE).filter(|_| v.in_progress())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered_as_people_expect() {
        let order = [
            "dev",
            "2026.12.23-nightly.1",
            "2026.12.21-testing.9",
            "2026.12.22-testing.2",
            "2026.12.22-testing.10",
            "0.9.4-alpha",
            "0.9.5-alpha",
            "0.9.5-alpha.2",
            "0.9.5-beta",
            "0.9.5",
            "0.9.10",
            "0.10.0-alpha",
            "0.10.0",
        ];
        for pair in order.windows(2) {
            assert_eq!(compare(pair[0], pair[1]), Ordering::Less, "{} < {}", pair[0], pair[1]);
            assert_eq!(compare(pair[1], pair[0]), Ordering::Greater);
        }
        assert_eq!(compare("v1.2.3", "1.2.3"), Ordering::Equal);
        assert_eq!(compare("dev", "x"), Ordering::Equal);
        // Versions become folder names.
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-", "1.2.3-a..b", "1.2.3/../x", "0.9.5-rc.1", "vv1.2.3"] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn a_channel_takes_the_same_whether_or_not_the_version_is_at_hand() {
        for version in ["2026.12.22-nightly.1", "2026.12.22-testing.1", "0.9.5-alpha.3", "0.9.5-beta", "0.9.5"] {
            let v = read(version).expect("it is a version");
            assert_eq!(channel_of(version), v.channel());
            for c in Channel::ALL {
                assert_eq!(takes(c, v.channel()), c.offers(&v), "{c} and {version}");
            }
        }
        assert_eq!(channel_of("dev"), Channel::Stable);
        assert_eq!((channel_named("testing"), channel_named("canary")), (Some(Channel::Testing), None));
    }

    #[test]
    fn a_tag_says_its_version() {
        for (tag, version) in [
            ("v0.10.0-alpha", "0.10.0-alpha"),
            ("v0.10.0", "0.10.0"),
            ("build-2026.12.31-testing.1", "2026.12.31-testing.1"),
            ("build-2026.12.31-nightly.12", "2026.12.31-nightly.12"),
        ] {
            assert_eq!(of_tag(tag), Some(version));
        }
        for tag in [
            "v2026.12.31-testing.1",
            "build-0.10.0-alpha",
            "build-v2026.12.31-testing.1",
            "build-build-2026.12.31-testing.1",
            "2026.12.31-testing.1",
            "0.10.0",
            "vv0.10.0",
            "build-2026.2.30-testing.1",
            "withdrawals",
            "nightly",
            "",
        ] {
            assert_eq!(of_tag(tag), None, "{tag}");
        }
    }

    #[test]
    fn a_date_and_a_number_are_not_compared() {
        assert_eq!(newer("2026.12.22-testing.10", "2026.12.22-testing.2"), Some(true));
        assert_eq!(newer("0.9.0", "0.10.0-alpha"), Some(false));
        for (a, b) in [("2026.12.22-testing.1", "0.10.0"), ("2026.12.22-testing.1", "2026.12.21-nightly.1")] {
            assert_eq!((newer(a, b), newer(b, a)), (None, None), "{a} and {b}");
        }
        assert_eq!(shown("2026.12.3-nightly.2"), "Nightly 2026.12.3.2");
        assert_eq!(made("2026.12.3-nightly.12"), Some((2026, 12, 3, 12)));
        assert!(made("2026.12.31-testing.10") > made("2026.12.31-nightly.9"));
        assert!(made("2027.1.1-nightly.1") > made("2026.12.31-testing.2"));
        assert_eq!((made("0.10.0-alpha"), made("dev")), (None, None));
        assert_eq!((shown("0.10.0-alpha").as_str(), shown("dev").as_str()), ("0.10.0-alpha", "dev"));
    }

    #[test]
    fn the_release_line_is_this_versions() {
        let this = line_of(env!("CARGO_PKG_VERSION")).expect("it is a version");
        assert_eq!(this.to_string(), LINE);
        assert_eq!(line_of("2026.12.22-testing.1"), line_of("0.10.4"));
        assert_eq!(line_of("dev"), None);
    }
}
