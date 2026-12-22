// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The logo service's finding side (LIB-127, LIB-128): logos of studios, networks and streaming
//! services, from Wikimedia Commons only, and only free files.
//!
//! Logos are never bundled. One is downloaded only after the owner agreed ([`LogoConsent`]), from
//! a source whose files say what may be done with them. Drawing the variants (matte, plate) and
//! keeping files belongs to the pictures worker and the library; this module finds, checks and
//! fetches. Anything without a logo is shown as its name.

use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::fetch::Request;
use crate::jv::{arr, at, s};
use crate::model::Source;
use crate::sources::Sources;
use crate::text::contains_any;
use crate::wikidata::{commons_credit, free_license, wikimedia_host};

/// The kinds of thing that can have a logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoKind {
    /// A film or TV studio.
    Studio,
    /// A TV network or channel.
    Network,
    /// A streaming service.
    Platform,
}

impl LogoKind {
    /// Reads the word the API and the database use.
    pub fn parse(s: &str) -> Option<LogoKind> {
        match s {
            "studio" => Some(LogoKind::Studio),
            "network" => Some(LogoKind::Network),
            "platform" => Some(LogoKind::Platform),
            _ => None,
        }
    }

    /// The word the API and the database use.
    pub fn as_str(self) -> &'static str {
        match self {
            LogoKind::Studio => "studio",
            LogoKind::Network => "network",
            LogoKind::Platform => "platform",
        }
    }

    fn words(self) -> &'static [&'static str] {
        match self {
            LogoKind::Studio => &[
                "studio",
                "company",
                "production",
                "producer",
                "animation",
                "entertainment",
                "distributor",
                "pictures",
                "film",
                "television",
                "conglomerate",
                "subsidiary",
                "label",
            ],
            LogoKind::Network => {
                &["network", "television", "channel", "broadcast", "streaming", "cable", "tv", "service", "station"]
            }
            LogoKind::Platform => {
                &["streaming", "video on demand", "service", "platform", "subscription", "television", "website"]
            }
        }
    }
}

/// What is known about a logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoStatus {
    /// Not looked for yet.
    Pending,
    /// There is a file.
    Found,
    /// Looked, and no source has one.
    None,
    /// Someone chose the name alone.
    Text,
}

/// Goes up if what the owner agreed to changes enough to ask again.
pub const LOGO_CONSENT_VERSION: &str = "1";

/// Goes up when the way variants are drawn changes, so older ones are made again.
pub const LOGO_MATTE_VERSION: &str = "2";

/// The most a logo picture may weigh.
pub const MAX_LOGO_BYTES: usize = 8 << 20;

/// What the owner decided about downloading logos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoConsent {
    /// Agreed to the current wording.
    Yes,
    /// Declined.
    No,
    /// Not asked yet (or the wording changed).
    Unasked,
}

impl LogoConsent {
    /// Reads the stored setting.
    pub fn from_setting(v: &str) -> Self {
        match v {
            LOGO_CONSENT_VERSION => LogoConsent::Yes,
            "0" => LogoConsent::No,
            _ => LogoConsent::Unasked,
        }
    }

    /// The setting to store for an answer.
    pub fn setting(accepted: bool) -> &'static str {
        if accepted { LOGO_CONSENT_VERSION } else { "0" }
    }

    /// Whether logos may be looked for now.
    pub fn allows_download(self) -> bool {
        self == LogoConsent::Yes
    }
}

/// A picture a source offers for something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoCandidate {
    /// Who offers it ("wikimedia").
    pub source: String,
    /// Its id there (the file name).
    pub source_id: String,
    /// What it is of.
    pub name: String,
    /// A short description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Where the picture is.
    pub image_url: String,
    /// Its page.
    pub page_url: String,
    /// Its licence.
    pub license: String,
    /// The licence's page.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license_url: String,
    /// The author.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub credit: String,
    /// Whether the name is exactly the one asked about: only these are used without someone choosing.
    pub exact: bool,
}

