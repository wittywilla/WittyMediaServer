// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What lies beside a song: booklets and notes to read, how loud it is, and pictures of its artist.
//!
//! Every file is found from a song the viewer may see, stays inside its library's folders, and is opened only when it is
//! a plain file (a link put in its place opens nothing).

use std::{
    collections::HashSet,
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_pictures::{ImageCache, MAX_PICTURE_BYTES, Slots};
use wms_scan::sidecars::loudness::{self, Gains};
use wms_scan::subtitles::decode_text;

use crate::{Error, Ffmpeg, Library, browse_music};

/// The most of a text file that is read.
const MAX_TEXT: u64 = 512 << 10;
/// The most files offered beside a song.
const MAX_EXTRAS: usize = 50;
/// The most entries of a folder looked through.
const MAX_ENTRIES: usize = 5000;
/// The largest `.wittyaudio` read.
const MAX_WITTYAUDIO: u64 = 32 << 20;
/// The pictures an artist's folder can hold.
const ARTIST_PICTURES: [&str; 4] = ["artist.jpg", "artist.jpeg", "artist.png", "artist.webp"];

/// The pictures an album's scans can be.
const PICTURES: [&str; 6] = ["jpg", "jpeg", "jfif", "png", "webp", "gif"];

/// What an extra file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraKind {
    /// A PDF, such as an album's booklet.
    Booklet,
    /// Words to read.
    Text,
    /// A picture, such as a scan of the sleeve. Only an album's files have them.
    Picture,
}

/// A file beside a song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extra {
    /// Its name in the folder.
    pub name: String,
    /// What it is.
    pub kind: ExtraKind,
    /// Its size in bytes.
    pub size: u64,
}

/// An extra file, opened.
#[derive(Debug)]
pub enum ExtraOpened {
    /// A text file's words.
    Text(String),
    /// A booklet, open to be sent, and its size.
    Pdf(File, u64),
}

/// A song's volume correction.
pub type Loudness = Gains;

/// A picture's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureData {
    /// What it is.
    pub mime: &'static str,
    /// The bytes.
    pub data: Vec<u8>,
    /// The picture's file or `cache:` reference, to make smaller copies of.
    pub location: String,
}

/// The kind of an extra by its name.
fn kind_of(name: &str) -> Option<ExtraKind> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => Some(ExtraKind::Booklet),
        "txt" | "md" | "nfo" => Some(ExtraKind::Text),
        _ => None,
    }
}

fn has_ext(name: &str, ext: &str) -> bool {
    let own = Path::new(name).extension().and_then(|e| e.to_str());
    own.is_some_and(|own| own.eq_ignore_ascii_case(ext))
}

/// Opens a file only if it is a plain file, and still the one the name led to: a link swapped in opens nothing.
pub(crate) fn open_plain(path: &Path) -> Option<File> {
    let before = std::fs::symlink_metadata(path).ok()?;
    if !before.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (opened.dev(), opened.ino()) != (before.dev(), before.ino()) {
            return None;
        }
    }
    let after = std::fs::symlink_metadata(path).ok()?;
    (opened.is_file() && after.is_file()).then_some(file)
}

/// The first `cap` bytes of a plain file, or nothing when it is larger.
fn read_whole(path: &Path, cap: u64) -> Option<Vec<u8>> {
    let file = open_plain(path)?;
    let mut data = Vec::new();
    file.take(cap + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= cap).then_some(data)
}

/// Where a path really is, when it is inside one of these folders.
pub(crate) fn inside(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    roots.iter().any(|root| std::fs::canonicalize(root).is_ok_and(|r| real.starts_with(r))).then_some(real)
}

pub(crate) fn roots(c: &Connection, library: i64) -> Result<Vec<PathBuf>, Error> {
    let mut q = c.prepare_cached("SELECT path FROM library_folders WHERE library_id = ?1")?;
    let found = q.query_map([library], |r| r.get::<_, String>(0).map(PathBuf::from))?.collect::<Result<_, _>>()?;
    Ok(found)
}

/// What is read of a kept probe.
#[derive(serde::Deserialize)]
struct Probed {
    #[serde(default)]
    tags: std::collections::BTreeMap<String, String>,
}

/// A song's file and what its probe said.
pub(crate) struct SongFile {
    path: Option<String>,
    probe: Option<String>,
    roots: Vec<PathBuf>,
}

impl SongFile {
    /// A file, with what its probe said and its library's folders.
    pub(crate) fn at(path: String, probe: Option<String>, roots: Vec<PathBuf>) -> SongFile {
        SongFile { path: Some(path), probe, roots }
    }

