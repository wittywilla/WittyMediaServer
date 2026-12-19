// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whether a committed picture is the one a drawing makes. Two PNGs written by different encoders hold the same pixels
//! in different bytes, so pictures (and the PNGs inside ICO and ICNS files) are compared by their pixels; everything
//! else byte for byte.

use crate::image::decode_png;

fn same_png(a: &[u8], b: &[u8]) -> bool {
    match (decode_png(a), decode_png(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

fn be32(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn le32(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// An ICO's directory entries (the first eight bytes of each) and the pictures they point at.
type IcoFrames<'a> = (Vec<[u8; 8]>, Vec<&'a [u8]>);

fn ico_frames(d: &[u8]) -> Option<IcoFrames<'_>> {
    let n = usize::from(u16::from_le_bytes(d.get(4..6)?.try_into().ok()?));
    let (mut heads, mut frames) = (Vec::new(), Vec::new());
    for i in 0..n {
        let e = 6 + 16 * i;
        heads.push(d.get(e..e + 8)?.try_into().ok()?);
        let (len, off) = (le32(d, e + 8)?, le32(d, e + 12)?);
        frames.push(d.get(off..off + len)?);
    }
    Some((heads, frames))
}

fn same_ico(a: &[u8], b: &[u8]) -> bool {
    match (ico_frames(a), ico_frames(b)) {
        (Some((ha, fa)), Some((hb, fb))) => ha == hb && fa.iter().zip(&fb).all(|(x, y)| same_png(x, y)),
        _ => false,
    }
}

fn icns_chunks(d: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    if d.get(..4)? != b"icns" {
        return None;
    }
    let mut at = 8;
    let mut out = Vec::new();
    while at < d.len() {
        let len = be32(d, at + 4)?;
        out.push((d.get(at..at + 4)?, d.get(at + 8..at + len)?));
        at += len;
    }
    Some(out)
}

fn same_icns(a: &[u8], b: &[u8]) -> bool {
    match (icns_chunks(a), icns_chunks(b)) {
        (Some(x), Some(y)) => {
            x.len() == y.len() && x.iter().zip(&y).all(|((ka, da), (kb, db))| ka == kb && same_png(da, db))
        }
        _ => false,
    }
}

/// Whether `old`, the committed file at `path`, is what `new` says it should be.
pub(crate) fn same(path: &str, old: &[u8], new: &[u8]) -> bool {
    if old == new {
        return true;
    }
    if old.is_empty() {
        return false;
    }
    match path.rsplit('.').next() {
        Some("png") => same_png(old, new),
        Some("ico") => same_ico(old, new),
        Some("icns") => same_icns(old, new),
        _ => false,
    }
}
