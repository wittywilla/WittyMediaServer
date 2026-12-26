// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Releases as GitHub lists them, the files each one carries for this system, and which one to offer.

use std::collections::HashMap;

use http::Uri;
use serde::{Deserialize, Serialize};

use crate::{
    layout::Kind,
    version::{Channel, channel_of, compare, line_of, made, newer, read, shown, takes, valid},
    withdrawn::Withdrawals,
};

/// Where releases are published.
pub const REPO: &str = "wittywilla/WittyMediaServer";
/// Shown when a release can't be installed from the app.
pub const RELEASES_PAGE: &str = "https://github.com/wittywilla/WittyMediaServer/releases";
/// Where GitHub's API is.
pub(crate) const API_BASE: &str = "https://api.github.com";

/// The most notes kept for a release.
const MAX_NOTES_BYTES: usize = 64 << 10;

/// One file attached to a release.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Asset {
    /// Its name.
    pub name: String,
    /// Where to get it.
    pub url: String,
    /// How big it is, as GitHub says.
    pub size: u64,
}

/// One file of a release, in GitHub's list.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhAsset {
    /// Its name.
    #[serde(default)]
    pub name: String,
    /// How big it is.
    #[serde(default)]
    pub size: u64,
    /// Where to get it.
    #[serde(default)]
    pub browser_download_url: String,
}

/// One entry of GitHub's list of a repository's releases.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct GhRelease {
    /// The tag, such as `v0.10.0-alpha`.
    #[serde(default)]
    pub tag_name: String,
    /// The release's title.
    #[serde(default)]
    pub name: Option<String>,
    /// The notes, in Markdown.
    #[serde(default)]
    pub body: Option<String>,
    /// The release's page.
    #[serde(default)]
    pub html_url: String,
    /// Not published yet.
    #[serde(default)]
    pub draft: bool,
    /// Marked as a pre-release.
    #[serde(default)]
    pub prerelease: bool,
    /// When it was published, as GitHub writes it.
    #[serde(default)]
    pub published_at: Option<String>,
    /// Its files.
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

/// A published version with the files this system needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    /// The version, with no `v`.
    pub version: String,
    /// The title.
    pub title: String,
    /// The notes, in Markdown.
    pub notes: String,
    /// The release's page.
    pub page: String,
    /// When it was published, in milliseconds since 1970 (0 when unknown).
    pub published_ms: i64,
    /// Marked as a pre-release.
    pub prerelease: bool,
    /// The package for this system.
    pub archive: Asset,
    /// The checksum list.
    pub sums: Asset,
    /// The checksum list's signature.
    pub sig: Asset,
    /// What changed in each version after the running one up to this, newest first.
    pub changes: Vec<crate::notes::Change>,
    /// Every file, by name (the installers among them).
    pub assets: HashMap<String, Asset>,
}

impl Release {
    /// The release carries a checksum list and its signature.
    pub fn signed(&self) -> bool {
        !self.sums.url.is_empty() && !self.sig.url.is_empty()
    }
}

/// An operating system and processor, in the words release files use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// `windows`, `darwin`, `linux` or `freebsd`.
    pub os: &'static str,
    /// `amd64`, `arm64` or `arm`.
    pub arch: &'static str,
}

impl Platform {
    /// The system this program runs on.
    pub fn current() -> Platform {
        let os = if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "macos") {
            "darwin"
        } else if cfg!(target_os = "freebsd") {
            "freebsd"
        } else {
            "linux"
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            "arm" => "arm",
            _ => "other",
        };
        Platform { os, arch }
    }

    fn label(self) -> &'static str {
        if self.os == "linux" && self.arch == "arm" { "armv7" } else { self.arch }
    }
}

/// The release package for a platform, as the release scripts build it.
pub fn archive_name(version: &str, platform: Platform) -> String {
    let ext = if platform.os == "windows" { ".zip" } else { ".tar.gz" };
    format!("wittymediaserver-{version}-{}-{}{ext}", platform.os, platform.label())
}

