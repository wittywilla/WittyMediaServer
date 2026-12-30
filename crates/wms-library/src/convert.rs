// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Converting a library between what lies beside the media and `.wittyinfo` files (LIB-057, RT4-162 to 164). Gathering
//! puts what lies beside each title in its file: an NFO's details, the usual pictures, a `.skip.json`'s or `.edl`'s
//! skips and, if asked, text subtitle files; a show's `tvshow.nfo` and pictures go in the show's file and a season's
//! poster in the season's; an album's cover and a song's `.lrc` lyrics go in `.wittyaudio` files. Spreading writes
//! them back out: skips, subtitles and pictures beside the media, and the NFO from what the title holds. What a file
//! already says is never replaced by what lies beside it. The names a title's service has for it in other languages go in
//! its file as well ([`crate::other_titles`]). The old files stay, unless asked to retire them: each one
//! taken in (or the `.wittyinfo`, when spreading) is then renamed to `<name>.bak`, which a scan doesn't read.
//! Jellyfin's seek previews, if asked, are copied beside the video ([`crate::previews`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use witty_format::edit::SUBTITLE_EXTS;
use witty_format::{Package, info};
use wms_db::rusqlite::params;
use wms_scan::markers::{self, Kind, Marker, Source};
use wms_scan::sidecars::nfo::{self, NfoKind, NfoSettings};
use wms_scan::sidecars::nfo_write::write_beside;
use wms_scan::sidecars::pictures::{self, FolderPictures, Role};
use wms_scan::subtitles::{RealFs, SubtitleFile, find_subtitles};

use crate::describe::Sources;
use crate::describe::metafolder::StopFlag;
use crate::wittyinfo::{InfoTarget, LoadedInfo};
use crate::{Error, Library, other_titles, previews};

/// How to convert.
#[derive(Debug, Clone, Default)]
pub struct ConvertOptions {
    /// Also take in (or write out) text subtitle files.
    pub subtitles: bool,
    /// Also take over the seek previews Jellyfin keeps beside a video.
    pub previews: bool,
    /// Take them over even where they couldn't be matched with the video. Such ones never retire Jellyfin's.
    pub unsure_previews: bool,
    /// FFmpeg, to match them with the video.
    pub tools: Option<wms_media::Tools>,
    /// Rename what was converted from to `.bak`.
    pub retire: bool,
    /// `.wittyinfo` files may be written beside the media; otherwise the server keeps them.
    pub beside: bool,
    /// The server's version.
    pub tool_version: String,
    /// When, as the files stamp it.
    pub at: String,
    /// `wittyinfo` (films, episodes and shows) or `wittyaudio` (songs and albums); none is both.
    pub format: Option<String>,
}

impl ConvertOptions {
    fn does(&self, format: &str) -> bool {
        self.format.as_deref().is_none_or(|f| f == format)
    }
}

/// What a conversion did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConvertReport {
    /// Films and episodes looked at.
    pub titles: i64,
    /// Shows looked at.
    pub shows: i64,
    /// Titles, shows, albums and songs that gained something.
    pub converted: i64,
    /// Films and episodes that gained something.
    pub titles_converted: i64,
    /// Shows that gained something.
    pub shows_converted: i64,
    /// Songs looked at.
    pub songs: i64,
    /// Songs that gained their lyrics.
    pub songs_converted: i64,
    /// Albums looked at.
    pub albums: i64,
    /// Albums that gained something.
    pub albums_converted: i64,
    /// Had nothing to convert.
    pub unchanged: i64,
    /// Could not be converted.
    pub failed: i64,
    /// Files renamed to `.bak`.
    pub retired: i64,
    /// What went wrong, for the log: at most 20.
    pub errors: Vec<String>,
    /// Films and episodes whose seek previews were taken over.
    #[serde(default)]
    pub previews: i64,
    /// How many had previews, or a folder of them, that stayed as they were.
    #[serde(default)]
    pub previews_left: i64,
    /// Why, for the first of them.
    #[serde(default)]
    pub left: Vec<Left>,
}

/// Something that stayed as it was, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Left {
    /// The title's name.
    pub title: String,
    /// Why, in a sentence.
    pub why: String,
}

/// How many titles a report says why of.
const MOST_LEFT: usize = 50;

impl ConvertReport {
    fn fail(&mut self, what: &str, why: impl std::fmt::Display) {
        self.failed += 1;
        if self.errors.len() < 20 {
            self.errors.push(format!("{what}: {why}"));
        }
    }
}

/// How much a conversion would find, for setup to offer it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(missing_docs)]
pub struct ConvertCounts {
    pub titles: i64,
    pub with_nfo: i64,
    pub with_art: i64,
    pub with_skips: i64,
    pub with_previews: i64,
    pub with_info: i64,
    pub shows: i64,
    pub shows_with_info: i64,
    pub shows_with_nfo: i64,
    pub songs: i64,
    pub songs_with_lyrics: i64,
    pub songs_with_info: i64,
    pub albums: i64,
    pub albums_with_art: i64,
    pub albums_with_info: i64,
    pub libraries: i64,
    pub read_only_libraries: i64,
}

/// How long counting may take before it answers with what it has.
const COUNT_FOR: Duration = Duration::from_secs(15);

