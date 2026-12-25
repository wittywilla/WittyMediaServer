// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures of titles (LIB-107 to LIB-115): stale artwork pointed at the next best picture, posters the server makes
//! (a frame from the video, or the title as a poster), thumbnails at the fixed widths, and the cache kept to its
//! limits. The drawing, the sizes and the failure memory are in `wms-pictures`; this is the part that knows items.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use wms_db::rusqlite::params;
use wms_pictures::{
    CacheLimits, FailurePolicy, FileState, Frames, ImageCache, PosterFallback, Rounding, Slots, SmallCopy, StaleArt,
    Thumbnailer, TitlePoster, TrimReport, best_frame, decide_stale_art, find_art, frame_poster, grab_frame,
    is_local_art, local_artwork, made_poster_name, photo_copy, poster_frame_time, render_title_poster, scan_still_time,
    small_copy, thumb_key, wide_poster,
};
use wms_scan::sidecars::pictures::FolderPictures;

use super::Sources;
use crate::{Error, Library};

/// Runs FFmpeg with these arguments and says why it failed. Cheap to share.
pub type Ffmpeg = Arc<dyn Fn(&[String]) -> Result<(), String> + Send + Sync>;

/// Where a picture of an item is: a `cache:` reference is in the image cache, anything else is a path.
pub fn picture_path(images: &ImageCache, location: &str) -> Option<PathBuf> {
    match location.strip_prefix("cache:") {
        Some(name) => images.path_of(name).ok(),
        None => Some(PathBuf::from(location)),
    }
}

/// The caches of pictures: artwork, small copies and thumbnails, with their limits.
#[derive(Debug)]
pub struct PictureStore {
    images: ImageCache,
    cache_dir: PathBuf,
    thumbs: Thumbnailer,
    slots: Slots,
    limits: CacheLimits,
    rounding: Rounding,
    /// The files, as they were, whose failure was logged.
    told: Mutex<HashSet<(String, i64, u64)>>,
}

/// The most failures remembered as logged; past it, it starts anew.
const MOST_TOLD: usize = 10_000;

/// What a video still is made from.
#[derive(Debug, Clone)]
pub struct StillOf<'a> {
    /// What FFmpeg is given to read.
    pub input: &'a [String],
    /// The file's path, date and size, which name the still.
    pub path: &'a str,
    /// The file's date, in seconds.
    pub mtime: i64,
    /// The file's size.
    pub size: u64,
    /// The film's length in seconds.
    pub runtime_sec: f64,
}

impl PictureStore {
    /// Caches in `cache_dir` (`thumbs`, `stills`, `lists`), with artwork in `images`. `turns` is how many pictures
    /// are made at once.
    pub fn new(cache_dir: impl Into<PathBuf>, images: ImageCache, turns: usize) -> Self {
        let cache_dir = cache_dir.into();
        let slots = Slots::new(turns.max(1));
        let thumbs = Thumbnailer::new(cache_dir.join("thumbs"), slots.clone(), FailurePolicy::default());
        PictureStore {
            images,
            cache_dir,
            thumbs,
            slots,
            limits: CacheLimits::default(),
            rounding: Rounding::Up,
            told: Mutex::default(),
        }
    }

