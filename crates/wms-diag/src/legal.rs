// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The words the project says about itself, in one place: the short notices shown beside content (`data/notices.json`)
//! and the full Legal page (`data/legal.json`). The web app bundles the same files and native apps read them from the
//! API, so every screen says the same thing. Also the privacy list of every address the server contacts, and the rules
//! for what a server's owner may write in their own notice.

use std::{collections::BTreeMap, sync::LazyLock};

use serde::{Deserialize, Serialize};

/// The most characters of the owner's own notice.
pub const MAX_OWNER_NOTICE: usize = 4000;
/// The most characters of the owner's contact details.
pub const MAX_OWNER_CONTACT: usize = 300;

/// One short notice. `section` is the part of the Legal page it links to.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Notice {
    /// What it says.
    pub text: String,
    /// The Legal page section it links to.
    pub section: String,
}

/// Everything a client needs to show the short notices. `ack_version` goes up only when the first-run
/// acknowledgement changes enough to ask again.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Notices {
    /// The version of the wording.
    pub version: u32,
    /// The version of the acknowledgement.
    #[serde(rename = "ackVersion")]
    pub ack_version: u32,
    /// The text of the link to the Legal page.
    #[serde(rename = "linkText")]
    pub link_text: String,
    /// The first-run acknowledgement.
    pub ack: String,
    /// The notices by kind.
    pub notices: BTreeMap<String, Notice>,
}

/// One heading of the Legal page. Each string in `body` is a paragraph; one starting with `- ` is a bullet. Inline,
/// `**bold**`, `[text](address)` and `[[FILL IN: ...]]` are the only markup.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Section {
    /// Its id.
    pub id: String,
    /// Its heading.
    pub title: String,
    /// Its paragraphs.
    pub body: Vec<String>,
}

/// One outside service on the privacy list.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Service {
    /// Its name.
    pub name: String,
    /// The addresses (hosts) the server contacts.
    pub hosts: Vec<String>,
    /// What it is told.
    pub gets: String,
    /// When.
    pub when: String,
    /// How to control it.
    pub control: String,
    /// The settings page that controls it.
    pub setting: String,
}

/// The whole Legal page.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Text {
    /// When it was last changed.
    pub updated: String,
    /// The sections.
    pub sections: Vec<Section>,
    /// The privacy list.
    pub services: Vec<Service>,
}

static NOTICES: LazyLock<Notices> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/notices.json")).expect("data/notices.json"));
static TEXT: LazyLock<Text> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/legal.json")).expect("data/legal.json"));

/// The short notices.
pub fn short() -> &'static Notices {
    &NOTICES
}

/// The Legal page.
pub fn full() -> &'static Text {
    &TEXT
}

/// What stands above the Legal page for a reader of another language, until its words are in that language too.
pub const IN_ENGLISH: &str = "This page is in English for now.";

/// What the project's owner still has to fill in on the Legal page.
pub fn placeholders() -> Vec<String> {
    let mut out = Vec::new();
    for s in &TEXT.sections {
        for p in &s.body {
            let mut rest = p.as_str();
            while let Some(i) = rest.find("[[FILL IN: ") {
                let after = &rest[i + 11..];
                let Some(end) = after.find("]]") else { break };
                out.push(after[..end].to_string());
                rest = &after[end + 2..];
            }
        }
    }
    out
}

/// Every address on the privacy list.
pub fn privacy_hosts() -> Vec<&'static str> {
    TEXT.services.iter().flat_map(|s| s.hosts.iter().map(String::as_str)).collect()
}

/// Whether a host is on the privacy list (a host under a listed one counts: `*.example.org` lists `a.example.org`).
pub fn on_privacy_list(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    privacy_hosts().iter().any(|h| {
        let h = h.to_ascii_lowercase();
        let h = h.trim_start_matches("*.");
        host == h || host.ends_with(&format!(".{h}"))
    })
}

/// Why an owner's notice can't be saved.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OwnerNoticeError {
    /// The notice is too long.
    #[error("Your notice is too long: {max} characters at most, and it has {len}.")]
    NoticeTooLong {
        /// The limit.
        max: usize,
        /// What was given.
        len: usize,
    },
    /// The contact details are too long.
    #[error("Your contact details are too long: {max} characters at most, and they have {len}.")]
    ContactTooLong {
        /// The limit.
        max: usize,
        /// What was given.
        len: usize,
    },
}

