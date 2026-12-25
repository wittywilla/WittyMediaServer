// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding special features on the Internet Archive and Wikimedia Commons, through their public APIs. Nothing is
//! downloaded here but answers and small pictures.
//!
//! * **License, fail closed.** Only the source's own license field is read, and only public domain and Creative Commons
//!   count as free. Everything else is link only. [`Hit::downloadable`] is the one place that says so.
//! * **Polite.** One request at a time to each source, a pause between them, few results, capped answers, a time limit,
//!   and only the words of the title go out.
//! * **Untrusted.** Every address shown or asked is built here or held to the source's own hosts; redirects are only
//!   followed for pictures, one at a time, within those hosts.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::time::Instant;
use url::Url;

use crate::fetch::{Fetch, FetchError, Request, Response};
use crate::pull::{Pull, Pulled};

/// The pause between two requests to one source.
pub const PAUSE: Duration = Duration::from_secs(1);
/// The most results kept from one source.
pub const MOST_PER_SOURCE: usize = 8;
/// The longest a searched title is.
const MOST_WORDS: usize = 100;
/// The most bytes read of a search's answer and of one title's details.
const SEARCH_BYTES: usize = 1 << 20;
const DETAILS_BYTES: usize = 2 << 20;
/// The most bytes of a result's picture.
pub const PICTURE_BYTES: usize = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(20);
/// How many pictures' addresses are remembered.
const REMEMBERED: usize = 200;

/// A place that is searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    /// The Internet Archive.
    Archive,
    /// Wikimedia Commons.
    Commons,
}

impl Site {
    /// Its name on the wire.
    pub fn word(self) -> &'static str {
        match self {
            Site::Archive => "internet-archive",
            Site::Commons => "wikimedia-commons",
        }
    }

    /// The site of a name on the wire.
    pub fn from_word(word: &str) -> Option<Site> {
        [Site::Archive, Site::Commons].into_iter().find(|s| s.word() == word)
    }

    /// Whether an address is `https` and on one of this site's own hosts.
    /// Nothing is ever asked of another.
    fn owns(self, url: &Url) -> bool {
        let Some(host) = url.host_str() else { return false };
        let ours = match self {
            Site::Archive => host == "archive.org" || host.ends_with(".archive.org"),
            Site::Commons => matches!(host, "commons.wikimedia.org" | "upload.wikimedia.org" | "thumb.wikimedia.org"),
        };
        ours && url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && url.password().is_none()
    }
}

/// What a source's license field says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum License {
    /// Public domain, CC0 included.
    PublicDomain,
    /// A Creative Commons license: `by`, `by-sa` and the like, with its version when said.
    CreativeCommons(&'static str, Option<String>),
    /// No license is stated.
    Missing,
    /// One that isn't recognized as free.
    Other,
}

const CC: [&str; 6] = ["by", "by-sa", "by-nd", "by-nc", "by-nc-sa", "by-nc-nd"];

