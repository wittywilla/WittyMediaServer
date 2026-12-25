// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading NFO files beside media (LIB-054): `<movie>`, `<tvshow>`, `<episodedetails>` and `<musicvideo>`, including
//! the dialects other programs write. Nothing in a file is believed: it goes through [`super::xml`] and
//! [`super::clean`]. An NFO that names a release instead of a title gives way to the file name.

use std::path::Path;

use super::clean;
use super::people::{ActorPhotos, CreditIn, NfoPeople};
use super::xml::{self, Element};
use super::{MAX_NFO, Problem, ReadError, read_sidecar};
use crate::names::title::{release_name, sort_title};

/// The comment this server puts at the top of the NFO files it writes. A file that carries it holds what a match said,
/// not what a person typed, and is read whether or not other programs' NFOs are.
pub const MARKER: &str = "<!-- written by WittyMediaServer -->";

/// Which kind of NFO a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NfoKind {
    /// `<movie>`
    Movie,
    /// `<tvshow>`
    Show,
    /// `<episodedetails>`
    Episode,
    /// `<musicvideo>`
    MusicVideo,
}

impl NfoKind {
    /// The root element's name.
    pub fn root(self) -> &'static str {
        match self {
            NfoKind::Movie => "movie",
            NfoKind::Show => "tvshow",
            NfoKind::Episode => "episodedetails",
            NfoKind::MusicVideo => "musicvideo",
        }
    }

    /// The kind a root element's name says.
    pub fn of_root(name: &str) -> Option<NfoKind> {
        [NfoKind::Movie, NfoKind::Show, NfoKind::Episode, NfoKind::MusicVideo].into_iter().find(|k| k.root() == name)
    }
}

/// What some programs write into an NFO about the person who used them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NfoOwn {
    /// `<watched>`.
    pub watched: bool,
    /// `<playcount>`.
    pub plays: i64,
    /// `<lastplayed>`, as it is written.
    pub last_played: String,
    /// `<userrating>`, above 0 and up to 10.
    pub rating: Option<f64>,
    /// `<resume><position>`, in seconds.
    pub position_s: f64,
    /// `<set>`, or its `<name>`: the collection a film is in. It says something of the movie, not of a person, so
    /// [`Nfo::movie_facts`] takes it too.
    pub set: String,
    /// `<showtitle>`: the show an episode is from.
    pub show: String,
}

impl NfoOwn {
    fn from_root(r: &Element) -> NfoOwn {
        let position = r.child("resume").and_then(|e| e.child_text("position").trim().parse::<f64>().ok());
        let set =
            r.child("set").map(|e| if e.child("name").is_some() { e.child_text("name") } else { e.text.as_str() });
        NfoOwn {
            watched: r.child_text("watched").trim().eq_ignore_ascii_case("true"),
            plays: r.child_text("playcount").trim().parse::<i64>().unwrap_or(0).clamp(0, 100_000),
            last_played: clean::line(r.child_text("lastplayed"), 40),
            rating: rating_of(r.child_text("userrating")).filter(|v| *v > 0.0),
            position_s: position.filter(|p| (0.0..1e7).contains(p)).unwrap_or(0.0),
            set: clean::line(set.unwrap_or_default(), 200),
            show: clean::line(r.child_text("showtitle"), 300),
        }
    }
}