/// What lies beside a film or an episode that a file can hold.
#[derive(Debug, Default)]
struct Beside {
    nfo: Option<PathBuf>,
    art: Vec<(&'static str, PathBuf)>,
    skips: Option<PathBuf>,
    subtitles: Vec<SubtitleFile>,
}

impl Beside {
    fn any(&self) -> bool {
        self.nfo.is_some() || !self.art.is_empty() || self.skips.is_some() || !self.subtitles.is_empty()
    }
}

fn plain(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

fn beside_item(media: &Path, episode: bool, subtitles: bool) -> Beside {
    let mut out = Beside::default();
    let Some(dir) = media.parent() else { return out };
    let base = media.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let nfos = if episode {
        vec![dir.join(format!("{base}.nfo"))]
    } else {
        vec![dir.join(format!("{base}.nfo")), dir.join("movie.nfo")]
    };
    out.nfo = nfos.into_iter().find(|p| plain(p));
    let folder = FolderPictures::read(dir);
    let roles: &[(&'static str, Role)] =
        if episode { &[("thumb", Role::Thumb)] } else { &[("poster", Role::Poster), ("backdrop", Role::Backdrop)] };
    for (name, role) in roles {
        let found = match role {
            Role::Poster => folder.poster(&base),
            Role::Backdrop => folder.backdrop(&base),
            Role::Thumb => folder.find(*role, &base),
        };
        if let Some(p) = found {
            out.art.push((name, p.to_path_buf()));
        }
    }
    let stem = dir.join(&base);
    let name = |ext: &str| PathBuf::from(format!("{}{ext}", stem.to_string_lossy()));
    let media_named = |ext: &str| PathBuf::from(format!("{}{ext}", media.to_string_lossy()));
    out.skips = [name(".skip.json"), media_named(".skip.json"), name(".edl"), media_named(".edl")]
        .into_iter()
        .find(|p| plain(p));
    if subtitles {
        out.subtitles = find_subtitles(&RealFs, media)
            .into_iter()
            .filter(|f| SUBTITLE_EXTS.iter().any(|e| f.path.to_string_lossy().to_ascii_lowercase().ends_with(e)))
            .collect();
    }
    out
}

/// Text no longer than a field holds, without control characters.
fn clip(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).take(max).collect::<String>().trim().to_owned()
}

/// Puts what an NFO says in the file's details, for what they don't say yet.
fn take_details(a: &mut Package, facts: &nfo::Facts) -> Result<bool, String> {
    let manifest = &a.doc.manifest;
    let part = |key: &str| manifest.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
    let (mut details, mut work) = (part("details"), part("work"));
    let (before, mut ids_added) = (details.len(), false);
    let mut put = |key: &str, value: Value| {
        if !details.contains_key(key) && !value.is_null() && value != json!("") && value != json!([]) {
            details.insert(key.to_owned(), value);
        }
    };
    let text = |t: &Option<String>, max| json!(t.as_deref().map(|t| clip(t, max)).unwrap_or_default());
    put("title", text(&facts.title, 200));
    put("sortTitle", text(&facts.sort_title, 200));
    put("year", json!(facts.year.filter(|y| (1000..=9999).contains(y))));
    put("overview", text(&facts.overview, 20_000));
    put("tagline", text(&facts.tagline, 200));
    put("genres", json!(facts.genres.iter().take(50).map(|g| clip(g, 200)).collect::<Vec<_>>()));
    put("contentRating", text(&facts.content_rating, 200));
    if let Some(s) = &facts.studio {
        put("studios", json!([clip(s, 200)]));
    }
    if let Some((provider, id)) = &facts.provider {
        let ids = work.entry("ids").or_insert_with(|| json!({}));
        if let Some(ids) = ids.as_object_mut()
            && !ids.contains_key(provider.as_str())
        {
            ids.insert(provider.as_str().to_owned(), json!(clip(id, 200)));
            ids_added = true;
        }
    }
    let changed = details.len() > before;
    if !changed && !ids_added {
        return Ok(false);
    }
    a.change(|m| {
        if changed {
            m.insert("details".into(), Value::Object(details));
        }
        if ids_added {
            m.insert("work".into(), Value::Object(work));
        }
    })
    .map_err(|e| e.to_string())?;
    Ok(true)
}

fn take_picture(a: &mut Package, role: &str, path: &Path) -> Result<bool, String> {
    if !a.pictures_of(role).is_empty() {
        return Ok(false);
    }
    let (bytes, ext) = pictures::read_picture(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if ext == ".gif" {
        return Ok(false);
    }
    a.put_picture(role, bytes, false).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

fn segments_from(markers: &[Marker]) -> Vec<Value> {
    markers
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut s =
                json!({"id": format!("s{}", i + 1), "type": m.kind.as_str(), "start": m.start_ms as f64 / 1000.0});
            if m.end_ms > m.start_ms {
                s["end"] = json!(m.end_ms as f64 / 1000.0);
            }
            if !m.label.is_empty() {
                s["label"] = json!(clip(&m.label, 200));
            }
            s
        })
        .collect()
}

fn list_len(a: &Package, key: &str) -> usize {
    a.doc.manifest.get(key).and_then(Value::as_array).map_or(0, Vec::len)
}

/// Takes what lies beside a film or an episode into its file; says which files it used.
fn gather_item(a: &mut Package, b: &Beside, episode: bool, duration_ms: i64) -> (Vec<PathBuf>, Vec<String>) {
    let (mut used, mut errors) = (Vec::new(), Vec::new());
    if let Some(p) = &b.nfo {
        let want = if episode { NfoKind::Episode } else { NfoKind::Movie };
        match nfo::read_file(p, Some(want), NfoSettings { read_foreign: true }) {
            Ok(Some(n)) => {
                let facts = if episode { n.episode_facts() } else { n.movie_facts(None) };
                match take_details(a, &facts) {
                    Ok(true) => used.push(p.clone()),
                    Ok(false) => {}
                    Err(e) => errors.push(e),
                }
            }
            Ok(None) => {}
            Err(e) => errors.push(format!("{}: {}", p.display(), e.msg)),
        }
    }
    for (role, p) in &b.art {
        match take_picture(a, role, p) {
            Ok(true) => used.push(p.clone()),
            Ok(false) => {}
            Err(e) => errors.push(e),
        }
    }
    if list_len(a, "segments") == 0
        && let Some(p) = &b.skips
        && let Ok(raw) = pictures::read_plain(p, markers::MAX_SIDECAR as u64)
    {
        let found = if p.to_string_lossy().ends_with(".edl") {
            markers::parse_edl(&raw)
        } else {
            markers::parse_skip_json(&raw, duration_ms).unwrap_or_default()
        };
        let segs = segments_from(&found);
        if !segs.is_empty() {
            match a.change(|m| {
                m.insert("segments".into(), Value::Array(segs));
            }) {
                Ok(()) => used.push(p.clone()),
                Err(e) => errors.push(format!("{}: {e}", p.display())),
            }
        }
    }
    let mut have: Vec<(String, bool, bool)> = info::subtitles(&a.doc)
        .into_iter()
        .map(|s| {
            let language = s.language.unwrap_or_default().to_ascii_lowercase();
            (language, s.kind == "forced", s.kind == "sdh")
        })
        .collect();
    for (i, f) in b.subtitles.iter().enumerate() {
        let key = (f.language.to_ascii_lowercase(), f.forced, f.sdh && !f.forced);
        if have.contains(&key) || have.len() >= 100 {
            continue;
        }
        let Ok(raw) = pictures::read_plain(&f.path, witty_format::limits::MAX_SUBTITLE) else { continue };
        if std::str::from_utf8(raw.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&raw)).is_err() {
            continue;
        }
        let ext = f.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let mut name = format!("subtitles/{:02}", i + 1);
        if !f.language.is_empty() {
            name.push_str(&format!(".{}", f.language.to_ascii_lowercase()));
        }
        if f.forced {
            name.push_str(".forced");
        }
        if f.sdh {
            name.push_str(".sdh");
        }
        name.push_str(&format!(".{ext}"));
        if !witty_format::names::valid_member_name(&name) {
            continue;
        }
        let mut entry = serde_json::Map::new();
        if let Some(language) = witty_format::lang::canonical(&f.language) {
            entry.insert("language".into(), language.into());
        }
        if !f.title.is_empty() {
            entry.insert("label".into(), clip(&f.title, 200).into());
        }
        if f.forced || f.sdh {
            entry.insert("kind".into(), if f.forced { "forced" } else { "sdh" }.into());
        }
        match a.put_subtitle(&name, raw, entry) {
            Ok(()) => {
                have.push(key);
                used.push(f.path.clone());
            }
            Err(e) => errors.push(format!("{}: {e}", f.path.display())),
        }
    }
    (used, errors)
}

fn retire(paths: &[PathBuf], roots: &[PathBuf]) -> i64 {
    let mut n = 0;
    for p in paths {
        let inside = roots.iter().any(|r| p.starts_with(r));
        if inside && plain(p) {
            let mut bak = p.clone().into_os_string();
            bak.push(".bak");
            if std::fs::rename(p, PathBuf::from(bak)).is_ok() {
                n += 1;
            }
        }
    }
    n
}

type Told<'a> = &'a (dyn Fn(usize, usize, &str) + Send + Sync);

/// What gathering shares between its parts.
struct Gather<'a> {
    skip: &'a [i64],
    o: &'a ConvertOptions,
    stop: &'a StopFlag,
    told: Told<'a>,
    total: usize,
    done: usize,
}

impl Library {
    async fn convert_ids(&self, libs: &[i64], kinds: &'static str) -> Result<Vec<(i64, i64)>, Error> {
        let libs = libs.to_vec();
        self.db
            .read(move |c| {
                let mut out = Vec::new();
                let mut st = c.prepare(&format!(
                    "SELECT id, library_id FROM items WHERE library_id = ?1 AND kind IN ({kinds}) AND missing = 0 ORDER BY id"
                ))?;
                for lib in libs {
                    out.extend(st.query_map([lib], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?.collect::<Result<Vec<_>, _>>()?);
                }
                Ok::<_, Error>(out)
            })
            .await
    }

    async fn read_only_libraries(&self, libs: &[i64]) -> Result<Vec<i64>, Error> {
        let libs = libs.to_vec();
        self.db
            .read(move |c| {
                let mut out = Vec::new();
                for l in libs {
                    if crate::describe::lib_ctx(c, l, "")?.read_only {
                        out.push(l);
                    }
                }
                Ok::<_, Error>(out)
            })
            .await
    }

    /// How much there is to convert in some libraries. It answers with what it has counted when it takes too long.
    pub async fn convert_counts(&self, libs: &[i64]) -> Result<ConvertCounts, Error> {
        let started = Instant::now();
        let mut c =
            ConvertCounts { libraries: i64::try_from(libs.len()).unwrap_or(i64::MAX), ..ConvertCounts::default() };
        c.read_only_libraries = i64::try_from(self.read_only_libraries(libs).await?.len()).unwrap_or(0);
        for (id, _) in self.convert_ids(libs, "'movie', 'video', 'episode'").await? {
            if started.elapsed() > COUNT_FOR {
                break;
            }
            let loaded = self.info_load(InfoTarget::Item(id)).await?;
            c.titles += 1;
            c.with_info += i64::from(loaded.archive.is_some());
            if let Some(media) = loaded.media.clone() {
                let episode = self.is_kind(id, "episode").await?;
                let (b, previews) = tokio::task::spawn_blocking(move || {
                    (beside_item(&media, episode, false), previews::theirs(&media).is_some())
                })
                .await
                .unwrap_or_default();
                c.with_previews += i64::from(previews);
                c.with_nfo += i64::from(b.nfo.is_some());
                c.with_art += i64::from(!b.art.is_empty());
                c.with_skips += i64::from(b.skips.is_some());
            }
        }
        for (id, _) in self.convert_ids(libs, "'show'").await? {
            if started.elapsed() > COUNT_FOR {
                break;
            }
            let loaded = self.info_load(InfoTarget::Show(id)).await?;
            c.shows += 1;
            c.shows_with_info += i64::from(loaded.archive.is_some());
            if let Some(dir) = loaded.path.as_deref().and_then(Path::parent) {
                c.shows_with_nfo += i64::from(plain(&dir.join("tvshow.nfo")));
            }
        }
        for (id, _) in self.convert_ids(libs, "'track'").await? {
            if started.elapsed() > COUNT_FOR {
                break;
            }
            let loaded = self.info_load(InfoTarget::Item(id)).await?;
            c.songs += 1;
            c.songs_with_info += i64::from(loaded.archive.is_some());
            if let Some(m) = &loaded.media {
                c.songs_with_lyrics += i64::from(plain(&m.with_extension("lrc")));
            }
        }
        for (id, _) in self.convert_ids(libs, "'album'").await? {
            if started.elapsed() > COUNT_FOR {
                break;
            }
            let loaded = self.info_load(InfoTarget::Album(id)).await?;
            c.albums += 1;
            c.albums_with_info += i64::from(loaded.archive.is_some());
            if let Some(dir) = loaded.path.as_deref().and_then(Path::parent) {
                c.albums_with_art += i64::from(FolderPictures::read(dir).find(Role::Poster, "").is_some());
            }
        }
        Ok(c)
    }

    async fn is_kind(&self, id: i64, kind: &'static str) -> Result<bool, Error> {
        self.db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row("SELECT kind = ?2 FROM items WHERE id = ?1", params![id, kind], |r| r.get(0))?,
                )
            })
            .await
    }

    async fn roots_of(&self, library: i64) -> Result<Vec<PathBuf>, Error> {
        self.db.read(move |c| Ok::<_, Error>(crate::describe::lib_ctx(c, library, "")?.roots)).await
    }

    async fn keep_gathered(
        &self,
        t: InfoTarget,
        loaded: &LoadedInfo,
        mut a: Package,
        o: &ConvertOptions,
    ) -> Result<(), Error> {
        if let (InfoTarget::Item(id), false) = (t, a.doc.manifest.contains_key("cuts"))
            && let Some(cut) = self.info_cut(id).await?
        {
            a.change(|m| {
                m.insert("cuts".into(), Value::Array(vec![cut]));
            })
            .map_err(|e| Error::invalid("info", e.to_string()))?;
        }
        let _ = loaded;
        self.info_save(t, a, &o.tool_version, &o.at, o.beside).await?;
        Ok(())
    }

    /// Takes what lies beside the titles of some libraries into their `.wittyinfo` and `.wittyaudio` files.
    /// `told` hears how far it is (done, of total, and what it is at); `stop` ends it between titles.
    pub async fn gather_info(
        &self,
        libs: &[i64],
        o: &ConvertOptions,
        stop: &StopFlag,
        told: Told<'_>,
    ) -> Result<ConvertReport, Error> {
        let mut rep = ConvertReport::default();
        let skip: Vec<i64> = self.read_only_libraries(libs).await?;
        let (mut items, mut shows, mut songs, mut albums) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        if o.does("wittyinfo") {
            items = self.convert_ids(libs, "'movie', 'video', 'episode'").await?;
            shows = self.convert_ids(libs, "'show'").await?;
        }
        if o.does("wittyaudio") {
            songs = self.convert_ids(libs, "'track'").await?;
            albums = self.convert_ids(libs, "'album'").await?;
        }
        let previews = if o.previews { items.clone() } else { Vec::new() };
        let total = items.len() + shows.len() + songs.len() + albums.len() + previews.len();
        let mut g = Gather { skip: &skip, o, stop, told, total, done: 0 };
        if Box::pin(self.gather_titles(items, &mut g, &mut rep)).await?
            || Box::pin(self.gather_shows(shows, &mut g, &mut rep)).await?
            || Box::pin(self.gather_songs(songs, &mut g, &mut rep)).await?
        {
            return Ok(rep);
        }
        if Box::pin(self.gather_albums(albums, &mut g, &mut rep)).await? {
            return Ok(rep);
        }
        Box::pin(self.gather_previews(previews, &mut g, &mut rep)).await?;
        Ok(rep)
    }

    /// Jellyfin's seek previews of films and episodes, copied beside each and described in its file.
    #[inline(never)]
    async fn gather_previews(
        &self,
        ids: Vec<(i64, i64)>,
        g: &mut Gather<'_>,
        rep: &mut ConvertReport,
    ) -> Result<(), Error> {
        for (id, lib) in ids {
            if g.stop.stopped() {
                return Ok(());
            }
            g.done += 1;
            if g.skip.contains(&lib) {
                continue;
            }
            (g.told)(g.done, g.total, &format!("title {id}"));
            let why = self.gather_preview(id, lib, g, rep).await?;
            if !why.is_empty() {
                rep.previews_left += 1;
                if rep.left.len() < MOST_LEFT {
                    rep.left.push(Left { title: self.title_and_files(id).await?.0, why: why.join(". ") });
                }
            }
        }
        Ok(())
    }

    /// One title's, and why anything of it stayed as it was.
    async fn gather_preview(
        &self,
        id: i64,
        lib: i64,
        g: &Gather<'_>,
        rep: &mut ConvertReport,
    ) -> Result<Vec<String>, Error> {
        let t = InfoTarget::Item(id);
        let loaded = self.info_load(t).await?;
        let Some(media) = loaded.media.clone() else { return Ok(Vec::new()) };
        let at = media.clone();
        if !tokio::task::spawn_blocking(move || previews::theirs(&at).is_some()).await.unwrap_or(false) {
            return Ok(Vec::new());
        }
        if !g.o.beside {
            return Ok(vec!["Saving next to your media is off".into()]);
        }
        if self.title_and_files(id).await?.1 != 1 {
            return Ok(vec!["The title is more than one file".into()]);
        }
        let mut a = match (&loaded.archive, &loaded.file_error) {
            (Some(a), _) => a.clone(),
            (None, Some(why)) => return Ok(vec![format!("Its .wittyinfo can't be read: {why}")]),
            (None, None) => self.info_blank(t).await?,
        };
        let o = g.o;
        let mut taken =
            previews::take(&mut a, &media, loaded.runtime_ms, o.tools.as_ref(), o.unsure_previews, &o.at, g.stop).await;
        if taken.new {
            if let Err(e) = self.keep_gathered(t, &loaded, a, o).await {
                rep.fail(&format!("title {id}"), &e);
                taken.left.push(e.to_string());
                return Ok(taken.left);
            }
            rep.previews += 1;
            rep.converted += 1;
        }
        if !o.retire {
            return Ok(taken.left);
        }
        // Through the file as it was saved, not as it was meant.
        let (saved, roots) = (self.info_load(t).await?.archive, self.roots_of(lib).await?);
        let ended = tokio::task::spawn_blocking(move || {
            match saved.ok_or("Its .wittyinfo can't be read").and_then(|a| previews::retire(&a, &media, &taken, &roots))
            {
                Ok(()) => (1, taken.left),
                Err(why) => {
                    taken.left.push(why.into());
                    (0, taken.left)
                }
            }
        });
        let (retired, left) = ended.await.map_err(|_| Error::invalid("convert", "It was cut off."))?;
        rep.retired += retired;
        Ok(left)
    }

    /// A title's name, and how many files it is.
    async fn title_and_files(&self, id: i64) -> Result<(String, i64), Error> {
        self.db
            .read(move |c| {
                let sql = "SELECT title, (SELECT count(*) FROM media_files WHERE item_id = ?1 AND missing = 0)
                           FROM items WHERE id = ?1";
                Ok::<_, Error>(c.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))?)
            })
            .await
    }

    #[inline(never)]
    async fn gather_titles(
        &self,
        ids: Vec<(i64, i64)>,
        g: &mut Gather<'_>,
        rep: &mut ConvertReport,
    ) -> Result<bool, Error> {
        for (id, lib) in ids {
            if g.stop.stopped() {
                return Ok(true);
            }
            g.done += 1;
            if g.skip.contains(&lib) {
                continue;
            }
            rep.titles += 1;
            (g.told)(g.done, g.total, &format!("title {id}"));
            let loaded = self.info_load(InfoTarget::Item(id)).await?;
            let Some(media) = loaded.media.clone() else {
                rep.unchanged += 1;
                continue;
            };
            let episode = self.is_kind(id, "episode").await?;
            let subs = g.o.subtitles && !episode_or_other_disc(&media);
            let b = tokio::task::spawn_blocking({
                let media = media.clone();
                move || beside_item(&media, episode, subs)
            })
            .await
            .unwrap_or_default();
            if !b.any() {
                rep.unchanged += 1;
                continue;
            }
            let mut a = match &loaded.archive {
                Some(a) => a.clone(),
                None => self.info_blank(InfoTarget::Item(id)).await?,
            };
            let duration = loaded.runtime_ms.unwrap_or(0);
            let (a, used, errors) = tokio::task::spawn_blocking(move || {
                let (used, errors) = gather_item(&mut a, &b, episode, duration);
                (a, used, errors)
            })
            .await
            .map_err(|_| Error::invalid("convert", "It was cut off."))?;
            for e in errors {
                rep.fail(&format!("title {id}"), e);
            }
            if used.is_empty() {
                rep.unchanged += 1;
                continue;
            }
            let mut a = a;
            if let Err(e) = self.put_titles(id, &mut a).await? {
                rep.fail(&format!("title {id}"), e);
            }
            if let Err(e) = self.keep_gathered(InfoTarget::Item(id), &loaded, a, g.o).await {
                rep.fail(&format!("title {id}"), e);
                continue;
            }
            rep.converted += 1;
            rep.titles_converted += 1;
            if g.o.retire {
                rep.retired += retire(&used, &self.roots_of(lib).await?);
            }
        }
        Ok(false)
    }

    #[inline(never)]
    async fn gather_shows(
        &self,
        ids: Vec<(i64, i64)>,
        g: &mut Gather<'_>,
        rep: &mut ConvertReport,
    ) -> Result<bool, Error> {
        for (id, lib) in ids {
            if g.stop.stopped() {
                return Ok(true);
            }
            g.done += 1;
            if g.skip.contains(&lib) {
                continue;
            }
            rep.shows += 1;
            (g.told)(g.done, g.total, &format!("show {id}"));
            let changed = self.gather_show(id, lib, g.o, rep).await?;
            if changed {
                rep.converted += 1;
                rep.shows_converted += 1;
            } else {
                rep.unchanged += 1;
            }
        }
        Ok(false)
    }

    #[inline(never)]
    async fn gather_songs(
        &self,
        ids: Vec<(i64, i64)>,
        g: &mut Gather<'_>,
        rep: &mut ConvertReport,
    ) -> Result<bool, Error> {
        for (id, lib) in ids {
            if g.stop.stopped() {
                return Ok(true);
            }
            g.done += 1;
            if g.skip.contains(&lib) {
                continue;
            }
            rep.songs += 1;
            (g.told)(g.done, g.total, &format!("song {id}"));
            let loaded = self.info_load(InfoTarget::Item(id)).await?;
            let Some(lrc) = loaded.media.as_ref().map(|m| m.with_extension("lrc")).filter(|p| plain(p)) else {
                continue;
            };
            let mut a = match &loaded.archive {
                Some(a) => a.clone(),
                None => self.info_blank(InfoTarget::Item(id)).await?,
            };
            let text = pictures::read_plain(&lrc, 1 << 20).unwrap_or_default();
            let before = list_len(&a, "lyrics");
            if let Err(e) = witty_format::convert::lrc::import(&mut a, &text) {
                rep.fail(&format!("song {id}"), e);
                continue;
            }
            if list_len(&a, "lyrics") == before {
                continue;
            }
            match self.keep_gathered(InfoTarget::Item(id), &loaded, a, g.o).await {
                Ok(()) => {
                    rep.converted += 1;
                    rep.songs_converted += 1;
                    if g.o.retire {
                        rep.retired += retire(&[lrc], &self.roots_of(lib).await?);
                    }
                }
                Err(e) => rep.fail(&format!("song {id}"), e),
            }
        }
        Ok(false)
    }

    #[inline(never)]
    async fn gather_albums(
        &self,
        ids: Vec<(i64, i64)>,
        g: &mut Gather<'_>,
        rep: &mut ConvertReport,
    ) -> Result<bool, Error> {
        for (id, lib) in ids {
            if g.stop.stopped() {
                return Ok(true);
            }
            g.done += 1;
            if g.skip.contains(&lib) {
                continue;
            }
            rep.albums += 1;
            (g.told)(g.done, g.total, &format!("album {id}"));
            let loaded = self.info_load(InfoTarget::Album(id)).await?;
            let Some(dir) = loaded.path.as_deref().and_then(Path::parent).map(Path::to_path_buf) else { continue };
            let Some(cover) = FolderPictures::read(&dir).find(Role::Poster, "").map(Path::to_path_buf) else {
                continue;
            };
            let mut a = match &loaded.archive {
                Some(a) => a.clone(),
                None => self.info_blank(InfoTarget::Album(id)).await?,
            };
            match take_picture(&mut a, "poster", &cover) {
                Ok(true) => match self.keep_gathered(InfoTarget::Album(id), &loaded, a, g.o).await {
                    Ok(()) => {
                        rep.converted += 1;
                        rep.albums_converted += 1;
                        if g.o.retire {
                            rep.retired += retire(&[cover], &self.roots_of(lib).await?);
                        }
                    }
                    Err(e) => rep.fail(&format!("album {id}"), e),
                },
                Ok(false) => {}
                Err(e) => rep.fail(&format!("album {id}"), e),
            }
        }
        Ok(false)
    }

    /// The names the title's service knows for it in other languages, into a file that is being made. What the file
    /// says already stays. The inner error is one to tell of: the file is made without them.
    async fn put_titles(&self, id: i64, a: &mut Package) -> Result<Result<(), String>, Error> {
        let titles = self.db.read(move |c| Ok::<_, Error>(other_titles::of_service(c, id)?)).await?;
        Ok(other_titles::put(a, &titles))
    }

    /// A show's `tvshow.nfo` and pictures into its file, and each season's poster into the season's.
    async fn gather_show(&self, id: i64, lib: i64, o: &ConvertOptions, rep: &mut ConvertReport) -> Result<bool, Error> {
        let loaded = self.info_load(InfoTarget::Show(id)).await?;
        let Some(dir) = loaded.path.as_deref().and_then(Path::parent).map(Path::to_path_buf) else { return Ok(false) };
        let mut a = match &loaded.archive {
            Some(a) => a.clone(),
            None => self.info_blank(InfoTarget::Show(id)).await?,
        };
        let (a, used, errors) = tokio::task::spawn_blocking({
            let dir = dir.clone();
            move || {
                let (mut used, mut errors) = (Vec::new(), Vec::new());
                let nfo_path = dir.join("tvshow.nfo");
                if plain(&nfo_path) {
                    match nfo::read_file(&nfo_path, Some(NfoKind::Show), NfoSettings { read_foreign: true }) {
                        Ok(Some(n)) => match take_details(&mut a, &n.show_facts()) {
                            Ok(true) => used.push(nfo_path),
                            Ok(false) => {}
                            Err(e) => errors.push(e),
                        },
                        Ok(None) => {}
                        Err(e) => errors.push(format!("{}: {}", nfo_path.display(), e.msg)),
                    }
                }
                let folder = FolderPictures::read(&dir);
                for (role, found) in [("poster", folder.poster("")), ("backdrop", folder.backdrop(""))] {
                    if let Some(p) = found {
                        match take_picture(&mut a, role, p) {
                            Ok(true) => used.push(p.to_path_buf()),
                            Ok(false) => {}
                            Err(e) => errors.push(e),
                        }
                    }
                }
                (a, used, errors)
            }
        })
        .await
        .map_err(|_| Error::invalid("convert", "It was cut off."))?;
        for e in errors {
            rep.fail(&format!("show {id}"), e);
        }
        let mut changed = false;
        let roots = self.roots_of(lib).await?;
        if !used.is_empty() {
            let mut a = a;
            if let Err(e) = self.put_titles(id, &mut a).await? {
                rep.fail(&format!("show {id}"), e);
            }
            match self.keep_gathered(InfoTarget::Show(id), &loaded, a, o).await {
                Ok(()) => {
                    changed = true;
                    if o.retire {
                        rep.retired += retire(&used, &roots);
                    }
                }
                Err(e) => rep.fail(&format!("show {id}"), e),
            }
        }
        // Each season's poster, in its own file.
        for n in self.seasons_of(id).await? {
            let name = if n == 0 { "season-specials".to_owned() } else { format!("season{n:02}") };
            let folder = FolderPictures::read(&dir);
            let Some(p) = folder.poster_named(&[format!("{name}-poster"), name.clone()]).map(Path::to_path_buf) else {
                continue;
            };
            let t = InfoTarget::Season(id, n);
            let sl = self.info_load(t).await?;
            let mut sa = match &sl.archive {
                Some(a) => a.clone(),
                None => self.info_blank(t).await?,
            };
            match take_picture(&mut sa, "poster", &p) {
                Ok(true) => match self.keep_gathered(t, &sl, sa, o).await {
                    Ok(()) => {
                        changed = true;
                        if o.retire {
                            rep.retired += retire(&[p], &roots);
                        }
                    }
                    Err(e) => rep.fail(&format!("show {id}, season {n}"), e),
                },
                Ok(false) => {}
                Err(e) => rep.fail(&format!("show {id}, season {n}"), e),
            }
        }
        Ok(changed)
    }

    async fn seasons_of(&self, show: i64) -> Result<Vec<u32>, Error> {
        self.db
            .read(move |c| {
                let mut st =
                    c.prepare("SELECT DISTINCT number FROM items WHERE parent_id = ?1 AND kind = 'season' AND number IS NOT NULL ORDER BY number")?;
                let rows = st.query_map([show], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
                Ok::<_, Error>(rows.into_iter().filter_map(|n| u32::try_from(n).ok()).collect())
            })
            .await
    }

    /// Writes what the titles' `.wittyinfo` files hold back out beside the media: skips as a `.skip.json`, subtitles,
    /// the pictures the usual way and, from what the title holds, the NFO. What is there already stays.
    pub async fn spread_info(
        &self,
        libs: &[i64],
        o: &ConvertOptions,
        sources: &Sources,
        stop: &StopFlag,
        told: Told<'_>,
    ) -> Result<ConvertReport, Error> {
        let mut rep = ConvertReport::default();
        let skip: Vec<i64> = self.read_only_libraries(libs).await?;
        let items = if o.does("wittyinfo") {
            self.convert_ids(libs, "'movie', 'video', 'episode', 'show'").await?
        } else {
            Vec::new()
        };
        let total = items.len();
        for (n, (id, lib)) in items.into_iter().enumerate() {
            if stop.stopped() {
                return Ok(rep);
            }
            if skip.contains(&lib) {
                continue;
            }
            told(n + 1, total, &format!("title {id}"));
            let show = self.is_kind(id, "show").await?;
            if show {
                rep.shows += 1;
            } else {
                rep.titles += 1;
            }
            let t = if show { InfoTarget::Show(id) } else { InfoTarget::Item(id) };
            let loaded = self.info_load(t).await?;
            let Some(archive) = loaded.archive.clone() else {
                rep.unchanged += 1;
                continue;
            };
            let roots = self.roots_of(lib).await?;
            let media = loaded.media.clone();
            let dir = if show {
                loaded.path.as_deref().and_then(Path::parent).map(Path::to_path_buf)
            } else {
                media.as_deref().and_then(Path::parent).map(Path::to_path_buf)
            };
            let Some(dir) = dir else {
                rep.unchanged += 1;
                continue;
            };
            let (subtitles, base) =
                (o.subtitles, media.as_deref().and_then(Path::file_stem).map(|s| s.to_string_lossy().into_owned()));
            let written = {
                let roots = roots.clone();
                tokio::task::spawn_blocking(move || spread_files(&archive, &dir, base.as_deref(), subtitles, &roots))
                    .await
                    .unwrap_or_default()
            };
            let nfo_written = match self.save_item_metadata(id, sources).await {
                Ok(r) => r.written.len(),
                Err(e) => {
                    rep.fail(&format!("title {id}"), e);
                    0
                }
            };
            if written == 0 && nfo_written == 0 {
                rep.unchanged += 1;
                continue;
            }
            rep.converted += 1;
            if show {
                rep.shows_converted += 1;
            } else {
                rep.titles_converted += 1;
            }
            if o.retire
                && o.beside
                && let (Some(path), true) =
                    (loaded.path.clone(), loaded.origin == Some(crate::wittyinfo::InfoOrigin::File))
            {
                rep.retired += retire(&[path], &roots);
            }
        }
        Ok(rep)
    }
}

