// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a `.wittyinfo` says to the player and to the editor (LIB-057): whether a file fits the cut it is used on, the
//! season's and the show's files an episode falls back on, the video's own chapters, and everything playing takes from
//! the files: skip ranges, scenes in place of chapters, content filters and where to start.

use std::borrow::Cow;

use witty_format::Document;
use witty_format::cut::on_cut;
use witty_format::info;
use wms_db::rusqlite::{self, OptionalExtension};
use wms_scan::markers::{self, Layer, Source};
use wms_scan::sidecars::clean;
use wms_scan::sidecars::wittyinfo::{self, Fit, Match};

use crate::wittyinfo::{InfoOrigin, InfoTarget, LoadedInfo};
use crate::{Error, Item, ItemKind, Library};

/// What a season's or a show's file holds, briefly.
#[derive(Debug, Clone)]
pub struct InfoSummary {
    /// Where it came from.
    pub origin: Option<InfoOrigin>,
    /// How many skip ranges it has.
    pub segments: usize,
    /// Why a file there can't be used.
    pub error: Option<String>,
}

/// An item's own file, and the season's and the show's it falls back on.
#[derive(Debug, Clone)]
pub struct ItemInfos {
    /// The item's own.
    pub item: LoadedInfo,
    /// How the item's own fits this cut; none when there is no file.
    pub fit: Option<Match>,
    /// The season's, for an episode.
    pub season: Option<LoadedInfo>,
    /// The show's, for an episode.
    pub show: Option<LoadedInfo>,
}

impl ItemInfos {
    /// The item's file when it is usable on this cut.
    pub fn usable(&self) -> Option<&Document> {
        let usable = self.fit.as_ref().is_some_and(|m| m.usable);
        usable.then(|| self.item.archive.as_ref().map(|a| &a.doc)).flatten()
    }
}

/// The video's own chapter.
#[derive(Debug, Clone, PartialEq)]
pub struct FileChapter {
    /// Where it starts.
    pub start_sec: f64,
    /// Its title.
    pub title: String,
}

/// A scene a file names, in place of the video's chapters.
#[derive(Debug, Clone, PartialEq)]
pub struct InfoScene {
    /// Where it starts.
    pub start_ms: i64,
    /// Its title.
    pub title: String,
    /// The moment to show as its picture.
    pub thumbnail_ms: Option<i64>,
}

/// Content a viewer may not want; their own settings decide what is done.
#[derive(Debug, Clone, PartialEq)]
pub struct InfoFilter {
    /// What kind.
    pub category: String,
    /// 1 mild, 2 moderate, 3 strong; 0 not said.
    pub severity: i64,
    /// Start.
    pub start_ms: i64,
    /// End.
    pub end_ms: i64,
    /// skip, mute or warn.
    pub action: String,
    /// A label.
    pub label: String,
}

/// A subtitle file kept inside an item's `.wittyinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoSubtitle {
    /// Its name under `subtitles/`.
    pub name: String,
    /// The file as it is.
    pub data: Vec<u8>,
    /// Its language.
    pub language: Option<String>,
    /// What to call it.
    pub label: Option<String>,
    /// full, forced, sdh and so on.
    pub kind: String,
}

/// What playing takes from an item's `.wittyinfo` files.
#[derive(Debug, Clone, Default)]
pub struct InfoPlayback {
    /// Where the item's own file came from; none when it has none.
    pub origin: Option<InfoOrigin>,
    /// How the item's file fits this cut.
    pub fit: Option<Match>,
    /// A season's or a show's file adds times.
    pub defaults: bool,
    /// The skip ranges of each file, most trusted first, ready to merge with what else is known of the video.
    pub segments: Vec<Layer>,
    /// Scenes, to be shown in place of the video's chapters when there are any.
    pub scenes: Vec<InfoScene>,
    /// Content filters.
    pub filters: Vec<InfoFilter>,
    /// Where playing starts the first time.
    pub start_at_ms: Option<i64>,
    /// Louder or quieter by this much.
    pub volume_db: Option<f64>,
    /// The picture's shape, for a file that says it wrong.
    pub aspect_ratio: String,
    /// The language the labels and scene titles are in.
    pub language: String,
    /// off, forced or always.
    pub subtitle_mode: String,
    /// The subtitle language to prefer.
    pub subtitle_language: String,
    /// The audio language to prefer.
    pub audio_language: String,
    /// The subtitle files inside the item's own file.
    pub subtitles: Vec<InfoSubtitle>,
}

/// A title's parent, its kind and its number.
type ParentRow = (Option<i64>, String, Option<i64>);

fn ms(sec: f64) -> i64 {
    (sec * 1000.0).round() as i64
}