/// A release's checksum list.
pub fn sums_name(version: &str) -> String {
    format!("wittymediaserver-{version}-SHA256SUMS.txt")
}

/// The release file that updates a copy installed as `kind`, or `None` when the release has none for this system.
pub fn installer_name(version: &str, platform: Platform, kind: Kind) -> Option<String> {
    let base = format!("wittymediaserver-{version}-");
    let (os, arch) = (platform.os, platform.arch);
    let label = platform.label();
    match kind {
        Kind::Msi => {
            (os == "windows" && matches!(arch, "amd64" | "arm64")).then(|| format!("{base}windows-{arch}.msi"))
        }
        Kind::Pkg => (os == "darwin").then(|| format!("{base}macos-{arch}.pkg")),
        Kind::Deb => (os == "linux").then(|| format!("{base}linux-{label}.deb")),
        Kind::Rpm => (os == "linux").then(|| format!("{base}linux-{label}.rpm")),
        Kind::FreeBsdPkg => (os == "freebsd").then(|| format!("{base}freebsd-{arch}.pkg")),
        Kind::AppImage | Kind::Flatpak | Kind::Snap => {
            // Made for these two only.
            if os == "linux" && matches!(arch, "amd64" | "arm64") {
                let ext = match kind {
                    Kind::AppImage => ".AppImage",
                    Kind::Flatpak => ".flatpak",
                    _ => ".snap",
                };
                Some(format!("{base}linux-{arch}{ext}"))
            } else {
                None
            }
        }
        Kind::Archive | Kind::Source => Some(archive_name(version, platform)),
    }
}

/// Downloads come from the project's GitHub releases over HTTPS only. With `loopback` (tests and development builds
/// only) this machine's own addresses are allowed too.
pub fn allowed_url(url: &Uri, loopback: bool) -> bool {
    let host = url.host().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase());
    if loopback && matches!(url.scheme_str(), Some("http" | "https")) {
        let local = match host.as_deref() {
            Some("localhost") => true,
            Some(name) => name.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()),
            None => false,
        };
        if local {
            return true;
        }
    }
    // No account in the address, and no port of its own.
    let plain = url.authority().is_some_and(|a| !a.as_str().contains('@') && a.port().is_none());
    if url.scheme_str() != Some("https") || !plain {
        return false;
    }
    matches!(
        host.as_deref(),
        Some(
            "github.com" | "api.github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
        )
    )
}

/// Whether a channel offers any of these releases, newer or not.
pub(crate) fn has_own(releases: &[GhRelease], follows: Channel) -> bool {
    releases.iter().any(|g| !g.draft && read(&g.tag_name).is_some_and(|v| follows.offers(&v)))
}

/// The running version, as releases are held against it.
///
/// A server's database can't be opened by an older server, so nobody is ever offered a step back, on another channel
/// neither. Between a testing and a nightly build the date and the day's number say which has the later code, and the
/// nightly of the same date and number is the testing build itself, once it was tested: a step forward, though never
/// back. When each was published says nothing, as a nightly comes out after testing builds that are ahead of it.
/// A date and a numbered version don't compare: between those, the later release is the one that was published later,
/// and a numbered one also has to be of the running build's release line or a later one.
pub(crate) struct Running<'a> {
    version: &'a str,
    /// When it came out, as far as is known.
    since: Option<jiff::Timestamp>,
}