static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s+(inc|llc|ltd|limited|corp|corporation|co|gmbh|sa|plc)$").expect("a fixed pattern")
});
static SHORTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s+(pictures|films?|studios?|entertainment|productions?|animation|television|tv|media|group|company)$",
    )
    .expect("a fixed pattern")
});
static CH_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:\[[a-z]{2,3}\]|\([a-z]{2,3}\)|[a-z]{2,3}\s*[:|]|[a-z]{2,3}\s+-)\s*")
        .expect("a fixed pattern")
});
static CH_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\s+|\s*[-.@|]\s*)(?:hd|fhd|uhd|sd|hevc|h\.?26[45]|4k|8k|\d{3,4}[pi]|\+\s*\d{1,2}|\.?[a-z]{2}@\w+)\s*$|\s*(?:\([^()]*\)|\[[^\[\]]*\])\s*$|\.[a-z]{2}\s*$").expect("a fixed pattern")
});
static CH_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[kw][a-z]{2,3}(?:-(?:tv|dt|hd|cd|ld))?$").expect("a fixed pattern"));
static CH_GENERIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:channel|ch|tv|television|station|stream|live|local|public|access|community|test|news|sports?|movies?|films?|music|kids|weather|shopping|radio|info|events?|adult|ppv|hd|sd|the|and|of|all|free|\d+)[\s/&+.-]*)+$").expect("a fixed pattern")
});

/// How two spellings of a name are told to be the same.
pub fn brand_key(name: &str) -> String {
    // Anything that is not a letter or a digit (in any script) is a space; runs become one.
    let spaced: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let k = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    SUFFIX.replace(&k, "").to_string()
}

/// Trims and bounds a name that came from a source or a person.
pub fn clean_brand_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).collect();
    n.trim().chars().take(120).collect()
}

/// The name a tuner or playlist channel would have its logo under, or "" when it isn't one worth
/// asking about. Only what is plainly not part of the name is removed.
pub fn channel_brand_name(name: &str) -> String {
    let mut n = clean_brand_name(name);
    n = CH_PREFIX.replace(&n, "").to_string();
    for _ in 0..4 {
        let next = CH_SUFFIX.replace(&n, "").to_string();
        if next == n {
            break;
        }
        n = next.trim().to_string();
    }
    let f: Vec<&str> = n.split_whitespace().collect();
    if f.len() == 2 && CH_CALL.is_match(f[0]) && f[1].trim_matches(|c: char| c.is_ascii_digit() || c == '.').is_empty()
    {
        n = f[0].to_string();
    }
    if n.contains(['/', '\\', '@', ':']) || n.len() > 60 || CH_GENERIC.is_match(&n) || brand_key(&n).chars().count() < 2
    {
        return String::new();
    }
    n
}

/// Public domain, or a licence that allows reuse, changes (these files are recoloured) and
/// commercial use.
pub fn free_logo_license(license: &str) -> bool {
    free_license(license)
}

/// An address the logo chooser may ask the server to show.
pub fn is_logo_preview(raw: &str) -> bool {
    wikimedia_host(raw)
}

/// Whether a stored logo was drawn with an older recipe and should be made again.
pub fn needs_remake(stored_version: &str) -> bool {
    stored_version != LOGO_MATTE_VERSION
}

/// Chooses among an entity's logo claims. One marked preferred comes first of all. Otherwise one
/// in English, or in no language in particular, comes before one marked as another language. Among
/// equals the last is taken, as the newest is usually last.
pub fn best_logo_file(claims: &[Value]) -> String {
    let (mut best, mut best_score) = (String::new(), -1);
    for c in claims {
        let f = at(at(at(c, "mainsnak"), "datavalue"), "value").as_str().unwrap_or("");
        if f.is_empty() {
            continue;
        }
        let mut score = 1;
        let langs = arr(at(at(c, "qualifiers"), "P407"));
        if !langs.is_empty() {
            score = 0;
            if langs.iter().any(|l| s(at(at(at(l, "datavalue"), "value"), "id")) == "Q1860") {
                score = 2;
            }
        }
        let rank = s(at(c, "rank"));
        if rank == "preferred" {
            score = 3;
        }
        if rank != "deprecated" && score >= best_score {
            best = f.to_string();
            best_score = score;
        }
    }
    best
}

