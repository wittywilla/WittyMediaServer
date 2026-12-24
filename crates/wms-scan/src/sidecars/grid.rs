// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tells a contact sheet (one picture that is a grid of many scenes) from a poster, by looking at it.
//!
//! The picture is decoded once, made grey and shrunk to at most [`LOOK`] pixels a side. A grid is at least 2 columns
//! by 3 rows (or 3 by 2) of equal cells, parted either by gutters of one colour, or by straight edges that run the
//! whole width and height at even spacing. A header, a footer and outer margins are allowed for. Anything less
//! regular is kept: it's worse to lose a poster than to show a sheet.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use image::{GrayImage, ImageReader, Limits, imageops};

use super::MAX_PICTURE;

/// The longest side the picture is looked at with.
const LOOK: u32 = 768;

/// A picture with more pixels than this is not decoded: it is taken as it is.
const MAX_PIXELS: u64 = 16 << 20;

/// How far a pixel of a gutter may be from the gutter's colour, and two neighbours from each other without an edge.
const NEAR: u8 = 10;

/// The most verdicts remembered.
const REMEMBERED: usize = 4096;

type Verdicts = HashMap<PathBuf, (u64, Option<SystemTime>, bool)>;

/// Whether the picture is a grid of scenes. One that can't be read or decoded isn't said to be one. The answer is
/// remembered until the file changes, and pictures are decoded one at a time, so memory stays bounded.
pub fn is_scene_grid(path: &Path) -> bool {
    static SEEN: Mutex<Option<Verdicts>> = Mutex::new(None);
    let Ok(meta) = std::fs::symlink_metadata(path) else { return false };
    if !meta.file_type().is_file() || meta.len() > MAX_PICTURE {
        return false;
    }
    let (size, modified) = (meta.len(), meta.modified().ok());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let seen = seen.get_or_insert_with(HashMap::new);
    if let Some(&(s, m, verdict)) = seen.get(path)
        && (s, m) == (size, modified)
    {
        return verdict;
    }
    let verdict = small_grey(path).is_some_and(|g| looks_like_grid(&g));
    if seen.len() >= REMEMBERED {
        seen.clear();
    }
    seen.insert(path.to_path_buf(), (size, modified, verdict));
    verdict
}

/// The picture, grey and small.
fn small_grey(path: &Path) -> Option<GrayImage> {
    let open = || ImageReader::open(path).ok()?.with_guessed_format().ok();
    let (w, h) = open()?.into_dimensions().ok()?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w.min(h) < 96 {
        return None;
    }
    let mut reader = open()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    reader.limits(limits);
    let grey = reader.decode().ok()?.into_luma8();
    let long = w.max(h);
    if long <= LOOK {
        return Some(grey);
    }
    let to = |side: u32| (u64::from(side) * u64::from(LOOK) / u64::from(long)).max(1) as u32;
    Some(imageops::thumbnail(&grey, to(w), to(h)))
}

/// Equal cells along one direction, and the gutters' colour when gutters are what parts them.
struct Cuts {
    cells: Vec<Range<usize>>,
    gutter: Option<u8>,
}

/// Whether a grey picture is a grid of scenes.
fn looks_like_grid(img: &GrayImage) -> bool {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = img.as_raw();
    let all_x: Vec<usize> = (0..w).collect();
    let rows = cuts(h, &all_x, 0.55, |y, x| px[y * w + x]);
    rows.iter().any(|r| {
        // Columns are judged only where the rows of the grid are: a header need not have them.
        let ys: Vec<usize> = r.cells.iter().flat_map(|c| c.start + 2..c.end.saturating_sub(2)).collect();
        let columns = cuts(w, &ys, 0.75, |x, y| px[y * w + x]);
        columns.iter().any(|c| {
            let (across, down) = (c.cells.len(), r.cells.len());
            ((across >= 2 && down >= 3) || (across >= 3 && down >= 2)) && filled(img, c, r)
        })
    })
}

/// Whether the cells hold pictures: frames are wider than a sliver, not flat colour, and not mostly gutter colour
/// (which is what rows of lettering on a plain ground are).
fn filled(img: &GrayImage, columns: &Cuts, rows: &Cuts) -> bool {
    let w = img.width() as usize;
    let px = img.as_raw();
    let mean_side = |c: &Cuts| c.cells.iter().map(Range::len).sum::<usize>() as f64 / c.cells.len() as f64;
    if !(0.45..=4.0).contains(&(mean_side(columns) / mean_side(rows))) {
        return false;
    }
    let gutter = rows.gutter.or(columns.gutter);
    let mut good = 0;
    for r in &rows.cells {
        for c in &columns.cells {
            let (mut n, mut sum, mut squares, mut same) = (0u64, 0u64, 0u64, 0u64);
            // Only the inside: where a line was found a pixel off, the neighbour's edge says nothing about this cell.
            let inside = |a: &Range<usize>| a.start + 3..a.end.saturating_sub(3);
            for y in inside(r) {
                let across = inside(c);
                for &v in &px[y * w + across.start..y * w + across.end] {
                    n += 1;
                    sum += u64::from(v);
                    squares += u64::from(v) * u64::from(v);
                    same += u64::from(gutter.is_some_and(|g| v.abs_diff(g) <= NEAR));
                }
            }
            let mean = sum as f64 / n as f64;
            let spread = (squares as f64 / n as f64 - mean * mean).max(0.0).sqrt();
            good += usize::from(spread > 10.0 && (same as f64) < 0.8 * n as f64);
        }
    }
    good * 4 >= rows.cells.len() * columns.cells.len() * 3
}

