// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Custom metadata agents (LIB-032): web services the owner points the server at, for catalogues
//! the built-in sources don't cover (a family archive, a club's film list, a script of their own).
//!
//! An agent is an address template. The server fills in the title, year and type and reads back
//! JSON in this shape, or a list of it, or `{"results": [...]}` (the first entry is used):
//!
//! ```json
//! {"id": "x1", "title": "…", "year": 2004, "overview": "…", "tagline": "…", "genres": ["…"],
//!  "rating": 7.4, "contentRating": "PG", "studio": "…", "runtimeMinutes": 93,
//!  "poster": "https://…", "backdrop": "https://…"}
//! ```
//!
//! Agents run before the built-in sources and only fill in what is still empty, so a sidecar
//! file or an edit always wins. An agent's own address may be on the home network, so it is
//! reached directly; anywhere it redirects to is the internet only, and its key is never sent
//! to another host.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::fetch::{Request, Response};
use crate::merge::TitleState;
use crate::model::Source;
use crate::text::{clean_list, clip};

/// What agents answered a moment ago, by agent and id, so that choosing an answer doesn't ask again.
pub type AgentAnswers =
    std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, (AgentResult, std::time::Instant)>>>;

/// The library types custom agents can serve.
pub const AGENT_KINDS: &[&str] = &["movies", "discs", "videos", "books"];

/// One custom agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    /// A short id: lower case letters, digits and dashes.
    pub id: String,
    /// A name for people (up to 60 characters).
    pub name: String,
    /// The address, with `{title}`, `{year}` and `{type}`.
    pub url: String,
    /// An optional `Name: value` header, for an API key. Never shown or logged.
    #[serde(default)]
    pub header: String,
    /// The library types it serves.
    pub kinds: Vec<String>,
    /// Whether it is on.
    #[serde(default)]
    pub enabled: bool,
}

fn agent_id_ok(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

impl Agent {
    /// Tidies an agent before it is saved, and says which of its fields can't be used and why.
    pub fn check(&mut self) -> std::result::Result<(), (&'static str, &'static str)> {
        self.name = self.name.trim().to_string();
        self.url = self.url.trim().to_string();
        self.header = self.header.trim().to_string();
        if self.name.is_empty() || self.name.chars().count() > 60 {
            return Err(("name", "Give it a name of up to 60 characters."));
        }
        if !agent_id_ok(&self.id) {
            return Err(("id", "Its ID is up to 40 lower case letters, digits and hyphens."));
        }
        let probe = self.url.replace("{title}", "x").replace("{year}", "2000").replace("{type}", "movie");
        match url::Url::parse(&probe) {
            Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
            _ => return Err(("url", "The address starts with http:// or https://.")),
        }
        if !self.url.contains("{title}") {
            return Err(("url", "The address needs {title} where the title goes."));
        }
        if !self.header.is_empty() && (!self.header.contains(':') || self.header.chars().any(char::is_control)) {
            return Err(("header", "The key is one line that looks like \"Name: value\"."));
        }
        self.kinds.retain(|k| AGENT_KINDS.contains(&k.as_str()));
        if self.kinds.is_empty() {
            return Err(("kinds", "Choose at least one kind of library."));
        }
        Ok(())
    }

    /// [`Agent::check`], as an error of this crate's.
    pub fn validate(&mut self) -> Result<()> {
        self.check().map_err(|(_, why)| Error::Refused(why.into()))
    }

    /// Whether the agent is on and covers a library type.
    pub fn serves(&self, lib_type: &str) -> bool {
        self.enabled && self.kinds.iter().any(|k| k == lib_type)
    }

    /// The host the owner typed, which may be reached even on the home network.
    pub fn host(&self) -> Option<String> {
        let probe = self.url.replace("{title}", "x").replace("{year}", "").replace("{type}", "movie");
        let u = url::Url::parse(&probe).ok()?;
        let h = u.host_str()?.to_ascii_lowercase();
        Some(match u.port() {
            Some(p) => format!("{h}:{p}"),
            None => h,
        })
    }

    /// The request for a picture this agent named. One on the agent's own server is asked for as the agent is, key and
    /// all, even on the home network; any other comes from the internet only and never sees the key.
    pub fn picture(&self, address: &str) -> Request {
        let theirs = url::Url::parse(address).ok().and_then(|u| {
            let host = u.host_str()?.to_ascii_lowercase();
            Some(u.port().map_or(host.clone(), |p| format!("{host}:{p}")))
        });
        let mut r = Request::get(address);
        if theirs.is_some() && theirs == self.host() {
            r.trusted_host = true;
            if let Some((k, v)) = self.header.split_once(':') {
                r = r.header(k.trim(), v.trim());
            }
        }
        r
    }

    /// The `Source` its answers carry.
    pub fn source(&self) -> Source {
        Source::Agent(self.id.clone())
    }

    /// The request that asks this agent about a title.
    pub fn request(&self, title: &str, year: Option<i32>, lib_type: &str) -> Request {
        let esc: String = url::form_urlencoded::byte_serialize(title.as_bytes()).collect();
        let y = year.map(|y| y.to_string()).unwrap_or_default();
        let u = self.url.replace("{title}", &esc).replace("{year}", &y).replace("{type}", agent_type(lib_type));
        let mut r = Request::get(u).header("Accept", "application/json").header("User-Agent", "WittyMediaServer");
        if let Some((k, v)) = self.header.split_once(':') {
            r = r.header(k.trim(), v.trim());
        }
        r.timeout = std::time::Duration::from_secs(15);
        r = r.limits(crate::limits::AGENT);
        r.trusted_host = true;
        r
    }
}

fn agent_type(lib_type: &str) -> &'static str {
    match lib_type {
        "movies" => "movie",
        "videos" => "video",
        "discs" => "disc",
        _ => "book",
    }
}

