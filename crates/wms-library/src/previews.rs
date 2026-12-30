// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The small pictures a player shows along the time bar, taken over from Jellyfin, which calls them trickplay.
//!
//! Jellyfin keeps them beside a video as `<video>.trickplay/<width> - <columns>x<rows>/<n>.jpg`: sheets of many
//! pictures, counted from 0. They are copied byte for byte to `<video>.wittyseek/<width>-<number>.jpg`, counted from 1,
//! and described in the `.wittyinfo` as `seekPreviews`. The format is a draft, so nothing plays them yet.
//!
//! How far apart the pictures are is only in Jellyfin's database. Here it is worked out from the length of the video,
//! and then compared with the video itself. The folder they came from is renamed only when every sheet of it was read
//! back through the `.wittyinfo` and is the same, and the time between the pictures was seen to be right. Jellyfin's
//! own data folder is never looked at.

use std::fs;
use std::io::{Cursor, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::{DynamicImage, imageops::FilterType};
use serde_json::{Map, Value, json};
use witty_format::{Package, limits};
use wms_media::{Tools, proc};
use wms_scan::sidecars::pictures::{picture_ext, read_plain};

use crate::describe::metafolder::StopFlag;

/// The ending of the folder Jellyfin keeps them in.
const THEIRS: &str = "trickplay";
/// The ending of ours.
const OURS: &str = "wittyseek";
/// The most sheets one set may have.
const MOST_SHEETS: usize = 10_000;
/// The most sets a file holds.
const MOST_SETS: usize = 20;
/// The most pictures side by side, or one below the other.
const MOST_ACROSS: u32 = 100;
/// What stays free on the drive.
const LEFT_FREE: u64 = 256 << 20;
/// The most intervals that are tried on the video.
const MOST_TRIED: usize = 12;
/// The intervals people set, tried first where there are more than that. Jellyfin's own is 10.
const USUAL: [u32; 12] = [10, 5, 2, 1, 3, 4, 15, 20, 30, 60, 6, 8];
/// How alike two small pictures are when they show the same moment: 1 is the same.
const ALIKE: f64 = 0.85;
/// How much better the right interval has to be than any other.
const CLEARLY: f64 = 0.1;
/// How small pictures are made to be compared.
const SMALL: (u32, u32) = (32, 18);

/// A folder beside a video, by the video's name.
fn beside(media: &Path, ending: &str) -> Option<PathBuf> {
    let mut name = media.file_stem()?.to_os_string();
    name.push(format!(".{ending}"));
    Some(media.parent()?.join(name))
}

fn a_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// Jellyfin's folder of a video, when there is one with sheets in its layout.
pub(crate) fn theirs(media: &Path) -> Option<PathBuf> {
    let folder = beside(media, THEIRS).filter(|f| a_folder(f) && media.is_file())?;
    let sets = fs::read_dir(&folder).ok()?;
    sets.flatten().any(|e| e.file_name().to_str().and_then(layout).is_some() && a_folder(&e.path())).then_some(folder)
}

/// What the name of a set's folder says: `320 - 10x10`.
fn layout(name: &str) -> Option<(u32, u32, u32)> {
    let (width, grid) = name.split_once(" - ")?;
    let (columns, rows) = grid.split_once('x')?;
    // A number as it is written: no sign, no zeros before it.
    let number = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0 && n.to_string() == s);
    Some((number(width)?, number(columns)?, number(rows)?))
}

/// One set of Jellyfin's, looked over: every sheet is there and can be opened.
#[derive(Debug)]
struct Set {
    width: u32,
    height: u32,
    columns: u32,
    rows: u32,
    /// In order.
    sheets: Vec<PathBuf>,
    bytes: u64,
    /// The last picture that isn't all black, counted from 0. After it come the empty places of the last sheet, or a
    /// black end of the film: nothing tells the two apart.
    last_seen: u32,
}

impl Set {
    fn on_a_sheet(&self) -> u32 {
        self.columns * self.rows
    }

