// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MIDI songs and SID and AdLib tunes as sound: each is played once, by `wms_midi` or `wms_tunes`, into a WAV file,
//! which is then served like any other song. The files are kept under a size cap, and the one played least recently
//! goes first.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::SystemTime;

use sha2::{Digest, Sha256};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use wms_midi::Song;
use wms_tunes::Tune;

/// Whether a file is heard only as the sound made of it here.
pub(crate) fn is_made(path: &Path) -> bool {
    wms_midi::is_midi_name(path) || wms_tunes::is_tune_name(path)
}

/// Why a song couldn't be made into sound.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("the file couldn't be read or written: {0}")]
    Io(#[from] std::io::Error),
    /// The file is at fault, in the reader's words.
    #[error("{0}")]
    Bad(String),
}

impl From<wms_midi::Error> for Error {
    fn from(e: wms_midi::Error) -> Error {
        match e {
            wms_midi::Error::Io(e) => Error::Io(e),
            other => Error::Bad(other.to_string()),
        }
    }
}

impl From<wms_tunes::Error> for Error {
    fn from(e: wms_tunes::Error) -> Error {
        match e {
            wms_tunes::Error::Io(e) => Error::Io(e),
            other => Error::Bad(other.to_string()),
        }
    }
}

/// The most room the kept songs take. An hour, the longest a file plays, is about 635 MB.
const LIMIT: u64 = 1 << 30;
/// How many songs are played into files at once.
const AT_ONCE: usize = 2;

#[derive(Debug)]
pub(crate) struct Midi {
    dir: PathBuf,
    limit: u64,
    /// One lock for each song being asked for now.
    songs: Mutex<HashMap<String, Weak<AsyncMutex<()>>>>,
    renders: Arc<Semaphore>,
}

impl Midi {
    pub(crate) fn new(dir: PathBuf) -> Midi {
        Midi { dir, limit: LIMIT, songs: Mutex::default(), renders: Arc::new(Semaphore::new(AT_ONCE)) }
    }

    /// The WAV file of the song at `path`, made now if it isn't kept.
    pub(crate) async fn wav(&self, path: &Path) -> Result<PathBuf, Error> {
        // A changed file is another song.
        let meta = tokio::fs::metadata(path).await?;
        let changed = meta.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
        let mut hash = Sha256::new();
        hash.update(path.as_os_str().as_encoded_bytes());
        hash.update(meta.len().to_le_bytes());
        hash.update(changed.map_or(0, |d| d.as_nanos()).to_le_bytes());
        let key: String = hash.finalize()[..16].iter().map(|b| format!("{b:02x}")).collect();

        let lock = {
            let mut songs = self.songs.lock().unwrap_or_else(PoisonError::into_inner);
            songs.retain(|_, l| l.strong_count() > 0);
            songs.get(&key).and_then(Weak::upgrade).unwrap_or_else(|| {
                let lock = Arc::default();
                songs.insert(key.clone(), Arc::downgrade(&lock));
                lock
            })
        };
        let one = lock.lock_owned().await;
        let wav = self.dir.join(format!("{key}.wav"));
        if tokio::fs::metadata(&wav).await.is_ok() {
            touch(&wav);
            return Ok(wav);
        }
        let turn = self.renders.clone().acquire_owned().await;
        let (source, out, dir, limit) = (path.to_owned(), wav.clone(), self.dir.clone(), self.limit);
        // The locks go with the work, so a listener who leaves doesn't let a second rendering start beside it.
        let made = tokio::task::spawn_blocking(move || {
            let _held = (one, turn);
            render(&source, &out)?;
            evict(&dir, limit, &out);
            Ok::<_, Error>(())
        });
        made.await.map_err(std::io::Error::other)??;
        Ok(wav)
    }
}

/// Written beside and renamed, so half a song is never served.
fn render(source: &Path, out: &Path) -> Result<(), Error> {
    enum Read {
        Midi(Song),
        Tune(Tune),
    }
    let song =
        if wms_tunes::is_tune_name(source) { Read::Tune(Tune::read(source)?) } else { Read::Midi(Song::read(source)?) };
    let partial = out.with_extension("part");
    let written = (|| {
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = std::io::BufWriter::new(std::fs::File::create(&partial)?);
        match &song {
            Read::Midi(song) => song.write_wav(&mut file)?,
            Read::Tune(tune) => tune.write_wav(&mut file)?,
        }
        file.flush()?;
        std::fs::rename(&partial, out)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

fn touch(wav: &Path) {
    let _ = std::fs::File::options().write(true).open(wav).and_then(|f| f.set_modified(SystemTime::now()));
}

/// Removes the songs played least recently until the rest fit; `keep`, just made, stays.
fn evict(dir: &Path, limit: u64, keep: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = read
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "wav"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = kept.iter().map(|k| k.1).sum();
    kept.sort();
    for (_, size, path) in kept {
        if total <= limit {
            break;
        }
        if path != keep && std::fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A one-note MIDI file of `beats` half seconds.
    fn midi(beats: u8) -> Vec<u8> {
        let mut track = vec![0x00, 0x90, 60, 100];
        for _ in 1..beats {
            track.extend([0x60, 0x90, 60, 100]);
        }
        track.extend([0x60, 0x80, 60, 0, 0x00, 0xff, 0x2f, 0x00]);
        let mut out = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
        out.extend((track.len() as u32).to_be_bytes());
        out.extend(track);
        out
    }

    #[tokio::test]
    async fn one_file_for_many_listeners_and_the_oldest_go_first() {
        let dir = tempfile::tempdir().unwrap();
        let songs: Vec<PathBuf> = (0..3).map(|i| dir.path().join(format!("song{i}.mid"))).collect();
        for s in &songs {
            std::fs::write(s, midi(2)).unwrap();
        }
        let mut midi_cache = Midi::new(dir.path().join("kept"));
        let (a, b) = tokio::join!(midi_cache.wav(&songs[0]), midi_cache.wav(&songs[0]));
        let first = a.unwrap();
        assert_eq!(first, b.unwrap());
        assert_eq!(std::fs::read_dir(&midi_cache.dir).unwrap().count(), 1);
        let size = std::fs::metadata(&first).unwrap().len();
        assert!(size > 44, "{size}");

        // Room for two.
        midi_cache.limit = size * 2 + size / 2;
        let second = midi_cache.wav(&songs[1]).await.unwrap();
        std::fs::File::options().write(true).open(&second).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
        let third = midi_cache.wav(&songs[2]).await.unwrap();
        assert!(first.is_file() && third.is_file() && !second.exists());

        std::fs::write(&songs[0], b"not a song").unwrap();
        assert!(matches!(midi_cache.wav(&songs[0]).await, Err(Error::Bad(_))));
    }
}
