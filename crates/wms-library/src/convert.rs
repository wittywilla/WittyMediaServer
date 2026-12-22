// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Converting a library between what lies beside the media and `.wittyinfo` files (LIB-057, RT4-162 to 164). Gathering
//! puts what lies beside each title in its file: an NFO's details, the usual pictures, a `.skip.json`'s or `.edl`'s
//! skips and, if asked, text subtitle files; a show's `tvshow.nfo` and pictures go in the show's file and a season's
//! poster in the season's; an album's cover and a song's `.lrc` lyrics go in `.wittyaudio` files. Spreading writes
//! them back out: skips, subtitles and pictures beside the media, and the NFO from what the title holds. What a file
//! already says is never replaced by what lies beside it. The old files stay, unless asked to retire them: each one
//! taken in (or the `.wittyinfo`, when spreading) is then renamed to `<name>.bak`, which a scan doesn't read.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use wms_db::rusqlite::params;
use wms_scan::markers::{self, Kind, Marker, Source};
use wms_scan::sidecars::nfo::{self, NfoKind, NfoSettings};
use wms_scan::sidecars::nfo_write::write_beside;
use wms_scan::sidecars::pictures::{self, FolderPictures, Role};
use wms_scan::sidecars::wittyinfo_edit::{Archive, ImageChange};
use wms_scan::subtitles::{RealFs, SubtitleFile, find_subtitles};

use crate::describe::Sources;
use crate::describe::metafolder::StopFlag;
use crate::wittyinfo::{InfoTarget, LoadedInfo};
use crate::{Error, Library};

/// How to convert.
#[derive(Debug, Clone, Default)]
pub struct ConvertOptions {
    /// Also take in (or write out) text subtitle files.
    pub subtitles: bool,
    /// Rename what was converted from to `.bak`.
    pub retire: bool,
    /// `.wittyinfo` files may be written beside the media; otherwise the server keeps them.
    pub beside: bool,
    /// Who the files say made them.
    pub author: String,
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
}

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
            .filter(|f| {
                wms_scan::sidecars::wittyinfo_edit::SUBTITLE_EXTS
                    .iter()
                    .any(|e| f.path.to_string_lossy().to_ascii_lowercase().ends_with(e))
            })
            .collect();
    }
    out
}

/// Puts what an NFO says in the manifest's metadata, for what it doesn't say yet.
fn take_metadata(a: &mut Archive, facts: &nfo::Facts) -> bool {
    let md = a.manifest.entry("metadata").or_insert_with(|| json!({}));
    let Some(md) = md.as_object_mut() else { return false };
    let before = md.len();
    let mut put = |key: &str, value: Value| {
        if !md.contains_key(key) && !value.is_null() && value != json!("") && value != json!([]) {
            md.insert(key.to_owned(), value);
        }
    };
    put("title", json!(facts.title.clone().unwrap_or_default()));
    put("sortTitle", json!(facts.sort_title.clone().unwrap_or_default()));
    put("year", json!(facts.year));
    put("overview", json!(facts.overview.clone().unwrap_or_default()));
    put("tagline", json!(facts.tagline.clone().unwrap_or_default()));
    put("genres", json!(facts.genres.iter().take(50).collect::<Vec<_>>()));
    put("contentRating", json!(facts.content_rating.clone().unwrap_or_default()));
    if let Some(s) = &facts.studio {
        put("studios", json!([s]));
    }
    if let Some((provider, id)) = &facts.provider {
        put("externalIds", json!({ provider.as_str(): id }));
    }
    let changed = md.len() > before;
    if md.is_empty() {
        a.manifest.remove("metadata");
    }
    changed
}

