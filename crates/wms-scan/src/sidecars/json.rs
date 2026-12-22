// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Details in a JSON file beside a title (LIB-058), read at scan, with the limits every file beside media is read
//! within (LIB-060): a size cap before anything is read, no trust in what is inside, plain text of sensible length
//! out, and a problem that names the file and the line.
//!
//! Two shapes: a title's own details (`<name>.metadata.json`), and what video archivers leave beside a file
//! (`.info.json`, or a plain `.json`), which gives a video's channel, date and tags.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::nfo::Facts;
use super::{MAX_JSON, Problem, ReadError, clean, read_sidecar};
use crate::names::kinds::LibraryKind;

/// The most a video archiver's `.info.json` is read up to: a huge one is mostly comments.
pub const MAX_VIDEO_JSON: u64 = 768 << 10;
/// The most tags, comments and other list entries kept from one file. JSON made of `{},{},...` takes far more room
/// decoded than on disk.
pub const MAX_WORDS: usize = 1000;
/// The most comments kept.
pub const MAX_COMMENTS: usize = 50_000;
/// Free-form extra details are kept only up to this size, in bytes.
pub const MAX_CUSTOM: usize = 16 << 10;

/// Whether a library of this kind reads JSON beside its titles: movies, shows, anime, videos, shorts, channels and
/// music videos.
pub fn json_sidecars_read(kind: LibraryKind) -> bool {
    matches!(
        kind,
        LibraryKind::Movies
            | LibraryKind::Shows
            | LibraryKind::Anime
            | LibraryKind::Videos
            | LibraryKind::Shorts
            | LibraryKind::Channels
            | LibraryKind::Musicvideos
    )
}

/// Where a title's own `.metadata.json` can be, most specific first: `<file>.metadata.json`, `<stem>.metadata.json`,
/// and (for a film) a `metadata.json` in its folder.
pub fn metadata_json_paths(media: &Path, folder_file: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut full = media.as_os_str().to_owned();
    full.push(".metadata.json");
    out.push(PathBuf::from(full));
    out.push(media.with_extension("metadata.json"));
    if folder_file && let Some(dir) = media.parent() {
        out.push(dir.join("metadata.json"));
    }
    out
}

/// Where a video archiver's sidecar can be, in the order they are tried.
pub fn archiver_json_paths(media: &Path) -> Vec<PathBuf> {
    let full = media.as_os_str().to_owned();
    let stem = media.with_extension("");
    let with = |ext: &str| {
        let mut p = full.clone();
        p.push(ext);
        PathBuf::from(p)
    };
    let mut out =
        vec![stem.with_extension("info.json"), with(".info.json"), stem.with_extension("json"), with(".json")];
    out.dedup();
    out
}

/// A title's own details, as a person writes them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SidecarJson {
    /// Title.
    pub title: String,
    /// Sort title.
    pub sort_title: String,
    /// Year.
    pub year: Option<i64>,
    /// Overview; present and empty says nothing.
    pub overview: Option<String>,
    /// Tagline.
    pub tagline: String,
    /// Genres.
    pub genres: Vec<String>,
    /// Rating from 0 to 10.
    pub rating: Option<f64>,
    /// A service.
    pub provider: Option<String>,
    /// Its id.
    pub provider_id: Option<String>,
    /// A web address or a file in the same folder.
    pub poster: String,
    /// The same for a backdrop.
    pub backdrop: String,
}

/// The year range a file may name.
fn valid_year(y: i64) -> bool {
    (1800..=3000).contains(&y)
}

/// Turns a reference to a picture into something safe to use: a web address, or a file inside `dir` (never a link
/// that leads out of it, never an absolute path). "" for anything else.
pub fn art_ref(reference: &str, dir: &Path) -> String {
    let r = reference.trim();
    if r.is_empty() {
        return String::new();
    }
    let low = r.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        return clean::url(r).unwrap_or_default();
    }
    if r.contains(':') || r.starts_with(['\\', '/']) || Path::new(r).is_absolute() {
        return String::new();
    }
    let rel = Path::new(r);
    if rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return String::new();
    }
    let p = dir.join(rel);
    // A link can lead out of the folder with a name that looks harmless.
    if let (Ok(real), Ok(real_dir)) = (std::fs::canonicalize(&p), std::fs::canonicalize(dir))
        && !real.starts_with(real_dir)
    {
        return String::new();
    }
    p.to_string_lossy().into_owned()
}