fn version(text: &str) -> Option<String> {
    let fine = text.len() <= 4 && text.split_once('.').is_some_and(|(a, b)| digits(a) && digits(b));
    fine.then(|| text.to_owned())
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

impl License {
    /// Reads a license address, as the Internet Archive's `licenseurl` holds it.
    pub fn from_url(value: Option<&Value>) -> License {
        let text = match value {
            None | Some(Value::Null) => return License::Missing,
            Some(Value::String(s)) if s.trim().is_empty() => return License::Missing,
            Some(Value::String(s)) => s.trim(),
            // Several at once, or something else: not clear, so not free.
            Some(_) => return License::Other,
        };
        let Ok(url) = Url::parse(text) else { return License::Other };
        let host = url.host_str().unwrap_or_default();
        if !matches!(url.scheme(), "http" | "https")
            || !matches!(host, "creativecommons.org" | "www.creativecommons.org")
        {
            return License::Other;
        }
        let path: Vec<&str> = url.path().split('/').filter(|p| !p.is_empty()).collect();
        match path.as_slice() {
            ["publicdomain", "zero" | "mark", ..] | ["licenses", "publicdomain"] => License::PublicDomain,
            ["licenses", code, rest @ ..] => match CC.iter().find(|c| *c == code) {
                Some(code) => License::CreativeCommons(code, rest.first().and_then(|v| version(v))),
                None => License::Other,
            },
            _ => License::Other,
        }
    }

    /// Reads a license code, as Wikimedia Commons' `License` field holds it (`cc0`, `pd`, `cc-by-sa-4.0`).
    pub fn from_code(code: Option<&str>) -> License {
        let code = code.map(|c| c.trim().to_ascii_lowercase()).unwrap_or_default();
        if code.is_empty() {
            return License::Missing;
        }
        if code == "cc0" || code == "pd" || code.starts_with("pd-") {
            return License::PublicDomain;
        }
        let Some(rest) = code.strip_prefix("cc-") else { return License::Other };
        // `by-sa-3.0` or, for a country's own, `by-sa-3.0-de`.
        let parts: Vec<&str> = rest.split('-').collect();
        let Some(at) = parts.iter().position(|p| version(p).is_some()) else {
            return CC.iter().find(|c| **c == rest).map_or(License::Other, |c| License::CreativeCommons(c, None));
        };
        let country = &parts[at + 1..];
        if country.len() > 1 || country.iter().any(|c| c.len() > 8 || !c.bytes().all(|b| b.is_ascii_lowercase())) {
            return License::Other;
        }
        let name = parts[..at].join("-");
        CC.iter().find(|c| **c == name).map_or(License::Other, |c| License::CreativeCommons(c, version(parts[at])))
    }

    /// Its name on the wire: `public-domain`, `cc-by-sa`, `none` or `other`.
    pub fn word(&self) -> String {
        match self {
            License::PublicDomain => "public-domain".into(),
            License::CreativeCommons(code, _) => format!("cc-{code}"),
            License::Missing => "none".into(),
            License::Other => "other".into(),
        }
    }

    /// Whether it lets the file be downloaded.
    pub fn is_free(&self) -> bool {
        matches!(self, License::PublicDomain | License::CreativeCommons(..))
    }

    /// The license's own page, made here, never echoed from an answer.
    pub fn url(&self) -> Option<String> {
        match self {
            License::PublicDomain => Some("https://creativecommons.org/publicdomain/mark/1.0/".into()),
            License::CreativeCommons(code, v) => {
                Some(format!("https://creativecommons.org/licenses/{code}/{}/", v.as_deref().unwrap_or("4.0")))
            }
            _ => None,
        }
    }
}

/// One thing found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Where it was found.
    pub site: Site,
    /// The source's own name for it: an Archive identifier, or a Commons `File:` title.
    pub id: String,
    /// The file in it that would be taken.
    pub file: Option<String>,
    /// Its title.
    pub title: String,
    /// What it looks to be (`trailer`, `interview`, … or `other`).
    pub kind: &'static str,
    /// Its own page.
    pub page: String,
    /// Whether there's a picture of it.
    pub picture: bool,
    /// Its length.
    pub runtime_ms: Option<i64>,
    /// Its size in bytes.
    pub size: Option<u64>,
    /// Its license.
    pub license: License,
    /// The source holds it back, whatever the license says.
    pub restricted: bool,
    /// Title and year both say it's this one.
    pub sure: bool,
}

impl Hit {
    /// Whether it may ever be downloaded. Only this says so; nothing a client sends does.
    pub fn downloadable(&self) -> bool {
        may_download(&self.license, self.restricted) && self.file.is_some()
    }
}

/// The one rule of what may be downloaded.
fn may_download(license: &License, restricted: bool) -> bool {
    license.is_free() && !restricted
}

/// What a source says of one file now, asked again before it is downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    /// The title of what holds it.
    pub title: String,
    /// Where the file is, built or checked here.
    pub url: Url,
    /// Its own page.
    pub page: String,
    /// Its size in bytes, when said.
    pub size: Option<u64>,
    /// Its length, when said.
    pub runtime_ms: Option<i64>,
    /// Its license.
    pub license: License,
    /// The source holds it back, whatever the license says.
    pub restricted: bool,
    /// Who made it, as the source says. Empty when it doesn't.
    pub credit: String,
}

