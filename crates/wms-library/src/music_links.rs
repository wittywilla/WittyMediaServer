// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Songs tied to their music videos (LIB-099): a round of matching over every song and video, ties and parts made by
//! hand, and what a song or a video is tied to. The matching itself is `wms_scan::music::matching`; this keeps what it
//! finds.

use std::collections::{HashMap, HashSet};

use wms_db::rusqlite::{self, Connection, OptionalExtension, params};
use wms_scan::music::match_videos;
use wms_scan::music::matching::{How, Recording, valid_sync_ms};

use wms_core::Viewer;

use crate::{Error, Library, now};

/// Most things a list of links, suggestions or candidates holds.
pub const MAX_LINKS: usize = 500;
/// Most songs or videos one round of matching looks at; a library beyond this is matched in part, never all in memory.
pub const MAX_MATCHED: usize = 50_000;

/// What one round of matching came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Matched {
    /// Pairs it tied without asking.
    pub tied: usize,
    /// Pairs left for an administrator to look at.
    pub suggested: usize,
}

/// A song and a video, tied or suggested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicLink {
    /// The song.
    pub song_id: i64,
    /// The video.
    pub video_id: i64,
    /// `tied` or `suggested`.
    pub state: String,
    /// `isrc`, `recording`, `name`, `close` or `hand`.
    pub how: String,
    /// Where the song starts in the video.
    pub sync_ms: Option<i64>,
    /// Who tied it, when someone did.
    pub by: String,
}

/// The song or the video at one end of a link.
#[derive(Debug, Clone, PartialEq)]
pub struct MusicSide {
    /// The item.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// Its title.
    pub title: String,
    /// The artist: a song's, a video's.
    pub artist: String,
    /// A song's album.
    pub album: String,
    /// Its length in seconds.
    pub runtime_sec: f64,
    /// When it last changed.
    pub updated_at: i64,
}

/// Which end of a link an item can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicRole {
    /// A song of a music library.
    Song,
    /// A video of a music video library.
    Video,
}

fn word(h: How) -> &'static str {
    match h {
        How::Isrc => "isrc",
        How::Recording => "recording",
        How::Name => "name",
        How::Close => "close",
    }
}

const ARTIST_OF_VIDEO: &str = "COALESCE(NULLIF(i.artist, ''), json_extract(i.studios, '$[0]'), '')";