    fn sheet_name(&self, i: usize) -> String {
        format!("{}-{:04}.jpg", self.width, i + 1)
    }

    /// How many pictures there are when they are this many seconds apart, if the sheets could hold just that.
    fn count(&self, seconds: f64, interval: u32) -> Option<u32> {
        let n = (seconds / f64::from(interval)).round();
        let sheets = u32::try_from(self.sheets.len()).ok()?;
        let most = sheets.checked_mul(self.on_a_sheet())?;
        // One picture more or less is a matter of rounding, so the one seen last counts in any case.
        let n = if n >= 1.0 && n <= f64::from(most) + 1.0 { n as u32 } else { return None };
        let n = if self.last_seen == n { n + 1 } else { n.min(most) };
        (n > self.last_seen && n > most - self.on_a_sheet()).then_some(n)
    }

    /// The whole numbers of seconds that could lie between two pictures of a video this long.
    fn intervals(&self, seconds: f64) -> Vec<u32> {
        let longest = (seconds / (f64::from(self.last_seen) + 0.5)).clamp(1.0, seconds.max(1.0)).ceil() as u32;
        let mut all: Vec<u32> = (1..=longest.min(86_400)).filter(|i| self.count(seconds, *i).is_some()).collect();
        if all.len() > MOST_TRIED {
            all.retain(|i| USUAL.contains(i));
        }
        all
    }

    fn picture(&self, sheet: &DynamicImage, n: u32) -> DynamicImage {
        let at = n % self.on_a_sheet();
        sheet.crop_imm(at % self.columns * self.width, at / self.columns * self.height, self.width, self.height)
    }

    /// Some pictures of the later part of the video, where a wrong interval is furthest off. Ones that show next to
    /// nothing are passed over.
    fn samples(&self) -> Result<Vec<(u32, Vec<f64>)>, String> {
        let mut out: Vec<(u32, Vec<f64>)> = Vec::new();
        for part in [0.95, 0.8, 0.65, 0.5] {
            let about = (f64::from(self.last_seen) * part) as u32;
            let sheet = about / self.on_a_sheet();
            let path = self.sheets.get(sheet as usize).ok_or("a sheet is missing")?;
            let image = open_sheet(path)?.0;
            let from = sheet * self.on_a_sheet();
            for n in (from.max(about.saturating_sub(4))..=about).rev() {
                let small = small(&self.picture(&image, n));
                if spread(&small) > 0.02 && out.iter().all(|(m, _)| *m != n) {
                    out.push((n, small));
                    break;
                }
            }
        }
        Ok(out)
    }
}

/// A sheet and its bytes, read as a stranger's picture is: an ordinary file, within the limits, a JPEG by its bytes.
fn open_sheet(path: &Path) -> Result<(DynamicImage, Vec<u8>), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let bytes = read_plain(path, limits::MAX_IMAGE).map_err(|e| format!("{name}: {e}"))?;
    if picture_ext(&bytes) != ".jpg" {
        return Err(format!("{name} isn't a JPEG"));
    }
    let image = wms_pictures::decode(Cursor::new(&bytes), limits::MAX_PIXELS)
        .map_err(|e| format!("{name} can't be read: {e}"))?;
    if image.width().max(image.height()) > limits::MAX_SIDE {
        return Err(format!("{name} is larger than {} pixels on a side", limits::MAX_SIDE));
    }
    Ok((image, bytes))
}