fn episode_or_other_disc(media: &Path) -> bool {
    media.is_dir()
}

/// Writes a file's skips, subtitles and pictures beside the media; how many files it wrote.
fn spread_files(a: &Package, dir: &Path, base: Option<&str>, subtitles: bool, roots: &[PathBuf]) -> usize {
    let mut n = 0;
    let Some(base) = base else { return spread_pictures(a, dir, "", roots) };
    // Skips.
    let skip_path = dir.join(format!("{base}.skip.json"));
    let existing = [dir.join(format!("{base}.skip.json")), dir.join(format!("{base}.edl"))];
    if !existing.iter().any(|p| plain(p)) {
        let (found, _) = markers::from_wittyinfo(&a.doc, Source::Wittyinfo, 1.0);
        let found: Vec<Marker> = found
            .into_iter()
            .filter(|m| matches!(m.kind, Kind::Intro | Kind::Recap | Kind::Credits | Kind::Commercial))
            .collect();
        if !found.is_empty()
            && let Ok(body) = serde_json::to_vec_pretty(&markers::SkipFile::from_markers(&found))
            && write_beside(&skip_path, &body, roots).is_ok()
        {
            n += 1;
        }
    }
    if subtitles {
        for e in info::subtitles(&a.doc) {
            let Some(member) = e.file.as_deref() else { continue };
            let Some(body) = a.files.get(member) else { continue };
            let ext = Path::new(member).extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            let mut name = base.to_owned();
            if let Some(l) = e.language.as_deref() {
                name.push_str(&format!(".{l}"));
            }
            if matches!(e.kind.as_str(), "forced" | "sdh") {
                name.push_str(&format!(".{}", e.kind));
            }
            let dest = dir.join(format!("{name}.{ext}"));
            if !plain(&dest) && write_beside(&dest, body, roots).is_ok() {
                n += 1;
            }
        }
    }
    n + spread_pictures(a, dir, base, roots)
}

fn spread_pictures(a: &Package, dir: &Path, base: &str, roots: &[PathBuf]) -> usize {
    let mut n = 0;
    let folder = FolderPictures::read(dir);
    for (role, suffix, r) in
        [("poster", "poster", Role::Poster), ("backdrop", "fanart", Role::Backdrop), ("thumb", "thumb", Role::Thumb)]
    {
        let Some(first) = a.pictures_of(role).into_iter().next() else { continue };
        let Some(body) = a.files.get(&first) else { continue };
        if folder.find(r, base).is_some() {
            continue;
        }
        let ext =
            Path::new(&first).extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| "jpg".into());
        let dest = if base.is_empty() {
            dir.join(format!("{suffix}.{ext}"))
        } else {
            dir.join(format!("{base}-{suffix}.{ext}"))
        };
        if write_beside(&dest, body, roots).is_ok() {
            n += 1;
        }
    }
    n
}
