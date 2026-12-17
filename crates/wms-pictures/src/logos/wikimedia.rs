// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding logos through Wikidata (CC0), which says which picture is a company's logo, on Wikimedia Commons, where
//! every file states its licence and only freely licensed or public domain files are allowed. Only files whose
//! licence allows this use are taken. A company's trademark in its logo is a separate matter, which the rights
//! notice beside logos says.
//!
//! The source never opens a connection itself: it asks a [`Transport`].

use std::future::Future;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use regex_lite::Regex;
use serde_json::Value;

use super::{Clock, LogoCandidate, LogoError, LogoKind, LogoSource, MAX_LOGO_BYTES, brand_key};

const WIKIDATA_API: &str = "https://www.wikidata.org/w/api.php";
const COMMONS_API: &str = "https://commons.wikimedia.org/w/api.php";
const PROP_LOGO_IMAGE: &str = "P154";
const PROP_ICON: &str = "P2910";
/// "language of work": a logo's language, where it has one.
const PROP_LANGUAGE: &str = "P407";
const ENGLISH: &str = "Q1860";
/// What the source is told it is talking to.
const USER_AGENT: &str = "WittyMediaServer (logo service)";
/// The most of an answer from the source that is read.
const MAX_ANSWER: usize = 32 << 20;
/// The pause between two asks of the source.
const GAP_MS: i64 = 200;

/// One GET. The transport must not follow redirects, must give up after a timeout (20 seconds is what the service
/// expects), must refuse addresses on the private network, and must stop reading the body after `max_bytes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    /// The whole address, query included.
    pub url: String,
    /// What to send as the user agent.
    pub user_agent: &'static str,
    /// The most bytes of the body to read.
    pub max_bytes: usize,
}

/// An answer. The body is cut off at the request's `max_bytes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpReply {
    /// The HTTP status.
    pub status: u16,
    /// The body.
    pub body: Vec<u8>,
}

/// The request could not be made or finished (no connection, a timeout, a refused address). The words never hold
/// the address asked for.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransportError(pub String);

/// HTTP, as the source needs it.
pub trait Transport: Send + Sync + 'static {
    /// Asks for an address.
    fn get(&self, request: HttpRequest) -> impl Future<Output = Result<HttpReply, TransportError>> + Send;
}

/// Finds logos on Wikimedia Commons through Wikidata.
#[derive(Debug)]
pub struct WikimediaSource<T, C> {
    transport: T,
    clock: C,
    wikidata: String,
    commons: String,
    /// When the next ask may be made, in clock milliseconds: the source is asked gently.
    next_ms: Mutex<i64>,
}

impl<T: Transport, C: Clock> WikimediaSource<T, C> {
    /// A source that asks the real services.
    pub fn new(transport: T, clock: C) -> Self {
        Self::with_endpoints(transport, clock, WIKIDATA_API, COMMONS_API)
    }

    /// A source that asks other addresses for the two services' API (a test's).
    pub fn with_endpoints(transport: T, clock: C, wikidata: &str, commons: &str) -> Self {
        WikimediaSource {
            transport,
            clock,
            wikidata: wikidata.to_string(),
            commons: commons.to_string(),
            next_ms: Mutex::new(0),
        }
    }

    async fn get_json(&self, base: &str, params: &[(&str, &str)]) -> Result<Value, LogoError> {
        let wait = {
            let mut next = self.next_ms.lock().unwrap_or_else(PoisonError::into_inner);
            let wait = (*next - self.clock.now_ms()).max(0);
            *next = self.clock.now_ms() + wait + GAP_MS;
            wait
        };
        if wait > 0 {
            self.clock.sleep(Duration::from_millis(wait as u64)).await;
        }
        let mut url = url::Url::parse(base).map_err(|_| LogoError::Source("wikimedia: bad address".into()))?;
        url.query_pairs_mut().extend_pairs(params).append_pair("format", "json");
        let reply = self
            .transport
            .get(HttpRequest { url: url.into(), user_agent: USER_AGENT, max_bytes: MAX_ANSWER })
            .await
            .map_err(|e| LogoError::Source(e.0))?;
        if reply.status != 200 {
            return Err(LogoError::Source(format!("wikimedia: {}", reply.status)));
        }
        serde_json::from_slice(&reply.body)
            .map_err(|_| LogoError::Source("wikimedia: an answer that isn't JSON".into()))
    }