impl SidecarJson {
    /// Reads the bytes of a file (cap 256 KB checked by the caller or by [`read_file`]).
    pub fn parse(data: &[u8]) -> Result<SidecarJson, (usize, String)> {
        let mut v: SidecarJson = serde_json::from_slice(data).map_err(|e| (e.line(), plain_json_error(&e)))?;
        v.clean();
        Ok(v)
    }

    fn clean(&mut self) {
        self.title = clean::line(&self.title, 300);
        self.sort_title = clean::line(&self.sort_title, 300);
        if self.year.is_some_and(|y| !valid_year(y)) {
            self.year = None;
        }
        if let Some(o) = &self.overview {
            self.overview = Some(clean::text(o, 20000));
        }
        self.tagline = clean::line(&self.tagline, 500);
        self.genres = clean::list(&self.genres, 30, 60);
        if self.rating.is_some_and(|r| !(0.0..=10.0).contains(&r) || r.is_nan()) {
            self.rating = None;
        }
        if let Some(p) = &self.provider {
            self.provider = Some(clean::line(p, 40).to_lowercase());
        }
        if let Some(id) = &self.provider_id {
            self.provider_id = Some(clean::provider_id(id).unwrap_or_default());
        }
    }

    /// What it says to put on the item. `dir` is the folder the file is in, for pictures it names.
    pub fn facts(&self, dir: &Path) -> Facts {
        let mut f = Facts::default();
        // A title that is a release's file name is not a title.
        if !self.title.is_empty() && !crate::names::title::release_name(&self.title) {
            f.title = Some(self.title.clone());
        }
        f.sort_title = (!self.sort_title.is_empty()).then(|| self.sort_title.clone());
        f.year = self.year.and_then(|y| i32::try_from(y).ok());
        f.overview = self.overview.clone().filter(|o| !o.is_empty());
        f.tagline = (!self.tagline.is_empty()).then(|| self.tagline.clone());
        f.genres = self.genres.clone();
        f.rating = self.rating;
        if let (Some(p), Some(id)) = (&self.provider, &self.provider_id)
            && !id.is_empty()
        {
            f.provider = Some((p.clone(), id.clone()));
        }
        let poster = art_ref(&self.poster, dir);
        f.poster = (!poster.is_empty()).then_some(poster);
        let backdrop = art_ref(&self.backdrop, dir);
        f.backdrop = (!backdrop.is_empty()).then_some(backdrop);
        f
    }
}

/// Says what the parser means, for someone who has never read JSON.
pub fn plain_json_error(e: &serde_json::Error) -> String {
    use serde_json::error::Category;
    match e.classify() {
        Category::Eof => "The file ends too soon. Something is missing, probably a closing } or \" at the end".into(),
        Category::Syntax => {
            let m = e.to_string();
            if m.contains("trailing comma") || m.contains("key must be a string") {
                "Something is wrong just before here. Often it's a comma after the last line in the file, which isn't allowed, or a name without \"quotes\"".into()
            } else if m.contains("expected `,` or `}`") {
                "A comma is missing at the end of the line before this one, or a \" that ends the text on it".into()
            } else if m.contains("expected `,` or `]`") {
                "A comma or a closing ] is missing in a list".into()
            } else if m.contains("control character") || m.contains("escape") {
                "There's something a text can't hold as it is. A line break must be written \\n, a \" must be written \\\", and a \\ must be written \\\\".into()
            } else if m.contains("expected value") {
                "This line has something that isn't a value. Text needs \"quotes\", a number doesn't, and a list goes in [square brackets]".into()
            } else if m.contains("trailing characters") {
                "There's something after the closing } at the end of the file. Everything has to be inside the { and }"
                    .into()
            } else {
                format!("This isn't valid JSON: {m}")
            }
        }
        Category::Data => format!("A value here is the wrong kind: {e}"),
        Category::Io => format!("This can't be read: {e}"),
    }
}

