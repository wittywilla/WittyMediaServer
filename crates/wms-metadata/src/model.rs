// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The shapes metadata travels in: sources, candidates, details, episodes and credits.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::text::{join_list, sort_title};

/// Where a value came from: a metadata service, or one of the other ways a title gets its facts.
/// This is what each field remembers about itself (LIB-043); a refresh may overwrite only what a
/// service gave.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// The owner typed it.
    You,
    /// Read from the file or folder name.
    File,
    /// Read from an NFO file.
    Nfo,
    /// A picture or file beside the media.
    Local,
    /// The title's `.wittyinfo` file.
    WittyInfo,
    /// A frame taken from the video.
    Frame,
    /// Made from the title (a drawn poster).
    Made,
    /// Read from the file itself (its probe).
    Probe,
    /// Written by this server's own NFO earlier.
    Saved,
    /// TMDB, films.
    Tmdb,
    /// TMDB, shows.
    TmdbTv,
    /// TheTVDB.
    Tvdb,
    /// TVmaze.
    Tvmaze,
    /// AniList.
    Anilist,
    /// Wikidata.
    Wikidata,
    /// One of the owner's custom agents, by its id.
    Agent(String),
    /// Anything else, kept as it was written.
    Other(String),
}

impl Source {
    /// The name stored and sent: `tmdb`, `tmdb-tv`, `agent:<id>` and so on.
    pub fn as_str(&self) -> String {
        match self {
            Source::You => "you".into(),
            Source::File => "file".into(),
            Source::Nfo => "nfo".into(),
            Source::Local => "local".into(),
            Source::WittyInfo => "wittyinfo".into(),
            Source::Frame => "frame".into(),
            Source::Made => "made".into(),
            Source::Probe => "probe".into(),
            Source::Saved => "saved".into(),
            Source::Tmdb => "tmdb".into(),
            Source::TmdbTv => "tmdb-tv".into(),
            Source::Tvdb => "tvdb".into(),
            Source::Tvmaze => "tvmaze".into(),
            Source::Anilist => "anilist".into(),
            Source::Wikidata => "wikidata".into(),
            Source::Agent(id) => format!("agent:{id}"),
            Source::Other(s) => s.clone(),
        }
    }

    /// Reads a stored name.
    pub fn parse(s: &str) -> Source {
        match s {
            "you" => Source::You,
            "file" => Source::File,
            "nfo" => Source::Nfo,
            "local" => Source::Local,
            "wittyinfo" => Source::WittyInfo,
            "frame" => Source::Frame,
            "made" => Source::Made,
            "probe" => Source::Probe,
            "saved" => Source::Saved,
            "tmdb" => Source::Tmdb,
            "tmdb-tv" => Source::TmdbTv,
            "tvdb" => Source::Tvdb,
            "tvmaze" => Source::Tvmaze,
            "anilist" => Source::Anilist,
            "wikidata" => Source::Wikidata,
            _ => match s.strip_prefix("agent:") {
                Some(id) => Source::Agent(id.to_string()),
                None => Source::Other(s.to_string()),
            },
        }
    }

    /// The words the owner sees for it.
    pub fn label(&self) -> String {
        match self {
            Source::You => "You".into(),
            Source::File => "File name".into(),
            Source::Nfo => "NFO file".into(),
            Source::Local => "Beside the file".into(),
            Source::WittyInfo => "The title\u{2019}s .wittyinfo".into(),
            Source::Frame => "From the video".into(),
            Source::Made => "Made from its title".into(),
            Source::Probe => "The file itself".into(),
            Source::Saved => "Saved earlier".into(),
            Source::Tmdb | Source::TmdbTv => "TMDB".into(),
            Source::Tvdb => "TheTVDB".into(),
            Source::Tvmaze => "TVmaze".into(),
            Source::Anilist => "AniList".into(),
            Source::Wikidata => "Wikidata".into(),
            Source::Agent(_) => "Custom agent".into(),
            Source::Other(s) => s.clone(),
        }
    }

