// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How long a DVD or a Blu-ray plays: its longest title, as its own tables say. Only those small tables are read,
//! never the video. What a disc says of itself comes before any length found under its name; a found one only picks
//! the title that is the film, where an extra is longer (`describe::store::length_on_disc`).

use std::collections::HashSet;
use std::path::PathBuf;

use serde_json::json;
use witty_disc_fs::DiscFs;
use wms_db::rusqlite::{Connection, params};

use super::job::{R, Runner};
use crate::Error;
use crate::events::ItemChange;

/// The biggest table that is read. Real ones are far smaller.
const MOST_TABLE: i64 = 8 << 20;
/// The most tables of one disc that are read.
const MOST_TABLES: usize = 3000;
/// How many of a disc's lengths are kept to choose from.
const MOST_KEPT: usize = 40;
/// Longer than any disc plays: a table that says so is damaged, or made to mislead.
const MOST_MS: i64 = 24 * 60 * 60 * 1000;

fn be16(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_be_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?)))
}

fn be32(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?)).ok()
}

/// How long a Blu-ray's playlist plays. A piece it comes back to counts once: some discs repeat a menu's for hours.
fn playlist_ms(b: &[u8]) -> Option<i64> {
    if !b.starts_with(b"MPLS") {
        return None;
    }
    let list = be32(b, 8)?;
    let count = be16(b, list.checked_add(6)?)?;
    let mut at = list.checked_add(10)?;
    let mut had = HashSet::new();
    let mut ticks = 0i64;
    for _ in 0..count {
        let item = at.checked_add(2)?;
        let (starts, ends) = (be32(b, item.checked_add(12)?)?, be32(b, item.checked_add(16)?)?);
        if had.insert((b.get(item..item + 5)?, starts, ends)) {
            ticks += i64::try_from(ends.saturating_sub(starts)).ok()?;
        }
        at = item.checked_add(be16(b, at)?)?;
    }
    // The clock of a playlist runs at 45 kHz.
    Some(ticks / 45)
}

/// Two decimal digits in one byte, as a DVD writes its times.
fn digits(b: u8) -> Option<i64> {
    let (tens, ones) = (b >> 4, b & 15);
    (tens < 10 && ones < 10).then(|| i64::from(tens * 10 + ones))
}

/// The longest program of one set of a DVD's titles.
fn title_set_ms(b: &[u8]) -> Option<i64> {
    if !b.starts_with(b"DVDVIDEO-VTS") {
        return None;
    }
    let table = be32(b, 0xCC)?.checked_mul(2048).filter(|at| *at > 0)?;
    let count = be16(b, table)?;
    let program = |n: usize| {
        let at = table.checked_add(be32(b, table + 8 + n * 8 + 4)?)?.checked_add(4)?;
        let time = b.get(at..at.checked_add(3)?)?;
        Some(((digits(time[0])? * 60 + digits(time[1])?) * 60 + digits(time[2])?) * 1000)
    };
    (0..count).filter_map(program).max()
}

/// How long the titles of this disc play, in milliseconds, the longest first. Empty: its tables don't say.
fn titles(disc: &dyn DiscFs) -> Vec<i64> {
    let named = |start: &str, end: &str| {
        let is = |path: &str| {
            let path = witty_disc_fs::key(path);
            path.starts_with(start) && path.ends_with(end)
        };
        let files = disc.files().iter().map(|f| f.path.clone());
        files.filter(|path| is(path)).take(MOST_TABLES).collect::<Vec<_>>()
    };
    let table = |path: &str| disc.read_file(path, MOST_TABLE).ok();
    let lists = named("BDMV/PLAYLIST/", ".MPLS");
    let mut all: Vec<i64> = if lists.is_empty() {
        // A set's second copy of its table is for when the first can't be read.
        let either = |path: &String| {
            let copy = || table(&format!("{}.BUP", path.get(..path.len() - 4)?)).and_then(|b| title_set_ms(&b));
            table(path).and_then(|b| title_set_ms(&b)).or_else(copy)
        };
        named("VIDEO_TS/VTS_", "_0.IFO").iter().filter_map(either).collect()
    } else {
        lists.iter().filter_map(|path| playlist_ms(&table(path)?)).collect()
    };
    all.retain(|ms| (1000..=MOST_MS).contains(ms));
    all.sort_unstable_by(|a, b| b.cmp(a));
    all.dedup();
    all.truncate(MOST_KEPT);
    all
}

