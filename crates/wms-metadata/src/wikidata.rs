// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Wikidata (LIB-034) and Wikimedia Commons posters (LIB-120).
//!
//! With no TMDB key Wikidata fills in basic facts about films: the year, genres, the US rating
//! (so parental controls work) and a short plot from the film's English Wikipedia article. No key
//! is needed. Wikidata is public domain (CC0); Wikipedia text is CC BY-SA 4.0 and credited in the
//! app. A poster comes only from Wikimedia Commons, where a film may have a free one, credited with
//! its licence and author. Only files whose licence allows free use are taken.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::fetch::Request;
use crate::jv::{arr, at, s};
use crate::matching::is_wikidata_id;
use crate::model::{Candidate, Details, Kind, Source};
use crate::sources::Sources;
use crate::text::{contains_any, first_n, readable, title_case, web_url};

const WIKI_UA: &str = "WittyMediaServer/0.10 (https://github.com/wittywilla/WittyMediaServer)";
const WD_PUBLICATION: &str = "P577";
const WD_GENRE: &str = "P136";
const WD_MPA_RATING: &str = "P1657";
const WD_DURATION: &str = "P2047";
const WD_INSTANCE_OF: &str = "P31";
const WD_PART_OF_SERIES: &str = "P179";
const WD_DIRECTOR: &str = "P57";
const WD_STUDIO: &str = "P272";
const WD_NETWORK: &str = "P449";
const WD_IMDB: &str = "P345";
/// Film poster: a Commons file.
const WD_FILM_POSTER: &str = "P3383";
/// Image: a Commons file, often a still, sometimes the poster.
const WD_IMAGE: &str = "P18";
/// Wikidata's kinds for a film: a film, and the ones kept apart from it (animated, animated feature, anime, short,
/// television and silent films).
const WD_FILMS: [&str; 7] = ["Q11424", "Q202866", "Q29168811", "Q20650540", "Q24862", "Q506240", "Q226730"];
/// Wikidata's kinds for a series: a television series, a miniseries, and animated ones.
const WD_SERIES: [&str; 5] = ["Q5398426", "Q1259759", "Q581714", "Q117467246", "Q63952888"];
/// The width of the thumbnail asked for: a poster card's largest.
pub const COMMONS_POSTER_WIDTH: u32 = 500;
/// What Commons said is kept this long: credits are read far more often than files change.
const COMMONS_CACHE_FOR: Duration = Duration::from_secs(6 * 3600);

static HIDDEN_SPAN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<span[^>]*display:\s*none[^>]*>.*?</span>").expect("a fixed pattern"));
static ANY_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").expect("a fixed pattern"));

/// A picture on Wikimedia Commons, with what its licence asks to be said about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommonsPicture {
    /// The thumbnail, on upload.wikimedia.org.
    #[serde(skip)]
    pub url: String,
    /// The file's page on Commons.
    pub page: String,
    /// The licence's short name.
    pub license: String,
    /// The licence's page.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license_url: String,
    /// The author, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub credit: String,
}

/// Public domain, or a licence that allows reuse, changes and commercial use. "No derivatives" and
/// "non-commercial" never appear on Commons, and are not taken if one ever does.
pub fn free_license(license: &str) -> bool {
    let l = license.to_lowercase();
    if ["-nc", " nc", "-nd", " nd", "non-free", "fair use"].iter().any(|x| l.contains(x)) {
        return false;
    }
    ["public domain", "pd", "cc0", "cc by", "cc-by", "attribution", "mit", "fal"].iter().any(|p| l.starts_with(p))
}

/// Whether an address is on Wikimedia's own servers (https only).
pub fn wikimedia_host(raw: &str) -> bool {
    let Ok(u) = url::Url::parse(raw) else { return false };
    if u.scheme() != "https" {
        return false;
    }
    let h = u.host_str().unwrap_or("").to_lowercase();
    h == "wikimedia.org" || h.ends_with(".wikimedia.org")
}

fn commons_key(name: &str) -> String {
    name.trim().trim_start_matches("File:").replace('_', " ")
}

/// A picture's address without what Commons adds for its statistics, so one file always has one address.
fn plain_address(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(mut u) => {
            u.set_query(None);
            u.set_fragment(None);
            u.to_string()
        }
        Err(_) => raw.to_string(),
    }
}