    /// Whether the value came from a metadata service, so a new match replaces it. What a person
    /// typed, an NFO, a file beside the media and the like are not services.
    pub fn is_service(&self) -> bool {
        !matches!(
            self,
            Source::You | Source::File | Source::Nfo | Source::Local | Source::Frame | Source::Made | Source::Probe
        ) && !matches!(self, Source::Other(s) if s.is_empty())
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_str())
    }
}

impl Serialize for Source {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.as_str())
    }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Source::parse(&String::deserialize(d)?))
    }
}

/// A film or a show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A film.
    Movie,
    /// A show (or anime series).
    Show,
}

impl Kind {
    /// `movie` or `show`.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Movie => "movie",
            Kind::Show => "show",
        }
    }
}

/// The kinds of library, as far as matching cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibType {
    /// Films.
    Movies,
    /// Discs.
    Discs,
    /// TV shows.
    Shows,
    /// Anime.
    Anime,
    /// Videos, books and the rest: not looked up as films.
    Other,
}

impl LibType {
    /// Reads the library type word.
    pub fn parse(s: &str) -> LibType {
        match s {
            "movies" => LibType::Movies,
            "discs" => LibType::Discs,
            "shows" => LibType::Shows,
            "anime" => LibType::Anime,
            _ => LibType::Other,
        }
    }
    /// A library whose titles are looked up. Home videos and the like are not.
    pub fn matchable(self) -> bool {
        self != LibType::Other
    }
    /// Films and discs.
    pub fn is_film(self) -> bool {
        matches!(self, LibType::Movies | LibType::Discs)
    }
    /// Shows and anime.
    pub fn is_tv(self) -> bool {
        matches!(self, LibType::Shows | LibType::Anime)
    }
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// The service.
    pub source: Source,
    /// Its id for the title.
    pub id: String,
    /// Film or show.
    pub kind: Kind,
    /// The name.
    pub title: String,
    /// The year, when known.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub year: Option<i32>,
    /// The service's rating, 0 to 10.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub rating: Option<f64>,
    /// A short plot.
    #[serde(default)]
    pub overview: String,
    /// A poster address.
    #[serde(default)]
    pub poster: String,
    /// The title's page on the service.
    #[serde(default)]
    pub url: String,
    /// How likely this is the right one, 0 to 100.
    #[serde(default)]
    pub score: u8,
    /// Why, in words the owner can check.
    #[serde(default)]
    pub reasons: Vec<String>,
}

impl Candidate {
    /// A candidate with only what a service said; the score is added by the search.
    pub fn new(source: Source, id: impl Into<String>, kind: Kind, title: impl Into<String>) -> Self {
        Candidate {
            source,
            id: id.into(),
            kind,
            title: title.into(),
            year: None,
            rating: None,
            overview: String::new(),
            poster: String::new(),
            url: String::new(),
            score: 0,
            reasons: vec![],
        }
    }
}

/// One person in a title's credits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CreditIn {
    /// Their name.
    pub name: String,
    /// Their ids on the services.
    pub ids: PersonIds,
    /// A picture address.
    #[serde(default)]
    pub photo: String,
    /// Cast, guest or crew.
    pub role: Role,
    /// Crew: the department.
    #[serde(default)]
    pub department: String,
    /// Crew: the job.
    #[serde(default)]
    pub job: String,
    /// Cast and guests: who they played.
    #[serde(default)]
    pub character: String,
    /// Cast: billing order, 0 first.
    #[serde(default)]
    pub order: i32,
}

/// A person's ids on the services.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonIds {
    /// TMDB.
    #[serde(default)]
    pub tmdb: String,
    /// TheTVDB.
    #[serde(default)]
    pub tvdb: String,
    /// TVmaze.
    #[serde(default)]
    pub tvmaze: String,
}

/// How a person is in a title.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// In the regular cast.
    #[default]
    Cast,
    /// A guest star in one episode.
    Guest,
    /// Behind the camera.
    Crew,
}