/// Reads a title's own details file. `Ok(None)` when it isn't there; a problem names the file and line.
pub fn read_file(path: &Path) -> Result<Option<SidecarJson>, Problem> {
    let name = path.to_string_lossy();
    let bytes = match read_sidecar(path, MAX_JSON) {
        Ok(b) => b,
        Err(ReadError::Missing) => return Ok(None),
        Err(e) => return Err(Problem::warning(&name, 0, "", format!("This file can't be read: {e}"))),
    };
    SidecarJson::parse(&bytes).map(Some).map_err(|(line, msg)| Problem::warning(&name, line, "", msg))
}

// ---------------------------------------------------------------- what archivers write

/// One comment kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comment {
    /// Who wrote it.
    pub author: String,
    /// What it says.
    pub text: String,
    /// When it was written, in seconds since 1970.
    pub written_at: Option<i64>,
    /// How many liked it.
    pub likes: Option<i64>,
}

/// What a video archiver (or a person, in a `.metadata.json`) says about a video. Only plain text of bounded length
/// and web addresses are kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoSidecar {
    /// `title`.
    pub title: String,
    /// `description`, or `overview`.
    pub description: String,
    /// Uploader, channel and creator names and ids.
    pub uploader: String,
    /// `channel`.
    pub channel: String,
    /// `creator`.
    pub creator: String,
    /// `artist` (music videos).
    pub artist: String,
    /// `album`.
    pub album: String,
    /// `platform`, or `extractor_key`, or `extractor`.
    pub platform: String,
    /// `webpage_url` or `url` (a web address only).
    pub url: String,
    /// `upload_date` or `date`, as written.
    pub date: String,
    /// `timestamp`, in seconds since 1970, for a source that gives no date.
    pub at: Option<i64>,
    /// `channel_id`, or `uploader_id`.
    pub channel_id: String,
    /// `channel_url`, or `uploader_url` (a web address only).
    pub channel_url: String,
    /// `handle`, or an `uploader_id` that is one.
    pub handle: String,
    /// `view_count`.
    pub views: i64,
    /// `like_count`.
    pub likes: i64,
    /// `custom`: free details, names and texts, up to [`MAX_CUSTOM`].
    pub custom: std::collections::BTreeMap<String, String>,
    /// `tags`.
    pub tags: Vec<String>,
    /// `categories`.
    pub categories: Vec<String>,
    /// `genres`.
    pub genres: Vec<String>,
    /// `age_limit`.
    pub age_limit: Option<i64>,
    /// `contentRating`.
    pub content_rating: String,
    /// `playlist_title` or `playlist`.
    pub playlist: String,
    /// Comments, up to [`MAX_COMMENTS`].
    pub comments: Vec<Comment>,
}

fn s(v: &Value, key: &str, max: usize) -> String {
    v.get(key).and_then(Value::as_str).map(|x| clean::line(x, max)).unwrap_or_default()
}