/// Commons' author field as words: hidden machine parts and markup gone, spaces tidied.
pub fn commons_credit(artist: &str) -> String {
    let t = HIDDEN_SPAN.replace_all(artist, "");
    let t = crate::text::unescape_html(&ANY_TAG.replace_all(&t, ""));
    crate::text::clip(&t.split_whitespace().collect::<Vec<_>>().join(" "), 300)
}

/// The Commons file a picture's address shows, or "" for any other address. An address such as
/// `https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/A_poster.jpg/500px-A_poster.jpg` is
/// "A poster.jpg", and so is the same on thumb.wikimedia.org.
pub fn commons_file_of(raw: &str) -> String {
    let Ok(u) = url::Url::parse(raw) else { return String::new() };
    if u.scheme() != "https" {
        return String::new();
    }
    let h = u.host_str().unwrap_or("").to_lowercase();
    if h != "upload.wikimedia.org" && h != "thumb.wikimedia.org" {
        return String::new();
    }
    let parts: Vec<&str> = u.path().trim_start_matches('/').split('/').collect();
    if parts.len() < 5 || parts[0] != "wikipedia" || parts[1] != "commons" {
        return String::new();
    }
    let i = if parts[2] == "thumb" { 3 } else { 2 };
    if parts.len() < i + 3 || parts[i].len() != 1 || parts[i + 1].len() != 2 {
        return String::new();
    }
    // The file name is percent-encoded in the path: decode it without turning "+" into a space.
    let raw_name = parts[i + 2];
    let decoded: Vec<u8> = {
        let b = raw_name.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut k = 0;
        while k < b.len() {
            if b[k] == b'%'
                && k + 2 < b.len()
                && let Ok(h) = u8::from_str_radix(&raw_name[k + 1..k + 3], 16)
            {
                out.push(h);
                k += 3;
            } else {
                out.push(b[k]);
                k += 1;
            }
        }
        out
    };
    match String::from_utf8(decoded) {
        Ok(n) => commons_key(&n),
        Err(_) => String::new(),
    }
}

/// The Commons file of a film's poster: its film poster (P3383), or else its image (P18) when
/// that is plainly a poster or key art by its name. A still from the film isn't a poster.
pub fn poster_file(e: &Value) -> String {
    for c in arr(at(at(e, "claims"), WD_FILM_POSTER)) {
        let f = snak_str(c);
        if !f.is_empty() {
            return f;
        }
    }
    for c in arr(at(at(e, "claims"), WD_IMAGE)) {
        let f = snak_str(c);
        if contains_any(&f.to_lowercase(), &["poster", "key art", "keyart", "key_art"]) {
            return f;
        }
    }
    String::new()
}

fn value(c: &Value) -> &Value {
    at(at(at(c, "mainsnak"), "datavalue"), "value")
}
fn snak_str(c: &Value) -> String {
    value(c).as_str().unwrap_or("").to_string()
}
fn snak_item(c: &Value) -> String {
    s(at(value(c), "id"))
}
fn snak_time(c: &Value) -> String {
    s(at(value(c), "time")).trim_start_matches('+').to_string()
}
fn snak_amount(c: &Value) -> f64 {
    s(at(value(c), "amount")).trim_start_matches('+').parse().unwrap_or(0.0)
}
/// A length in minutes, from the unit it is given in. None when that isn't a unit of time.
fn snak_minutes(c: &Value) -> Option<i32> {
    let unit = s(at(value(c), "unit"));
    let minutes = match unit.rsplit('/').next().unwrap_or_default() {
        "Q11574" => snak_amount(c) / 60.0,
        "Q7727" => snak_amount(c),
        "Q25235" => snak_amount(c) * 60.0,
        _ => return None,
    };
    // A film shorter than a minute still has a length.
    (minutes > 0.0 && minutes < 10_000.0).then(|| (minutes.round() as i32).max(1))
}
fn year_claim(e: &Value) -> Option<i32> {
    arr(at(at(e, "claims"), WD_PUBLICATION)).first().and_then(|c| first_n(&snak_time(c), 4).parse().ok())
}

/// What a film's own description says about what it is: a show, a film, or neither.
fn wd_what(desc: &str) -> Option<Kind> {
    let d = desc.to_lowercase();
    if contains_any(&d, &["series", "show", "miniseries", "sitcom", "anime"]) {
        Some(Kind::Show)
    } else if contains_any(&d, &["film", "movie"]) {
        Some(Kind::Movie)
    } else {
        None
    }
}