impl<'a> Running<'a> {
    pub(crate) fn new(releases: &[GhRelease], version: &'a str) -> Running<'a> {
        let own = releases.iter().find(|g| read(&g.tag_name).is_some_and(|v| Some(v) == read(version)));
        Running { version, since: own.and_then(published).or_else(|| made_on(version)) }
    }

    /// Whether a release is a step forward from it.
    pub(crate) fn is_before(&self, g: &GhRelease) -> bool {
        let version = g.tag_name.strip_prefix('v').unwrap_or(&g.tag_name);
        if !valid(version) {
            return false;
        }
        if !valid(self.version) {
            return true;
        }
        if let Some(newer) = newer(version, self.version) {
            return newer;
        }
        if let (Some(theirs), Some(ours)) = (made(version), made(self.version)) {
            return theirs > ours || (theirs == ours && channel_of(version) == Channel::Nightly);
        }
        if !channel_of(version).in_progress() && line_of(version) < line_of(self.version) {
            return false;
        }
        // A numbered version that isn't on the list any more is older than everything that is.
        self.since.is_none_or(|since| published(g).is_some_and(|at| at > since))
    }
}

fn published(g: &GhRelease) -> Option<jiff::Timestamp> {
    g.published_at.as_deref().and_then(|t| t.parse().ok())
}

/// The start of the day a build is named by.
fn made_on(version: &str) -> Option<jiff::Timestamp> {
    let (year, month, day, _) = made(version)?;
    let day = jiff::civil::Date::new(year.try_into().ok()?, month.try_into().ok()?, day.try_into().ok()?);
    day.ok()?.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok().map(|t| t.timestamp())
}

/// Picks the newest release the channel `follows` offers that is a step forward from `current` and has a package for
/// `platform`. Drafts, unreadable and withdrawn versions are skipped.
pub fn latest(
    releases: &[GhRelease],
    current: &str,
    follows: Channel,
    platform: Platform,
    withdrawn: Option<&Withdrawals>,
    loopback: bool,
) -> Option<Release> {
    let running = Running::new(releases, current);
    let mut best: Option<Release> = None;
    for g in releases {
        let version = g.tag_name.strip_prefix('v').unwrap_or(&g.tag_name);
        if g.draft || !running.is_before(g) {
            continue;
        }
        if best.as_ref().is_some_and(|b| compare(version, &b.version).is_le()) {
            continue;
        }
        // One marked as a pre-release isn't finished, whatever its number says.
        let on = match channel_of(version) {
            Channel::Stable if g.prerelease => Channel::Beta,
            on => on,
        };
        if !takes(follows, on) || withdrawn.is_some_and(|w| w.find(version).is_some()) {
            continue;
        }
        let mut r = Release {
            version: version.to_owned(),
            title: g.name.clone().unwrap_or_default(),
            notes: g.body.clone().unwrap_or_default(),
            page: g.html_url.clone(),
            published_ms: published(g).map_or(0, |t| t.as_millisecond()),
            prerelease: g.prerelease,
            ..Release::default()
        };
        let want = archive_name(version, platform);
        let sums = sums_name(version);
        for a in &g.assets {
            let asset = Asset { name: a.name.clone(), url: a.browser_download_url.clone(), size: a.size };
            if a.name == want {
                r.archive = asset.clone();
            } else if a.name == sums {
                r.sums = asset.clone();
            } else if a.name == format!("{sums}.sig") {
                r.sig = asset.clone();
            }
            r.assets.insert(a.name.clone(), asset);
        }
        if r.archive.url.is_empty() {
            continue;
        }
        if r.notes.len() > MAX_NOTES_BYTES {
            let mut cut = MAX_NOTES_BYTES;
            while !r.notes.is_char_boundary(cut) {
                cut -= 1;
            }
            r.notes.truncate(cut);
            r.notes.push('…');
        }
        if r.title.is_empty() {
            r.title = format!("WittyMediaServer {}", shown(version));
        }
        if !r.page.parse::<Uri>().is_ok_and(|u| allowed_url(&u, loopback)) {
            r.page = RELEASES_PAGE.to_owned();
        }
        best = Some(r);
    }
    if let Some(r) = &mut best {
        r.changes = crate::notes::changes(releases, &running, follows, &r.version);
    }
    best
}