/// The ways a side of `n` pixels can be read as equal cells that cover at least `cover` of it. `at(i, j)` is the
/// pixel at `i` along that side and `j` across it, for the `j` in `across`.
fn cuts(n: usize, across: &[usize], cover: f64, at: impl Fn(usize, usize) -> u8) -> Vec<Cuts> {
    if across.is_empty() {
        return Vec::new();
    }
    let least = (n / 20).max(16);
    let need = (cover * n as f64) as usize;
    let mut out = gutter_cuts(n, across, least, need, &at);
    out.extend(edge_cuts(n, across, least, need, &at));
    out
}

/// Cells parted by gutters: lines of one colour from end to end.
fn gutter_cuts(n: usize, across: &[usize], least: usize, need: usize, at: &impl Fn(usize, usize) -> u8) -> Vec<Cuts> {
    // Each line's colour when it is all one colour.
    let flat: Vec<Option<u8>> = (0..n)
        .map(|i| {
            let mut counts = [0usize; 256];
            for &j in across {
                counts[usize::from(at(i, j))] += 1;
            }
            let mut seen = 0;
            let median = counts.iter().position(|c| {
                seen += c;
                seen * 2 >= across.len()
            })?;
            let near = usize::from(NEAR);
            let close: usize = counts[median.saturating_sub(near)..=(median + near).min(255)].iter().sum();
            (close * 50 >= across.len() * 49).then_some(median as u8)
        })
        .collect();
    let mut parts: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while i < n {
        let start = i;
        while i < n && flat[i].is_none() {
            i += 1;
        }
        if i > start {
            parts.push(start..i);
        }
        i += 1;
    }
    let level = |gap: Range<usize>| {
        let (sum, k) = flat[gap].iter().flatten().fold((0u32, 0u32), |(s, k), &v| (s + u32::from(v), k + 1));
        (sum / k.max(1)) as u8
    };
    let mut out: Vec<Cuts> = Vec::new();
    for first in 0..parts.len() {
        let size = parts[first].len();
        if size < least {
            continue;
        }
        let slack = (size / 12).max(3);
        let mut gutter = None;
        let mut last = first;
        while let Some(next) = parts.get(last + 1) {
            let gap = parts[last].end..next.start;
            let colour = level(gap.clone());
            if next.len().abs_diff(size) > slack
                || gap.len() > size / 2
                || gutter.is_some_and(|g: u8| g.abs_diff(colour) > 16)
            {
                break;
            }
            gutter.get_or_insert(colour);
            last += 1;
        }
        // Every run of two or more, the longest first: a heading as tall as a row may sit at either end.
        for end in (first + 1..=last).rev() {
            if parts[end].end - parts[first].start >= need && out.len() < 24 {
                out.push(Cuts { cells: parts[first..=end].to_vec(), gutter });
            }
        }
    }
    out
}

/// Cells that touch: an edge runs from end to end wherever one meets the next.
fn edge_cuts(n: usize, across: &[usize], least: usize, need: usize, at: &impl Fn(usize, usize) -> u8) -> Vec<Cuts> {
    let strength: Vec<f64> = (0..n)
        .map(|i| {
            if i == 0 || i + 1 >= n {
                return 0.0;
            }
            let edges = across.iter().filter(|&&j| at(i - 1, j).abs_diff(at(i + 1, j)) > NEAR).count();
            edges as f64 / across.len() as f64
        })
        .collect();
    // An edge that stands out from what is a little way to each side, so that noise and texture are none.
    let mut lines: Vec<(usize, usize)> = Vec::new();
    for i in 0..n {
        let around = (strength[i.saturating_sub(7)] + strength[(i + 7).min(n - 1)]) / 2.0;
        if strength[i] >= 0.6 && strength[i] - around >= 0.25 {
            match lines.last_mut() {
                Some(last) if i - last.1 <= 4 => last.1 = i,
                _ => lines.push((i, i)),
            }
        }
    }
    let lines: Vec<usize> = lines.into_iter().map(|(a, b)| a.midpoint(b)).collect();
    // A picture full of edges is texture, not a grid.
    if lines.is_empty() || lines.len() > 64 {
        return Vec::new();
    }
    let mut ends = lines.clone();
    ends.retain(|&l| l > 3 && l + 3 < n);
    ends.insert(0, 0);
    ends.push(n);
    let has = |at: f64| lines.iter().any(|&l| (l as f64 - at).abs() <= 3.0);
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for &from in &ends {
        for &to in ends.iter().filter(|&&to| to >= from + need) {
            let most = ((to - from) / least).min(16);
            let even = |k: &usize| {
                let step = (to - from) as f64 / *k as f64;
                (1..*k).all(|i| has(from as f64 + step * i as f64))
            };
            if let Some(k) = (2..=most).rev().find(even) {
                found.push((k, to - from, from));
            }
        }
    }
    // The most cells first, then the most of the picture.
    found.sort_unstable_by(|a, b| b.cmp(a));
    found
        .into_iter()
        .take(12)
        .map(|(k, length, from)| {
            let cell = |i: usize| from + length * i / k..from + length * (i + 1) / k;
            Cuts { cells: (0..k).map(cell).collect(), gutter: None }
        })
        .collect()
}

#[cfg(test)]
#[path = "grid_tests.rs"]
mod tests;