    fn of(c: &Connection, viewer: &Viewer, song: i64) -> Result<SongFile, Error> {
        let song = browse_music::song(c, viewer, song)?;
        let row: Option<(String, Option<String>)> = c
            .query_row(
                "SELECT path, probe FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
                params![song.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (path, probe) = row.map_or((None, None), |(p, q)| (Some(p), q));
        Ok(SongFile { path, probe, roots: roots(c, song.library_id)? })
    }

    /// The file itself, when it is one on this computer and in the library: not a disc's track or a web address.
    pub(crate) fn local(&self) -> Option<PathBuf> {
        let path = self.path.as_deref().filter(|p| !p.contains("://") && !p.contains("#track="))?;
        inside(Path::new(path), &self.roots).filter(|p| p.is_file())
    }
}

/// The readable files of a folder, without the words that belong to one song, and its pictures when they are wanted.
pub(crate) fn extras_in(dir: &Path, pictures: bool) -> Vec<Extra> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut media = HashSet::new();
    let mut found = Vec::new();
    for entry in entries.take(MAX_ENTRIES).flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let is_picture = || pictures && PICTURES.iter().any(|e| has_ext(&name, e));
        let Some(kind) = kind_of(&name).or_else(|| is_picture().then_some(ExtraKind::Picture)) else {
            media.insert(stem);
            continue;
        };
        // `file_type` doesn't follow links.
        if name.starts_with('.') || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if kind == ExtraKind::Picture && meta.len() > MAX_PICTURE_BYTES as u64 {
            continue;
        }
        found.push((stem, Extra { name, kind, size: meta.len() }));
    }
    // "Song.txt" beside "Song.mp3" is that song's words, which are its lyrics.
    let mut extras: Vec<Extra> = found
        .into_iter()
        .filter(|(stem, e)| e.kind != ExtraKind::Text || !media.contains(stem))
        .map(|(_, e)| e)
        .collect();
    extras.sort_by(|a, b| a.name.cmp(&b.name));
    extras.truncate(MAX_EXTRAS);
    extras
}

/// Opens a file to read. A picture isn't one.
pub(crate) fn open_extra_at(path: &Path, kind: ExtraKind) -> Result<ExtraOpened, Error> {
    let open = open_plain(path).ok_or(Error::NotFound)?;
    match kind {
        ExtraKind::Booklet => {
            let size = open.metadata().map_err(|_| Error::NotFound)?.len();
            Ok(ExtraOpened::Pdf(open, size))
        }
        ExtraKind::Text => {
            let mut data = Vec::new();
            open.take(MAX_TEXT).read_to_end(&mut data).map_err(|_| Error::NotFound)?;
            Ok(ExtraOpened::Text(decode_text(&data)))
        }
        ExtraKind::Picture => Err(Error::NotFound),
    }
}

fn gain(value: &str) -> Option<f64> {
    let number = value.trim().split([' ', 'd', 'D']).next()?;
    number.parse().ok().filter(|v: &f64| (-60.0..=60.0).contains(v))
}

/// Opus keeps its gain in 1/256 dB, aimed 5 dB quieter than ReplayGain.
fn r128(value: &str) -> Option<f64> {
    value.trim().parse::<i16>().ok().map(|n| f64::from(n) / 256.0 + 5.0)
}

fn from_tags<'a>(tags: impl IntoIterator<Item = (&'a String, &'a String)>) -> Gains {
    let mut out = Gains::default();
    let mut opus = Gains::default();
    for (key, value) in tags {
        match key.to_ascii_lowercase().as_str() {
            "replaygain_track_gain" => out.track_db = gain(value),
            "replaygain_album_gain" => out.album_db = gain(value),
            "replaygain_track_peak" => out.track_peak = gain(value).filter(|v| *v >= 0.0),
            "replaygain_album_peak" => out.album_peak = gain(value).filter(|v| *v >= 0.0),
            "r128_track_gain" => opus.track_db = r128(value),
            "r128_album_gain" => opus.album_db = r128(value),
            _ => {}
        }
    }
    out.or(opus)
}

/// A `.wittyaudio` beside the song says first; then the file's own tags, as the scan's probe kept them or, failing that,
/// read from the file.
pub(crate) fn loudness_of(file: &SongFile) -> Gains {
    let path = file.local();
    let mut said = Gains::default();
    if let Some(path) = &path {
        for beside in [path.with_extension("wittyaudio"), path.with_file_name("album.wittyaudio")] {
            if let Some(data) = read_whole(&beside, MAX_WITTYAUDIO) {
                said = said.or(loudness::read(&data));
            }
        }
    }
    if !said.is_empty() {
        return said;
    }
    let probed = file.probe.as_deref().and_then(|p| serde_json::from_str::<Probed>(p).ok());
    let tagged = probed.map(|p| from_tags(&p.tags)).unwrap_or_default();
    if !tagged.is_empty() {
        return tagged;
    }
    let native = path.and_then(|p| wms_scan::music::read_tags_file(&p).ok().flatten());
    native.map(|n| from_tags(&n.tags)).unwrap_or_default()
}