/// Everything a service knows about one title.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    /// The source sent a description that was wiki code: it was left out, which says nothing about the one kept.
    #[serde(skip)]
    pub refused_overview: bool,
    /// The service.
    pub source: Option<Source>,
    /// Its id.
    pub id: String,
    /// Film or show.
    pub kind: Option<Kind>,
    /// The title's page on the service.
    #[serde(default)]
    pub url: String,
    /// The name.
    pub title: String,
    /// The name in other languages the service gave with it, by language tag. Only for the title's own file and for
    /// search: the name shown stays the one files are matched by.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub titles: BTreeMap<String, String>,
    /// The year.
    pub year: Option<i32>,
    /// The plot.
    pub overview: String,
    /// The tagline.
    pub tagline: String,
    /// Genres.
    pub genres: Vec<String>,
    /// Rating 0 to 10.
    pub rating: Option<f64>,
    /// Certificate such as PG-13.
    pub content_rating: String,
    /// Studios.
    pub studios: Vec<String>,
    /// The network or channel.
    pub network: String,
    /// Director (a film) or creators (a show).
    pub director: String,
    /// The film series it belongs to.
    pub series: String,
    /// Continuing, Ended...
    pub status: String,
    /// Runtime in minutes.
    pub runtime_min: i32,
    /// The best poster, backdrop, banner and logo.
    pub poster: String,
    /// See `poster`.
    pub backdrop: String,
    /// See `poster`.
    pub banner: String,
    /// See `poster`.
    pub logo: String,
    /// Every poster the service has, best first.
    pub posters: Vec<String>,
    /// Every backdrop.
    pub backdrops: Vec<String>,
    /// Every banner.
    pub banners: Vec<String>,
    /// Every logo.
    pub logos: Vec<String>,
    /// Season posters by season number.
    pub season_posters: BTreeMap<i32, String>,
    /// Weekdays the show aired on.
    pub air_days: Vec<String>,
    /// `HH:MM`.
    pub air_time: String,
    /// The title's people. A source that gives none leaves `credits_read` false.
    pub credits: Vec<CreditIn>,
    /// Whether the people were asked for (an empty list then means nobody).
    pub credits_read: bool,
    /// Guest stars and crew of episodes by the service's episode id, when it names them with the show.
    pub episode_credits: Option<BTreeMap<String, Vec<CreditIn>>>,
}

impl Details {
    /// The fields a match can give, as text (a list is joined with `|`): what a diff compares.
    pub fn fields(&self) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        let mut put = |k: &str, v: String| {
            m.insert(k.to_string(), v);
        };
        put("title", self.title.clone());
        put("overview", self.overview.clone());
        put("tagline", self.tagline.clone());
        put("genres", join_list(&self.genres));
        put("contentRating", self.content_rating.clone());
        put("rating", self.rating.map(float_str).unwrap_or_default());
        put("studios", join_list(&self.studios));
        put("network", self.network.clone());
        put("director", self.director.clone());
        put("series", self.series.clone());
        put("status", self.status.clone());
        put("year", self.year.map(|y| y.to_string()).unwrap_or_default());
        put("poster", self.poster.clone());
        put("backdrop", self.backdrop.clone());
        put("banner", self.banner.clone());
        put("logo", self.logo.clone());
        if !self.title.is_empty() {
            put("sortTitle", sort_title(&self.title));
        }
        m
    }
}

/// A number as the shortest text that reads back the same (7.5, not 7.500000).
pub fn float_str(f: f64) -> String {
    format!("{f}")
}

/// One episode as a service lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EpisodeMeta {
    /// The service's id for the episode.
    pub id: String,
    /// Season (0 for specials).
    pub season: i32,
    /// Number in the season.
    pub number: i32,
    /// Its name.
    pub title: String,
    /// The plot.
    pub overview: String,
    /// Air date, `YYYY-MM-DD`.
    pub aired: String,
    /// Runtime in minutes.
    pub runtime_min: i32,
    /// A still.
    pub image: String,
    /// Guest stars and crew, when asked for.
    pub credits: Vec<CreditIn>,
    /// Whether they were asked for.
    pub credits_read: bool,
}

/// A show's episodes by (season, number).
pub type Episodes = BTreeMap<(i32, i32), EpisodeMeta>;

/// A picture a source has for a title, for the artwork picker (LIB-121).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtCandidate {
    /// The picture's address.
    pub url: String,
    /// The service that has it.
    pub source: Source,
}