const NOT_WORDS: &[&str] = &[
    "album",
    "song",
    "single",
    "given name",
    "family name",
    "surname",
    "disambiguation",
    "human",
    "actor",
    "actress",
    "singer",
    "episode",
    "novel",
    "book",
    "character",
    "painting",
];

impl Sources {
    /// Logo candidates for a name, best first: exact names first, in the order Wikidata ranked
    /// them. A name with a trailing "Pictures", "Films"... is asked again without it when nothing was found.
    pub async fn logo_find(&self, kind: LogoKind, name: &str) -> Result<Vec<LogoCandidate>> {
        let out = self.logo_find_named(kind, name).await?;
        if out.is_empty() {
            let short = SHORTER.replace(name, "").to_string();
            if short != name && !short.is_empty() {
                return self.logo_find_named(kind, &short).await;
            }
        }
        Ok(out)
    }

    async fn logo_find_named(&self, kind: LogoKind, name: &str) -> Result<Vec<LogoCandidate>> {
        let base = self.cfg.urls.wikidata.clone();
        let q = |pairs: &[(&str, &str)]| {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in pairs {
                ser.append_pair(k, v);
            }
            format!("{base}?{}", ser.finish())
        };
        let found = self
            .wiki_get(q(&[
                ("action", "wbsearchentities"),
                ("search", name),
                ("language", "en"),
                ("type", "item"),
                ("limit", "12"),
                ("format", "json"),
            ]))
            .await?;
        let ids: Vec<String> = arr(at(&found, "search")).iter().map(|r| s(at(r, "id"))).collect();
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let joined = ids.join("|");
        let ents = self
            .wiki_get(q(&[
                ("action", "wbgetentities"),
                ("ids", &joined),
                ("props", "labels|aliases|descriptions|claims"),
                ("languages", "en"),
                ("format", "json"),
            ]))
            .await?;
        let key = brand_key(name);
        struct Pick {
            label: String,
            desc: String,
            file: String,
            exact: bool,
        }
        let mut picks = Vec::new();
        for id in &ids {
            let e = at(at(&ents, "entities"), id);
            if e.is_null() {
                continue;
            }
            let desc_raw = s(at(at(at(e, "descriptions"), "en"), "value"));
            let desc = desc_raw.to_lowercase();
            if contains_any(&desc, NOT_WORDS) || (!desc.is_empty() && !contains_any(&desc, kind.words())) {
                continue;
            }
            let mut file = best_logo_file(arr(at(at(e, "claims"), "P154")));
            if file.is_empty() {
                file = best_logo_file(arr(at(at(e, "claims"), "P2910")));
            }
            if file.is_empty() {
                continue;
            }
            let label = s(at(at(at(e, "labels"), "en"), "value"));
            let exact = brand_key(&label) == key
                || arr(at(at(e, "aliases"), "en")).iter().any(|a| brand_key(&s(at(a, "value"))) == key);
            picks.push(Pick { label, desc: desc_raw, file, exact });
        }
        if picks.is_empty() {
            return Ok(vec![]);
        }
        let titles: Vec<String> = picks.iter().map(|p| format!("File:{}", p.file)).collect();
        let info = self.logo_file_info(&titles).await?;
        let mut out: Vec<LogoCandidate> = Vec::new();
        for p in picks {
            if let Some(mut c) = info.get(&p.file.replace('_', " ")).cloned() {
                c.name = p.label;
                c.note = p.desc;
                c.exact = p.exact;
                out.push(c);
            }
        }
        let (mut exact, rest): (Vec<_>, Vec<_>) = out.into_iter().partition(|c| c.exact);
        exact.extend(rest);
        Ok(exact)
    }