impl Details {
    /// Whether it may be downloaded.
    pub fn downloadable(&self) -> bool {
        may_download(&self.license, self.restricted)
    }
}

/// Why a file couldn't be looked up or opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// The source didn't answer, or not in a way that can be read.
    NoAnswer,
    /// It has no such file.
    NotThere,
    /// It led somewhere that isn't one of the source's own hosts, or too many times.
    LedAway,
}

/// Opens a file of `site`, from byte `from` on. Redirects are followed only within the source's own hosts, each one
/// looked at before it is asked.
pub async fn open(pull: &dyn Pull, site: Site, url: &Url, from: u64, mark: Option<&str>) -> Result<Pulled, Gone> {
    let mut url = url.clone();
    for _ in 0..6 {
        if !site.owns(&url) {
            return Err(Gone::LedAway);
        }
        let answer = pull.pull(&url, from, mark).await.map_err(|e| match e {
            FetchError::Refused => Gone::LedAway,
            _ => Gone::NoAnswer,
        })?;
        match answer.status {
            301 | 302 | 303 | 307 | 308 => {
                url = answer.header("location").and_then(|to| url.join(to).ok()).ok_or(Gone::LedAway)?;
            }
            _ => return Ok(answer),
        }
    }
    Err(Gone::LedAway)
}

/// The words of a piece of HTML.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars().take(2000) {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ");
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    line(Some(&Value::String(out))).unwrap_or_default()
}

/// What a search found.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The words that were sent.
    pub searched: String,
    /// Sure ones first.
    pub hits: Vec<Hit>,
    /// The sources that didn't answer.
    pub failed: Vec<Site>,
}