fn mime_of(data: &[u8]) -> Option<&'static str> {
    wms_scan::music::native::sniff_image(data).filter(|m| *m != "image/bmp")
}

pub(crate) fn picture_at(path: &Path) -> Option<PictureData> {
    let data = read_whole(path, MAX_PICTURE_BYTES as u64)?;
    Some(PictureData { mime: mime_of(&data)?, data, location: path.to_string_lossy().into_owned() })
}

/// A picture kept in the image cache.
pub(crate) fn cached_picture(images: &ImageCache, reference: &str) -> Option<PictureData> {
    let data = images.read(reference.strip_prefix("cache:")?).ok()?;
    Some(PictureData { mime: mime_of(&data)?, data, location: reference.to_owned() })
}

/// How many covers are taken out of songs at once: each may hold a large picture, or run FFmpeg.
static COVER_TURNS: LazyLock<Slots> = LazyLock::new(|| Slots::new(2));

/// The cover inside a song's file, kept in the image cache: its `cache:` reference, or nothing when the file holds no
/// picture that can be had. MP3, FLAC and MP4 are read here; other formats need FFmpeg.
///
/// The kept copy is found again by the file's path, size and date, so the song is only opened again when it changes.
/// The caller has checked that the file may be read. This blocks: call it off the async threads.
pub fn song_cover(images: &ImageCache, song: &Path, ffmpeg: Option<&Ffmpeg>) -> Option<String> {
    let meta = std::fs::metadata(song).ok().filter(std::fs::Metadata::is_file)?;
    let mut key = DefaultHasher::new();
    (song, meta.len(), meta.modified().ok()).hash(&mut key);
    let notes = images.dir().join("song-covers");
    let note = notes.join(format!("{:016x}", key.finish()));
    // An empty note: FFmpeg looked, and there was nothing.
    let kept = || {
        let name = std::fs::read_to_string(&note).ok()?;
        if name.is_empty() {
            return Some(None);
        }
        images.path_of(&name).is_ok_and(|p| p.is_file()).then(|| Some(format!("cache:{name}")))
    };
    if let Some(found) = kept() {
        return found;
    }
    let _turn = COVER_TURNS.take();
    // Another request may have taken it out while this one waited.
    if let Some(found) = kept() {
        return found;
    }
    std::fs::create_dir_all(&notes).ok()?;
    let native = wms_scan::music::embedded_picture_file(song).ok().flatten().and_then(|p| images.put(&p.data).ok());
    let native = native.map(|kept| kept.name);
    let taken = match (native, ffmpeg) {
        (Some(name), _) => Some(name),
        (None, Some(run)) => ffmpeg_cover(images, song, &note.with_extension("part"), run),
        // Not noted: FFmpeg may be there next time.
        (None, None) => return None,
    };
    let name = taken.as_deref().unwrap_or_default();
    if let Err(error) = wms_pictures::write_atomic(&note, name.as_bytes()) {
        tracing::warn!(%error, "couldn't note where a song's cover is kept");
    }
    taken.map(|name| format!("cache:{name}"))
}

/// The attached picture of a file as it is, by way of FFmpeg.
fn ffmpeg_cover(images: &ImageCache, song: &Path, out: &Path, run: &Ffmpeg) -> Option<String> {
    let args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"]
        .into_iter()
        .map(str::to_owned)
        .chain([format!("file:{}", song.to_str()?)])
        .chain(["-map", "0:v:0", "-frames:v", "1", "-c:v", "copy", "-f", "image2", "-update", "1"].map(str::to_owned))
        .chain([out.to_str()?.to_owned()])
        .collect();
    let ran = run(&args);
    let data = read_whole(out, MAX_PICTURE_BYTES as u64);
    let _ = std::fs::remove_file(out);
    ran.ok()?;
    images.put(&data?).ok().map(|kept| kept.name)
}

/// Where the pictures of an artist may be, as the database has them.
pub(crate) struct ArtistPlaces {
    pub name: String,
    /// A song's file of theirs.
    song: Option<SongFile>,
    /// An album's cover: where from and where.
    covers: Vec<(String, String)>,
    /// The picture an administrator chose for them.
    chosen: Option<String>,
}