/// Chooses which of the series a source names to collect a film under. Some films have several,
/// and some of those are only lists of a studio's films, so the one that shares a word with the
/// film's title comes first, and a list is never a series.
pub fn pick_series(names: &[String], title: &str) -> String {
    let in_title: Vec<String> =
        title.to_lowercase().split_whitespace().filter(|w| w.len() > 3).map(str::to_string).collect();
    let mut first = "";
    for name in names {
        let l = name.to_lowercase();
        if name.is_empty() || contains_any(&l, &["list of", "filmography", "feature film"]) || l.ends_with(" films") {
            continue;
        }
        if l.split_whitespace().any(|w| in_title.iter().any(|t| t == w)) {
            return collection_name(name);
        }
        if first.is_empty() {
            first = name;
        }
    }
    if first.is_empty() { String::new() } else { collection_name(first) }
}

fn collection_name(series: &str) -> String {
    let l = series.to_lowercase();
    if contains_any(&l, &["collection", "series", "trilogy", "saga", "franchise"]) {
        series.to_string()
    } else {
        format!("{series} Collection")
    }
}

fn film_description_ok(d: &str) -> bool {
    (d.contains("film") || d.contains("movie"))
        && !contains_any(
            d,
            &["series", "franchise", "trilogy", "soundtrack", "character", "festival", "studio", "company", "book"],
        )
}