    /// With other limits.
    pub fn with_limits(mut self, limits: CacheLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Where a picture of an item is, as [`picture_path`] says.
    pub fn path_of(&self, location: &str) -> Option<PathBuf> {
        picture_path(&self.images, location)
    }

    /// A smaller copy of a poster or cover, made the first time it is asked for (LIB-111, LIB-112). A width is put
    /// on the fixed list; one wider than the widest gets the widest copy, never the original.
    pub fn small(&self, location: &str, width: u32) -> Result<SmallCopy, Error> {
        let path = self.path_of(location).ok_or(Error::NotFound)?;
        small_copy(&path, location, self.images.dir(), width, self.rounding, &self.slots)
            .map_err(|e| Error::invalid("picture", e.to_string()))
    }

    /// A copy of a photo turned `turn` degrees clockwise, sized for the ask. `None` when it can't be read, so that
    /// the picture is sent as it is.
    pub fn turned(&self, at: &std::path::Path, turn: u32, width: Option<u32>, height: Option<u32>) -> Option<PathBuf> {
        wms_pictures::turned_copy(at, self.images.dir(), turn, width, height, &self.slots).ok()
    }

    /// A photo's own picture, small and upright, with nothing the camera noted. Made the first time it is asked for and
    /// kept; a file that keeps failing is given up.
    pub fn photo(
        &self,
        of: &StillOf<'_>,
        turn: u32,
        (width, height): (Option<u32>, Option<u32>),
        run: Option<&Ffmpeg>,
    ) -> Result<PathBuf, Error> {
        let key = thumb_key(&format!("photo:{}|r{turn}|h{height:?}", of.path), of.mtime, of.size, width.unwrap_or(0));
        self.thumbs
            .get(&key, |out| {
                let run = run.map(|r| &**r as &dyn Fn(&[String]) -> Result<(), String>);
                photo_copy(Path::new(of.path), out, turn, width, height, run).map_err(|e| e.to_string())
            })
            .map_err(|e| self.unmade(of, &e))
    }

    /// A video still for a thumbnail, made the first time it is asked for and kept; a file that keeps failing is
    /// given up (LIB-110, LIB-113, LIB-114).
    pub fn video_still(&self, of: &StillOf<'_>, width: u32, run: &Ffmpeg) -> Result<PathBuf, Error> {
        let key = thumb_key(of.path, of.mtime, of.size, width);
        let at = scan_still_time(of.runtime_sec);
        self.thumbs
            .get(&key, |out| grab_frame(&**run, of.input, at, width, out).map_err(|e| e.to_string()))
            .map_err(|e| self.unmade(of, &e))
    }

    /// A still of a video at a moment in it (a chapter's picture), made the first time it is asked for and kept, a few
    /// at a time like any thumbnail. The moment is part of what names the still.
    pub fn video_still_at(&self, of: &StillOf<'_>, at_sec: f64, width: u32, run: &Ffmpeg) -> Result<PathBuf, Error> {
        let at_sec = at_sec.max(0.0);
        let key = thumb_key(&format!("{}@{}", of.path, (at_sec * 1000.0).round() as i64), of.mtime, of.size, width);
        self.thumbs
            .get(&key, |out| grab_frame(&**run, of.input, at_sec, width, out).map_err(|e| e.to_string()))
            .map_err(|e| self.unmade(of, &e))
    }

    /// A picture that can't be made, logged once for a file until the file changes: a page asks for it at every visit.
    fn unmade(&self, of: &StillOf<'_>, error: &wms_pictures::PictureError) -> Error {
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        if told.len() >= MOST_TOLD {
            told.clear();
        }
        if told.insert((of.path.to_owned(), of.mtime, of.size)) {
            tracing::warn!(path = of.path, %error, "no picture can be made of a file");
        }
        Error::invalid("picture", error.to_string())
    }

    /// The thumbnail maker, for its failure log.
    pub fn thumbnailer(&self) -> &Thumbnailer {
        &self.thumbs
    }

    /// Trims what can be made again to its limits (LIB-115); a scan does this when it ends. Artwork is never trimmed.
    pub fn trim(&self) -> TrimReport {
        self.images.trim(&self.cache_dir, &self.limits)
    }
}

/// What making posters did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PosterReport {
    /// Posters made from a frame of the video.
    pub frames: usize,
    /// Posters made from the title's own words.
    pub titles: usize,
    /// Titles left without, as the setting says (or for want of FFmpeg).
    pub left: usize,
}

/// What a poster for a film can be made from.
struct Film {
    title: String,
    year: Option<i64>,
    runtime: f64,
    /// Its media file, or nothing for a show.
    media: String,
    /// Its wide picture on disk, when it has one.
    wide: Option<PathBuf>,
}

/// Part of the name of a poster made from a film, so that one made another way is another file.
const FILM_POSTER: &str = "film-poster-1";

/// How the name of a frame chosen by looking starts, which tells it from one taken blind.
pub(super) const LOOKED_AT: &str = "thumb-f1-";

/// What names a file as it is now.
fn as_it_is(path: &Path) -> String {
    format!("{}|{}|{}", path.display(), mtime_secs(path), std::fs::metadata(path).map_or(0, |m| m.len()))
}