/// Checks and cleans an owner's own notice and contact details (trims them; limits their length).
pub fn check_owner_text(notice: &str, contact: &str) -> Result<(String, String), OwnerNoticeError> {
    let (n, c) = (notice.trim(), contact.trim());
    if n.chars().count() > MAX_OWNER_NOTICE {
        return Err(OwnerNoticeError::NoticeTooLong { max: MAX_OWNER_NOTICE, len: n.chars().count() });
    }
    if c.chars().count() > MAX_OWNER_CONTACT {
        return Err(OwnerNoticeError::ContactTooLong { max: MAX_OWNER_CONTACT, len: c.chars().count() });
    }
    Ok((n.to_string(), c.to_string()))
}

/// The acknowledgement the setup wizard and the first sign-in ask for, stored once with the time. `legalAck` is the
/// version acknowledged (0 = never) and `legalAckAt` when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ack {
    /// The version acknowledged; 0 when never.
    pub version: u32,
    /// When, as the server wrote it.
    pub at: String,
}

impl Ack {
    /// Whether the person must be asked: never acknowledged, or the wording changed enough to ask again.
    pub fn needed(&self) -> bool {
        self.version < short().ack_version
    }

    /// Records the acknowledgement of the current wording at `now`. Asking again is only needed when the version rises.
    pub fn acknowledge(&mut self, now: &str) {
        self.version = short().ack_version;
        self.at = now.to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_exists_and_links_to_a_section() {
        let sections: Vec<_> = full().sections.iter().map(|s| s.id.as_str()).collect();
        for s in &full().sections {
            assert!(!s.id.is_empty() && !s.title.is_empty() && !s.body.is_empty(), "{}", s.id);
        }
        for (id, n) in &short().notices {
            assert!(!n.text.is_empty(), "{id}");
            assert!(sections.contains(&n.section.as_str()), "{id} links to {}", n.section);
        }
        for id in [
            "general",
            "searchResults",
            "webResults",
            "metadata",
            "webMedia",
            "tv",
            "games",
            "creators",
            "reader",
            "local",
            "thirdPartyServer",
            "connect",
            "cores",
            "modules",
        ] {
            assert!(short().notices.contains_key(id), "{id}");
        }
    }

    #[test]
    fn the_legal_page_covers_everything() {
        let want = [
            ("terms", "GNU Affero General Public License v3.0 or later"),
            ("no-warranty", "AS IS"),
            ("no-affiliation", "endorsed by"),
            ("third-party", "not endorsed or certified by TMDB"),
            ("your-content", "provide, host, own"),
            ("sharing", "you're the one sharing"),
            ("trademarks", "Blu-ray Disc Association"),
            ("games", "BIOS"),
            ("copy-protection", "decrypts"),
            ("cryptography", "encryption"),
            ("privacy", "No telemetry"),
            ("licenses", "THIRD_PARTY_LICENSES"),
            ("flashing", "photosensitive"),
            ("ratings", "guarantee"),
            ("server-owners", "own notice"),
            ("contact", "FILL IN"),
        ];
        for (id, phrase) in want {
            let body = full().sections.iter().find(|s| s.id == id).map(|s| s.body.join("\n")).unwrap_or_default();
            assert!(body.contains(phrase), "section {id} should mention {phrase:?}");
        }
        let terms = full().sections.iter().find(|s| s.id == "terms").map(|s| s.body.join("\n")).unwrap_or_default();
        assert!(terms.contains("isn't legal advice") && terms.contains("Local law applies"));
    }

    #[test]
    fn third_party_notices_say_the_same_thing() {
        for id in [
            "searchResults",
            "webResults",
            "metadata",
            "webMedia",
            "tv",
            "games",
            "cores",
            "modules",
            "reader",
            "thirdPartyServer",
        ] {
            assert!(short().notices[id].text.contains("associated with, endorsed by or checked by"), "{id}");
        }
        assert!(short().ack.contains("responsible for having the rights"));
    }

    #[test]
    fn the_owner_is_told_what_is_left_to_fill_in() {
        assert!(!placeholders().is_empty());
    }

    #[test]
    fn the_notice_is_asked_for_once() {
        let mut ack = Ack::default();
        assert!(ack.needed());
        ack.acknowledge("2026-12-16T10:00:00Z");
        assert!(!ack.needed());
        assert_eq!(ack.at, "2026-12-16T10:00:00Z");
    }

    #[test]
    fn owner_text_is_limited() {
        assert_eq!(check_owner_text("  hi ", " me ").expect("ok"), ("hi".into(), "me".into()));
        assert!(matches!(
            check_owner_text(&"x".repeat(MAX_OWNER_NOTICE + 1), ""),
            Err(OwnerNoticeError::NoticeTooLong { .. })
        ));
        assert!(matches!(
            check_owner_text("", &"x".repeat(MAX_OWNER_CONTACT + 1)),
            Err(OwnerNoticeError::ContactTooLong { .. })
        ));
    }

    /// Every web address written in the Rust code is on the privacy list, or is one of the project's own pages, or a
    /// standard that is only a name (an XML namespace), or a local address.
    #[test]
    fn every_host_in_the_code_is_on_the_privacy_list() {
        const NOT_CONTACTED: &[&str] = &[
            "localhost",
            "127.0.0.1",
            "example.com",
            "example.org",
            "example.test",
            "schemas.xmlsoap.org",
            "www.w3.org",
            "json-schema.org",
            "creativecommons.org",
            "www.gnu.org",
            "opensource.org",
            "spdx.org",
            "crates.io",
            "docs.rs",
            "wittymedia.app",
            "wittywilla.github.io",
            "ns.adobe.com",
            "purl.org",
            "www.apache.org",
            "schemas.android.com",
            "www.idpf.org",
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut bad = Vec::new();
        let mut files = Vec::new();
        for c in std::fs::read_dir(&root).expect("crates").flatten() {
            walk(&c.path().join("src"), &mut files);
        }
        for f in files {
            let name = f.to_string_lossy();
            if f.ends_with("legal.rs")
                || name.contains("generated")
                || f.ends_with("tests.rs")
                || name.contains("/tests/")
            {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            // Test modules hold made-up addresses; the program never contacts them.
            let text = text.split("#[cfg(test)]").next().unwrap_or_default();
            for part in text.split("https://").skip(1) {
                let host: String =
                    part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
                let host = host.trim_matches('.').to_string();
                if host.is_empty()
                    || !host.contains('.')
                    || host.ends_with(".example")
                    || host.ends_with(".test")
                    || on_privacy_list(&host)
                    || same_site_as_a_listed_service(&host)
                    || NOT_CONTACTED.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
                {
                    continue;
                }
                bad.push(format!("{host} in {}", f.display()));
            }
        }
        assert!(bad.is_empty(), "these addresses aren't on the privacy list: {bad:?}");
    }

    /// A web page of a service already on the list under another host (its website beside its API): the server only
    /// shows such addresses as links.
    fn same_site_as_a_listed_service(host: &str) -> bool {
        let site = |h: &str| {
            let labels: Vec<&str> = h.trim_start_matches("*.").rsplit('.').take(2).collect();
            labels.into_iter().rev().collect::<Vec<_>>().join(".")
        };
        let mine = site(host);
        privacy_hosts().iter().any(|h| site(h) == mine)
    }

    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }

    #[test]
    fn web_screens_ask_for_notices_that_exist() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src");
        let mut files = Vec::new();
        fn walk_tsx(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk_tsx(&p, out);
                } else if p.extension().is_some_and(|x| x == "tsx") {
                    out.push(p);
                }
            }
        }
        walk_tsx(&dir, &mut files);
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            for part in text.split("<LegalNote kind=\"").skip(1) {
                let kind: String = part.chars().take_while(char::is_ascii_alphanumeric).collect();
                assert!(
                    short().notices.contains_key(&kind),
                    "{} asks for a notice that doesn't exist: {kind}",
                    f.display()
                );
            }
        }
    }
}