    async fn find_named(&self, kind: LogoKind, name: &str) -> Result<Vec<LogoCandidate>, LogoError> {
        let search = self
            .get_json(
                &self.wikidata,
                &[
                    ("action", "wbsearchentities"),
                    ("search", name),
                    ("language", "en"),
                    ("type", "item"),
                    ("limit", "12"),
                ],
            )
            .await?;
        let ids: Vec<String> = search["search"]
            .as_array()
            .map(|a| a.iter().filter_map(|r| r["id"].as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let joined = ids.join("|");
        let ents = self
            .get_json(
                &self.wikidata,
                &[
                    ("action", "wbgetentities"),
                    ("ids", &joined),
                    ("props", "labels|aliases|descriptions|claims"),
                    ("languages", "en"),
                ],
            )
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
            let e = &ents["entities"][id.as_str()];
            if e.is_null() {
                continue;
            }
            let label = e["labels"]["en"]["value"].as_str().unwrap_or("").to_string();
            let desc = e["descriptions"]["en"]["value"].as_str().unwrap_or("").to_string();
            let lower = desc.to_lowercase();
            if contains_any(&lower, NOT_WORDS) || (!lower.is_empty() && !contains_any(&lower, kind_words(kind))) {
                continue;
            }
            let mut file = best_logo_file(claims(e, PROP_LOGO_IMAGE));
            if file.is_empty() {
                file = best_logo_file(claims(e, PROP_ICON));
            }
            if file.is_empty() {
                continue;
            }
            let aliased = e["aliases"]["en"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| brand_key(x["value"].as_str().unwrap_or("")) == key));
            picks.push(Pick { exact: brand_key(&label) == key || aliased, label, desc, file });
        }
        if picks.is_empty() {
            return Ok(Vec::new());
        }
        let titles: Vec<String> = picks.iter().map(|p| format!("File:{}", p.file)).collect();
        let info = self.file_info(&titles).await?;
        let mut out: Vec<LogoCandidate> = Vec::new();
        for p in picks {
            let title = normal_file_title(&format!("File:{}", p.file));
            let Some((_, c)) = info.iter().find(|(t, _)| *t == title) else { continue };
            out.push(LogoCandidate { name: p.label, note: p.desc, exact: p.exact, ..c.clone() });
        }
        // Exact names first, in the order Wikidata ranked them.
        let (mut exact, rest): (Vec<_>, Vec<_>) = out.into_iter().partition(|c| c.exact);
        exact.extend(rest);
        Ok(exact)
    }

    /// Reads Commons' facts about files. Anything whose licence is not plainly one that allows this use is left
    /// out.
    async fn file_info(&self, titles: &[String]) -> Result<Vec<(String, LogoCandidate)>, LogoError> {
        let joined = titles.join("|");
        let res = self
            .get_json(
                &self.commons,
                &[
                    ("action", "query"),
                    ("titles", &joined),
                    ("prop", "imageinfo"),
                    ("iiprop", "url|mime|extmetadata"),
                    ("iiurlwidth", "640"),
                    ("iiextmetadatafilter", "LicenseShortName|LicenseUrl|Artist|NonFree|Copyrighted"),
                ],
            )
            .await?;
        let mut out = Vec::new();
        let Some(pages) = res["query"]["pages"].as_object() else { return Ok(out) };
        for p in pages.values() {
            let title = p["title"].as_str().unwrap_or("");
            let Some(ii) = p["imageinfo"].get(0) else { continue };
            let meta = |k: &str| ii["extmetadata"][k]["value"].as_str().unwrap_or("").trim().to_string();
            let license = meta("LicenseShortName");
            let thumb = ii["thumburl"].as_str().unwrap_or("");
            if meta("NonFree").eq_ignore_ascii_case("true") || !free_logo_license(&license) || !wikimedia_host(thumb) {
                continue;
            }
            static TAGS: LazyLock<Regex> = LazyLock::new(|| {
                #[allow(clippy::expect_used, reason = "a fixed pattern")]
                Regex::new(r"<[^>]*>").expect("a fixed pattern")
            });
            let artist = TAGS.replace_all(&meta("Artist"), "").trim().to_string();
            out.push((
                normal_file_title(title),
                LogoCandidate {
                    source: "wikimedia".into(),
                    source_id: title.strip_prefix("File:").unwrap_or(title).to_string(),
                    image_url: thumb.to_string(),
                    page_url: web_url(ii["descriptionurl"].as_str().unwrap_or("")),
                    license,
                    license_url: web_url(&meta("LicenseUrl")),
                    credit: artist.chars().take(300).collect(),
                    ..LogoCandidate::default()
                },
            ));
        }
        Ok(out)
    }
}