/// An NFO read and cleaned. Fields a kind doesn't have stay empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Nfo {
    /// Which kind it is.
    pub kind: Option<NfoKind>,
    /// `<title>`, cleaned.
    pub title: String,
    /// Some tools write the release's file name as the title and the real one here.
    pub original_title: String,
    /// `<sorttitle>`.
    pub sort_title: String,
    /// `<year>`, when it is a year.
    pub year: Option<i32>,
    /// `<plot>`.
    pub plot: String,
    /// `<outline>`.
    pub outline: String,
    /// `<tagline>`.
    pub tagline: String,
    /// Every `<genre>`.
    pub genres: Vec<String>,
    /// Every `<tag>` (music videos).
    pub tags: Vec<String>,
    /// `<rating>` from 0 to 10, or the first positive `<ratings><rating><value>`.
    pub rating: Option<f64>,
    /// `<mpaa>`.
    pub mpaa: String,
    /// `<studio>`.
    pub studio: String,
    /// `<status>` (shows).
    pub status: String,
    /// `<runtime>` in minutes.
    pub runtime_min: Option<i32>,
    /// `<premiered>`.
    pub premiered: String,
    /// `<aired>` (episodes).
    pub aired: String,
    /// `<season>` (episodes).
    pub season: Option<i32>,
    /// `<episode>` (episodes).
    pub episode: Option<i32>,
    /// Every `<thumb>`.
    pub thumbs: Vec<String>,
    /// `<fanart><thumb>`.
    pub fanart: Vec<String>,
    /// `<uniqueid type="...">`: (type, id), ids cleaned.
    pub unique_ids: Vec<(String, String)>,
    /// `<tmdbid>`.
    pub tmdb_id: String,
    /// `<tvdbid>`.
    pub tvdb_id: String,
    /// Music video: `<artist>`.
    pub artist: String,
    /// Music video: `<album>`.
    pub album: String,
    /// Music video: `<isrc>`.
    pub isrc: String,
    /// Music video: `<musicbrainzrecordingid>`.
    pub recording_id: String,
    /// Music video: `<musicbrainztrackid>`.
    pub track_id: String,
    /// `<watched>`, or a `<playcount>` above none.
    pub watched: bool,
    /// `<playcount>`.
    pub play_count: i64,
    /// `<lastplayed>`: its day, as year, month and day.
    pub last_played: Option<(i32, u8, u8)>,
    /// Who it names.
    pub people: NfoPeople,
    /// What the one person who used it did with the title. No scan takes it: it isn't known whose it is.
    pub own: NfoOwn,
    /// The line the root starts on.
    pub line: usize,
}

fn valid_year(y: i32) -> bool {
    (1800..=3000).contains(&y)
}

fn int(s: &str) -> Option<i32> {
    s.trim().parse::<i32>().ok()
}

/// A length in minutes: a plain number is minutes; `95 min`, `1h 35m`, `5700 s`, `PT1H35M` and `1:35:00` say theirs.
fn minutes(text: &str) -> Option<i32> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(plain) = int(&text) {
        return Some(plain);
    }
    let mut seconds = 0f64;
    if text.contains(':') {
        let parts: Vec<u32> = text.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
        let [h, m, s] = match parts[..] {
            [h, m] => [h, m, 0],
            [h, m, s] => [h, m, s],
            _ => return None,
        };
        seconds = f64::from(h) * 3600.0 + f64::from(m) * 60.0 + f64::from(s);
    } else {
        let mut rest = text.strip_prefix("pt").unwrap_or(&text).trim_start();
        while !rest.is_empty() {
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
            let amount: f64 = rest[..end].parse().ok()?;
            let unit = rest[end..].trim_start();
            seconds += amount
                * match unit.chars().next()? {
                    'h' => 3600.0,
                    'm' => 60.0,
                    's' => 1.0,
                    _ => return None,
                };
            rest = unit.trim_start_matches(|c: char| !c.is_ascii_digit());
        }
    }
    (seconds > 0.0 && seconds < 6e6).then(|| ((seconds / 60.0).round() as i32).max(1))
}