fn recordings(c: &Connection, songs: bool) -> Result<Vec<Recording>, Error> {
    let (kind, item_kind, artist) =
        if songs { ("music", "track", "COALESCE(i.artist, '')") } else { ("musicvideos", "video", ARTIST_OF_VIDEO) };
    let sql = format!(
        "SELECT i.id, i.title, {artist}, COALESCE(i.album_artist, ''), COALESCE(json_extract(i.extra, '$.isrc'), ''),
                COALESCE(json_extract(i.extra, '$.mbid'), ''), COALESCE(i.runtime_ms, 0)
         FROM items i JOIN libraries b ON b.id = i.library_id
         WHERE b.kind = ?1 AND i.kind = ?2 AND i.missing = 0 ORDER BY i.id LIMIT {MAX_MATCHED}"
    );
    let mut st = c.prepare(&sql)?;
    let rows = st.query_map(params![kind, item_kind], |r| {
        let (artist, album_artist): (String, String) = (r.get(2)?, r.get(3)?);
        Ok(Recording {
            id: r.get(0)?,
            title: r.get(1)?,
            artists: [artist, album_artist].into_iter().filter(|a| !a.is_empty()).collect(),
            isrc: r.get(4)?,
            mbid: r.get(5)?,
            seconds: r.get::<_, i64>(6)? as f64 / 1000.0,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn rematch(c: &rusqlite::Transaction<'_>) -> Result<Matched, Error> {
    let songs = recordings(c, true)?;
    let videos = recordings(c, false)?;
    let mut untied: HashSet<(i64, i64)> = HashSet::new();
    let mut handled: HashSet<i64> = HashSet::new();
    {
        let mut st = c.prepare("SELECT song_id, video_id, state FROM music_links WHERE by <> ''")?;
        for row in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))? {
            let (song, video, state) = row?;
            if state == "tied" {
                handled.insert(video);
            } else {
                untied.insert((song, video));
            }
        }
    }
    let open: Vec<Recording> = videos.into_iter().filter(|v| !handled.contains(&v.id)).collect();
    let pairs = match_videos(&songs, &open, |s, v| untied.contains(&(s, v)));

    type Was = (String, String, Option<i64>);
    let mut old: HashMap<(i64, i64), Was> = HashMap::new();
    {
        let mut st = c.prepare("SELECT song_id, video_id, state, how, sync_ms FROM music_links WHERE by = ''")?;
        for row in st.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?, r.get(4)?))))? {
            let (k, w) = row?;
            old.insert(k, w);
        }
    }
    let at = now();
    let mut res = Matched::default();
    for p in pairs {
        let state = if p.sure { "tied" } else { "suggested" };
        if p.sure {
            res.tied += 1;
        } else {
            res.suggested += 1;
        }
        let how = word(p.how);
        let was = old.remove(&(p.song_id, p.video_id));
        // Only what changed is written: a scan that finds nothing new writes nothing.
        if was.as_ref().is_some_and(|(s, h, y)| s == state && h == how && *y == p.sync_ms) {
            continue;
        }
        c.execute(
            "INSERT INTO music_links (song_id, video_id, state, how, sync_ms, by, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?6)
             ON CONFLICT (song_id, video_id) DO UPDATE SET state = excluded.state, how = excluded.how,
               sync_ms = excluded.sync_ms, updated_at = excluded.updated_at WHERE music_links.by = ''",
            params![p.song_id, p.video_id, state, how, p.sync_ms, at],
        )?;
    }
    for (song, video) in old.into_keys() {
        c.execute("DELETE FROM music_links WHERE song_id = ?1 AND video_id = ?2 AND by = ''", [song, video])?;
    }
    Ok(res)
}

fn role_of(c: &Connection, item: i64) -> Result<Option<MusicRole>, Error> {
    let row: Option<(String, String)> = c
        .query_row(
            "SELECT b.kind, i.kind FROM items i JOIN libraries b ON b.id = i.library_id WHERE i.id = ?1",
            [item],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match row.as_ref().map(|(a, b)| (a.as_str(), b.as_str())) {
        Some(("music", "track")) => Some(MusicRole::Song),
        Some(("musicvideos", "video")) => Some(MusicRole::Video),
        _ => None,
    })
}

fn link_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<MusicLink> {
    Ok(MusicLink {
        song_id: r.get(0)?,
        video_id: r.get(1)?,
        state: r.get(2)?,
        how: r.get(3)?,
        sync_ms: r.get(4)?,
        by: r.get(5)?,
    })
}

const COLS: &str = "song_id, video_id, state, how, sync_ms, by";

fn not_a_pair() -> Error {
    Error::invalid("song", "That isn't a song and a music video.")
}

fn check_pair(c: &Connection, song: i64, video: i64) -> Result<(), Error> {
    if role_of(c, song)? == Some(MusicRole::Song) && role_of(c, video)? == Some(MusicRole::Video) {
        Ok(())
    } else {
        Err(not_a_pair())
    }
}

impl Library {
    /// Matches every song with every music video again. What someone tied or untied stays as it is; the rest is
    /// replaced with this round's answer.
    pub async fn rematch_music(&self) -> Result<Matched, Error> {
        self.db.write(rematch).await
    }

