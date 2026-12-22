// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How loud songs are, for playing them at one level. After a scan every new song is listened to once, at low priority
//! and on one processor, and what was found is kept with its file; nothing is measured when a song is played. A song
//! that says its own gain isn't listened to.

use std::{collections::HashMap, path::Path, time::Duration};

use wms_db::rusqlite::{Connection, params, params_from_iter, types::Value};
use wms_media::{RunOptions, proc};
use wms_scan::sidecars::loudness::Gains;

use crate::music_files::{SongFile, blocking, loudness_of};
use crate::{Error, Library, Listening};

/// What a song is brought to: ReplayGain 2's level.
const TARGET_LUFS: f64 = -18.0;
/// The meter's floor: a silent file.
const SILENT_LUFS: f64 = -70.0;
/// The longest one song may take.
const TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// How many songs are looked up at once.
const BATCH: usize = 25;
/// How often a run looks whether the people being served are gone.
const WAIT: Duration = Duration::from_secs(5);

/// The songs of a music library with a file on this computer that nothing is kept about, or that changed since.
const WAITING: &str = "FROM media_files m JOIN items i ON i.id = m.item_id JOIN libraries b ON b.id = i.library_id
  LEFT JOIN file_loudness l ON l.file_id = m.id AND l.size = m.size AND l.modified = m.modified
  WHERE i.library_id = ?1 AND b.kind = 'music' AND i.kind = 'track' AND i.missing = 0 AND m.missing = 0 AND m.part = 0
    AND instr(m.path, '://') = 0 AND instr(m.path, '#track=') = 0 AND l.file_id IS NULL";

/// A file to listen to.
struct Waiting {
    id: i64,
    size: i64,
    modified: i64,
    file: SongFile,
}