fn words(v: &Value, key: &str, max_items: usize, max_len: usize) -> Vec<String> {
    let items: Vec<String> = v
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().take(MAX_WORDS).filter_map(|x| x.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    clean::list(&items, max_items, max_len)
}

impl VideoSidecar {
    /// Reads and cleans one. Types that don't fit are skipped, not an error: archivers write many shapes.
    pub fn parse(data: &[u8]) -> Result<VideoSidecar, (usize, String)> {
        let v: Value = serde_json::from_slice(data).map_err(|e| (e.line(), plain_json_error(&e)))?;
        if !v.is_object() {
            return Err((1, "The whole file has to be one { ... } with names and values inside".into()));
        }
        let first =
            |keys: &[&str], max: usize| keys.iter().map(|k| s(&v, k, max)).find(|x| !x.is_empty()).unwrap_or_default();
        let addr = |keys: &[&str]| {
            keys.iter().filter_map(|k| v.get(k).and_then(Value::as_str)).find_map(clean::url).unwrap_or_default()
        };
        let comments = v
            .get("comments")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .take(MAX_COMMENTS)
                    .filter_map(|c| {
                        Some(Comment {
                            author: clean::line(c.get("author")?.as_str().unwrap_or(""), 200),
                            text: clean::text(c.get("text")?.as_str()?, 10000),
                            written_at: c.get("timestamp").and_then(Value::as_f64).map(|t| t as i64),
                            likes: c.get("like_count").and_then(Value::as_i64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let count = |key: &str| v.get(key).and_then(Value::as_i64).unwrap_or(0).max(0);
        let id = first(&["uploader_id"], 200);
        let mut custom = std::collections::BTreeMap::new();
        let mut room = MAX_CUSTOM;
        for (name, value) in v.get("custom").and_then(Value::as_object).into_iter().flatten() {
            let value = match value {
                Value::String(s) => clean::text(s, 2000),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            let name = clean::line(name, 100);
            // What the quotes and commas of the kept JSON take is counted too.
            let takes = name.len() + value.len() + 8;
            if name.is_empty() || value.is_empty() || takes > room {
                continue;
            }
            room -= takes;
            custom.insert(name, value);
        }
        Ok(VideoSidecar {
            at: v.get("timestamp").and_then(Value::as_f64).filter(|t| *t > 0.0).map(|t| t as i64),
            channel_id: first(&["channel_id", "uploader_id"], 200),
            channel_url: addr(&["channel_url", "uploader_url"]),
            handle: match first(&["handle"], 200) {
                h if h.is_empty() && id.starts_with('@') => id,
                h => h,
            },
            views: count("view_count"),
            likes: count("like_count"),
            custom,
            title: first(&["title", "fulltitle"], 500),
            description: clean::text(
                v.get("overview")
                    .and_then(Value::as_str)
                    .filter(|x| !x.is_empty())
                    .or_else(|| v.get("description").and_then(Value::as_str))
                    .unwrap_or(""),
                20000,
            ),
            uploader: first(&["uploader", "uploader_id"], 500),
            channel: first(&["channel", "channel_id"], 500),
            creator: first(&["creator"], 500),
            artist: first(&["artist"], 500),
            album: first(&["album"], 500),
            platform: first(&["platform", "extractor_key", "extractor"], 500),
            url: addr(&["webpage_url", "url"]),
            date: first(&["upload_date", "date"], 500),
            tags: words(&v, "tags", 200, 100),
            categories: words(&v, "categories", 50, 100),
            genres: words(&v, "genres", 30, 60),
            age_limit: v.get("age_limit").and_then(Value::as_i64),
            content_rating: first(&["contentRating"], 500),
            playlist: first(&["playlist_title", "playlist"], 500),
            comments,
        })
    }

    /// Lays an owner's own `.metadata.json` over what the archiver said: the owner's fields win.
    pub fn overlaid_by(mut self, own: &VideoSidecar) -> VideoSidecar {
        macro_rules! take {
            ($($f:ident),*) => { $( if !own.$f.is_empty() { self.$f = own.$f.clone(); } )* };
        }
        take!(title, description, creator, platform, url, date, tags, genres, content_rating, custom);
        self
    }
}

/// Reads the sidecars of a video: the archiver's first found, then the owner's own `.metadata.json` over it.
pub fn video_sidecar_for(media: &Path) -> (Option<VideoSidecar>, Vec<Problem>) {
    let mut problems = Vec::new();
    let mut read = |p: &Path| -> Option<VideoSidecar> {
        match read_sidecar(p, MAX_VIDEO_JSON) {
            Ok(b) => match VideoSidecar::parse(&b) {
                Ok(v) => Some(v),
                Err((line, msg)) => {
                    problems.push(Problem::warning(&p.to_string_lossy(), line, "", msg));
                    None
                }
            },
            Err(ReadError::Missing) => None,
            Err(e) => {
                problems.push(Problem::warning(&p.to_string_lossy(), 0, "", format!("This file can't be read: {e}")));
                None
            }
        }
    };
    let mut side = archiver_json_paths(media).iter().find_map(|p| read(p));
    for p in metadata_json_paths(media, false) {
        let Some(own) = read(&p) else { continue };
        side = Some(match side {
            None => own,
            Some(s) => s.overlaid_by(&own),
        });
        break;
    }
    (side, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_sidecar_still_reads() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("movie.json");
        std::fs::write(&p, r#"{"title":"Another Made-Up Film","year":2001,"genres":["A","a","B"],"rating":7.5,"provider":"TMDB","providerId":"42","poster":"poster.jpg","backdrop":"../x.jpg"}"#).unwrap();
        let v = read_file(&p).unwrap().unwrap();
        let f = v.facts(d.path());
        assert_eq!(f.title.as_deref(), Some("Another Made-Up Film"));
        assert_eq!((f.year, f.rating, f.genres.len()), (Some(2001), Some(7.5), 2));
        assert_eq!(f.provider, Some(("tmdb".into(), "42".into())));
        assert!(f.poster.unwrap().ends_with("poster.jpg"));
        assert_eq!(f.backdrop, None);
    }

    #[test]
    fn a_large_sidecar_is_not_read() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("movie.json");
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(256 << 20).unwrap();
        assert!(read_file(&p).unwrap_err().msg.contains("too big"));
    }

    #[test]
    fn problems_name_the_line() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("movie.json");
        std::fs::write(&p, "{\n  \"title\": \"x\"\n  \"year\": 3\n}").unwrap();
        let e = read_file(&p).unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.msg.contains("comma"), "{}", e.msg);
        assert!(read_file(&d.path().join("none.json")).unwrap().is_none());
    }

    #[test]
    fn values_are_bounded() {
        let v = SidecarJson::parse(
            br#"{"title":"<b>T</b>","year":99999,"rating":11,"overview":"<script>x</script>fine","providerId":"a b"}"#,
        )
        .unwrap();
        assert_eq!(v.title, "T");
        assert_eq!((v.year, v.rating), (None, None));
        assert_eq!(v.overview.as_deref(), Some("fine"));
        assert_eq!(v.provider_id.as_deref(), Some(""));
        assert!(
            SidecarJson::parse(b"{\"rating\": 1e999}").is_err()
                || SidecarJson::parse(b"{\"rating\": 1e999}").unwrap().rating.is_none()
        );
    }

    #[test]
    fn only_some_libraries_read_json() {
        assert!(
            json_sidecars_read(LibraryKind::Movies)
                && json_sidecars_read(LibraryKind::Musicvideos)
                && json_sidecars_read(LibraryKind::Channels)
        );
        assert!(
            !json_sidecars_read(LibraryKind::Music)
                && !json_sidecars_read(LibraryKind::Books)
                && !json_sidecars_read(LibraryKind::Photos)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_cannot_lead_out_of_the_folder() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("secret.jpg"), b"x").unwrap();
        std::os::unix::fs::symlink(out.path().join("secret.jpg"), d.path().join("poster.jpg")).unwrap();
        assert_eq!(art_ref("poster.jpg", d.path()), "");
        assert_eq!(art_ref("/etc/passwd", d.path()), "");
        assert_eq!(art_ref("C:\\x.jpg", d.path()), "");
        assert_eq!(art_ref("javascript:alert(1)", d.path()), "");
    }

    #[test]
    fn archiver_sidecars_are_cleaned_and_overlaid() {
        let a = VideoSidecar::parse(br#"{"title":"Vid","description":"<i>d</i>","uploader":"U","upload_date":"20240102","tags":["x","X","y"],"webpage_url":"https://e.org/v","url":"javascript:1","comments":[{"author":"a","text":"hi"},{"author":"b"}],"age_limit":"x"}"#).unwrap();
        assert_eq!(
            (a.title.as_str(), a.description.as_str(), a.tags.len(), a.url.as_str(), a.comments.len(), a.age_limit),
            ("Vid", "d", 2, "https://e.org/v", 1, None)
        );
        let own = VideoSidecar::parse(br#"{"title":"Mine"}"#).unwrap();
        let m = a.overlaid_by(&own);
        assert_eq!((m.title.as_str(), m.uploader.as_str()), ("Mine", "U"));
        assert!(VideoSidecar::parse(b"[1]").is_err());
        let d = tempfile::tempdir().unwrap();
        let media = d.path().join("clip.mp4");
        std::fs::write(d.path().join("clip.info.json"), br#"{"title":"Vid","tags":["a"]}"#).unwrap();
        std::fs::write(d.path().join("clip.metadata.json"), br#"{"title":"Mine"}"#).unwrap();
        let (side, problems) = video_sidecar_for(&media);
        assert!(problems.is_empty());
        assert_eq!(side.unwrap().title, "Mine");
    }
}