fn places(c: &Connection, viewer: &Viewer, artist: i64) -> Result<ArtistPlaces, Error> {
    let page = crate::browse_music::SongQuery { artist: Some(artist), limit: Some(1), ..Default::default() };
    let library: i64 = c
        .query_row("SELECT library_id FROM items WHERE id = ?1 AND kind = 'artist'", [artist], |r| r.get(0))
        .optional()?
        .ok_or(Error::NotFound)?;
    let page =
        crate::browse_music::song_list(c, viewer, &crate::browse_music::SongQuery { library: Some(library), ..page })?;
    let name: String = c.query_row("SELECT title FROM items WHERE id = ?1", [artist], |r| r.get(0))?;
    let Some(first) = page.rows.first() else { return Err(Error::NotFound) };
    let song = SongFile::of(c, viewer, first.id)?;
    // Covers of the albums the viewer may see.
    let albums = crate::browse_music::AlbumQuery {
        library: Some(library),
        artist: Some(artist),
        sort: crate::browse_music::AlbumSort::Year,
        limit: Some(20),
        ..Default::default()
    };
    let albums = crate::browse_music::album_list(c, viewer, &albums)?.rows;
    let mut covers = Vec::new();
    for album in albums.iter().filter(|a| a.has_picture) {
        let cover: Option<(String, String)> = c
            .query_row(
                "SELECT source, location FROM item_pictures WHERE item_id = ?1 AND role IN ('cover', 'poster')
                 ORDER BY role LIMIT 1",
                [album.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        covers.extend(cover);
    }
    let chosen = c
        .query_row(
            "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = 'cover' AND source = 'you'",
            [artist],
            |r| r.get(0),
        )
        .optional()?;
    Ok(ArtistPlaces { name, song: Some(song), covers, chosen })
}

impl ArtistPlaces {
    /// The picture an administrator chose.
    pub(crate) fn chosen_picture(&self, images: &ImageCache) -> Option<PictureData> {
        let location = self.chosen.as_deref()?;
        if location.starts_with("cache:") {
            return cached_picture(images, location);
        }
        picture_at(&inside(Path::new(location), &self.song.as_ref()?.roots)?)
    }

    /// A picture in the artist's folder, or in the folder of one of their albums.
    pub(crate) fn folder_picture(&self) -> Option<PictureData> {
        let song = self.song.as_ref()?;
        let path = song.local()?;
        let album = path.parent()?;
        [album.parent(), Some(album)]
            .into_iter()
            .flatten()
            .find_map(|dir| ARTIST_PICTURES.iter().find_map(|name| picture_at(&inside(&dir.join(name), &song.roots)?)))
    }

    /// A cover of one of their albums, to stand in.
    pub(crate) fn cover(&self, images: &ImageCache, ffmpeg: Option<&Ffmpeg>) -> Option<PictureData> {
        let roots = &self.song.as_ref()?.roots;
        self.covers.iter().find_map(|(source, location)| {
            if location.starts_with("cache:") {
                return cached_picture(images, location);
            }
            let path = inside(Path::new(location), roots)?;
            if source == "embedded" {
                return cached_picture(images, &song_cover(images, &path, ffmpeg)?);
            }
            picture_at(&path)
        })
    }
}

impl Library {
    /// The files to read beside a song.
    pub async fn song_extras(&self, viewer: &Viewer, song: i64) -> Result<Vec<Extra>, Error> {
        let viewer = viewer.clone();
        let file = self.db.read(move |c| SongFile::of(c, &viewer, song)).await?;
        blocking(move || Ok(file.local().and_then(|p| p.parent().map(|dir| extras_in(dir, false))).unwrap_or_default()))
            .await
    }

    /// One of the files [`Library::song_extras`] lists, by its name. Any other name is not found.
    pub async fn open_extra(&self, viewer: &Viewer, song: i64, name: String) -> Result<ExtraOpened, Error> {
        let viewer = viewer.clone();
        let file = self.db.read(move |c| SongFile::of(c, &viewer, song)).await?;
        blocking(move || {
            let song = file.local().ok_or(Error::NotFound)?;
            let dir = song.parent().ok_or(Error::NotFound)?;
            // Only a name the folder itself gave, so nothing asked for can lead anywhere else.
            let extra = extras_in(dir, false).into_iter().find(|e| e.name == name).ok_or(Error::NotFound)?;
            open_extra_at(&dir.join(&extra.name), extra.kind)
        })
        .await
    }

    /// The volume correction of a song: what its files say, and what was measured for what they don't.
    pub async fn loudness(&self, viewer: &Viewer, song: i64) -> Result<Loudness, Error> {
        let viewer = viewer.clone();
        let read = self.db.read(move |c| {
            let file = SongFile::of(c, &viewer, song)?;
            // What was measured, as the lists have it.
            let kept = browse_music::song(c, &viewer, song)?.loudness;
            Ok::<_, Error>((file, kept))
        });
        let (file, kept) = read.await?;
        blocking(move || Ok(loudness_of(&file).or(kept))).await
    }

    pub(crate) async fn artist_places(&self, viewer: &Viewer, artist: i64) -> Result<ArtistPlaces, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| places(c, &viewer, artist)).await
    }
}

/// File work off the async threads.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work).await.map_err(|_| Error::NotFound)?
}