fn waiting(c: &Connection, library: i64, after: i64) -> Result<Vec<Waiting>, Error> {
    let roots = crate::music_files::roots(c, library)?;
    let sql =
        format!("SELECT m.id, m.size, m.modified, m.path, m.probe {WAITING} AND m.id > ?2 ORDER BY m.id LIMIT ?3");
    let mut q = c.prepare(&sql)?;
    let rows = q.query_map(params![library, after, i64::try_from(BATCH).unwrap_or(i64::MAX)], |r| {
        Ok(Waiting {
            id: r.get(0)?,
            size: r.get(1)?,
            modified: r.get(2)?,
            file: SongFile::at(r.get(3)?, r.get(4)?, roots.clone()),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// What the meter's summary says: the loudness of the whole in LUFS and the highest sample as a share of full scale.
fn summary(said: &str) -> Option<(f64, Option<f64>)> {
    let said = &said[said.rfind("Summary:")?..];
    let number = |name: &str, unit: &str| {
        said.lines()
            .find_map(|line| line.trim().strip_prefix(name)?.trim().strip_suffix(unit)?.trim().parse::<f64>().ok())
    };
    let lufs = number("I:", "LUFS").filter(|v| v.is_finite())?;
    let peak = number("Peak:", "dBFS").filter(|v| v.is_finite()).map(|db| 10f64.powf(db / 20.0));
    Some((lufs, peak))
}

/// Listens to one song. `Err` when FFmpeg itself can't be run; a song it can't read has no gains.
async fn measure(ffmpeg: &Path, song: &Path) -> Result<Gains, wms_media::MediaError> {
    let mut args = proc::args(["-hide_banner", "-nostats", "-nostdin", "-loglevel", "info", "-threads", "1"]);
    args.extend(wms_media::file_input(song));
    // The meter's line for every tenth of a second is left out: only its summary is read.
    args.extend(proc::args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-af", "ebur128=peak=sample:framelog=verbose"]));
    args.extend(proc::args(["-f", "null", "-"]));
    let options = RunOptions { low_priority: true, timeout: Some(TIMEOUT), ..RunOptions::default() };
    let out = match proc::run(ffmpeg, &args, &options).await {
        Ok(out) => out,
        Err(wms_media::MediaError::TimedOut { .. }) => return Ok(Gains::default()),
        Err(error) => return Err(error),
    };
    let Some((lufs, peak)) = summary(&out.stderr).filter(|(lufs, _)| out.success() && *lufs > SILENT_LUFS) else {
        return Ok(Gains::default());
    };
    let gain = (TARGET_LUFS - lufs).clamp(-60.0, 60.0);
    Ok(Gains { track_db: Some((gain * 100.0).round() / 100.0), track_peak: peak, ..Gains::default() })
}

/// What is kept of these songs' files.
pub(crate) fn of_songs(c: &Connection, ids: &[i64]) -> Result<HashMap<i64, Gains>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT m.item_id, l.track_db, l.album_db, l.track_peak, l.album_peak FROM media_files m
         JOIN file_loudness l ON l.file_id = m.id AND l.size = m.size AND l.modified = m.modified
         WHERE m.part = 0 AND m.missing = 0 AND m.item_id IN ({})",
        vec!["?"; ids.len()].join(",")
    );
    let ids = ids.iter().map(|id| Value::Integer(*id));
    let mut q = c.prepare(&sql)?;
    let rows = q.query_map(params_from_iter(ids), |r| Ok((r.get(0)?, gains(r, 1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn gains(r: &wms_db::rusqlite::Row<'_>, at: usize) -> wms_db::rusqlite::Result<Gains> {
    Ok(Gains { track_db: r.get(at)?, album_db: r.get(at + 1)?, track_peak: r.get(at + 2)?, album_peak: r.get(at + 3)? })
}

/// One song of an album, for the album's own level.
struct Part {
    length: f64,
    gains: Option<Gains>,
}

/// An album's level and highest sample: what its songs' own tags say of it, or else what its songs come to together, by
/// how long each is. Nothing until every song has been listened to, so an album doesn't change as it is measured.
fn together(parts: &[Part]) -> Gains {
    if let Some(said) = parts.iter().filter_map(|p| p.gains).find(|g| g.album_db.is_some()) {
        return Gains { track_db: None, track_peak: None, ..said };
    }
    if parts.iter().any(|p| p.gains.is_none()) {
        return Gains::default();
    }
    let (mut energy, mut length, mut peak) = (0.0, 0.0, None::<f64>);
    for part in parts {
        let Some(Gains { track_db: Some(gain), track_peak, .. }) = part.gains else { continue };
        energy += part.length * 10f64.powf((TARGET_LUFS - gain) / 10.0);
        length += part.length;
        peak = track_peak.map(|p| peak.map_or(p, |most| most.max(p))).or(peak);
    }
    if length <= 0.0 {
        return Gains::default();
    }
    let gain = (TARGET_LUFS - 10.0 * (energy / length).log10()).clamp(-60.0, 60.0);
    Gains { album_db: Some((gain * 100.0).round() / 100.0), album_peak: peak, ..Gains::default() }
}

/// The levels of these albums, those that have one.
pub(crate) fn of_albums(c: &Connection, ids: &[i64]) -> Result<HashMap<i64, Gains>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT i.parent_id, coalesce(i.runtime_ms, 0), l.file_id IS NOT NULL, l.track_db, l.album_db, l.track_peak,
           l.album_peak
         FROM items i JOIN media_files m ON m.item_id = i.id AND m.part = 0 AND m.missing = 0
         LEFT JOIN file_loudness l ON l.file_id = m.id AND l.size = m.size AND l.modified = m.modified
         WHERE i.kind = 'track' AND i.missing = 0 AND i.parent_id IN ({})",
        vec!["?"; ids.len()].join(",")
    );
    let ids = ids.iter().map(|id| Value::Integer(*id));
    let mut albums: HashMap<i64, Vec<Part>> = HashMap::new();
    let mut q = c.prepare(&sql)?;
    let mut rows = q.query(params_from_iter(ids))?;
    while let Some(r) = rows.next()? {
        // A song of unknown length counts for a little, so an album of them still has a level.
        let length = r.get::<_, i64>(1)?.max(1000) as f64;
        let gains = if r.get(2)? { Some(gains(r, 3)?) } else { None };
        albums.entry(r.get(0)?).or_default().push(Part { length, gains });
    }
    Ok(albums.into_iter().map(|(id, parts)| (id, together(&parts))).filter(|(_, g)| !g.is_empty()).collect())
}

impl Library {
    /// How many songs of a library wait to be listened to.
    pub async fn songs_to_measure(&self, library: i64) -> Result<u64, Error> {
        let sql = format!("SELECT count(*) {WAITING}");
        let n: i64 = self.db.read(move |c| Ok::<_, Error>(c.query_row(&sql, [library], |r| r.get(0))?)).await?;
        Ok(u64::try_from(n).unwrap_or(0))
    }

    /// Listens to the next few songs after file `after`, one at a time, waiting while people are being served. Says how
    /// many it did and the last file it came to, or `None` when there are no more.
    pub async fn measure_songs(
        &self,
        library: i64,
        after: i64,
        ffmpeg: &Path,
        run: &Listening,
    ) -> Result<Option<(u64, i64)>, Error> {
        let batch = self.db.read(move |c| waiting(c, library, after)).await?;
        let Some(last) = batch.last().map(|w| w.id) else { return Ok(None) };
        let mut done = 0;
        for w in batch {
            while (run.busy)() && !(run.stop)() {
                tokio::time::sleep(WAIT).await;
            }
            if (run.stop)() {
                return Ok(None);
            }
            let Waiting { id, size, modified, file } = w;
            let (path, said) = blocking(move || Ok((file.local(), loudness_of(&file)))).await?;
            // A drive that isn't there now may be there next time.
            let Some(path) = path else { continue };
            let (source, found) = if said.track_db.is_some() {
                ("tags", said)
            } else {
                let heard = measure(ffmpeg, &path).await.map_err(|e| Error::Source(e.to_string()))?;
                ("measured", said.or(heard))
            };
            let write = self.db.write(move |tx| {
                // The file may have left the library meanwhile.
                tx.execute(
                    "INSERT OR REPLACE INTO file_loudness
                       (file_id, size, modified, source, track_db, album_db, track_peak, album_peak)
                     SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8 FROM media_files WHERE id = ?1",
                    params![
                        id,
                        size,
                        modified,
                        source,
                        found.track_db,
                        found.album_db,
                        found.track_peak,
                        found.album_peak
                    ],
                )?;
                Ok::<_, Error>(())
            });
            write.await?;
            done += 1;
        }
        Ok(Some((done, last)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meters_summary_is_read() {
        let said = "[Parsed_ebur128_0 @ 0x1] Summary:\n\n  Integrated loudness:\n    I:         -23.0 LUFS\n    \
                    Threshold: -33.0 LUFS\n\n  Loudness range:\n    LRA:         0.0 LU\n\n  Sample peak:\n    Peak:       \
                    -6.0 dBFS\n";
        let (lufs, peak) = summary(said).expect("a summary");
        assert!((lufs + 23.0).abs() < 1e-9 && (peak.expect("a peak") - 0.501).abs() < 0.001);
        assert_eq!(summary("Summary:\n I: -70.0 LUFS\n Peak: -inf dBFS"), Some((-70.0, None)));
        assert_eq!(summary("Conversion failed!"), None);
    }

    #[test]
    fn an_album_has_a_level_once_all_its_songs_do() {
        let song = |length, gain| Part {
            length,
            gains: Some(Gains { track_db: gain, track_peak: gain.map(|_| 0.5), ..Gains::default() }),
        };
        let level = |parts: &[Part]| together(parts).album_db;
        assert_eq!(level(&[song(1000.0, Some(-4.0)), song(9000.0, Some(-4.0))]), Some(-4.0));
        // The louder song counts for more, and a silent one for nothing.
        let mixed = level(&[song(1000.0, Some(-10.0)), song(1000.0, Some(0.0)), song(1000.0, None)]).expect("a level");
        assert!((-10.0..-5.0).contains(&mixed), "{mixed}");
        assert_eq!(level(&[song(1000.0, Some(-4.0)), Part { length: 1000.0, gains: None }]), None);
        assert_eq!(level(&[]), None);
    }
}