/// The words of a title as they are sent: letters, numbers and apostrophes, so nothing in it is taken as a search's
/// own signs.
pub fn search_words(title: &str) -> String {
    let clean: String =
        title.chars().map(|c| if c.is_alphanumeric() || matches!(c, '\'' | '’') { c } else { ' ' }).collect();
    let mut out = String::new();
    for word in clean.split_whitespace() {
        if out.chars().count() + word.chars().count() >= MOST_WORDS {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['\'', '’'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn year_of(word: &str) -> Option<i64> {
    (word.len() == 4 && digits(word)).then(|| word.parse().ok()).flatten().filter(|y| (1870..2100).contains(y))
}

/// Words that may stand beside a title in the name of one of its special features.
const EXTRA_WORDS: &[&str] = &[
    "a",
    "an",
    "and",
    "behind",
    "clip",
    "commentary",
    "cut",
    "deleted",
    "featurette",
    "film",
    "final",
    "for",
    "from",
    "hd",
    "interview",
    "interviews",
    "movie",
    "making",
    "of",
    "official",
    "on",
    "scene",
    "scenes",
    "short",
    "teaser",
    "the",
    "theatrical",
    "trailer",
    "with",
    "1080p",
    "720p",
    "2160p",
    "4k",
];

fn kind_of(rest: &[&str]) -> &'static str {
    let has = |w: &str| rest.contains(&w);
    if has("trailer") || has("teaser") {
        "trailer"
    } else if has("commentary") {
        "commentary"
    } else if has("interview") || has("interviews") {
        "interview"
    } else if has("deleted") {
        "deleted-scene"
    } else if has("behind") && has("scenes") {
        "behind-the-scenes"
    } else if has("making") || has("featurette") {
        "featurette"
    } else {
        "other"
    }
}

/// How a result's title fits the one searched: `None` when it doesn't, or is the title itself and no special feature of
/// it; else its kind and whether it's sure.
pub fn matched(title: &str, year: Option<i64>, found: &str, found_year: Option<i64>) -> Option<(&'static str, bool)> {
    let want = words(title);
    let have = words(found);
    if want.is_empty() {
        return None;
    }
    let at = have.windows(want.len()).position(|w| w == want.as_slice())?;
    let beside: Vec<&str> = have[..at].iter().chain(&have[at + want.len()..]).map(String::as_str).collect();
    let written: Vec<i64> = beside.iter().filter_map(|w| year_of(w)).collect();
    let rest: Vec<&str> = beside.into_iter().filter(|w| year_of(w).is_none()).collect();
    if rest.iter().all(|w| matches!(*w, "the" | "a" | "movie" | "film" | "hd" | "1080p" | "720p" | "2160p" | "4k")) {
        return None;
    }
    let kind = kind_of(&rest);
    let year_fits = year.is_some_and(|y| match written.as_slice() {
        [] => found_year.is_some_and(|f| (f - y).abs() <= 1),
        all => all.iter().all(|w| *w == y),
    });
    let only_known = rest.iter().all(|w| EXTRA_WORDS.contains(w));
    Some((kind, year_fits && only_known && kind != "other"))
}

/// A short, single line of text from an answer.
fn line(value: Option<&Value>) -> Option<String> {
    let text = match value? {
        Value::String(s) => s.as_str(),
        Value::Array(a) => a.first()?.as_str()?,
        _ => return None,
    };
    let clean: String = text.chars().take(200).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = clean.trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}

fn number(value: Option<&Value>) -> Option<f64> {
    let n = match value? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then_some(n)
}

/// The first four digits of a year or a date.
fn year_in(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => n.as_i64().filter(|y| (1870..2100).contains(y)),
        v => year_of(line(Some(v))?.get(..4)?),
    }
}

/// Seconds, or `h:mm:ss`, in milliseconds.
fn length_ms(value: Option<&Value>) -> Option<i64> {
    let seconds = match value? {
        Value::String(s) if s.contains(':') => {
            s.split(':').try_fold(0.0, |all, part| part.parse::<f64>().ok().map(|p| all * 60.0 + p))?
        }
        v => number(Some(v))?,
    };
    if !(seconds.is_finite() && seconds > 0.0 && seconds < 1e6) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let ms = (seconds * 1000.0) as i64;
    Some(ms)
}

fn archive_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && !id.starts_with('.')
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

const VIDEO: [&str; 8] = [".mp4", ".mkv", ".webm", ".ogv", ".avi", ".mov", ".mpeg", ".mpg"];

/// The name of a listed file, when it is a video that could be taken.
fn usable(f: &Value) -> Option<&str> {
    let name = f.get("name")?.as_str()?;
    let fine = name.len() <= 300
        && !name.starts_with('/')
        && !name.split('/').any(|p| p == "." || p == "..")
        && !name.chars().any(|c| c.is_control() || c == '\\')
        && video_name(name);
    let private = f.get("private").is_some_and(|p| p != &Value::Bool(false) && p != "false");
    (fine && !private).then_some(name)
}

/// Whether a file's name ends as a video's does.
fn video_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIDEO.iter().any(|end| lower.ends_with(end))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn size_of(value: Option<&Value>) -> Option<u64> {
    number(value).map(|s| s as u64)
}

/// The file that would be taken: the video as it was sent in, else an MP4 made of it, else any video.
fn archive_file(files: &[Value]) -> Option<(String, Option<i64>, Option<u64>)> {
    let found = files.iter().take(2000).filter_map(|f| Some((usable(f)?, f)));
    let best = found.min_by_key(|(name, f)| {
        match (f.get("source").and_then(Value::as_str), name.to_ascii_lowercase().ends_with(".mp4")) {
            (Some("original"), _) => 0,
            (_, true) => 1,
            _ => 2,
        }
    })?;
    Some((best.0.to_owned(), length_ms(best.1.get("length")), size_of(best.1.get("size"))))
}

/// The Archive holds it back: it is dark, or only lent.
fn held_back(details: &Value, about: &Value) -> bool {
    let dark = details.get("is_dark").is_some_and(|v| v != &Value::Bool(false));
    dark || about.get("access-restricted-item").is_some_and(|v| v != "false")
}

fn archive_details_url(id: &str) -> Option<Url> {
    let mut url = Url::parse("https://archive.org/metadata/").ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().push(id);
    Some(url)
}

fn commons_page(id: &str) -> Option<Url> {
    let mut page = Url::parse("https://commons.wikimedia.org/wiki/").ok()?;
    page.path_segments_mut().ok()?.pop_if_empty().push(&id.replace(' ', "_"));
    Some(page)
}

fn commons_api() -> Option<Url> {
    let mut url = Url::parse("https://commons.wikimedia.org/w/api.php").ok()?;
    url.query_pairs_mut()
        .append_pair("action", "query")
        .append_pair("format", "json")
        .append_pair("formatversion", "2")
        .append_pair("prop", "imageinfo")
        .append_pair("iiprop", "url|size|extmetadata")
        .append_pair("iiextmetadatafilter", "License|NonFree|DateTimeOriginal|Artist");
    Some(url)
}

/// What Commons says of a file's license.
fn commons_license(info: &Value) -> License {
    let extra = |key: &str| info.pointer(&format!("/extmetadata/{key}/value"));
    let non_free = extra("NonFree").is_some_and(|v| v != "" && v != "false" && v != &Value::Bool(false));
    match non_free {
        true => License::Other,
        false => License::from_code(extra("License").and_then(Value::as_str)),
    }
}

/// Asks the sources.
pub struct Finder {
    fetch: Arc<dyn Fetch>,
    pause: Duration,
    /// Each source's turn, holding when it was last asked.
    turns: [tokio::sync::Mutex<Option<Instant>>; 2],
    /// Where the pictures of what was found are, so that only those are ever fetched.
    pictures: Mutex<VecDeque<(Site, String, Url)>>,
}

impl std::fmt::Debug for Finder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Finder")
    }
}