impl<T: Transport, C: Clock> LogoSource for WikimediaSource<T, C> {
    /// Lists candidates, best first. `exact` marks those whose name is the name asked about, which are the only
    /// ones used without someone choosing. A name with a word like "Pictures" or "Studios" at the end is tried
    /// again without it if nothing was found.
    async fn find(&self, kind: LogoKind, name: &str) -> Result<Vec<LogoCandidate>, LogoError> {
        let out = self.find_named(kind, name).await?;
        if out.is_empty() {
            static SHORTER: LazyLock<Regex> = LazyLock::new(|| {
                #[allow(clippy::expect_used, reason = "a fixed pattern")]
                Regex::new(r"(?i)\s+(pictures|films?|studios?|entertainment|productions?|animation|television|tv|media|group|company)$")
                    .expect("a fixed pattern")
            });
            let short = SHORTER.replace(name, "");
            if short != name && !short.is_empty() {
                return self.find_named(kind, &short).await;
            }
        }
        Ok(out)
    }

    /// Downloads a candidate's picture. Only an address on Wikimedia's own servers is asked for.
    async fn fetch(&self, c: &LogoCandidate) -> Result<Vec<u8>, LogoError> {
        if !wikimedia_host(&c.image_url) {
            return Err(LogoError::Source("not a Wikimedia address".into()));
        }
        let reply = self
            .transport
            .get(HttpRequest { url: c.image_url.clone(), user_agent: USER_AGENT, max_bytes: MAX_LOGO_BYTES + 1 })
            .await
            .map_err(|e| LogoError::Source(e.0))?;
        if reply.status != 200 {
            return Err(LogoError::Source(format!("wikimedia: {}", reply.status)));
        }
        Ok(reply.body)
    }
}

/// What an entity's short description has to say to be the right sort of thing. A film called the same as a studio
/// has a picture too, and it is not a logo.
fn kind_words(kind: LogoKind) -> &'static [&'static str] {
    match kind {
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

/// What rules an entity out.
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

fn contains_any(s: &str, words: &[&str]) -> bool {
    words.iter().any(|w| s.contains(w))
}

fn claims<'a>(entity: &'a Value, property: &str) -> &'a [Value] {
    entity["claims"][property].as_array().map_or(&[], Vec::as_slice)
}

/// Chooses among an entity's logos (its claims). One marked as preferred comes first of all. Otherwise one in
/// English, or in no language in particular, comes before one marked as being in another language: a console's
/// Japanese counterpart's logo may be listed too, and is listed last. Among equals the last is taken, as the newest
/// is usually last. A deprecated one is never used. Empty if there is none.
fn best_logo_file(claims: &[Value]) -> String {
    let (mut best, mut best_score) = (String::new(), -1);
    for c in claims {
        let Some(file) = c["mainsnak"]["datavalue"]["value"].as_str().filter(|f| !f.is_empty()) else { continue };
        // No language given.
        let mut score = 1;
        if let Some(langs) = c["qualifiers"][PROP_LANGUAGE].as_array().filter(|l| !l.is_empty()) {
            score = 0;
            // A language's value is an object, other properties' are strings.
            if langs.iter().any(|l| l["datavalue"]["value"]["id"].as_str() == Some(ENGLISH)) {
                score = 2;
            }
        }
        let rank = c["rank"].as_str().unwrap_or("");
        if rank == "preferred" {
            score = 3;
        }
        if rank != "deprecated" && score >= best_score {
            best = file.to_string();
            best_score = score;
        }
    }
    best
}

fn normal_file_title(t: &str) -> String {
    t.replace('_', " ")
}

/// Keeps an address only when it is a web address.
fn web_url(s: &str) -> String {
    let s = s.trim();
    let l = s.to_lowercase();
    if l.starts_with("https://") || l.starts_with("http://") { s.to_string() } else { String::new() }
}