    async fn logo_file_info(&self, titles: &[String]) -> Result<BTreeMap<String, LogoCandidate>> {
        let joined = titles.join("|");
        // Finished before any await: the serializer isn't Sync.
        let query = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in [
                ("action", "query"),
                ("titles", joined.as_str()),
                ("prop", "imageinfo"),
                ("iiprop", "url|mime|extmetadata"),
                ("iiurlwidth", "640"),
                ("iiextmetadatafilter", "LicenseShortName|LicenseUrl|Artist|NonFree|Copyrighted"),
                ("format", "json"),
            ] {
                ser.append_pair(k, v);
            }
            ser.finish()
        };
        let res = self.wiki_get(format!("{}?{query}", self.cfg.urls.commons)).await?;
        let mut out = BTreeMap::new();
        if let Some(pages) = at(at(&res, "query"), "pages").as_object() {
            for p in pages.values() {
                let Some(ii) = arr(at(p, "imageinfo")).first() else { continue };
                let meta = |k: &str| s(at(at(at(ii, "extmetadata"), k), "value")).trim().to_string();
                let license = meta("LicenseShortName");
                let thumb = s(at(ii, "thumburl"));
                if meta("NonFree").eq_ignore_ascii_case("true")
                    || !free_logo_license(&license)
                    || !wikimedia_host(&thumb)
                {
                    continue;
                }
                let title = s(at(p, "title"));
                let file = title.trim_start_matches("File:").replace('_', " ");
                out.insert(
                    file,
                    LogoCandidate {
                        source: "wikimedia".into(),
                        source_id: title.trim_start_matches("File:").to_string(),
                        name: String::new(),
                        note: String::new(),
                        image_url: thumb,
                        page_url: crate::text::web_url(&s(at(ii, "descriptionurl"))),
                        license,
                        license_url: crate::text::web_url(&meta("LicenseUrl")),
                        credit: commons_credit(&meta("Artist")),
                        exact: false,
                    },
                );
            }
        }
        Ok(out)
    }

    /// Downloads a candidate's picture (at most 8 MiB, from Wikimedia's own servers only).
    pub async fn logo_fetch(&self, c: &LogoCandidate) -> Result<Vec<u8>> {
        if !wikimedia_host(&c.image_url) {
            return Err(Error::Refused("not a Wikimedia address".into()));
        }
        let req = Request::get(c.image_url.clone())
            .header("User-Agent", "WittyMediaServer/0.10 (https://github.com/wittywilla/WittyMediaServer)")
            .timeout(Duration::from_secs(20))
            .limits(crate::limits::PICTURE);
        let res = self.send("Wikimedia", req).await?;
        if res.body.len() > MAX_LOGO_BYTES {
            return Err(Error::Refused("that picture is too big".into()));
        }
        Ok(res.body)
    }

    /// The logo a studio, network or service has, when one candidate's name is exactly the name
    /// asked about: a guess is never used without someone choosing. `None` otherwise.
    pub async fn logo(
        &self,
        consent: LogoConsent,
        kind: LogoKind,
        name: &str,
    ) -> Result<Option<(LogoCandidate, Vec<u8>)>> {
        if !consent.allows_download() {
            return Ok(None);
        }
        let name = clean_brand_name(name);
        if brand_key(&name).is_empty() {
            return Ok(None);
        }
        let list = self.logo_find(kind, &name).await?;
        match list.into_iter().find(|c| c.exact) {
            Some(c) => {
                let bytes = self.logo_fetch(&c).await?;
                Ok(Some((c, bytes)))
            }
            None => Ok(None),
        }
    }
}

/// The credit line a source's candidates are shown with.
pub fn logo_source_label(source: &str) -> String {
    if source == "wikimedia" { Source::Wikidata.label() + " / Wikimedia Commons" } else { source.to_string() }
}