fn summary_of(l: &LoadedInfo) -> InfoSummary {
    InfoSummary {
        origin: l.origin,
        segments: l
            .archive
            .as_ref()
            .and_then(|a| a.doc.manifest.get("segments"))
            .and_then(|v| v.as_array())
            .map_or(0, Vec::len),
        error: l.file_error.clone(),
    }
}

impl Library {
    /// An item's `.wittyinfo` and how it fits the cut, with the season's and the show's it falls back on.
    pub async fn item_infos(&self, item: i64) -> Result<ItemInfos, Error> {
        let own = self.info_load(InfoTarget::Item(item)).await?;
        let fit = self.info_fit(&own).await;
        let parents = self
            .db
            .read(move |c| {
                // An episode sits in a season, a season in a show.
                let row = |id: i64| -> rusqlite::Result<Option<ParentRow>> {
                    c.query_row("SELECT parent_id, kind, number FROM items WHERE id = ?1", [id], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()
                };
                let mut out = None;
                if let Some((Some(season_id), kind, _)) = row(item)?
                    && kind == "episode"
                    && let Some((Some(show), skind, number)) = row(season_id)?
                    && skind == "season"
                {
                    out = Some((show, u32::try_from(number.unwrap_or(0).max(0)).unwrap_or(0)));
                }
                Ok::<_, Error>(out)
            })
            .await?;
        let (mut season, mut show) = (None, None);
        if let Some((show_id, number)) = parents {
            season = Some(self.info_load(InfoTarget::Season(show_id, number)).await?);
            show = Some(self.info_load(InfoTarget::Show(show_id)).await?);
        }
        Ok(ItemInfos { item: own, fit, season, show })
    }

    /// How a loaded file fits the cut it is used on: by its fingerprint when it has one, else by the video's length.
    /// A file someone said to use anyway is used.
    pub async fn info_fit(&self, loaded: &LoadedInfo) -> Option<Match> {
        let doc = &loaded.archive.as_ref()?.doc;
        let duration = loaded.runtime_ms.map_or(0.0, |m| m as f64 / 1000.0);
        let media = loaded.media.clone().filter(|_| wittyinfo::has_fingerprint(doc));
        let fingerprint = match media {
            Some(path) => {
                tokio::task::spawn_blocking(move || wittyinfo::fingerprint_file(&path).ok()).await.ok().flatten()
            }
            None => None,
        };
        let mut m = wittyinfo::match_media(doc, duration, fingerprint);
        if !m.usable && loaded.force {
            m.result = Fit::Forced;
            m.usable = true;
        }
        Some(m)
    }

    /// What a season's and a show's file hold, for an episode's editor.
    pub fn info_summaries(infos: &ItemInfos) -> (Option<InfoSummary>, Option<InfoSummary>) {
        (infos.season.as_ref().map(summary_of), infos.show.as_ref().map(summary_of))
    }

    /// Puts a title's name, tagline and overview in the language of who reads it (`wanted`, most wanted first), where
    /// its `.wittyinfo` or `.wittyaudio` has them. Only for a title already found for that person: it changes words, nothing else.
    pub async fn translate_item(&self, item: &mut Item, wanted: &[String]) {
        if wanted.is_empty() {
            return;
        }
        let target = match item.kind {
            ItemKind::Movie | ItemKind::Video | ItemKind::Episode => InfoTarget::Item(item.id),
            // A song's and an album's words are in their `.wittyaudio`.
            ItemKind::Track => InfoTarget::Item(item.id),
            ItemKind::Album => InfoTarget::Album(item.id),
            ItemKind::Show => InfoTarget::Show(item.id),
            ItemKind::Season => match (item.parent_id, item.number.and_then(|n| u32::try_from(n).ok())) {
                (Some(show), Some(number)) => InfoTarget::Season(show, number),
                _ => return,
            },
            _ => return,
        };
        // A file that can't be read leaves the words as they are.
        let Ok(loaded) = self.info_load(target).await else { return };
        let Some(file) = loaded.archive else { return };
        let said = info::translated_details(&file.doc, wanted);
        // The file may be anyone's: its name is one line, without hidden characters.
        let title = said.title.map(|t| clean::line(&t, 0)).filter(|t| !t.is_empty());
        if let Some(title) = title {
            item.title = title;
        }
        if said.overview.is_some() {
            item.overview = said.overview;
        }
        if said.tagline.is_some() {
            item.tagline = said.tagline;
        }
    }

    /// A title's name, overview and tagline as they are kept, in no other language: what a translator works from.
    /// For an administrator's editor only; it looks at nobody's limits.
    pub async fn own_words(&self, item: i64) -> Result<(String, Option<String>, Option<String>), Error> {
        self.db
            .read(move |c| {
                c.query_row("SELECT title, overview, tagline FROM items WHERE id = ?1", [item], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?
                .ok_or(Error::NotFound)
            })
            .await
    }

    /// The chapters in the video file itself, from what the probe found.
    pub async fn info_chapters(&self, item: i64) -> Result<Vec<FileChapter>, Error> {
        let probe: Option<String> = self
            .db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row(
                        "SELECT probe FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
                        [item],
                        |r| r.get::<_, Option<String>>(0),
                    )
                    .optional()?
                    .flatten(),
                )
            })
            .await?;
        let Some(info) = probe.and_then(|p| serde_json::from_str::<wms_media::MediaInfo>(&p).ok()) else {
            return Ok(Vec::new());
        };
        Ok(info
            .chapters
            .iter()
            .map(|c| FileChapter { start_sec: c.start_ms as f64 / 1000.0, title: c.title.clone().unwrap_or_default() })
            .collect())
    }

    /// What playing takes from an item's `.wittyinfo` files: skip ranges (which the caller merges with the other
    /// sources of markers), scenes, content filters, where to start, and the file's playback preferences. A file made
    /// for another cut gives nothing unless someone said to use it anyway; a season's or a show's file gives times.
    pub async fn wittyinfo_playback(&self, item: i64) -> Result<InfoPlayback, Error> {
        self.wittyinfo_playback_in(item, &[]).await
    }

    /// [`Library::wittyinfo_playback`] with the names of scenes, parts, filters and subtitles in the language of who
    /// plays it (`wanted`, most wanted first), where the files have them.
    pub async fn wittyinfo_playback_in(&self, item: i64, wanted: &[String]) -> Result<InfoPlayback, Error> {
        let infos = self.item_infos(item).await?;
        let mut out = InfoPlayback { origin: infos.item.origin, fit: infos.fit.clone(), ..InfoPlayback::default() };
        let layer = |doc: &Document, source, rate| {
            let (markers, absent) = markers::from_wittyinfo(doc, source, rate);
            Layer { source, markers, absent }
        };
        if let Some(doc) = infos.usable() {
            let doc = &*info::in_language(doc, wanted);
            let cut = infos.fit.as_ref().and_then(|m| m.cut.as_deref());
            let doc = &*cut.map_or(Cow::Borrowed(doc), |id| on_cut(doc, id));
            let rate = infos.fit.as_ref().map_or(1.0, |m| m.rate);
            let at = |sec: f64| ms(sec * rate);
            out.segments.push(layer(doc, Source::Wittyinfo, rate));
            out.scenes = info::chapters(doc)
                .into_iter()
                .map(|c| InfoScene {
                    start_ms: at(c.start),
                    thumbnail_ms: (c.thumbnail_at != c.start).then(|| at(c.thumbnail_at)),
                    title: c.title,
                })
                .collect();
            out.filters = info::filters(doc)
                .into_iter()
                .map(|f| InfoFilter {
                    category: f.category,
                    severity: f.severity.map_or(0, i64::from),
                    start_ms: at(f.start),
                    end_ms: at(f.end),
                    // No player blurs yet, so a blur is said as a warning.
                    action: match f.action {
                        Some(info::FilterAction::Skip) => "skip",
                        Some(info::FilterAction::Mute) => "mute",
                        Some(info::FilterAction::Blur | info::FilterAction::Warn) => "warn",
                        None => "",
                    }
                    .to_owned(),
                    label: f.label.unwrap_or_default(),
                })
                .collect();
            out.language = doc.get("/language").and_then(|l| l.as_str()).unwrap_or_default().to_owned();
            let p = info::playback(doc);
            out.start_at_ms = p.start_at.map(at);
            out.volume_db = p.volume_db;
            out.aspect_ratio = p.aspect_ratio.unwrap_or_default();
            out.subtitle_mode = p.subtitle_mode.unwrap_or_default();
            out.subtitle_language = p.subtitle_language.unwrap_or_default();
            out.audio_language = p.audio_language.unwrap_or_default();
            let files = infos.item.archive.as_ref().map(|a| &a.files);
            out.subtitles = info::subtitles(doc)
                .into_iter()
                .filter_map(|s| {
                    let member = s.file?;
                    Some(InfoSubtitle {
                        data: files?.get(&member)?.clone(),
                        name: member.strip_prefix("subtitles/")?.to_owned(),
                        language: s.language,
                        label: s.label,
                        kind: s.kind,
                    })
                })
                .collect();
        }
        for (loaded, source) in [(&infos.season, Source::SeasonInfo), (&infos.show, Source::ShowInfo)] {
            if let Some(file) = loaded.as_ref().and_then(|l| l.archive.as_ref()) {
                out.defaults = true;
                out.segments.push(layer(&info::in_language(&file.doc, wanted), source, 1.0));
            }
        }
        Ok(out)
    }
}