fn take_picture(a: &mut Archive, role: &str, path: &Path) -> Result<bool, String> {
    if a.artwork().get(role).is_some_and(|l| !l.is_empty()) {
        return Ok(false);
    }
    let (bytes, ext) = pictures::read_picture(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if ext == ".gif" {
        return Ok(false);
    }
    a.change_images(role, ImageChange { picture: bytes, ext: ext.into(), ..ImageChange::default() })?;
    Ok(true)
}

fn segments_from(markers: &[Marker]) -> Vec<Value> {
    markers
        .iter()
        .map(|m| {
            let mut s = json!({"type": m.kind.as_str(), "start": m.start_ms as f64 / 1000.0});
            if m.end_ms > m.start_ms {
                s["end"] = json!(m.end_ms as f64 / 1000.0);
            }
            if !m.label.is_empty() {
                s["label"] = json!(m.label);
            }
            s
        })
        .collect()
}

/// Takes what lies beside a film or an episode into its file; says which files it used.
fn gather_item(a: &mut Archive, b: &Beside, episode: bool, duration_ms: i64) -> (Vec<PathBuf>, Vec<String>) {
    let (mut used, mut errors) = (Vec::new(), Vec::new());
    if let Some(p) = &b.nfo {
        let want = if episode { NfoKind::Episode } else { NfoKind::Movie };
        match nfo::read_file(p, Some(want), NfoSettings { read_foreign: true }) {
            Ok(Some(n)) => {
                let facts = if episode { n.episode_facts() } else { n.movie_facts(None) };
                if take_metadata(a, &facts) {
                    used.push(p.clone());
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
    if a.manifest.get("segments").is_none_or(|v| v.as_array().is_none_or(Vec::is_empty))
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
            a.manifest.insert("segments".into(), Value::Array(segs));
            used.push(p.clone());
        }
    }
    let have: Vec<(String, bool, bool)> = a
        .manifest
        .get("subtitles")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .map(|s| {
                    (
                        s.get("language").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase(),
                        s.get("forced").and_then(Value::as_bool).unwrap_or(false),
                        s.get("sdh").and_then(Value::as_bool).unwrap_or(false),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut have = have;
    for (i, f) in b.subtitles.iter().enumerate() {
        let key = (f.language.to_ascii_lowercase(), f.forced, f.sdh);
        if have.contains(&key) || have.len() >= 100 {
            continue;
        }
        let Ok(raw) = pictures::read_plain(&f.path, wms_scan::sidecars::wittyinfo_edit::MAX_SUBTITLE as u64) else {
            continue;
        };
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
        if !wms_scan::sidecars::wittyinfo_edit::valid_member_name(&name) {
            continue;
        }
        let mut entry = json!({"file": name});
        if !f.language.is_empty() {
            entry["language"] = json!(f.language);
        }
        if !f.title.is_empty() {
            entry["title"] = json!(f.title);
        }
        if f.forced {
            entry["forced"] = json!(true);
        }
        if f.sdh {
            entry["sdh"] = json!(true);
        }
        a.put_subtitle(&name, raw, entry);
        have.push(key);
        used.push(f.path.clone());
    }
    (used, errors)
}

/// A `.lrc` file's lines in time: `[mm:ss.xx]words`.
pub fn lyrics_from_lrc(text: &str) -> Vec<Value> {
    let mut lines: Vec<(f64, String)> = Vec::new();
    for raw in text.lines().take(5000) {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(tail) = rest.strip_prefix('[') {
            let Some((tag, after)) = tail.split_once(']') else { break };
            let Some((m, s)) = tag.split_once(':') else { break };
            let (Ok(m), Ok(s)) = (m.parse::<f64>(), s.parse::<f64>()) else { break };
            times.push(m * 60.0 + s);
            rest = after.trim_start();
        }
        for t in times {
            lines.push((t, rest.trim().to_owned()));
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.into_iter().map(|(t, text)| json!({"start": (t * 1000.0).round() / 1000.0, "text": text})).collect()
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
                let b =
                    tokio::task::spawn_blocking(move || beside_item(&media, episode, false)).await.unwrap_or_default();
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
        mut a: Archive,
        o: &ConvertOptions,
    ) -> Result<(), Error> {
        if let (InfoTarget::Item(id), false) = (t, a.manifest.contains_key("identity"))
            && let Some(Value::Object(identity)) = self.info_identity(id).await?
        {
            a.manifest.insert("identity".into(), Value::Object(identity));
        }
        let _ = loaded;
        self.info_save(t, a, &o.author, &o.tool_version, &o.at, o.beside).await?;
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
        let total = items.len() + shows.len() + songs.len() + albums.len();
        let mut g = Gather { skip: &skip, o, stop, told, total, done: 0 };
        if Box::pin(self.gather_titles(items, &mut g, &mut rep)).await?
            || Box::pin(self.gather_shows(shows, &mut g, &mut rep)).await?
            || Box::pin(self.gather_songs(songs, &mut g, &mut rep)).await?
        {
            return Ok(rep);
        }
        Box::pin(self.gather_albums(albums, &mut g, &mut rep)).await?;
        Ok(rep)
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
            let has = a.manifest.get("audio").and_then(|v| v.get("lyrics")).is_some();
            let text =
                pictures::read_plain(&lrc, 1 << 20).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
            let lines = lyrics_from_lrc(&text);
            if has || lines.is_empty() {
                continue;
            }
            let audio = a.manifest.entry("audio").or_insert_with(|| json!({}));
            if let Some(m) = audio.as_object_mut() {
                m.insert("lyrics".into(), json!({"lines": lines}));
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
                        Ok(Some(n)) if take_metadata(&mut a, &n.show_facts()) => used.push(nfo_path),
                        Ok(_) => {}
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
fn spread_files(a: &Archive, dir: &Path, base: Option<&str>, subtitles: bool, roots: &[PathBuf]) -> usize {
    let mut n = 0;
    let Some(base) = base else { return spread_pictures(a, dir, "", roots) };
    // Skips.
    let skip_path = dir.join(format!("{base}.skip.json"));
    let existing = [dir.join(format!("{base}.skip.json")), dir.join(format!("{base}.edl"))];
    if !existing.iter().any(|p| plain(p))
        && let Ok(info) = a.info()
    {
        let (found, _) = markers::from_wittyinfo(&info, Source::Wittyinfo);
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
        let entries = a.manifest.get("subtitles").and_then(Value::as_array).cloned().unwrap_or_default();
        for e in entries {
            let Some(member) = e.get("file").and_then(Value::as_str) else { continue };
            let Some(body) = a.files.get(member) else { continue };
            let ext = Path::new(member).extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            let mut name = base.to_owned();
            if let Some(l) = e.get("language").and_then(Value::as_str).filter(|l| !l.is_empty()) {
                name.push_str(&format!(".{l}"));
            }
            if e.get("forced").and_then(Value::as_bool) == Some(true) {
                name.push_str(".forced");
            }
            if e.get("sdh").and_then(Value::as_bool) == Some(true) {
                name.push_str(".sdh");
            }
            let dest = dir.join(format!("{name}.{ext}"));
            if !plain(&dest) && write_beside(&dest, body, roots).is_ok() {
                n += 1;
            }
        }
    }
    n + spread_pictures(a, dir, base, roots)
}

fn spread_pictures(a: &Archive, dir: &Path, base: &str, roots: &[PathBuf]) -> usize {
    let mut n = 0;
    let folder = FolderPictures::read(dir);
    for (role, names) in a.artwork() {
        let Some(first) = names.first() else { continue };
        let Some(body) = a.files.get(first) else { continue };
        let (suffix, r) = match role.as_str() {
            "poster" => ("poster", Role::Poster),
            "backdrop" => ("fanart", Role::Backdrop),
            "thumb" => ("thumb", Role::Thumb),
            _ => continue,
        };
        if folder.find(r, base).is_some() {
            continue;
        }
        let ext =
            Path::new(first).extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| "jpg".into());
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_are_read_from_lrc_lines_in_time_order() {
        let lines =
            lyrics_from_lrc("[ar:The Foxes]\n[00:12.50]Second\n[00:01.00][01:00.00]First and again\n\nplain words\n");
        let text: Vec<(f64, &str)> =
            lines.iter().map(|l| (l["start"].as_f64().unwrap(), l["text"].as_str().unwrap())).collect();
        assert_eq!(text, vec![(1.0, "First and again"), (12.5, "Second"), (60.0, "First and again")]);
    }
}