/// A disc in the library, with its files as they are now.
struct Disc {
    item: i64,
    files: Vec<PathBuf>,
    /// What tells these files from others: when it is the same, they aren't read again.
    mark: String,
}

/// The discs whose files haven't been read for their length yet.
fn unread(c: &Connection, library: i64) -> Result<Vec<Disc>, Error> {
    let sql = "SELECT i.id, m.path, m.size, m.modified, coalesce(json_extract(i.extra, '$.discLength.of'), '')
               FROM items i JOIN media_files m ON m.item_id = i.id AND m.missing = 0
               WHERE i.library_id = ?1 AND i.missing = 0 AND i.kind IN ('movie', 'episode', 'video', 'extra')
                 AND (json_extract(i.extra, '$.disc.format') LIKE 'dvd%' OR json_extract(i.extra, '$.disc.format') LIKE 'bluray%')
               ORDER BY i.id, m.part";
    let mut all: Vec<(Disc, String)> = Vec::new();
    let mut q = c.prepare_cached(sql)?;
    let mut rows = q.query([library])?;
    while let Some(r) = rows.next()? {
        let item: i64 = r.get(0)?;
        if all.last().is_none_or(|(d, _)| d.item != item) {
            all.push((Disc { item, files: Vec::new(), mark: String::new() }, r.get(4)?));
        }
        if let Some((disc, _)) = all.last_mut() {
            disc.files.push(PathBuf::from(r.get::<_, String>(1)?));
            disc.mark += &format!("{}:{};", r.get::<_, i64>(2)?, r.get::<_, i64>(3)?);
        }
    }
    Ok(all.into_iter().filter(|(d, had)| d.mark != *had).map(|(d, _)| d).collect())
}

/// Keeps what a disc says of its length. One that says nothing keeps the length it had. A disc with several titles is
/// looked up again, to tell the film from the rest.
fn keep(c: &Connection, disc: &Disc, all: &[i64], now: i64) -> Result<bool, Error> {
    let read = json!({"of": disc.mark, "titles": all}).to_string();
    let sql = "UPDATE items SET extra = json_set(extra, '$.discLength', json(?2)) WHERE id = ?1";
    c.execute(sql, params![disc.item, read])?;
    if all.len() > 1 {
        let sql = "UPDATE items SET extra = json_set(extra, '$.askLength', json('true')), describe = 1 WHERE id = ?1";
        c.execute(sql, [disc.item])?;
    }
    let Some(longest) = all.first() else { return Ok(false) };
    let sql = "UPDATE items SET runtime_ms = ?2, updated_at = ?3 WHERE id = ?1 AND runtime_ms IS NOT ?2";
    Ok(c.execute(sql, params![disc.item, longest, now])? > 0)
}

/// The lengths a disc has to choose from. For a title on several discs that is one: their longest together, and none
/// when one of them doesn't say.
fn all_of(files: &[PathBuf]) -> Vec<i64> {
    let one = |path: &PathBuf| witty_disc_fs::open_path(path).map_or_else(|_| Vec::new(), |d| titles(d.as_ref()));
    match files {
        [file] => one(file),
        _ => files.iter().map(|f| one(f).first().copied()).sum::<Option<i64>>().into_iter().collect(),
    }
}