/// Whether a licence is public domain, or one that allows reuse, changes (these files are recoloured) and
/// commercial use. "No derivatives" and "non-commercial" never appear on Commons, and are not taken if one ever
/// does.
pub fn free_logo_license(license: &str) -> bool {
    let l = license.to_lowercase();
    if ["-nc", " nc", "-nd", " nd", "non-free", "fair use"].iter().any(|w| l.contains(w)) {
        return false;
    }
    ["public domain", "pd", "cc0", "cc by", "cc-by", "attribution", "mit", "fal"].iter().any(|p| l.starts_with(p))
}

/// An address the logo chooser may ask the server to show: on Wikimedia's own servers, over HTTPS.
pub fn is_logo_preview(raw: &str) -> bool {
    wikimedia_host(raw)
}

fn wikimedia_host(raw: &str) -> bool {
    let Ok(u) = url::Url::parse(raw) else { return false };
    if u.scheme() != "https" {
        return false;
    }
    u.host_str().is_some_and(|h| {
        let h = h.to_lowercase();
        h == "wikimedia.org" || h.ends_with(".wikimedia.org")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claim(rank: &str, file: &str, language: Option<&str>) -> Value {
        let mut c = json!({"rank": rank, "mainsnak": {"datavalue": {"value": file}}});
        if let Some(lang) = language {
            c["qualifiers"] = json!({"P407": [{"datavalue": {"value": {"id": lang}}}]});
        }
        c
    }

    #[test]
    fn the_best_logo_file_is_chosen_by_rank_and_language() {
        const OTHER: &str = "Q5287";
        let cases = [
            // The English one wins over another language's, though that is listed last.
            (
                "English over another language",
                vec![claim("normal", "One logo.svg", Some(ENGLISH)), claim("normal", "Other one.svg", Some(OTHER))],
                "One logo.svg",
            ),
            (
                "no language over another language",
                vec![claim("normal", "Plain.svg", None), claim("normal", "Other.svg", Some(OTHER))],
                "Plain.svg",
            ),
            (
                "preferred over everything",
                vec![claim("preferred", "Chosen.svg", None), claim("normal", "English.svg", Some(ENGLISH))],
                "Chosen.svg",
            ),
            (
                "the last among equals",
                vec![claim("normal", "Old.svg", None), claim("normal", "New.svg", None)],
                "New.svg",
            ),
            ("another language beats nothing", vec![claim("normal", "Only.svg", Some(OTHER))], "Only.svg"),
            ("deprecated is never used", vec![claim("deprecated", "Wrong.svg", None)], ""),
        ];
        for (name, claims, want) in cases {
            assert_eq!(best_logo_file(&claims), want, "{name}");
        }
    }

    /// An entity's claims come all together, and other properties' qualifiers hold strings. One of those must not
    /// stop its logos being read.
    #[test]
    fn logo_claims_are_read_beside_other_properties() {
        let entity: Value = serde_json::from_str(
            r#"{"claims": {
            "P3984": [{"rank":"normal","mainsnak":{"datavalue":{"value":"a name"}},"qualifiers":{"P1810":[{"datavalue":{"value":"named as"}}]}}],
            "P625": [{"rank":"normal","mainsnak":{"datavalue":{"value":{"latitude":1}}},"qualifiers":{"P585":[{"datavalue":{"value":{"time":"+2020"}}}]}}],
            "P154": [
                {"rank":"normal","mainsnak":{"datavalue":{"value":"One logo.svg"}},"qualifiers":{"P407":[{"datavalue":{"value":{"id":"Q1860"}}}],"P1810":[{"datavalue":{"value":"One"}}]}},
                {"rank":"normal","mainsnak":{"datavalue":{"value":"Other one.svg"}},"qualifiers":{"P407":[{"datavalue":{"value":{"id":"Q5287"}}}]}}
            ]}}"#,
        )
        .unwrap();
        assert_eq!(best_logo_file(claims(&entity, PROP_LOGO_IMAGE)), "One logo.svg");
        // An entity with no claims, as Wikidata sends them (an empty list).
        let bare = json!({"claims": []});
        assert_eq!(best_logo_file(claims(&bare, PROP_LOGO_IMAGE)), "");
    }
}