impl Finder {
    /// A finder asking through `fetch`, which in the server is the guarded one, pausing `pause` between requests to a
    /// source.
    pub fn new(fetch: Arc<dyn Fetch>, pause: Duration) -> Finder {
        Finder { fetch, pause, turns: Default::default(), pictures: Mutex::default() }
    }

    /// One request, when it's this source's turn. Redirects are not followed.
    async fn ask(&self, site: Site, url: &Url, max: usize) -> Result<Response, FetchError> {
        if !site.owns(url) {
            return Err(FetchError::Refused);
        }
        let mut last = self.turns[usize::from(site == Site::Commons)].lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + self.pause).await;
        }
        let reply = self.fetch.fetch(Request::get(url.as_str()).timeout(TIMEOUT).max_bytes(max)).await;
        *last = Some(Instant::now());
        // Held again here, whatever fetched it.
        match reply {
            Ok(r) if r.body.len() > max => Err(FetchError::TooBig),
            other => other,
        }
    }

    async fn json(&self, site: Site, url: &Url, max: usize) -> Option<Value> {
        let reply = self.ask(site, url, max).await.ok()?;
        if reply.status != 200 {
            return None;
        }
        serde_json::from_slice(&reply.body).ok()
    }

    fn remember(&self, site: Site, id: &str, url: Url) {
        if let Ok(mut all) = self.pictures.lock() {
            all.retain(|(s, i, _)| !(*s == site && i == id));
            all.push_back((site, id.to_owned(), url));
            while all.len() > REMEMBERED {
                all.pop_front();
            }
        }
    }

    /// Searches `sites` for special features of a title. Only the title's words are sent; the year stays here.
    pub async fn search(&self, sites: &[Site], title: &str, year: Option<i64>) -> Found {
        let searched = search_words(title);
        let mut found = Found { searched: searched.clone(), ..Found::default() };
        if words(&searched).is_empty() {
            return found;
        }
        let archive = async {
            match sites.contains(&Site::Archive) {
                true => Some((Site::Archive, self.archive(&searched, title, year).await)),
                false => None,
            }
        };
        let commons = async {
            match sites.contains(&Site::Commons) {
                true => Some((Site::Commons, self.commons(&searched, title, year).await)),
                false => None,
            }
        };
        let (archive, commons) = tokio::join!(archive, commons);
        for (site, hits) in [archive, commons].into_iter().flatten() {
            match hits {
                Some(hits) => found.hits.extend(hits),
                None => found.failed.push(site),
            }
        }
        found.hits.sort_by_key(|h| (!h.sure, !h.downloadable()));
        found
    }

    /// `None` when the source didn't answer.
    async fn archive(&self, searched: &str, title: &str, year: Option<i64>) -> Option<Vec<Hit>> {
        let mut url = Url::parse("https://archive.org/advancedsearch.php").ok()?;
        url.query_pairs_mut()
            .append_pair("q", &format!("title:(\"{searched}\") AND mediatype:(movies)"))
            .append_pair("fl[]", "identifier")
            .append_pair("fl[]", "title")
            .append_pair("fl[]", "year")
            .append_pair("rows", "30")
            .append_pair("output", "json");
        let answer = self.json(Site::Archive, &url, SEARCH_BYTES).await?;
        let docs = answer.pointer("/response/docs")?.as_array()?;
        let wanted = docs.iter().take(30).filter_map(|d| {
            let id = d.get("identifier")?.as_str().filter(|i| archive_id(i))?;
            let name = line(d.get("title"))?;
            let (kind, sure) = matched(title, year, &name, year_in(d.get("year")))?;
            Some((id, name, kind, sure))
        });
        let mut hits = Vec::new();
        for (id, name, kind, sure) in wanted.take(MOST_PER_SOURCE) {
            let url = archive_details_url(id)?;
            // One title that can't be read is left out; the others still show.
            let Some(details) = self.json(Site::Archive, &url, DETAILS_BYTES).await else { continue };
            let Some(about) = details.get("metadata") else { continue };
            let file = details.get("files").and_then(Value::as_array).and_then(|f| archive_file(f));
            let restricted = held_back(&details, about);
            let picture = Url::parse("https://archive.org/services/img/").ok().and_then(|mut u| {
                u.path_segments_mut().ok()?.pop_if_empty().push(id);
                Some(u)
            });
            if let Some(picture) = picture.clone() {
                self.remember(Site::Archive, id, picture);
            }
            hits.push(Hit {
                site: Site::Archive,
                id: id.to_owned(),
                title: name,
                kind,
                page: format!("https://archive.org/details/{id}"),
                picture: picture.is_some(),
                runtime_ms: file.as_ref().and_then(|f| f.1),
                size: file.as_ref().and_then(|f| f.2),
                file: file.map(|f| f.0),
                license: License::from_url(about.get("licenseurl")),
                restricted,
                sure,
            });
        }
        Some(hits)
    }

    async fn commons(&self, searched: &str, title: &str, year: Option<i64>) -> Option<Vec<Hit>> {
        let mut url = commons_api()?;
        url.query_pairs_mut()
            .append_pair("generator", "search")
            .append_pair("gsrsearch", &format!("\"{searched}\" filetype:video"))
            .append_pair("gsrnamespace", "6")
            .append_pair("gsrlimit", "30")
            .append_pair("iiurlwidth", "320");
        let answer = self.json(Site::Commons, &url, SEARCH_BYTES).await?;
        // With nothing found there is no "query" at all.
        if answer.get("error").is_some() || !answer.is_object() {
            return None;
        }
        let pages = answer.pointer("/query/pages").and_then(Value::as_array);
        let mut pages: Vec<&Value> = pages.into_iter().flatten().take(30).collect();
        pages.sort_by_key(|p| p.get("index").and_then(Value::as_i64));
        let hits = pages.into_iter().filter_map(|p| {
            let id = p.get("title")?.as_str().filter(|t| t.len() <= 300 && !t.chars().any(char::is_control))?;
            let name = id.strip_prefix("File:")?;
            let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem).replace('_', " ");
            let name = line(Some(&Value::String(name)))?;
            let info = p.pointer("/imageinfo/0")?;
            let extra = |key: &str| info.pointer(&format!("/extmetadata/{key}/value"));
            let (kind, sure) = matched(title, year, &name, year_in(extra("DateTimeOriginal")))?;
            let ours = |key: &str| {
                info.get(key).and_then(Value::as_str).and_then(|u| Url::parse(u).ok()).filter(|u| Site::Commons.owns(u))
            };
            let page = commons_page(id)?;
            let picture = ours("thumburl");
            if let Some(picture) = picture.clone() {
                self.remember(Site::Commons, id, picture);
            }
            let size = size_of(info.get("size"));
            Some(Hit {
                site: Site::Commons,
                id: id.to_owned(),
                file: ours("url").map(|_| id.to_owned()),
                title: name,
                kind,
                page: page.into(),
                picture: picture.is_some(),
                runtime_ms: length_ms(info.get("duration")),
                size,
                license: commons_license(info),
                restricted: false,
                sure,
            })
        });
        Some(hits.take(MOST_PER_SOURCE).collect())
    }

    /// What the source says now of one file of one title. Only its own names go in; the address of the file is built
    /// or checked here.
    pub async fn details(&self, site: Site, id: &str, file: &str) -> Result<Details, Gone> {
        match site {
            Site::Archive => self.archive_one(id, file).await,
            Site::Commons => self.commons_one(id, file).await,
        }
    }

    async fn archive_one(&self, id: &str, file: &str) -> Result<Details, Gone> {
        if !archive_id(id) {
            return Err(Gone::NotThere);
        }
        let url = archive_details_url(id).ok_or(Gone::NotThere)?;
        let details = self.json(Site::Archive, &url, DETAILS_BYTES).await.ok_or(Gone::NoAnswer)?;
        let about = details.get("metadata").ok_or(Gone::NotThere)?;
        let listed = details.get("files").and_then(Value::as_array).ok_or(Gone::NotThere)?;
        let found = listed.iter().take(2000).find(|f| usable(f) == Some(file)).ok_or(Gone::NotThere)?;
        let mut url = Url::parse("https://archive.org/download/").map_err(|_| Gone::NotThere)?;
        url.path_segments_mut().map_err(|()| Gone::NotThere)?.pop_if_empty().push(id).extend(file.split('/'));
        Ok(Details {
            title: line(about.get("title")).unwrap_or_else(|| id.to_owned()),
            url,
            page: format!("https://archive.org/details/{id}"),
            size: size_of(found.get("size")),
            runtime_ms: length_ms(found.get("length")),
            license: License::from_url(about.get("licenseurl")),
            restricted: held_back(&details, about),
            credit: line(about.get("creator")).map(|c| plain(&c)).unwrap_or_default(),
        })
    }

    async fn commons_one(&self, id: &str, file: &str) -> Result<Details, Gone> {
        let named = id.strip_prefix("File:").filter(|_| {
            // A bar would ask about several at once.
            id == file && id.len() <= 300 && !id.chars().any(|c| c.is_control() || c == '|') && video_name(id)
        });
        let named = named.ok_or(Gone::NotThere)?;
        let mut url = commons_api().ok_or(Gone::NotThere)?;
        url.query_pairs_mut().append_pair("titles", id);
        let answer = self.json(Site::Commons, &url, SEARCH_BYTES).await.ok_or(Gone::NoAnswer)?;
        let page = answer.pointer("/query/pages/0").ok_or(Gone::NoAnswer)?;
        if page.get("title").and_then(Value::as_str) != Some(id) {
            return Err(Gone::NotThere);
        }
        let info = page.pointer("/imageinfo/0").ok_or(Gone::NotThere)?;
        let url = info.get("url").and_then(Value::as_str).and_then(|u| Url::parse(u).ok());
        let url = url.filter(|u| Site::Commons.owns(u)).ok_or(Gone::NotThere)?;
        let name = named.rsplit_once('.').map_or(named, |(stem, _)| stem).replace('_', " ");
        Ok(Details {
            title: line(Some(&Value::String(name))).ok_or(Gone::NotThere)?,
            url,
            page: commons_page(id).ok_or(Gone::NotThere)?.into(),
            size: size_of(info.get("size")),
            runtime_ms: length_ms(info.get("duration")),
            license: commons_license(info),
            restricted: false,
            credit: info.pointer("/extmetadata/Artist/value").and_then(Value::as_str).map(plain).unwrap_or_default(),
        })
    }

    /// The picture of something a search found. Redirects are followed only within the source's own hosts.
    pub async fn picture(&self, site: Site, id: &str) -> Option<Vec<u8>> {
        let mut url = {
            let all = self.pictures.lock().ok()?;
            all.iter().find(|(s, i, _)| *s == site && i == id)?.2.clone()
        };
        for _ in 0..4 {
            let reply = self.ask(site, &url, PICTURE_BYTES).await.ok()?;
            match reply.status {
                200 => return Some(reply.body),
                301 | 302 | 303 | 307 | 308 => url = url.join(reply.header("location")?).ok()?,
                _ => return None,
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "find_extras_tests.rs"]
mod tests;