fn wd_url(base: &str, q: &[(&str, &str)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in q {
        s.append_pair(k, v);
    }
    format!("{base}?{}", s.finish())
}

impl Sources {
    pub(crate) async fn wiki_get(&self, url: String) -> Result<Value> {
        self.kept.gates.wikimedia.pass(self.cfg.pacing.wikimedia).await;
        let req = Request::get(url)
            .header("User-Agent", WIKI_UA)
            .limits(crate::limits::WIKIDATA)
            .timeout(Duration::from_secs(15));
        let res = self.http.fetch(req).await?;
        match res.status {
            200 => serde_json::from_slice(&res.body).map_err(|_| Error::Parse { source_name: "Wikidata" }),
            404 => Err(Error::NotFound),
            status => Err(Error::Status { source_name: "Wikidata", status, detail: String::new() }),
        }
    }

    async fn wd_entities(&self, ids: &[String], props: &str) -> Result<BTreeMap<String, Value>> {
        let joined = ids.join("|");
        let sites = match self.cfg.other_language() {
            Some(tag) => format!("enwiki|{}wiki", crate::language::short(tag)),
            None => "enwiki".into(),
        };
        let u = wd_url(
            &self.cfg.urls.wikidata,
            &[
                ("action", "wbgetentities"),
                ("ids", &joined),
                ("props", props),
                ("languages", "en"),
                ("sitefilter", &sites),
                ("format", "json"),
            ],
        );
        let v = self.wiki_get(u).await?;
        Ok(at(&v, "entities")
            .as_object()
            .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default())
    }

    /// The films and series whose names, any of them, have these words, best first.
    async fn wd_search_text_ids(&self, q: &str) -> Result<Vec<String>> {
        let kinds: Vec<String> =
            WD_FILMS.iter().chain(&WD_SERIES).map(|kind| format!("{WD_INSTANCE_OF}={kind}")).collect();
        let srsearch = format!("{} haswbstatement:{}", q.replace('"', " "), kinds.join("|"));
        let u = wd_url(
            &self.cfg.urls.wikidata,
            &[("action", "query"), ("list", "search"), ("srlimit", "10"), ("format", "json"), ("srsearch", &srsearch)],
        );
        let v = self.wiki_get(u).await?;
        Ok(arr(at(at(&v, "query"), "search")).iter().map(|r| s(at(r, "title"))).filter(|t| is_wikidata_id(t)).collect())
    }

    /// The entity with this IMDb id.
    pub(crate) async fn wikidata_by_imdb(&self, id: &str) -> Result<Option<String>> {
        let srsearch = format!("haswbstatement:{WD_IMDB}={id}");
        let u = wd_url(
            &self.cfg.urls.wikidata,
            &[("action", "query"), ("list", "search"), ("srsearch", &srsearch), ("format", "json")],
        );
        let v = self.wiki_get(u).await?;
        Ok(arr(at(at(&v, "query"), "search")).first().map(|r| s(at(r, "title"))))
    }

    fn wd_candidate(
        &self,
        id: &str,
        kind: Kind,
        label: &str,
        desc: &str,
        e: Option<&Value>,
        poster: &str,
    ) -> Candidate {
        let mut c = Candidate::new(Source::Wikidata, id, kind, label);
        c.overview = desc.to_string();
        c.poster = poster.to_string();
        c.year = e.and_then(year_claim);
        c
    }

    /// The search as a source: films and series by name, then by any name when that finds nothing.
    pub(crate) async fn wikidata_search(&self, q: &str) -> Result<Vec<Candidate>> {
        let u = wd_url(
            &self.cfg.urls.wikidata,
            &[
                ("action", "wbsearchentities"),
                ("search", q),
                ("language", "en"),
                ("type", "item"),
                ("limit", "20"),
                ("format", "json"),
            ],
        );
        let v = self.wiki_get(u).await?;
        let mut ids = Vec::new();
        let mut info: BTreeMap<String, (Kind, String, String)> = BTreeMap::new();
        for r in arr(at(&v, "search")) {
            let desc = s(at(r, "description"));
            let d = desc.to_lowercase();
            let Some(kind) = wd_what(&desc) else { continue };
            if contains_any(
                &d,
                &[
                    "franchise",
                    "film series",
                    "trilogy",
                    "soundtrack",
                    "character",
                    "festival",
                    "studio",
                    "company",
                    "book",
                    "episode",
                    "season of",
                    "album",
                ],
            ) {
                continue;
            }
            let id = s(at(r, "id"));
            ids.push(id.clone());
            info.insert(id, (kind, s(at(r, "label")), desc));
        }
        if ids.is_empty() {
            return self.wikidata_search_text(q).await;
        }
        let ents = self.wd_entities(&ids, "claims").await?;
        let posters = self.commons_posters(&ents).await;
        Ok(ids
            .iter()
            .map(|id| {
                let (kind, label, desc) = &info[id];
                self.wd_candidate(
                    id,
                    *kind,
                    label,
                    desc,
                    ents.get(id),
                    posters.get(id).map(String::as_str).unwrap_or(""),
                )
            })
            .collect())
    }

    /// Looks through everything a film or series is called, for a name that doesn't start the way
    /// its entry does: "Dr Story The Treeline" for "The Treeline".
    async fn wikidata_search_text(&self, q: &str) -> Result<Vec<Candidate>> {
        let ids = self.wd_search_text_ids(q).await?;
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let ents = self.wd_entities(&ids, "claims|labels|descriptions").await?;
        let posters = self.commons_posters(&ents).await;
        let mut out = Vec::new();
        for id in &ids {
            let Some(e) = ents.get(id) else { continue };
            let desc = s(at(at(at(e, "descriptions"), "en"), "value"));
            let kind = wd_what(&desc).unwrap_or(Kind::Movie);
            out.push(self.wd_candidate(
                id,
                kind,
                &s(at(at(at(e, "labels"), "en"), "value")),
                &desc,
                Some(e),
                posters.get(id).map(String::as_str).unwrap_or(""),
            ));
        }
        Ok(out)
    }

    /// One film or series in full: year, runtime, genres, director, studios, network, certificate,
    /// collection, a plot from Wikipedia and a free poster from Commons where there is one.
    pub(crate) async fn wikidata_details(&self, id: &str) -> Result<Details> {
        if !is_wikidata_id(id) {
            return Err(Error::NotFound);
        }
        let ents = self.wd_entities(&[id.to_string()], "claims|labels|descriptions|sitelinks").await?;
        let e = ents.get(id).ok_or(Error::NotFound)?;
        Ok(self.wd_build(id, e).await)
    }

    async fn wd_build(&self, id: &str, e: &Value) -> Details {
        let desc = s(at(at(at(e, "descriptions"), "en"), "value"));
        let mut d = Details {
            source: Some(Source::Wikidata),
            id: id.to_string(),
            kind: wd_what(&desc),
            title: s(at(at(at(e, "labels"), "en"), "value")),
            ..Default::default()
        };
        d.url = crate::matching::source_url(&Source::Wikidata, id);
        d.year = year_claim(e);
        d.runtime_min = arr(at(at(e, "claims"), WD_DURATION)).iter().find_map(snak_minutes).unwrap_or(0);
        // Other items are named in a second request, in one go.
        let mut refs: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut all: Vec<String> = Vec::new();
        for p in [WD_GENRE, WD_DIRECTOR, WD_STUDIO, WD_NETWORK, WD_MPA_RATING, WD_PART_OF_SERIES] {
            for c in arr(at(at(e, "claims"), p)).iter().take(12) {
                let r = snak_item(c);
                if !r.is_empty() {
                    refs.entry(p).or_default().push(r.clone());
                    all.push(r);
                }
            }
        }
        all.truncate(50);
        if !all.is_empty()
            && let Ok(names) = self.wd_entities(&all, "labels").await
        {
            let label = |r: &str| names.get(r).map(|n| s(at(at(at(n, "labels"), "en"), "value"))).unwrap_or_default();
            let of = |p: &str| refs.get(p).cloned().unwrap_or_default();
            for r in of(WD_GENRE) {
                let l = label(&r);
                if !l.is_empty() {
                    let l = l
                        .trim_end_matches(" film")
                        .trim_end_matches(" movie")
                        .trim_end_matches(" television series")
                        .to_string();
                    d.genres.push(title_case(&l));
                }
            }
            d.director =
                of(WD_DIRECTOR).iter().map(|r| label(r)).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ");
            d.studios = of(WD_STUDIO).iter().map(|r| label(r)).filter(|l| !l.is_empty()).collect();
            if let Some(r) = of(WD_NETWORK).first() {
                d.network = label(r);
            }
            if let Some(r) = of(WD_MPA_RATING).first() {
                d.content_rating = label(r).trim_end_matches(" rating").to_string();
            }
            let series: Vec<String> = of(WD_PART_OF_SERIES).iter().map(|r| label(r)).collect();
            d.series = pick_series(&series, &d.title);
        }
        let page = s(at(at(at(e, "sitelinks"), "enwiki"), "title"));
        if !page.is_empty() {
            let u = format!("{}{}", self.cfg.urls.wikipedia_summary, crate::tmdb::enc(&page.replace(' ', "_")));
            // The article's own plain-text extract. One an article's broken markup got into is passed over.
            if let Ok(sum) = self.wiki_get(u).await {
                let here = s(at(&sum, "extract"));
                if readable(&here) {
                    d.overview = here;
                }
            }
        }
        if let Some(tag) = self.cfg.other_language() {
            let code = crate::language::short(tag);
            let page = s(at(at(at(e, "sitelinks"), &format!("{code}wiki")), "title"));
            if !page.is_empty() {
                let base = self.cfg.urls.wikipedia_summary.replacen("//en.", &format!("//{code}."), 1);
                let u = format!("{base}{}", crate::tmdb::enc(&page.replace(' ', "_")));
                if let Ok(sum) = self.wiki_get(u).await {
                    let there = s(at(&sum, "extract"));
                    if readable(&there) {
                        d.overview = there;
                    }
                }
            }
        }
        if d.overview.is_empty() {
            d.overview = desc;
        }
        let p = self.commons_poster(e).await;
        if !p.is_empty() {
            d.posters = vec![p.clone()];
            d.poster = p;
        }
        d
    }

    // ---- Commons ---------------------------------------------------------

    /// Commons' facts about files, by name ("Poster.jpg"), with a thumbnail `width` wide. A file
    /// whose licence isn't plainly free, or that isn't on Wikimedia's own servers, is left out.
    pub(crate) async fn commons_pictures(
        &self,
        files: &[String],
        width: u32,
    ) -> Result<HashMap<String, CommonsPicture>> {
        let mut out = HashMap::new();
        for batch in files.chunks(50) {
            let titles: Vec<String> = batch.iter().map(|f| format!("File:{}", commons_key(f))).collect();
            let joined = titles.join("|");
            let w = width.to_string();
            let u = wd_url(
                &self.cfg.urls.commons,
                &[
                    ("action", "query"),
                    ("titles", &joined),
                    ("prop", "imageinfo"),
                    ("iiprop", "url|extmetadata"),
                    ("iiurlwidth", &w),
                    ("iiextmetadatafilter", "LicenseShortName|LicenseUrl|Artist|NonFree"),
                    ("format", "json"),
                ],
            );
            let res = self.wiki_get(u).await?;
            let q = at(&res, "query");
            let mut asked: HashMap<String, String> = batch.iter().map(|f| (commons_key(f), commons_key(f))).collect();
            for n in arr(at(q, "normalized")) {
                if let Some(a) = asked.get(&commons_key(&s(at(n, "from")))).cloned() {
                    asked.insert(commons_key(&s(at(n, "to"))), a);
                }
            }
            if let Some(pages) = at(q, "pages").as_object() {
                for p in pages.values() {
                    let Some(ii) = arr(at(p, "imageinfo")).first() else { continue };
                    let meta = |k: &str| s(at(at(at(ii, "extmetadata"), k), "value")).trim().to_string();
                    let license = meta("LicenseShortName");
                    let thumb = s(at(ii, "thumburl"));
                    if meta("NonFree").eq_ignore_ascii_case("true")
                        || !free_license(&license)
                        || !wikimedia_host(&thumb)
                    {
                        continue;
                    }
                    let Some(name) = asked.get(&commons_key(&s(at(p, "title")))) else { continue };
                    out.insert(
                        name.clone(),
                        CommonsPicture {
                            url: plain_address(&thumb),
                            page: web_url(&s(at(ii, "descriptionurl"))),
                            license,
                            license_url: web_url(&meta("LicenseUrl")),
                            credit: commons_credit(&meta("Artist")),
                        },
                    );
                }
            }
        }
        Ok(out)
    }

    /// The thumbnail of a film's poster on Commons, or "" when it has none that is free.
    async fn commons_poster(&self, e: &Value) -> String {
        let f = poster_file(e);
        if f.is_empty() {
            return String::new();
        }
        match self.commons_pictures(std::slice::from_ref(&f), COMMONS_POSTER_WIDTH).await {
            Ok(p) => p.get(&commons_key(&f)).map(|p| p.url.clone()).unwrap_or_default(),
            Err(_) => String::new(),
        }
    }

    /// Posters of several films at once, by entity id.
    async fn commons_posters(&self, ents: &BTreeMap<String, Value>) -> BTreeMap<String, String> {
        let mut files: BTreeMap<String, String> = BTreeMap::new();
        let mut names = Vec::new();
        for (id, e) in ents {
            let f = poster_file(e);
            if !f.is_empty() {
                files.insert(id.clone(), commons_key(&f));
                names.push(f);
            }
        }
        if names.is_empty() {
            return BTreeMap::new();
        }
        let pics = self.commons_pictures(&names, COMMONS_POSTER_WIDTH).await.unwrap_or_default();
        files.into_iter().filter_map(|(id, f)| pics.get(&f).map(|p| (id, p.url.clone()))).collect()
    }

    /// The free poster from Commons of the film with this Wikidata id, or "".
    pub async fn wikidata_poster(&self, id: &str) -> String {
        if !is_wikidata_id(id) {
            return String::new();
        }
        let Ok(ents) = self.wd_entities(&[id.to_string()], "claims").await else { return String::new() };
        match ents.get(id) {
            Some(e) => self.commons_poster(e).await,
            None => String::new(),
        }
    }

    /// Says, for each address that is a picture on Commons, where it came from and under what
    /// licence (credited wherever artwork credits are shown). Addresses of anything else, and files
    /// Commons no longer has as free, are left out.
    pub async fn commons_credits(&self, addresses: &[String]) -> BTreeMap<String, CommonsPicture> {
        let mut by_file: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for a in addresses {
            let f = commons_file_of(a);
            if !f.is_empty() {
                by_file.entry(f).or_default().push(a.clone());
            }
        }
        let mut out = BTreeMap::new();
        let mut ask = Vec::new();
        if let Ok(cache) = self.kept.commons_cache.lock() {
            for (f, addrs) in &by_file {
                match cache.get(f) {
                    Some((t, p)) if t.elapsed() < COMMONS_CACHE_FOR => {
                        if let Some(p) = p {
                            for a in addrs {
                                out.insert(a.clone(), p.clone());
                            }
                        }
                    }
                    _ => ask.push(f.clone()),
                }
            }
        }
        if ask.is_empty() {
            return out;
        }
        ask.sort();
        let res = self.commons_pictures(&ask, COMMONS_POSTER_WIDTH).await;
        if let Ok(mut cache) = self.kept.commons_cache.lock() {
            cache.retain(|_, (at, _)| at.elapsed() < COMMONS_CACHE_FOR);
            for f in &ask {
                let p = res.as_ref().ok().and_then(|m| m.get(f)).cloned();
                // Remembered either way once Commons answered: a file it no longer has as free stays
                // uncredited rather than being asked about on every visit.
                if p.is_some() || res.is_ok() {
                    cache.insert(f.clone(), (Instant::now(), p.clone()));
                }
                if let Some(p) = p {
                    for a in &by_file[f] {
                        out.insert(a.clone(), p.clone());
                    }
                }
            }
        }
        out
    }

    // ---- films with no TMDB key -----------------------------------------

    /// The first film in search order whose year matches (or the first film when there is no
    /// year), none when none does. Candidates from the full-text search, which finds series too,
    /// must be films.
    async fn wd_pick_film(
        &self,
        year: Option<i32>,
        cands: &[String],
        by_text: bool,
    ) -> Result<Option<(String, Value)>> {
        if cands.is_empty() {
            return Ok(None);
        }
        let ents = self.wd_entities(cands, "claims|labels|descriptions|sitelinks").await?;
        for id in cands {
            let Some(e) = ents.get(id) else { continue };
            if by_text
                && !arr(at(at(e, "claims"), WD_INSTANCE_OF)).iter().any(|c| WD_FILMS.contains(&snak_item(c).as_str()))
            {
                continue;
            }
            if year.is_none_or(|y| released_near(e, y)) {
                return Ok(Some((id.clone(), e.clone())));
            }
        }
        Ok(None)
    }

    /// Basic facts, the rating and a free poster for a film with no TMDB key (LIB-034). `NotFound`
    /// when no film of that name (and year) is found.
    pub(crate) async fn wikidata_film(&self, name: &str, year: Option<i32>) -> Result<Details> {
        let u = wd_url(
            &self.cfg.urls.wikidata,
            &[
                ("action", "wbsearchentities"),
                ("search", name),
                ("language", "en"),
                ("type", "item"),
                ("limit", "10"),
                ("format", "json"),
            ],
        );
        let v = self.wiki_get(u).await?;
        let mut cands: Vec<String> = arr(at(&v, "search"))
            .iter()
            .filter(|r| film_description_ok(&s(at(r, "description")).to_lowercase()))
            .map(|r| s(at(r, "id")))
            .collect();
        let mut by_text = false;
        if cands.is_empty() {
            // A name that doesn't start the way the film's entry does: everything films are called is searched instead.
            cands = self.wd_search_text_ids(name).await?;
            by_text = true;
        }
        let mut best = self.wd_pick_film(year, &cands, by_text).await?;
        if best.is_none()
            && let Some(y) = year
        {
            // Films of that name, but none of that year: the full text with the year finds the one whose description gives it.
            let ids = self.wd_search_text_ids(&format!("{name} {y}")).await?;
            best = self.wd_pick_film(year, &ids, true).await?;
        }
        let (id, e) = best.ok_or(Error::NotFound)?;
        let mut d = self.wd_build(&id, &e).await;
        d.kind = Some(Kind::Movie);
        Ok(d)
    }
}

/// Whether any of a film's release dates is within a year of this one. A film can have several: a
/// premiere in one year and a release in the next.
pub fn released_near(e: &Value, year: i32) -> bool {
    arr(at(at(e, "claims"), WD_PUBLICATION))
        .iter()
        .any(|c| first_n(&snak_time(c), 4).parse::<i32>().is_ok_and(|y| y != 0 && (y - year).abs() <= 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_read_in_its_own_unit() {
        let claim = |amount: &str, unit: &str| {
            let value = serde_json::json!({"amount": amount, "unit": unit});
            serde_json::json!({"mainsnak": {"datavalue": {"value": value}}})
        };
        let of = |amount, id: &str| snak_minutes(&claim(amount, &format!("http://www.wikidata.org/entity/{id}")));
        assert_eq!(of("+635", "Q11574"), Some(11), "seconds");
        assert_eq!(of("+98", "Q7727"), Some(98), "minutes");
        assert_eq!(of("+1.5", "Q25235"), Some(90), "hours");
        assert_eq!(of("+98", "Q11573"), None, "not a time");
        assert_eq!(snak_minutes(&claim("+98", "1")), None, "no unit");
        assert_eq!(of("-5", "Q7727"), None);
    }
}