/// A picture made small and grey, from 0 to 1.
fn small(picture: &DynamicImage) -> Vec<f64> {
    let small = picture.resize_exact(SMALL.0, SMALL.1, FilterType::Triangle).into_luma8();
    small.into_raw().into_iter().map(|v| f64::from(v) / 255.0).collect()
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

/// How far the parts of a picture are from its mean.
fn spread(v: &[f64]) -> f64 {
    let m = mean(v);
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

/// How alike two pictures are, whatever their brightness: 1 is the same, 0 has nothing in common.
fn alike(a: &[f64], b: &[f64]) -> f64 {
    let (ma, mb, both) = (mean(a), mean(b), spread(a) * spread(b));
    if both <= f64::EPSILON || a.len() != b.len() {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum::<f64>() / a.len() as f64 / both
}

/// Looks over one set. Everything has to be right, for nothing is guessed about a damaged one.
fn look(folder: &Path, name: &str, stop: &StopFlag) -> Result<Set, String> {
    let (width, columns, rows) = layout(name).ok_or("its name isn't one Jellyfin gives")?;
    if columns > MOST_ACROSS || rows > MOST_ACROSS || width > limits::MAX_SIDE {
        return Err("its sheets hold more pictures than fits".into());
    }
    let mut numbers = Vec::new();
    for e in fs::read_dir(folder).map_err(|e| e.to_string())? {
        let name = e.map_err(|e| e.to_string())?.file_name().to_string_lossy().into_owned();
        // What systems leave in any folder.
        if name.starts_with('.') || ["thumbs.db", "desktop.ini"].contains(&name.to_lowercase().as_str()) {
            continue;
        }
        let number = name.strip_suffix(".jpg").and_then(|n| n.parse::<usize>().ok().filter(|i| i.to_string() == n));
        numbers.push(number.ok_or_else(|| format!("it has a file that isn't a sheet: {name}"))?);
        if numbers.len() > MOST_SHEETS {
            return Err(format!("it has more than {MOST_SHEETS} sheets"));
        }
    }
    numbers.sort_unstable();
    if numbers.is_empty() {
        return Err("it has no sheets".into());
    }
    if let Some((i, _)) = numbers.iter().enumerate().find(|(i, n)| i != *n) {
        return Err(format!("sheet {i}.jpg is missing"));
    }
    let sheets: Vec<PathBuf> = numbers.iter().map(|n| folder.join(format!("{n}.jpg"))).collect();
    let mut set = Set { width, height: 0, columns, rows, sheets, bytes: 0, last_seen: 0 };
    for (i, path) in set.sheets.iter().enumerate() {
        if stop.stopped() {
            return Err("it was stopped".into());
        }
        let (image, bytes) = open_sheet(path)?;
        set.bytes += bytes.len() as u64;
        if i == 0 {
            set.height = image.height() / rows;
        }
        let last = i + 1 == set.sheets.len();
        let high = image.height();
        let whole = high == set.height * rows || (last && i > 0 && high > 0 && high % set.height.max(1) == 0);
        if set.height == 0 || image.width() != width * columns || !whole || high > set.height * rows {
            return Err(format!("{i}.jpg is {} by {high} pixels, which doesn't fit {name}", image.width()));
        }
        if last {
            let from = u32::try_from(i).unwrap_or(0) * set.on_a_sheet();
            let there = (0..high / set.height * columns).rev();
            let seen = there
                .map(|n| from + n)
                .find(|n| set.picture(&image, *n).into_luma8().into_raw().iter().any(|v| *v > 24));
            set.last_seen = seen.unwrap_or(from);
        }
    }
    Ok(set)
}

/// How the time between the pictures of a set is known.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Interval {
    seconds: u32,
    count: u32,
    /// The pictures were seen to be at their moments in the video.
    compared: bool,
    certainty: f64,
}

/// The picture of the video at a moment, made small.
async fn frame(tools: &Tools, media: &Path, at: f64) -> Option<Vec<f64>> {
    let at = format!("{at:.3}");
    let filter = format!("scale={}:{}:flags=area,format=gray", SMALL.0, SMALL.1);
    let mut args = proc::args(["-hide_banner", "-loglevel", "error", "-nostdin", "-ss", &at]);
    args.extend(wms_media::file_input(media));
    args.extend(proc::args(["-map", "0:v:0", "-an", "-sn", "-dn", "-frames:v", "1", "-vf", &filter]));
    args.extend(proc::args(["-f", "rawvideo", "pipe:1"]));
    let options =
        proc::RunOptions { low_priority: true, timeout: Some(Duration::from_secs(60)), ..proc::RunOptions::default() };
    let out = proc::run(&tools.ffmpeg, &args, &options).await.ok().filter(proc::Output::success)?;
    let whole = out.stdout.len() == (SMALL.0 * SMALL.1) as usize;
    whole.then(|| out.stdout.iter().map(|v| f64::from(*v) / 255.0).collect())
}

/// Finds how far apart the pictures are: what the length allows, tried on the video.
async fn interval(
    set: &Set,
    media: &Path,
    seconds: f64,
    tools: Option<&Tools>,
    stop: &StopFlag,
) -> Result<Interval, String> {
    let could_be = set.intervals(seconds);
    let Some(&first) = could_be.first() else {
        return Err("the number of pictures doesn't fit the length of the video".into());
    };
    let known = |i: u32, compared, certainty| Interval {
        seconds: i,
        count: set.count(seconds, i).unwrap_or(1),
        compared,
        certainty,
    };
    // Not compared: sure only when there is no other. 10 is Jellyfin's own.
    let guess = match could_be.as_slice() {
        [_] => known(first, false, 0.8),
        all => known(if all.contains(&10) { 10 } else { first }, false, 0.5),
    };
    let Some(tools) = tools else { return Ok(guess) };
    let samples = set.samples()?;
    // Pictures that all look the same fit everywhere, and so say nothing.
    let differ = samples.iter().enumerate().any(|(i, (_, a))| samples[..i].iter().any(|(_, b)| alike(a, b) < ALIKE));
    if samples.len() < 2 || !differ {
        return Ok(guess);
    }
    let mut found: Vec<(u32, f64, bool)> = Vec::new();
    for i in could_be {
        let mut scores = Vec::new();
        for (n, picture) in &samples {
            if stop.stopped() {
                return Err("it was stopped".into());
            }
            // FFmpeg pictures the middle of each stretch.
            let at = (f64::from(*n) + 0.5) * f64::from(i);
            let seen = if at < seconds { frame(tools, media, at).await } else { None };
            scores.push(seen.map_or(0.0, |s| alike(picture, &s)));
        }
        // One of them may lie at a cut.
        let right = scores.iter().filter(|s| **s >= ALIKE).count() + 1 >= samples.len().max(3);
        found.push((i, mean(&scores), right));
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    match found.as_slice() {
        [(i, score, true), rest @ ..] if rest.first().is_none_or(|(_, next, _)| score - next >= CLEARLY) => {
            Ok(known(*i, true, 1.0))
        }
        _ => Ok(guess),
    }
}

/// What a set is called in a `.wittyinfo`.
fn entry(set: &Set, known: Interval, seconds: f64, at: &str) -> Value {
    json!({
        "id": format!("seek{}", set.width),
        "files": format!("{}-{{number}}.jpg", set.width),
        "width": set.width, "height": set.height, "columns": set.columns, "rows": set.rows,
        "interval": known.seconds,
        "intervalFrom": if known.compared { "compared" } else { "runtime" },
        "count": known.count,
        "duration": (seconds * 1000.0).round() / 1000.0,
        "origin": { "how": "program", "source": "jellyfin", "certainty": known.certainty, "at": at },
    })
}

fn entries(file: &Package) -> &[Value] {
    file.doc.manifest.get("seekPreviews").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The entry of a set by its width. What a file says already is never replaced.
fn entry_for(file: &Package, width: u32) -> Option<&Value> {
    entries(file).iter().find(|e| e.get("width").and_then(Value::as_u64) == Some(width.into()))
}

/// Puts the entries in the file, and where they came from.
fn describe(file: &mut Package, new: Vec<Value>) -> Result<(), String> {
    let mut all = entries(file).to_vec();
    all.extend(new);
    let part = |v: Option<&Value>| v.and_then(Value::as_object).cloned().unwrap_or_default();
    let mut record: Map<String, Value> = part(file.doc.manifest.get("record"));
    let sources = record.entry("sources").or_insert_with(|| json!([]));
    let Some(sources) = sources.as_array_mut() else { return Err("its list of sources can't be read".into()) };
    if !sources.iter().any(|s| s.get("id").and_then(Value::as_str) == Some("jellyfin")) {
        sources.push(json!({ "id": "jellyfin", "kind": "file", "label": "Jellyfin" }));
    }
    let change = file.change(|m| {
        m.insert("record".into(), Value::Object(record));
        m.insert("seekPreviews".into(), Value::Array(all));
    });
    change.map_err(|e| e.to_string())
}

/// Takes away an unfinished folder of ours, and nothing in it that isn't.
fn clear(making: &Path) -> std::io::Result<()> {
    if !a_folder(making) {
        return if fs::symlink_metadata(making).is_ok() { Err(ErrorKind::AlreadyExists.into()) } else { Ok(()) };
    }
    let ours = |name: &str| {
        let number = name.strip_suffix(".jpg").and_then(|n| n.split_once('-'));
        number.is_some_and(|(w, n)| [w, n].iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
    };
    for e in fs::read_dir(making)?.flatten() {
        if e.file_name().to_str().is_some_and(ours) && e.file_type()?.is_file() {
            fs::remove_file(e.path())?;
        }
    }
    fs::remove_dir(making)
}

/// Whether a file is there and holds just these bytes.
fn holds(path: &Path, bytes: &[u8]) -> bool {
    read_plain(path, limits::MAX_IMAGE).is_ok_and(|b| b == bytes)
}

/// Copies the sheets of these sets beside the video: into a folder with a name of its own first, each read back from
/// the disk, and only then to where they belong. A picture that is there already is never replaced.
fn copy(media: &Path, sets: &[&Set]) -> Result<(), String> {
    let no = |e: std::io::Error| format!("the pictures couldn't be written: {e}");
    let (Some(making), Some(to)) = (beside(media, "wittyseek.making"), beside(media, OURS)) else {
        return Err("the video has no folder".into());
    };
    let more: u64 = sets.iter().map(|s| s.bytes).sum();
    let free = media.parent().and_then(wms_play::convert::engine::free_bytes);
    if free.is_some_and(|free| free < more + LEFT_FREE) {
        return Err("the drive hasn't enough room for a second copy".into());
    }
    clear(&making).map_err(no)?;
    fs::create_dir(&making).map_err(no)?;
    let copied = (|| {
        for set in sets {
            for (i, from) in set.sheets.iter().enumerate() {
                let bytes = read_plain(from, limits::MAX_IMAGE).map_err(|e| e.to_string())?;
                let at = making.join(set.sheet_name(i));
                fs::write(&at, &bytes).and_then(|()| fs::File::open(&at)?.sync_all()).map_err(no)?;
                if !holds(&at, &bytes) {
                    return Err("a copied picture isn't what was written".to_owned());
                }
            }
        }
        if fs::symlink_metadata(&to).is_err() {
            return fs::rename(&making, &to).map_err(no);
        }
        if !a_folder(&to) {
            return Err(format!("there is something else called {}", to.file_name().unwrap_or_default().display()));
        }
        for set in sets {
            for i in 0..set.sheets.len() {
                let (from, at) = (making.join(set.sheet_name(i)), to.join(set.sheet_name(i)));
                if fs::symlink_metadata(&at).is_err() {
                    fs::rename(&from, &at).map_err(no)?;
                } else if !holds(&at, &fs::read(&from).map_err(no)?) {
                    return Err(format!("another picture is there under the name {}", set.sheet_name(i)));
                }
            }
        }
        Ok(())
    })();
    let _ = clear(&making);
    copied
}

/// Whether a set can be read through the saved file, each sheet the same as Jellyfin's is now.
fn same(file: &Package, folder: &Path, set: &Set) -> bool {
    let Some(e) = entry_for(file, set.width) else { return false };
    let number = |key: &str| e.get(key).and_then(Value::as_u64);
    let Some(count) = number("count").filter(|c| *c > 0) else { return false };
    let Some(files) = e.get("files").and_then(Value::as_str).and_then(|f| f.split_once("{number}")) else {
        return false;
    };
    // Only a plain name in the folder of this video.
    let plain = !format!("{}{}", files.0, files.1).contains(['/', '\\', ':']);
    plain
        && a_folder(folder)
        && number("columns") == Some(set.columns.into())
        && number("rows") == Some(set.rows.into())
        && number("height") == Some(set.height.into())
        && usize::try_from(count.div_ceil(set.on_a_sheet().into())) == Ok(set.sheets.len())
        && set.sheets.iter().enumerate().all(|(i, from)| {
            read_plain(from, limits::MAX_IMAGE)
                .is_ok_and(|b| holds(&folder.join(format!("{}{:04}{}", files.0, i + 1, files.1)), &b))
        })
}

/// What was found and copied for one video.
#[derive(Debug, Default)]
pub(crate) struct Taken {
    sets: Vec<Set>,
    /// The file has something new to save.
    pub(crate) new: bool,
    /// Why something was left as it is.
    pub(crate) left: Vec<String>,
    /// Something of Jellyfin's folder wasn't understood or taken.
    odd: bool,
}

/// Copies Jellyfin's previews of a video beside it and describes them in `file`. With `unsure`, also those whose
/// interval is only worked out from the video's length.
pub(crate) async fn take(
    file: &mut Package,
    media: &Path,
    runtime_ms: Option<i64>,
    tools: Option<&Tools>,
    unsure: bool,
    at: &str,
    stop: &StopFlag,
) -> Taken {
    let mut out = Taken::default();
    let Some(folder) = theirs(media) else { return out };
    // The video's own length, not one a website gave.
    let seconds = match tools {
        Some(tools) => tools.probe(media).await.ok().and_then(|i| i.duration_ms),
        None => runtime_ms,
    };
    let Some(seconds) = seconds.filter(|ms| *ms > 0).map(|ms| ms as f64 / 1000.0) else {
        out.odd = true;
        out.left.push("how long the video is isn't known".into());
        return out;
    };
    let looked = tokio::task::spawn_blocking({
        let stop = stop.clone();
        move || {
            let mut names: Vec<String> = fs::read_dir(&folder)
                .map(|all| all.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            names.sort();
            // Jellyfin's own mark, and what systems leave.
            names.retain(|n| !n.starts_with('.'));
            names.into_iter().map(|n| (look(&folder.join(&n), &n, &stop), n)).collect::<Vec<_>>()
        }
    });
    let mut new = Vec::new();
    for (looked, name) in looked.await.unwrap_or_default() {
        let set = match looked {
            Ok(set) => set,
            Err(why) => {
                out.odd = true;
                out.left.push(format!("{name}: {why}"));
                continue;
            }
        };
        if entry_for(file, set.width).is_none() && !out.sets.iter().any(|s| s.width == set.width) {
            let known = match interval(&set, media, seconds, tools, stop).await {
                Ok(known) if known.compared || unsure => known,
                Ok(known) => {
                    out.odd = true;
                    out.left.push(format!(
                        "{name}: the pictures couldn't be matched with the video. They may be {} seconds apart",
                        known.seconds
                    ));
                    continue;
                }
                Err(why) => {
                    out.odd = true;
                    out.left.push(format!("{name}: {why}"));
                    continue;
                }
            };
            if entries(file).len() + new.len() >= MOST_SETS {
                out.odd = true;
                out.left.push(format!("{name}: the file has {MOST_SETS} sets already"));
                continue;
            }
            new.push((out.sets.len(), entry(&set, known, seconds, at)));
        }
        out.sets.push(set);
    }
    if new.is_empty() {
        return out;
    }
    let copied = tokio::task::spawn_blocking({
        let (media, which) = (media.to_owned(), new.iter().map(|(i, _)| *i).collect::<Vec<_>>());
        move || {
            let sets = std::mem::take(&mut out.sets);
            let done = copy(&media, &which.iter().map(|i| &sets[*i]).collect::<Vec<_>>());
            out.sets = sets;
            (out, done)
        }
    });
    let Ok((mut out, done)) = copied.await else {
        return Taken { odd: true, left: vec!["it was cut off".into()], ..Taken::default() };
    };
    match done.and_then(|()| describe(file, new.into_iter().map(|(_, e)| e).collect())) {
        Ok(()) => out.new = true,
        Err(why) => {
            out.odd = true;
            out.left.push(why);
        }
    }
    out
}

/// Renames Jellyfin's folder to `.bak`, once everything in it was read back through the saved `file`. Says why not,
/// when it stays.
pub(crate) fn retire(file: &Package, media: &Path, taken: &Taken, roots: &[PathBuf]) -> Result<(), &'static str> {
    let (Some(from), Some(ours)) = (beside(media, THEIRS), beside(media, OURS)) else { return Err("it has no folder") };
    if taken.odd || taken.sets.is_empty() {
        return Err("Jellyfin's folder stays, for not everything in it was taken over");
    }
    if !taken.sets.iter().all(|s| same(file, &ours, s)) {
        return Err("Jellyfin's folder stays, for the copies aren't the same");
    }
    let seen = |s: &Set| {
        entry_for(file, s.width).and_then(|e| e.get("intervalFrom")).and_then(Value::as_str) == Some("compared")
    };
    if !taken.sets.iter().all(seen) {
        return Err("Jellyfin's folder stays, for the pictures weren't matched with the video");
    }
    let real = fs::canonicalize(&from).map_err(|_| "Jellyfin's folder is gone")?;
    if !a_folder(&from) || !roots.iter().any(|r| fs::canonicalize(r).is_ok_and(|r| real.starts_with(r))) {
        return Err("Jellyfin's folder stays, for it isn't in the library");
    }
    let mut to = from.clone().into_os_string();
    to.push(".bak");
    if fs::symlink_metadata(&to).is_ok() {
        return Err("Jellyfin's folder stays, for there is an older one ending in .bak");
    }
    fs::rename(&from, &to).map_err(|_| "Jellyfin's folder couldn't be renamed")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(sheets: usize, last_seen: u32) -> Set {
        let sheets = vec![PathBuf::new(); sheets];
        Set { width: 320, height: 180, columns: 10, rows: 10, sheets, bytes: 0, last_seen }
    }

    #[test]
    fn only_jellyfins_own_names_are_a_layout() {
        assert_eq!(layout("320 - 10x10"), Some((320, 10, 10)));
        for name in ["320", "320-10x10", "0 - 10x10", "320 - 10x0", "0320 - 10x10", "+320 - 10x10", "320 - 10x10 ", ""]
        {
            assert_eq!(layout(name), None, "{name}");
        }
    }

    #[test]
    fn the_length_and_the_last_picture_say_how_far_apart_they_can_be() {
        // 1 h 45 min on 7 sheets, 631 pictures seen: 10, or 9 if all the rest is a black end.
        assert_eq!(set(7, 630).intervals(6312.48), [9, 10]);
        assert_eq!(set(7, 630).count(6312.48, 10), Some(631));
        // A film that ends in black leaves more open.
        assert!(set(2, 120).intervals(1421.4).len() > 1);
        assert!(set(2, 120).intervals(1421.4).contains(&10));
        // Pictures for a video of another length.
        assert!(set(7, 630).intervals(300.0).is_empty());
    }

    #[test]
    fn pictures_are_alike_whatever_their_brightness() {
        let a: Vec<f64> = (0..576).map(|i| f64::from(i % 32) / 32.0).collect();
        let b: Vec<f64> = a.iter().map(|v| v * 0.7 + 0.1).collect();
        let c: Vec<f64> = (0..576).map(|i| f64::from(i / 32) / 18.0).collect();
        assert!(alike(&a, &b) > 0.99 && alike(&a, &c) < 0.2);
        assert_eq!(alike(&a, &vec![0.5; 576]), 0.0, "an even picture is like nothing");
    }
}