/// What an agent answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgentResult {
    /// Its own id for the title.
    pub id: String,
    /// The name.
    pub title: String,
    /// The year.
    pub year: i32,
    /// The plot.
    pub overview: String,
    /// The tagline.
    pub tagline: String,
    /// Genres.
    pub genres: Vec<String>,
    /// Rating 0 to 10.
    pub rating: f64,
    /// Certificate.
    pub content_rating: String,
    /// The studio.
    pub studio: String,
    /// Runtime in minutes.
    pub runtime_minutes: i32,
    /// A poster address.
    pub poster: String,
    /// A backdrop address.
    pub backdrop: String,
}

/// Reads what an agent answered.
pub fn parse_agent_answer(raw: &[u8]) -> Result<AgentResult> {
    let bad = || Error::Refused("the answer is not JSON in the agent format".into());
    let v: serde_json::Value = serde_json::from_slice(raw).map_err(|_| bad())?;
    let first = match &v {
        serde_json::Value::Array(a) => a.first().cloned(),
        serde_json::Value::Object(o) => match o.get("results") {
            Some(serde_json::Value::Array(a)) => a.first().cloned(),
            _ => Some(v.clone()),
        },
        _ => return Err(bad()),
    };
    let Some(first) = first else { return Err(Error::NotFound) };
    let mut r: AgentResult = serde_json::from_value(first).map_err(|_| bad())?;
    if r.title.is_empty() && r.overview.is_empty() && r.poster.is_empty() {
        return Err(Error::NotFound);
    }
    r.overview = clip(&r.overview, 10000);
    r.tagline = clip(&r.tagline, 500);
    r.genres.truncate(12);
    Ok(r)
}

/// Reads the agents setting (a JSON list); bad entries are dropped.
pub fn parse_agents(raw: &str) -> Vec<Agent> {
    let Ok(list) = serde_json::from_str::<Vec<Agent>>(raw) else { return vec![] };
    list.into_iter().filter_map(|mut a| a.validate().ok().map(|()| a)).collect()
}

/// Turns the HTTP answer into a result, or the right error.
pub(crate) fn read_answer(agent: &Agent, res: &Response) -> Result<AgentResult> {
    match res.status {
        404 => Err(Error::NotFound),
        200 => parse_agent_answer(&res.body),
        s => Err(Error::Refused(format!("{} answered {s}", agent.name))),
    }
}

/// What a fill from an agent leaves for the caller: pictures to fetch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentFill {
    /// A poster address to download, when the title had none (or only a made one).
    pub poster: Option<String>,
    /// A backdrop address to download, when the title had none.
    pub backdrop: Option<String>,
    /// A runtime in minutes to set, when the title has none.
    pub runtime_min: Option<i32>,
}