/// The day a time such as `2024-05-17 21:03:00` starts with.
fn day_of(s: &str) -> Option<(i32, u8, u8)> {
    let mut parts = s.trim().get(..10)?.split('-');
    let (y, m, d) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    (valid_year(y) && (1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

fn rating_of(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| (0.0..=10.0).contains(v) && !v.is_nan())
}

impl Nfo {
    /// Reads an NFO of the kind a caller wants (`None`: any of the four). The file is cut after its last closing tag
    /// (after the first, for an episode: a file for several episodes holds one document after another).
    pub fn parse(data: &[u8], want: Option<NfoKind>) -> Result<Nfo, xml::XmlError> {
        let cut = match want {
            Some(k) => xml::cut_at_close(data, &format!("</{}>", k.root()), k == NfoKind::Episode),
            None => data,
        };
        let root = xml::parse(cut)?;
        let kind = NfoKind::of_root(&root.name);
        if let Some(k) = want {
            if kind != Some(k) {
                return Err(xml::XmlError {
                    line: root.line,
                    msg: format!("This NFO starts with <{}>, not <{}>", clean::line(&root.name, 40), k.root()),
                });
            }
        } else if kind.is_none() {
            return Err(xml::XmlError {
                line: 1,
                msg: format!(
                    "This NFO starts with <{}>. An NFO here has to be a <movie>, <tvshow>, <episodedetails> or <musicvideo>",
                    clean::line(&root.name, 40)
                ),
            });
        }
        Ok(Nfo::from_root(&root, kind))
    }

    fn from_root(r: &Element, kind: Option<NfoKind>) -> Nfo {
        let t = |name: &str| r.child_text(name);
        let mut n = Nfo {
            kind,
            line: r.line,
            title: clean::line(t("title"), 300),
            original_title: clean::line(t("originaltitle"), 300),
            sort_title: clean::line(t("sorttitle"), 300),
            plot: clean::text(t("plot"), 20000),
            outline: clean::text(t("outline"), 20000),
            tagline: clean::line(t("tagline"), 500),
            genres: clean::list(&r.texts("genre"), 30, 60),
            tags: clean::list(&r.texts("tag"), 50, 60),
            mpaa: clean::line(t("mpaa"), 20),
            studio: clean::line(&r.texts("studio").first().cloned().unwrap_or_default(), 120),
            status: clean::line(t("status"), 40),
            premiered: clean::line(t("premiered"), 20),
            aired: clean::line(t("aired"), 20),
            artist: clean::line(t("artist"), 300),
            album: clean::line(t("album"), 300),
            isrc: clean::line(t("isrc"), 20),
            recording_id: clean::line(t("musicbrainzrecordingid"), 80),
            track_id: clean::line(t("musicbrainztrackid"), 80),
            tmdb_id: clean::provider_id(t("tmdbid")).unwrap_or_default(),
            tvdb_id: clean::provider_id(t("tvdbid")).unwrap_or_default(),
            year: int(t("year")).filter(|y| valid_year(*y)),
            runtime_min: minutes(t("runtime")).filter(|m| (0..=100_000).contains(m)),
            season: int(t("season")).filter(|s| (0..=9999).contains(s)),
            episode: int(t("episode")).filter(|e| (0..=99_999).contains(e)),
            thumbs: r.texts("thumb"),
            fanart: r.child("fanart").map(|f| f.texts("thumb")).unwrap_or_default(),
            people: NfoPeople::from_element(r),
            own: NfoOwn::from_root(r),
            play_count: int(t("playcount")).map_or(0, |n| i64::from(n.clamp(0, 100_000))),
            last_played: day_of(t("lastplayed")),
            ..Nfo::default()
        };
        n.watched = n.play_count > 0 || t("watched").trim().eq_ignore_ascii_case("true");
        n.rating = rating_of(t("rating")).filter(|v| *v > 0.0).or_else(|| {
            r.child("ratings")
                .and_then(|rs| rs.all("rating").find_map(|x| rating_of(x.child_text("value")).filter(|v| *v > 0.0)))
        });
        for u in r.all("uniqueid") {
            if let Some(id) = clean::provider_id(&u.text) {
                n.unique_ids.push((u.attr("type").unwrap_or("").trim().to_lowercase(), id));
            }
        }
        n
    }

    /// The id the NFO gives for a service, if it does.
    pub fn id_of(&self, service: &str) -> Option<&str> {
        self.unique_ids.iter().rev().find(|(t, _)| t == service).map(|(_, id)| id.as_str())
    }

    /// The people it names. `show_dir`: a show's folder, which holds the `.actors` pictures of its episodes.
    pub fn credits(&self, dirs: &[&Path]) -> Vec<CreditIn> {
        let photos = ActorPhotos::read(dirs);
        self.people.credits(self.kind == Some(NfoKind::Episode), Some(&photos))
    }
}

/// What a film's NFO says to put on the item, with the file name's own findings taking priority where the NFO is only a
/// release name. A `None` or empty field says nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// The title.
    pub title: Option<String>,
    /// The sort title.
    pub sort_title: Option<String>,
    /// The year.
    pub year: Option<i32>,
    /// The overview.
    pub overview: Option<String>,
    /// The tagline.
    pub tagline: Option<String>,
    /// Genres (empty: none said).
    pub genres: Vec<String>,
    /// Rating.
    pub rating: Option<f64>,
    /// Content rating.
    pub content_rating: Option<String>,
    /// Studio (a show's network).
    pub studio: Option<String>,
    /// The movie series a `<set>` names (movies).
    pub series: Option<String>,
    /// Status (shows).
    pub status: Option<String>,
    /// Runtime in seconds; the caller takes it only when it has none of its own.
    pub runtime_sec: Option<f64>,
    /// Service and id; a show takes it only when it has none yet.
    pub provider: Option<(String, String)>,
    /// A poster's web address; the caller takes it only when it has no picture.
    pub poster: Option<String>,
    /// A backdrop's web address, taken the same way.
    pub backdrop: Option<String>,
    /// Air date (episodes).
    pub aired: Option<String>,
    /// Season (episodes, with episode).
    pub season: Option<i32>,
    /// Episode (episodes, with season).
    pub episode: Option<i32>,
    /// Artist (music videos).
    pub artist: Option<String>,
    /// Album (music videos).
    pub album: Option<String>,
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}

fn first_web(list: &[String]) -> Option<String> {
    list.iter().find_map(|t| clean::url(t))
}

impl Nfo {
    /// What a film's NFO says. `name_year` is a year already read from the folder or file name, which a downloader's NFO
    /// (its title a release name, its year the day the file came out) does not move.
    pub fn movie_facts(&self, name_year: Option<i32>) -> Facts {
        let mut f = Facts::default();
        let release = release_name(&self.title);
        // A release's file name as the title: the original title when it's a real one, else the title found from the
        // folder or file stays.
        let mut title = self.title.clone();
        if release {
            title = if !self.original_title.is_empty() && !release_name(&self.original_title) {
                self.original_title.clone()
            } else {
                String::new()
            };
        }
        f.title = some(&title);
        f.sort_title = some(&self.sort_title);
        if !(release && name_year.is_some()) {
            f.year = self
                .year
                .or_else(|| self.premiered.get(..4).and_then(|y| y.parse::<i32>().ok()).filter(|y| valid_year(*y)));
        }
        f.overview = some(if self.plot.is_empty() { &self.outline } else { &self.plot });
        f.tagline = some(&self.tagline);
        f.genres = self.genres.clone();
        f.rating = self.rating;
        f.content_rating = some(&self.mpaa);
        f.studio = some(&self.studio);
        f.series = some(&self.own.set);
        f.runtime_sec = self.runtime_min.filter(|m| *m > 0).map(|m| f64::from(m) * 60.0);
        if let Some(id) = self.id_of("tmdb") {
            f.provider = Some(("tmdb".into(), id.to_owned()));
        }
        if !self.tmdb_id.is_empty() {
            f.provider = Some(("tmdb".into(), self.tmdb_id.clone()));
        }
        f.poster = first_web(&self.thumbs);
        f.backdrop = first_web(&self.fanart);
        f
    }

    /// What a tvshow.nfo says.
    pub fn show_facts(&self) -> Facts {
        let mut f = Facts::default();
        if !self.title.is_empty() {
            f.title = Some(self.title.clone());
            f.sort_title = Some(sort_title(&self.title));
        }
        f.year = self
            .year
            .or_else(|| self.premiered.get(..4).and_then(|y| y.parse::<i32>().ok()).filter(|y| valid_year(*y)));
        f.overview = some(&self.plot);
        f.genres = self.genres.clone();
        f.content_rating = some(&self.mpaa);
        f.studio = some(&self.studio);
        f.status = some(&self.status);
        f.rating = self.rating;
        let id = self.id_of("tvdb").map_or_else(|| self.tvdb_id.clone(), str::to_owned);
        if !id.is_empty() {
            f.provider = Some(("tvdb".into(), id));
        }
        f
    }

    /// What an episode's NFO says.
    pub fn episode_facts(&self) -> Facts {
        let mut f = Facts {
            title: some(&self.title),
            overview: some(&self.plot),
            aired: some(&self.aired),
            ..Facts::default()
        };
        if self.season.is_some() && self.episode.is_some() {
            f.season = self.season;
            f.episode = self.episode;
        }
        f.rating = self.rating;
        f.poster = first_web(&self.thumbs);
        f
    }

    /// What a music video's NFO says.
    pub fn music_video_facts(&self) -> Facts {
        Facts {
            title: some(&self.title),
            artist: some(&self.artist),
            album: some(&self.album),
            overview: some(&self.plot),
            year: self.year,
            genres: self.genres.clone(),
            ..Facts::default()
        }
    }

    /// Whether an episode or show NFO has anything to say, as Go's readers answered true or false.
    pub fn says_something(&self) -> bool {
        match self.kind {
            Some(NfoKind::Show) => !self.title.is_empty(),
            Some(NfoKind::Episode) => !self.title.is_empty() || !self.plot.is_empty(),
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- files and settings

/// A library's switch for NFO files: other programs' (a downloader's, a media centre's) are read unless a library says
/// not to. The server's own NFOs are read either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NfoSettings {
    /// Whether NFOs other programs wrote are read.
    pub read_foreign: bool,
}

impl Default for NfoSettings {
    fn default() -> Self {
        NfoSettings { read_foreign: true }
    }
}

/// Whether these bytes carry the server's marker: it wrote this NFO, so it holds what a match said.
pub fn is_ours(bytes: &[u8]) -> bool {
    let m = MARKER.as_bytes();
    bytes.windows(m.len()).any(|w| w == m)
}

/// Whether the NFO file at this path was written by this server.
pub fn file_is_ours(path: &Path) -> bool {
    read_sidecar(path, MAX_NFO).is_ok_and(|b| is_ours(&b))
}

impl NfoSettings {
    /// Whether this NFO may be read for an item of the library.
    pub fn usable(self, path: &Path) -> bool {
        self.read_foreign || file_is_ours(path)
    }

    /// The paths among these that the library reads.
    pub fn usable_of(self, paths: &[std::path::PathBuf]) -> Vec<&std::path::PathBuf> {
        paths.iter().filter(|p| self.usable(p)).collect()
    }
}

/// Reads an NFO file: size limited to 1 MB, read without trust, and a problem names the file and the line. `Ok(None)`
/// for a file that isn't there.
pub fn read_file(path: &Path, want: Option<NfoKind>, settings: NfoSettings) -> Result<Option<Nfo>, Problem> {
    let name = path.to_string_lossy();
    let bytes = match read_sidecar(path, MAX_NFO) {
        Ok(b) => b,
        Err(ReadError::Missing) => return Ok(None),
        Err(e) => return Err(Problem::warning(&name, 0, "", format!("This NFO can't be read: {e}"))),
    };
    if !settings.read_foreign && !is_ours(&bytes) {
        return Ok(None);
    }
    Nfo::parse(&bytes, want).map(Some).map_err(|e| Problem::warning(&name, e.line, "", e.msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie(body: &str) -> Nfo {
        Nfo::parse(
            format!("<?xml version=\"1.0\"?><movie>{body}<year>1978</year></movie>").as_bytes(),
            Some(NfoKind::Movie),
        )
        .unwrap()
    }

    #[test]
    fn a_length_is_read_in_the_unit_it_is_written_in() {
        for (text, is) in
            [("95", 95), ("95 min", 95), ("1h 35m", 95), ("PT1H35M", 95), ("1:35:00", 95), ("635 sec", 11)]
        {
            assert_eq!(minutes(text), Some(is), "{text}");
        }
        for text in ["", "long", "95 parsecs or so", "1:2:3:4", "1e9 h"] {
            assert_eq!(minutes(text), None, "{text}");
        }
    }

    #[test]
    fn a_release_title_gives_way() {
        let shortened = "Invasion.of.the.Body.Snat ... VP.WEB-DL.DD.5.1.H.265-PiRaTeS";
        // The original title is a real one: it's the title.
        let n =
            movie(&format!("<title>{shortened}</title><originaltitle>Invasion of the Body Snatchers</originaltitle>"));
        assert_eq!(n.movie_facts(None).title.as_deref(), Some("Invasion of the Body Snatchers"));
        // No original title: the title from the folder stays.
        let n = movie("<title>Invasion.of.the.Body.Snatchers.1978.1080p.BluRay.x264-GROUP</title>");
        assert_eq!(n.movie_facts(None).title, None);
        // A real title is still taken.
        assert_eq!(movie("<title>Dr. No</title>").movie_facts(None).title.as_deref(), Some("Dr. No"));
    }

    #[test]
    fn a_release_nfo_keeps_the_folders_year() {
        let n = Nfo::parse(
            b"<movie><title>How.the.Grinch.Stole.Chri ... 160p.AAC.2.0.HDR.x265-hallowed</title><originaltitle>How the Grinch Stole Christmas!</originaltitle><year>2024</year><premiered>2024-12-29</premiered></movie>",
            Some(NfoKind::Movie),
        )
        .unwrap();
        let f = n.movie_facts(Some(1966));
        assert_eq!((f.year, f.title.as_deref()), (None, Some("How the Grinch Stole Christmas!")));
        let real =
            Nfo::parse(b"<movie><title>A Real Title</title><year>2001</year></movie>", Some(NfoKind::Movie)).unwrap();
        assert_eq!(real.movie_facts(Some(2000)).year, Some(2001));
        let by_date = Nfo::parse(b"<movie><title>X</title><premiered>1999-05-01</premiered></movie>", None).unwrap();
        assert_eq!(by_date.movie_facts(None).year, Some(1999));
    }

    #[test]
    fn foreign_dialects() {
        let n = Nfo::parse(
            b"<movie><title>T</title><ratings><rating name=\"imdb\" max=\"10\"><value>0</value></rating><rating name=\"x\"><value>7.5</value></rating></ratings>\
              <uniqueid type=\"imdb\">tt1</uniqueid><uniqueid type=\"tmdb\" default=\"true\">808</uniqueid><studio>One</studio><studio>Two</studio>\
              <plot></plot><outline>Short</outline><thumb>https://example.org/p.jpg</thumb><fanart><thumb>file:///etc/passwd</thumb></fanart></movie>\nhttps://example.org/trailing",
            Some(NfoKind::Movie),
        )
        .unwrap();
        let f = n.movie_facts(None);
        assert_eq!(f.rating, Some(7.5));
        assert_eq!(f.provider, Some(("tmdb".into(), "808".into())));
        assert_eq!(f.overview.as_deref(), Some("Short"));
        assert_eq!(f.studio.as_deref(), Some("One"));
        assert_eq!(f.poster.as_deref(), Some("https://example.org/p.jpg"));
        assert_eq!(f.backdrop, None);
    }

    #[test]
    fn show_and_episode() {
        let s = Nfo::parse(b"<tvshow><title>The Lantern Show</title><premiered>2002-03-04</premiered><tvdbid>76163</tvdbid><studio>Net</studio></tvshow>", Some(NfoKind::Show)).unwrap();
        let f = s.show_facts();
        assert_eq!(
            (f.year, f.studio.as_deref(), f.provider),
            (Some(2002), Some("Net"), Some(("tvdb".into(), "76163".into())))
        );
        assert_eq!(f.sort_title.as_deref(), Some("Lantern Show"));
        let e = Nfo::parse(b"<episodedetails><title>One</title><season>1</season><episode>2</episode></episodedetails><episodedetails><title>Two</title></episodedetails>", Some(NfoKind::Episode)).unwrap();
        let f = e.episode_facts();
        assert_eq!((f.title.as_deref(), f.season, f.episode), (Some("One"), Some(1), Some(2)));
        assert!(Nfo::parse(b"<movie/>", Some(NfoKind::Show)).is_err());
        assert!(Nfo::parse(b"<foo/>", None).is_err());
    }

    #[test]
    fn values_are_cleaned_and_bounded() {
        let n = Nfo::parse(b"<movie><title>A <b>B</b>C</title><year>99999</year><rating>11</rating><runtime>-4</runtime><genre>X</genre><genre>x</genre></movie>", None).unwrap();
        assert_eq!(n.title, "A C"); // markup inside is dropped with what it holds
        assert_eq!((n.year, n.rating, n.runtime_min), (None, None, None));
        assert_eq!(n.genres, vec!["X"]);
    }

    #[test]
    fn foreign_nfos_can_be_switched_off() {
        let d = tempfile::tempdir().unwrap();
        let (theirs, ours) = (d.path().join("a.nfo"), d.path().join("b.nfo"));
        std::fs::write(&theirs, "<movie><title>X</title></movie>").unwrap();
        std::fs::write(&ours, format!("<movie><title>Y</title></movie>\n{MARKER}")).unwrap();
        let off = NfoSettings { read_foreign: false };
        assert!(!off.usable(&theirs) && off.usable(&ours) && NfoSettings::default().usable(&theirs));
        assert!(read_file(&theirs, None, off).unwrap().is_none());
        assert_eq!(read_file(&ours, None, off).unwrap().unwrap().title, "Y");
        assert!(read_file(&d.path().join("none.nfo"), None, off).unwrap().is_none());
        std::fs::write(d.path().join("bad.nfo"), "<movie>\n<title>x</movie>").unwrap();
        let p = read_file(&d.path().join("bad.nfo"), None, NfoSettings::default()).unwrap_err();
        assert!(p.line >= 1 && p.file.ends_with("bad.nfo"), "{p}");
        let paths = vec![theirs.clone(), ours.clone()];
        assert_eq!(off.usable_of(&paths), vec![&ours]);
    }

    #[test]
    fn nfo_files_over_a_megabyte_are_not_read() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("big.nfo");
        std::fs::write(&p, format!("<movie><plot>{}</plot></movie>", "x".repeat(1 << 20))).unwrap();
        assert!(read_file(&p, None, NfoSettings::default()).unwrap_err().msg.contains("too big"));
    }

    #[test]
    fn watched_marks_are_read() {
        let read = |x: &str| {
            let n = Nfo::parse(format!("<movie><title>A</title>{x}</movie>").as_bytes(), Some(NfoKind::Movie)).unwrap();
            (n.watched, n.play_count, n.last_played)
        };
        let both = "<watched>true</watched><playcount>2</playcount><lastplayed>2024-05-17 21:03:00</lastplayed>";
        assert_eq!(read(both), (true, 2, Some((2024, 5, 17))));
        assert_eq!(read("<playcount>1</playcount>"), (true, 1, None));
        assert_eq!(
            read("<watched>false</watched><playcount>0</playcount><lastplayed>never</lastplayed>"),
            (false, 0, None)
        );
    }
}