    /// The song or the video at one end of a link, when the viewer may see it and it is still there.
    pub async fn music_side(&self, viewer: &Viewer, id: i64) -> Result<Option<MusicSide>, Error> {
        match self.item(viewer, id).await {
            Ok(_) => {}
            Err(Error::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        }
        self.db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row(
                        &format!(
                            "SELECT i.id, i.library_id, i.title, i.kind, COALESCE(i.artist, ''), COALESCE(i.album_artist, ''),
                                    COALESCE(i.album, ''), COALESCE(i.runtime_ms, 0), i.updated_at, {ARTIST_OF_VIDEO}
                             FROM items i WHERE i.id = ?1 AND i.missing = 0"
                        ),
                        [id],
                        |r| {
                            let video = r.get::<_, String>(3)? == "video";
                            let (artist, album_artist): (String, String) = (r.get(4)?, r.get(5)?);
                            Ok(MusicSide {
                                id: r.get(0)?,
                                library_id: r.get(1)?,
                                title: r.get(2)?,
                                artist: if video {
                                    r.get(9)?
                                } else if artist.is_empty() {
                                    album_artist
                                } else {
                                    artist
                                },
                                album: if video { String::new() } else { r.get(6)? },
                                runtime_sec: r.get::<_, i64>(7)? as f64 / 1000.0,
                                updated_at: r.get(8)?,
                            })
                        },
                    )
                    .optional()?,
                )
            })
            .await
    }

    /// The music videos the viewer may see, by artist or newest first, a page at a time, and whether there are more.
    pub async fn music_videos(
        &self,
        viewer: &Viewer,
        search: &str,
        latest: bool,
        limit: usize,
        offset: usize,
    ) -> Result<(Vec<i64>, bool), Error> {
        let limit = if limit == 0 || limit > 100 { 60 } else { limit };
        let search = search.trim().to_owned();
        let like = format!("%{}%", search.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                use wms_db::rusqlite::types::Value;
                let (limits_sql, mut args) = crate::items::limits(&viewer);
                let mut filters = format!(
                    "i.kind = 'video' AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})
                     AND i.library_id IN (SELECT id FROM libraries WHERE kind = 'musicvideos')"
                );
                if !search.is_empty() {
                    filters.push_str(&format!(
                        " AND (i.title LIKE ? ESCAPE '\\' OR {ARTIST_OF_VIDEO} LIKE ? ESCAPE '\\')"
                    ));
                    args.push(Value::Text(like.clone()));
                    args.push(Value::Text(like));
                }
                let order = if latest {
                    "i.added_at DESC, i.id DESC".to_owned()
                } else {
                    format!("lower({ARTIST_OF_VIDEO}), i.sort_title, i.id")
                };
                args.push(Value::Integer((limit + 1) as i64));
                args.push(Value::Integer(offset as i64));
                let sql = format!(
                    "SELECT i.id FROM {} WHERE {filters} ORDER BY {order} LIMIT ? OFFSET ?",
                    crate::items::FROM
                );
                let mut st = c.prepare(&sql)?;
                let rows = st.query_map(wms_db::rusqlite::params_from_iter(&args), |r| r.get::<_, i64>(0))?;
                let mut ids = rows.collect::<Result<Vec<i64>, _>>()?;
                let more = ids.len() > limit;
                ids.truncate(limit);
                Ok::<_, Error>((ids, more))
            })
            .await
    }

    /// Whether a library holds songs or music videos.
    pub async fn is_music_library(&self, library: i64) -> Result<bool, Error> {
        self.db
            .read(move |c| {
                let kind: Option<String> =
                    c.query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0)).optional()?;
                Ok::<_, Error>(matches!(kind.as_deref(), Some("music" | "musicvideos")))
            })
            .await
    }

    /// Which end of a link an item can be, if any.
    pub async fn music_role(&self, item: i64) -> Result<Option<MusicRole>, Error> {
        self.db.read(move |c| role_of(c, item)).await
    }

    /// Every tie and suggestion an item is in, ties first.
    pub async fn music_links_of(&self, item: i64, ties_only: bool) -> Result<Vec<MusicLink>, Error> {
        self.db
            .read(move |c| {
                let sql = format!(
                    "SELECT {COLS} FROM music_links WHERE (song_id = ?1 OR video_id = ?1) AND state IN ('tied', 'suggested')
                     AND (?2 = 0 OR state = 'tied') ORDER BY state = 'suggested', by = '', created_at, song_id, video_id
                     LIMIT {MAX_LINKS}"
                );
                let mut st = c.prepare(&sql)?;
                let rows = st.query_map(params![item, i64::from(ties_only)], link_of)?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// What an administrator might want to look at, newest first.
    pub async fn music_suggestions(&self, limit: usize) -> Result<Vec<MusicLink>, Error> {
        let limit = if limit == 0 || limit > MAX_LINKS { 100 } else { limit };
        self.db
            .read(move |c| {
                let mut st = c.prepare(&format!(
                    "SELECT {COLS} FROM music_links WHERE state = 'suggested' ORDER BY created_at DESC, video_id, song_id LIMIT ?1"
                ))?;
                let rows = st.query_map([limit as i64], link_of)?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// One pair's link, if there is one.
    pub async fn music_link(&self, song: i64, video: i64) -> Result<Option<MusicLink>, Error> {
        self.db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row(
                        &format!("SELECT {COLS} FROM music_links WHERE song_id = ?1 AND video_id = ?2"),
                        [song, video],
                        link_of,
                    )
                    .optional()?,
                )
            })
            .await
    }

    /// Ties a song to a video for good: a match never changes it. A video has one song, so whatever it was tied to
    /// before is untied, and stays so. `sync_ms` sets where the song starts in the video; `keep_sync` leaves it as it
    /// was.
    pub async fn tie_music(
        &self,
        song: i64,
        video: i64,
        sync_ms: Option<i64>,
        keep_sync: bool,
        by: &str,
    ) -> Result<(), Error> {
        if let Some(ms) = sync_ms
            && valid_sync_ms(ms).is_none()
        {
            return Err(Error::invalid("syncMs", "That's more than ten minutes out."));
        }
        let by = if by.is_empty() { "admin".to_owned() } else { by.to_owned() };
        self.db
            .write(move |tx| {
                check_pair(tx, song, video)?;
                let at = now();
                tx.execute(
                    "UPDATE music_links SET state = 'untied', by = ?1, updated_at = ?2
                     WHERE video_id = ?3 AND song_id <> ?4 AND state = 'tied'",
                    params![by, at, video, song],
                )?;
                tx.execute(
                    "DELETE FROM music_links WHERE video_id = ?1 AND song_id <> ?2 AND state = 'suggested'",
                    [video, song],
                )?;
                let sync = if keep_sync { ", sync_ms = music_links.sync_ms" } else { ", sync_ms = excluded.sync_ms" };
                tx.execute(
                    &format!(
                        "INSERT INTO music_links (song_id, video_id, state, how, sync_ms, by, created_at, updated_at)
                         VALUES (?1, ?2, 'tied', 'hand', ?3, ?4, ?5, ?5)
                         ON CONFLICT (song_id, video_id) DO UPDATE SET state = 'tied',
                           how = CASE WHEN music_links.how IN ('isrc', 'recording', 'name') THEN music_links.how ELSE 'hand' END,
                           by = excluded.by, updated_at = excluded.updated_at{sync}"
                    ),
                    params![song, video, sync_ms, by, at],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Parts a song and a video, and remembers it, so no match ties them again.
    pub async fn untie_music(&self, song: i64, video: i64, by: &str) -> Result<(), Error> {
        let by = if by.is_empty() { "admin".to_owned() } else { by.to_owned() };
        self.db
            .write(move |tx| {
                check_pair(tx, song, video)?;
                let at = now();
                tx.execute(
                    "INSERT INTO music_links (song_id, video_id, state, how, sync_ms, by, created_at, updated_at)
                     VALUES (?1, ?2, 'untied', 'hand', NULL, ?3, ?4, ?4)
                     ON CONFLICT (song_id, video_id) DO UPDATE SET state = 'untied', by = excluded.by,
                       updated_at = excluded.updated_at",
                    params![song, video, by, at],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// The video each of these songs is tied to (the one tied by hand first), where the viewer may see it.
    pub async fn videos_of(&self, viewer: &Viewer, songs: Vec<i64>) -> Result<HashMap<i64, i64>, Error> {
        if songs.is_empty() {
            return Ok(HashMap::new());
        }
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                use wms_db::rusqlite::types::Value;
                let marks = |n: usize| vec!["?"; n].join(", ");
                let mut tied: Vec<(i64, i64)> = Vec::new();
                for some in songs.chunks(500) {
                    let mut st = c.prepare(&format!(
                        "SELECT song_id, video_id FROM music_links WHERE state = 'tied' AND song_id IN ({})
                         ORDER BY by = '', created_at, video_id",
                        marks(some.len())
                    ))?;
                    let rows =
                        st.query_map(wms_db::rusqlite::params_from_iter(some), |r| Ok((r.get(0)?, r.get(1)?)))?;
                    for row in rows {
                        tied.push(row?);
                    }
                }
                let videos: Vec<i64> = tied.iter().map(|(_, v)| *v).collect();
                let mut seen: HashSet<i64> = HashSet::new();
                for some in videos.chunks(500) {
                    let (limits_sql, mut args) = crate::items::limits(&viewer);
                    args.extend(some.iter().map(|id| Value::Integer(*id)));
                    let sql = format!(
                        "SELECT i.id FROM {} WHERE ({limits_sql}) AND i.missing = 0 AND i.hidden = 0 AND i.id IN ({})",
                        crate::items::FROM,
                        marks(some.len())
                    );
                    let mut st = c.prepare(&sql)?;
                    let rows = st.query_map(wms_db::rusqlite::params_from_iter(&args), |r| r.get::<_, i64>(0))?;
                    for row in rows {
                        seen.insert(row?);
                    }
                }
                let mut all = HashMap::new();
                for (song, video) in tied {
                    if seen.contains(&video) {
                        all.entry(song).or_insert(video);
                    }
                }
                Ok::<_, Error>(all)
            })
            .await
    }

    /// Makes `video` the song's one video by hand, or with `None` says it has none. What it was tied to before is
    /// untied, and no match ties it again.
    pub async fn set_song_video(&self, song: i64, video: Option<i64>, by: &str) -> Result<(), Error> {
        let by = if by.is_empty() { "admin".to_owned() } else { by.to_owned() };
        let who = by.clone();
        self.db
            .write(move |tx| {
                match video {
                    Some(video) => check_pair(tx, song, video)?,
                    None if role_of(tx, song)? == Some(MusicRole::Song) => {}
                    None => return Err(not_a_pair()),
                }
                tx.execute(
                    "UPDATE music_links SET state = 'untied', by = ?1, updated_at = ?2
                     WHERE song_id = ?3 AND video_id IS NOT ?4 AND state IN ('tied', 'suggested')",
                    params![who, now(), song, video],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        match video {
            Some(video) => self.tie_music(song, video, None, true, &by).await,
            None => Ok(()),
        }
    }

    /// Items on the other side of a link to choose from by hand: videos for a song, songs for a video, whose title or
    /// artist has `q` in it.
    pub async fn music_candidates(&self, item: i64, q: &str, limit: usize) -> Result<Vec<i64>, Error> {
        let limit = if limit == 0 || limit > 50 { 30 } else { limit };
        let like = format!("%{}%", q.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        self.db
            .read(move |c| {
                let (other, kind, artist) = match role_of(c, item)? {
                    Some(MusicRole::Song) => ("musicvideos", "video", ARTIST_OF_VIDEO),
                    Some(MusicRole::Video) => ("music", "track", "(COALESCE(i.artist, '') || ' ' || COALESCE(i.album_artist, ''))"),
                    None => return Err(not_a_pair()),
                };
                let mut st = c.prepare(&format!(
                    "SELECT i.id FROM items i JOIN libraries b ON b.id = i.library_id
                     WHERE b.kind = ?1 AND i.kind = ?2 AND i.missing = 0 AND (i.title LIKE ?3 ESCAPE '\\' OR {artist} LIKE ?3 ESCAPE '\\')
                     ORDER BY i.sort_title, i.id LIMIT ?4"
                ))?;
                let rows = st.query_map(params![other, kind, like, limit as i64], |r| r.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }
}