/// Gives the library's DVDs and Blu-rays the length they have themselves.
pub(super) async fn read(r: &mut Runner) -> R<()> {
    let library = r.library;
    let discs = r.read(move |c| unread(c, library)).await?;
    let mut changed = Vec::new();
    for disc in discs {
        r.point().await?;
        let files = disc.files.clone();
        let all = r.blocking(move || all_of(&files)).await?;
        let item = disc.item;
        if r.write(move |tx| keep(tx, &disc, &all, crate::now())).await? {
            changed.push(item);
        }
    }
    if !changed.is_empty() {
        r.inner.library.emit_items(library, ItemChange::Changed, changed).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist(items: &[(&[u8; 5], u32, u32)]) -> Vec<u8> {
        let mut b = b"MPLS0200".to_vec();
        b.extend(20u32.to_be_bytes());
        b.resize(20, 0);
        b.extend([0; 6]);
        b.extend((items.len() as u16).to_be_bytes());
        b.extend([0; 2]);
        for (clip, starts, ends) in items {
            b.extend(20u16.to_be_bytes());
            b.extend(*clip);
            b.extend(b"M2TS\0\0\0");
            b.extend(starts.to_be_bytes());
            b.extend(ends.to_be_bytes());
        }
        b
    }

    fn title_set(times: &[[u8; 3]]) -> Vec<u8> {
        let mut b = b"DVDVIDEO-VTS".to_vec();
        b.resize(2048, 0);
        b[0xCC..0xD0].copy_from_slice(&1u32.to_be_bytes());
        b.extend((times.len() as u16).to_be_bytes());
        b.extend([0; 6]);
        for n in 0..times.len() {
            b.extend([0; 4]);
            b.extend((8 + times.len() as u32 * 8 + n as u32 * 8).to_be_bytes());
        }
        for t in times {
            b.extend([0, 0, 0, 0, t[0], t[1], t[2], 0]);
        }
        b
    }

    #[test]
    fn a_disc_is_as_long_as_its_longest_title() {
        let at = tempfile::tempdir().unwrap();
        let lists = at.path().join("bd/BDMV/PLAYLIST");
        std::fs::create_dir_all(&lists).unwrap();
        std::fs::write(at.path().join("bd/BDMV/index.bdmv"), "INDX").unwrap();
        let film = playlist(&[(b"00001", 90_000, 90_000 + 45_000 * 635)]);
        std::fs::write(lists.join("00800.mpls"), film).unwrap();
        // A menu that goes round for hours, and a damaged table.
        std::fs::write(lists.join("00001.mpls"), playlist(&[(b"00002", 0, 45_000 * 60); 900])).unwrap();
        std::fs::write(lists.join("00002.mpls"), &playlist(&[(b"00003", 0, 45_000 * 9000)])[..40]).unwrap();
        assert_eq!(all_of(&[at.path().join("bd")]), [635_000, 60_000]);

        let dvd = at.path().join("dvd/VIDEO_TS");
        std::fs::create_dir_all(&dvd).unwrap();
        std::fs::write(dvd.join("VIDEO_TS.IFO"), "DVDVIDEO-VMG").unwrap();
        std::fs::write(dvd.join("VTS_01_0.IFO"), title_set(&[[0, 0x10, 0x35], [0, 0, 0x30]])).unwrap();
        std::fs::write(dvd.join("VTS_02_0.IFO"), "damaged").unwrap();
        std::fs::write(dvd.join("VTS_02_0.BUP"), title_set(&[[1, 0x35, 0]])).unwrap();
        assert_eq!(all_of(&[at.path().join("dvd")]), [95 * 60_000, 635_000]);
        assert_eq!(all_of(&[at.path().join("dvd"), at.path().join("bd")]), [95 * 60_000 + 635_000]);
        assert_eq!(all_of(&[at.path().join("dvd"), at.path().join("gone")]), [0i64; 0]);
    }

    #[test]
    fn a_damaged_table_is_no_length_and_no_crash() {
        for whole in [playlist(&[(b"00001", 0, 45_000)]), title_set(&[[0, 0x10, 0x35]])] {
            for n in 0..whole.len() {
                let _ = (playlist_ms(&whole[..n]), title_set_ms(&whole[..n]));
                let mut odd = whole.clone();
                odd[n] = 0xFF;
                let _ = (playlist_ms(&odd), title_set_ms(&odd));
            }
        }
    }
}
