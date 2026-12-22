// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A song's words: a file beside it, then its own tags, then (only if the owner turned it on) a free lyrics service,
//! whose answer is kept on this server and never shared.

use std::path::Path;

use serde_json::{Value, json};
use witty_client_api::types::{LyricLine, Lyrics};
use wms_api::Problem;
use wms_library::{self as lib, LyricsFound, LyricsSong, Words};

use super::*;
use crate::{App, Caller, Scan};

/// What the lyrics service is asked at.
const SERVICE: &str = "https://lrclib.net";
/// How long a look-up that found nothing is believed.
const NOT_FOUND_FOR: u64 = 24 * 60 * 60;

fn words_of(words: Words, source: &str) -> Lyrics {
    if words.timed.is_empty() {
        return Lyrics { synced: None, plain: Some(words.plain), source: source.into() };
    }
    let synced = words.timed.into_iter().map(|l| LyricLine { start_ms: l.start_ms, text: l.text }).collect();
    Lyrics { synced: Some(synced), plain: None, source: source.into() }
}

/// A file beside the song with its name and `.lrc` (timed), `.elrc` or `.txt`, whatever the case of its letters.
fn beside(song: &Path) -> Words {
    let (Some(dir), Some(stem)) = (song.parent(), song.file_stem().and_then(|s| s.to_str())) else {
        return Words::default();
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return Words::default() };
    let (mut timed_file, mut text_file) = (None, None);
    for e in entries.flatten().take(5000) {
        let path = e.path();
        let (Some(name_stem), Some(ext)) = (path.file_stem().and_then(|s| s.to_str()), path.extension()) else {
            continue;
        };
        if !name_stem.eq_ignore_ascii_case(stem) || !e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        match ext.to_string_lossy().to_ascii_lowercase().as_str() {
            "lrc" | "elrc" => timed_file = Some(path),
            "txt" => text_file = Some(path),
            _ => {}
        }
    }
    for path in [timed_file, text_file].into_iter().flatten() {
        let Ok(file) = std::fs::File::open(&path) else { continue };
        let mut bytes = Vec::new();
        if std::io::Read::read_to_end(&mut std::io::Read::take(file, lib::MAX_LYRICS_BYTES as u64), &mut bytes).is_err()
        {
            continue;
        }
        let words = lib::parse_lyrics(&lib::decode_lyrics(&bytes));
        if !words.is_empty() {
            return words;
        }
    }
    Words::default()
}

/// Percent-encodes a query value.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What the service has for a song: the exact look-up first, then a search keeping only what is about as long.
async fn ask_service(scan: &Scan, song: &LyricsSong) -> Option<LyricsFound> {
    let max = 2 * lib::MAX_LYRICS_BYTES + (1 << 16);
    let mut q = format!("artist_name={}&track_name={}", encode(&song.artist), encode(&song.title));
    if !song.album.is_empty() {
        q.push_str(&format!("&album_name={}", encode(&song.album)));
    }
    if song.duration_sec > 0.0 {
        q.push_str(&format!("&duration={}", song.duration_sec.round() as i64));
    }
    let (status, body) = scan.fetch_json(&format!("{SERVICE}/api/get?{q}"), max).await?;
    if status == 200 {
        let found = LyricsFound::from_record(&serde_json::from_slice::<Value>(&body).ok()?);
        return (!found.words().is_empty() || found.instrumental).then_some(found);
    }
    if status != 404 {
        return None;
    }
    let mut q = format!("track_name={}", encode(&song.title));
    if !song.artist.is_empty() {
        q.push_str(&format!("&artist_name={}", encode(&song.artist)));
    }
    let (status, body) = scan.fetch_json(&format!("{SERVICE}/api/search?{q}"), max).await?;
    if status != 200 {
        return None;
    }
    let rows: Vec<Value> = serde_json::from_slice(&body).ok()?;
    let list = rows.iter().take(30).map(LyricsFound::from_record).collect();
    lib::best_match(list, song.duration_sec)
}

/// What was kept of a look-up: the words, or the time it found nothing at.
fn kept(path: &Path) -> Option<Option<Words>> {
    let value: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let text = |k: &str| value[k].as_str().unwrap_or_default().to_owned();
    let words = LyricsFound { synced: text("synced"), plain: text("plain"), ..LyricsFound::default() }.words();
    if !words.is_empty() {
        return Some(Some(words));
    }
    // Nothing was found: believed for a day, then asked again.
    (value["at"].as_u64().is_some_and(|at| now().saturating_sub(at) < NOT_FOUND_FOR)).then_some(None)
}

fn keep(path: &Path, found: Option<&LyricsFound>) {
    let value = match found {
        Some(f) => json!({"synced": f.synced, "plain": f.plain, "at": now()}),
        None => json!({"at": now()}),
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, value.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

impl App {
    /// A song's words, or 404.
    pub(super) async fn lyrics_of(&self, caller: &Caller, id: &str) -> Result<Lyrics, Problem> {
        let viewer = caller.viewer()?;
        let none = || Problem::not_found().detail("There are no words for this song.");
        let id = number(id).map_err(|_| none())?;
        let song = self.library.lyrics_song(viewer, id).await.map_err(library_problem)?.ok_or_else(none)?;
        let scan = self.scan()?;
        let at = std::path::PathBuf::from(&song.path);
        let words = tokio::task::spawn_blocking(move || beside(&at)).await.unwrap_or_default();
        if !words.is_empty() {
            return Ok(words_of(words, "sidecar"));
        }
        if let Some(Ok(info)) = scan.probe(Path::new(&song.path)).await {
            for (key, value) in &info.tags {
                if matches!(key.as_str(), "lyrics" | "unsyncedlyrics" | "unsynced lyrics" | "uslt")
                    || key.starts_with("lyrics-")
                {
                    let words = lib::parse_lyrics(&lib::decode_lyrics(value.as_bytes()));
                    if !words.is_empty() {
                        return Ok(words_of(words, "embedded"));
                    }
                }
            }
        }
        if !self.core.settings().await.map_err(problem)?.lyrics_online {
            return Err(none());
        }
        let file = scan.lyrics_dir().join(format!("{id}.json"));
        let cache = file.clone();
        if let Some(held) = tokio::task::spawn_blocking(move || kept(&cache)).await.ok().flatten() {
            return held.map(|w| words_of(w, "online")).ok_or_else(none);
        }
        let found = ask_service(scan, &song).await;
        let words = found.as_ref().map(LyricsFound::words).filter(|w| !w.is_empty());
        let to_keep = found.clone();
        tokio::task::spawn_blocking(move || keep(&file, to_keep.as_ref())).await.ok();
        words.map(|w| words_of(w, "online")).ok_or_else(none)
    }
}