/// Fills a film's empty fields from an agent's answer (and nothing else). Pictures are for the
/// caller to download, because an agent on the local network can't be reached later when a page
/// asks for the picture.
pub fn fill_from_agent(
    t: &mut TitleState,
    agent: &Agent,
    r: &AgentResult,
    has_runtime: bool,
    poster_is_made: bool,
) -> AgentFill {
    let src = agent.source();
    let put = |t: &mut TitleState, f: &str, v: String| {
        if t.field(f).is_empty() && !v.is_empty() && t.set_field(f, &v).is_ok() && !t.field(f).is_empty() {
            t.meta.sources.insert(f.to_string(), src.clone());
        }
    };
    put(t, "overview", r.overview.clone());
    put(t, "tagline", r.tagline.clone());
    put(t, "genres", clean_list(&r.genres, 30, 60).join("|"));
    if r.rating > 0.0 && r.rating <= 10.0 {
        put(t, "rating", crate::model::float_str(r.rating));
    }
    put(t, "contentRating", clip(&r.content_rating, 20));
    put(t, "studios", clip(&r.studio, 120));
    if r.year > 1800 && r.year < 3000 {
        put(t, "year", r.year.to_string());
    }
    let mut fill = AgentFill::default();
    if !has_runtime && r.runtime_minutes > 0 && r.runtime_minutes < 10000 {
        fill.runtime_min = Some(r.runtime_minutes);
    }
    if (t.field("poster").is_empty() || poster_is_made) && !r.poster.is_empty() {
        fill.poster = Some(r.poster.clone());
    }
    if t.field("backdrop").is_empty() && !r.backdrop.is_empty() {
        fill.backdrop = Some(r.backdrop.clone());
    }
    if t.provider.is_none() && !r.id.is_empty() {
        t.provider = Some((src, clip(&r.id, 200)));
    }
    fill
}