/// Draws a picture into the image cache under `name`, unless it is there already. `false` when it couldn't be.
async fn keep_made(s: &Sources, name: String, draw: impl FnOnce() -> Option<Vec<u8>> + Send + 'static) -> bool {
    let cache = s.images.clone();
    tokio::task::spawn_blocking(move || {
        cache.contains(&name)
            || draw().is_some_and(|bytes| {
                cache.path_of(&name).ok().is_some_and(|path| wms_pictures::write_atomic(&path, &bytes).is_ok())
            })
    })
    .await
    .unwrap_or(false)
}

/// The poster of a film that has none anywhere: its best frame; else its wide picture cut to shape with its name; else,
/// when it gave only poor frames, its name alone. Gives the cache name and the picture's source. `None` leaves the
/// title for another scan: nothing to make it from, or someone is watching. A file that hasn't changed is never read
/// for frames twice.
async fn film_poster(s: &Sources, ffmpeg: Option<Ffmpeg>, of: Film) -> Option<(String, &'static str)> {
    let words = TitlePoster {
        title: of.title.chars().take(120).collect(),
        line: of.year.filter(|y| *y > 0).map(|y| y.to_string()).unwrap_or_default(),
        hue: None,
        frame: false,
    };
    let mut poor = false;
    if let (Some(run), false) = (ffmpeg, of.media.is_empty()) {
        let key = hex(&Sha256::digest(format!("{FILM_POSTER}|{}", as_it_is(Path::new(&of.media)))));
        let name = format!("{LOOKED_AT}{}.jpg", &key[..20]);
        if s.images.contains(&name) {
            return Some((name, "frame"));
        }
        let watched = s.watched.clone();
        let watching = move || watched.as_ref().is_some_and(|w| w());
        // Someone watching has the disk and the processor to themselves.
        if watching() {
            return None;
        }
        let (cache, input, runtime) = (s.images.clone(), vec!["-i".to_string(), of.media.clone()], of.runtime);
        let kept = name.clone();
        let found = tokio::task::spawn_blocking(move || {
            let path = cache.path_of(&kept).ok()?;
            let work = path.with_extension("work.jpg");
            Some(match best_frame(&*run, &input, runtime, &work, &watching)? {
                Frames::Good(frame) => {
                    let bytes = frame_poster(&frame).ok()?;
                    wms_pictures::write_atomic(&path, &bytes).ok()?;
                    Frames::Good(frame)
                }
                other => other,
            })
        })
        .await
        .ok()
        .flatten();
        match found {
            Some(Frames::Good(_)) => return Some((name, "frame")),
            Some(Frames::Poor) => poor = true,
            Some(Frames::Unreadable) => {}
            None => return None,
        }
    }
    if let Some(wide) = of.wide {
        let key = hex(&Sha256::digest(format!("{FILM_POSTER}|{}|{}|{}", as_it_is(&wide), words.title, words.line)));
        let name = format!("thumb-{}.jpg", &key[..20]);
        let (p, from) = (words.clone(), wide);
        let draw = move || {
            let bytes = wms_scan::sidecars::pictures::read_picture(&from).ok()?.0;
            let img = wms_pictures::decode(std::io::Cursor::new(bytes), wms_pictures::MAX_ART_PIXELS).ok()?;
            wide_poster(&img, &p).ok()
        };
        if keep_made(s, name.clone(), draw).await {
            return Some((name, "made"));
        }
    }
    if poor {
        let name = made_poster_name(&words, true);
        if keep_made(s, name.clone(), move || render_title_poster(&words, None).ok()).await {
            return Some((name, "made"));
        }
    }
    None
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// When a file last changed, in seconds, as a thumbnail key wants it.
pub fn mtime_secs(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

impl Library {
    /// Points a poster or backdrop whose picture beside the media was renamed or removed at the next best picture
    /// (LIB-107). A picture missing while its media is missing too is a drive that is away, and stays. With nothing
    /// else to point at, the picture is forgotten and the next scan makes a poster. Returns how many changed.
    pub async fn fix_stale_art(&self, library: i64) -> Result<usize, Error> {
        type Row = (i64, String, String, String);
        let rows: Vec<(Row, String)> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT p.item_id, p.role, p.location,
                        coalesce((SELECT path FROM media_files m WHERE m.item_id = p.item_id AND m.missing = 0
                                  ORDER BY part LIMIT 1), ''), i.kind
                     FROM item_pictures p JOIN items i ON i.id = p.item_id
                     WHERE i.library_id = ?1 AND p.role IN ('poster', 'backdrop', 'thumbnail')",
                )?;
                let rows = stmt
                    .query_map([library], |r| {
                        Ok(((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), r.get::<_, String>(4)?))
                    })?
                    .collect::<Result<Vec<(Row, String)>, _>>()?;
                Ok::<_, Error>(rows)
            })
            .await?;
        let is_file = |p: &Path| p.is_file();
        let mut todo: Vec<Row> = Vec::new();
        for ((item, role, stored, media), kind) in rows {
            // A film's or a show's picture has a shape to keep, as the scan has it.
            let shaped = matches!(kind.as_str(), "movie" | "video" | "show" | "extra");
            if !is_local_art(&stored) {
                continue;
            }
            let media_path = Path::new(&media);
            let media_state = if media.is_empty() { FileState::Unknown } else { FileState::of(media_path) };
            let found = match (media_path.parent(), media_path.file_stem()) {
                (Some(dir), Some(stem)) if media_state == FileState::Present => {
                    let base = stem.to_string_lossy();
                    match role.as_str() {
                        "poster" if shaped => FolderPictures::read(dir).poster(&base).map(Path::to_path_buf),
                        "backdrop" if shaped => FolderPictures::read(dir).backdrop(&base).map(Path::to_path_buf),
                        "poster" => local_artwork(dir, &base, &is_file).0,
                        "backdrop" => local_artwork(dir, &base, &is_file).1,
                        _ => find_art(dir, &[&format!("{base}-thumb")], &is_file),
                    }
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
                }
                _ => String::new(),
            };
            if let StaleArt::Replace(next) =
                decide_stale_art(&stored, FileState::of(Path::new(&stored)), media_state, &found)
            {
                todo.push((item, role, stored, next));
            }
        }
        if todo.is_empty() {
            return Ok(0);
        }
        let mut touched: Vec<i64> = todo.iter().map(|t| t.0).collect();
        touched.sort_unstable();
        touched.dedup();
        let n = self
            .db
            .write(move |tx| {
                let mut n = 0;
                for (item, role, stored, next) in todo {
                    // A scan or an edit may have changed it since: only what still holds the old picture is changed.
                    n += if next.is_empty() {
                        tx.execute(
                            "DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2 AND location = ?3",
                            params![item, role, stored],
                        )?
                    } else {
                        tx.execute(
                            "UPDATE item_pictures SET location = ?4, source = 'beside'
                             WHERE item_id = ?1 AND role = ?2 AND location = ?3",
                            params![item, role, stored, next],
                        )?
                    };
                }
                Ok::<_, Error>(n)
            })
            .await?;
        if n > 0 {
            self.items_changed(library, &touched).await;
        }
        Ok(n)
    }

    /// Where a wide picture is on disk.
    fn wide_of(&self, location: &str, s: &Sources) -> Option<PathBuf> {
        let at = match location.strip_prefix("cache:") {
            Some(name) => s.images.path_of(name).ok()?,
            None if location.is_empty() => return None,
            None => PathBuf::from(location),
        };
        at.is_file().then_some(at)
    }

    /// Gives titles with no poster the one the "noPoster" setting says (LIB-108): a frame from the video, the title
    /// as a poster, or nothing. An episode with no still gets a frame as its thumbnail when the setting says frames
    /// (a title card isn't a still), as the first server did after a scan. A person's choice, a service's picture and one beside the media are never replaced.
    /// `ffmpeg` runs FFmpeg for frames; without it a frame can't be taken and the title is left for the next time.
    pub async fn make_posters(&self, library: i64, s: &Sources, ffmpeg: Option<Ffmpeg>) -> Result<PosterReport, Error> {
        self.make_posters_of(library, Vec::new(), s, ffmpeg).await
    }

    /// The same for these titles only; none named is all of them.
    pub async fn make_posters_of(
        &self,
        library: i64,
        only: Vec<i64>,
        s: &Sources,
        ffmpeg: Option<Ffmpeg>,
    ) -> Result<PosterReport, Error> {
        type Row = (i64, String, Option<i64>, Option<i64>, String, bool, String);
        let rows: Vec<Row> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT i.id, i.title, i.year, i.runtime_ms,
                        coalesce((SELECT path FROM media_files m WHERE m.item_id = i.id AND m.missing = 0
                                  ORDER BY part LIMIT 1), ''), i.kind = 'episode',
                        coalesce((SELECT location FROM item_pictures b WHERE b.item_id = i.id
                                  AND b.role = 'backdrop'), '')
                     FROM items i WHERE i.library_id = ?1 AND i.kind IN ('movie', 'video', 'show', 'episode')
                       AND i.missing = 0 AND (?2 = '[]' OR i.id IN (SELECT value FROM json_each(?2)))
                       AND NOT EXISTS (SELECT 1 FROM item_pictures p WHERE p.item_id = i.id
                                       AND p.role = CASE WHEN i.kind = 'episode' THEN 'thumbnail' ELSE 'poster' END)",
                )?;
                let rows = stmt
                    .query_map(params![library, serde_json::json!(only).to_string()], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
                    })?
                    .collect::<Result<Vec<Row>, _>>()?;
                Ok::<_, Error>(rows)
            })
            .await?;
        let mut rep = PosterReport::default();
        let mut made: Vec<(i64, String, &'static str, &'static str)> = Vec::new();
        for (id, title, year, runtime, media, episode, backdrop) in rows {
            let role = if episode { "thumbnail" } else { "poster" };
            let runtime = runtime.unwrap_or(0) as f64 / 1000.0;
            match s.settings.no_poster.fallback(&title, year.map(|y| y as i32), false) {
                PosterFallback::Title(_) if episode => rep.left += 1,
                PosterFallback::Nothing => rep.left += 1,
                PosterFallback::Title(p) => {
                    let name = made_poster_name(&p, true);
                    if keep_made(s, name.clone(), move || render_title_poster(&p, None).ok()).await {
                        made.push((id, format!("cache:{name}"), "made", role));
                        rep.titles += 1;
                    }
                }
                PosterFallback::Frame if episode => {
                    let (Some(run), false) = (ffmpeg.clone(), media.is_empty()) else {
                        rep.left += 1;
                        continue;
                    };
                    let key = hex(&Sha256::digest(format!("frame|{media}")));
                    let name = format!("thumb-{}.jpg", &key[..20]);
                    let Ok(path) = s.images.path_of(&name) else { continue };
                    let at = poster_frame_time(runtime);
                    let input = vec!["-i".to_string(), media.clone()];
                    let ok = tokio::task::spawn_blocking(move || grab_frame(&*run, &input, at, 600, &path).is_ok())
                        .await
                        .unwrap_or(false);
                    if ok {
                        made.push((id, format!("cache:{name}"), "frame", role));
                        rep.frames += 1;
                    } else {
                        rep.left += 1;
                    }
                }
                PosterFallback::Frame => {
                    let wide = self.wide_of(&backdrop, s);
                    let of = Film { title, year, runtime, media, wide };
                    match film_poster(s, ffmpeg.clone(), of).await {
                        Some((name, source)) => {
                            made.push((id, format!("cache:{name}"), source, role));
                            if source == "frame" {
                                rep.frames += 1;
                            } else {
                                rep.titles += 1;
                            }
                        }
                        None => rep.left += 1,
                    }
                }
            }
        }
        if !made.is_empty() {
            self.db
                .write(move |tx| {
                    for (id, location, source, role) in made {
                        tx.execute(
                            "INSERT OR IGNORE INTO item_pictures (item_id, role, source, location)
                             VALUES (?1, ?4, ?2, ?3)",
                            params![id, source, location, role],
                        )?;
                    }
                    Ok::<_, Error>(())
                })
                .await?;
            self.core.tell(wms_core::Change::Items { library });
        }
        Ok(rep)
    }
}