/// What kind of picture some bytes are (`.jpg`, `.png`, `.webp`, `.gif`), or `None`.
pub fn picture_ext(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(".jpg")
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(".png")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some(".webp")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some(".gif")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merge::TitleKind;

    fn agent() -> Agent {
        Agent {
            id: "club".into(),
            name: "Film Club".into(),
            url: "http://catalog.lan:8080/find?t={title}&y={year}&k={type}".into(),
            header: "X-Key: s3cret".into(),
            kinds: vec!["movies".into(), "nonsense".into()],
            enabled: true,
        }
    }

    #[test]
    fn agents_are_checked_before_they_are_saved() {
        let mut a = agent();
        a.validate().unwrap();
        assert_eq!(a.kinds, vec!["movies"]);
        for bad in [
            Agent { name: String::new(), ..agent() },
            Agent { id: "Bad Id".into(), ..agent() },
            Agent { url: "ftp://x/{title}".into(), ..agent() },
            Agent { url: "http://x/find".into(), ..agent() },
            Agent { header: "no colon".into(), ..agent() },
            Agent { kinds: vec!["x".into()], ..agent() },
            Agent { name: "n".repeat(61), ..agent() },
        ] {
            let mut b = bad;
            assert!(b.validate().is_err(), "{b:?}");
        }
    }

    #[test]
    fn an_agent_serves_only_what_it_is_set_for() {
        let a = agent();
        assert!(a.serves("movies") && !a.serves("shows") && !a.serves("books"));
        assert!(!Agent { enabled: false, ..agent() }.serves("movies"));
    }

    #[test]
    fn the_request_fills_the_template_and_carries_the_header() {
        let r = agent().request("Paper Lantern & Co", Some(2011), "movies");
        assert_eq!(r.url, "http://catalog.lan:8080/find?t=Paper+Lantern+%26+Co&y=2011&k=movie");
        assert!(r.headers.iter().any(|(k, v)| k == "X-Key" && v == "s3cret"));
        assert!(r.trusted_host);
        assert_eq!(r.max_bytes, 2 << 20);
        let shown = format!("{r:?}");
        assert!(!shown.contains("s3cret"));
        assert_eq!(agent().request("x", None, "discs").url, "http://catalog.lan:8080/find?t=x&y=&k=disc");
        assert_eq!(agent().host().as_deref(), Some("catalog.lan:8080"));
    }

    #[test]
    fn answers_may_be_one_a_list_or_wrapped() {
        let one = br#"{"id":"x1","title":"The Paper Lantern","year":2011,"genres":["Drama"]}"#;
        assert_eq!(parse_agent_answer(one).unwrap().title, "The Paper Lantern");
        let list = br#"[{"title":"First"},{"title":"Second"}]"#;
        assert_eq!(parse_agent_answer(list).unwrap().title, "First");
        let wrapped = br#"{"results":[{"title":"In results"}]}"#;
        assert_eq!(parse_agent_answer(wrapped).unwrap().title, "In results");
        assert!(matches!(parse_agent_answer(b"[]"), Err(Error::NotFound)));
        assert!(matches!(parse_agent_answer(br#"{"year":2000}"#), Err(Error::NotFound)));
        assert!(parse_agent_answer(b"nonsense").is_err());
        assert!(parse_agent_answer(b"42").is_err());
        let big = format!(
            r#"{{"title":"T","overview":"{}","genres":{}}}"#,
            "x".repeat(20000),
            serde_json::to_string(&vec!["g"; 40]).unwrap()
        );
        let r = parse_agent_answer(big.as_bytes()).unwrap();
        assert_eq!((r.overview.len(), r.genres.len()), (10000, 12));
    }

    #[test]
    fn bad_agents_are_dropped_from_the_setting() {
        let raw = r#"[{"id":"a","name":"A","url":"http://x/{title}","kinds":["movies"],"enabled":true},{"id":"B!","name":"B","url":"http://x/{title}","kinds":["movies"]}]"#;
        let l = parse_agents(raw);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, "a");
        assert!(parse_agents("nonsense").is_empty());
        assert!(parse_agents("").is_empty());
    }

    #[test]
    fn an_agent_fills_only_what_is_empty() {
        let mut t = TitleState::new(TitleKind::Film, &[("title", "Paper Lantern"), ("overview", "Mine.")]);
        let r = AgentResult {
            id: "x1".into(),
            title: "Other".into(),
            year: 2011,
            overview: "Theirs.".into(),
            genres: vec!["Drama".into()],
            rating: 7.4,
            studio: "Lantern Works".into(),
            runtime_minutes: 93,
            poster: "http://catalog.lan/p.jpg".into(),
            ..Default::default()
        };
        let fill = fill_from_agent(&mut t, &agent(), &r, false, false);
        assert_eq!(t.field("overview"), "Mine.", "what is there stays");
        assert_eq!(t.field("genres"), "Drama");
        assert_eq!(t.field("year"), "2011");
        assert_eq!(t.field("studios"), "Lantern Works");
        assert_eq!(t.meta.sources["genres"], Source::Agent("club".into()));
        assert!(!t.meta.sources.contains_key("overview"));
        assert_eq!(fill.poster.as_deref(), Some("http://catalog.lan/p.jpg"));
        assert_eq!(fill.runtime_min, Some(93));
        assert_eq!(t.provider, Some((Source::Agent("club".into()), "x1".into())));
        // A title that has a match keeps it.
        let mut m = TitleState::new(TitleKind::Film, &[("title", "X")]);
        m.provider = Some((Source::Tmdb, "5".into()));
        fill_from_agent(&mut m, &agent(), &r, true, false);
        assert_eq!(m.provider, Some((Source::Tmdb, "5".into())));
        // A made poster is replaced by the agent's.
        let mut p = TitleState::new(TitleKind::Film, &[("title", "X"), ("poster", "cache:made-1")]);
        assert!(fill_from_agent(&mut p, &agent(), &r, true, true).poster.is_some());
    }

    #[test]
    fn pictures_are_known_by_their_bytes() {
        assert_eq!(picture_ext(&[0xff, 0xd8, 0xff, 0xe0]), Some(".jpg"));
        assert_eq!(picture_ext(b"\x89PNG\r\n\x1a\nxxxx"), Some(".png"));
        assert_eq!(picture_ext(b"RIFF\0\0\0\0WEBPVP8 "), Some(".webp"));
        assert_eq!(picture_ext(b"GIF89a.."), Some(".gif"));
        assert_eq!(picture_ext(b"<html>"), None);
    }
}
