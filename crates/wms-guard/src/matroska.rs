// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Matroska and WebM: a ContentEncryption element, or a content encoding of type 1.

use crate::mp4::MOOV_MAX;
use crate::source::{read_up_to, Source};

const SEGMENT: u32 = 0x1853_8067;
const TRACKS: u32 = 0x1654_AE6B;
const CLUSTER: u32 = 0x1F43_B675;
const TRACK_ENTRY: u32 = 0xAE;
const ENCODINGS: u32 = 0x6D80;
const ENCODING: u32 = 0x6240;
const ENCODING_TYPE: u32 = 0x5033;
const ENCRYPTION: u32 = 0x5035;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POS: u32 = 0x53AC;
/// How deep nested elements are followed.
const MAX_DEPTH: u32 = 16;

/// Whether a head starts an EBML file.
pub(crate) fn is_ebml_head(b: &[u8]) -> bool {
    b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
}

/// One element: its ID, its size (-1 for unknown), its header length, its body as far as the bytes hold it, and what
/// follows it.
struct Element<'a> {
    id: u32,
    size: i64,
    header: usize,
    body: &'a [u8],
    next: &'a [u8],
}

fn element(b: &[u8]) -> Option<Element<'_>> {
    let first = *b.first()?;
    if first == 0 {
        return None;
    }
    let n = first.leading_zeros() as usize + 1;
    if n > 4 || n > b.len() {
        return None;
    }
    let id = b[..n].iter().fold(0u32, |a, &c| a << 8 | u32::from(c));
    let (size, used) = size(&b[n..])?;
    let rest = &b[n + used..];
    let header = n + used;
    match usize::try_from(size) {
        Ok(s) if s <= rest.len() => Some(Element { id, size, header, body: &rest[..s], next: &rest[s..] }),
        _ => Some(Element { id, size, header, body: rest, next: &[] }),
    }
}

/// An element's size; -1 says "unknown". None for nonsense.
fn size(b: &[u8]) -> Option<(i64, usize)> {
    let first = *b.first()?;
    if first == 0 {
        return None;
    }
    let n = first.leading_zeros() as usize + 1;
    if n > b.len() {
        return None;
    }
    let mut v = i64::from(first) & (0xFF >> n);
    let mut all_ones = v == 0xFF >> n;
    for &c in &b[1..n] {
        v = v << 8 | i64::from(c);
        all_ones = all_ones && c == 0xFF;
    }
    Some((if all_ones { -1 } else { v }, n))
}

fn uint_is(body: &[u8], want: u64) -> bool {
    !body.is_empty() && body.len() <= 8 && body.iter().fold(0u64, |a, &c| a << 8 | u64::from(c)) == want
}

/// Reads the track list for a ContentEncryption element, or a ContentEncodingType of 1, which is what encryption is
/// called there. It goes by structure, so the marks inside codec data or pictures mean nothing.
///
/// The track list is usually in the file's first few kilobytes. When it isn't, the segment's seek index says where it
/// is, and it is read from there: a file mustn't escape the check by putting its track list late.
pub(crate) fn protected(src: &dyn Source, head: &[u8]) -> bool {
    let mut rest = head;
    while !rest.is_empty() {
        let Some(el) = element(rest) else { return false };
        if el.id != SEGMENT {
            rest = el.next;
            continue;
        }
        let body_at = head.len() - rest.len() + el.header;
        let (found, done, at) = segment(el.body);
        if done {
            return found;
        }
        return at.is_some_and(|at| tracks_at(src, (body_at + at) as u64));
    }
    false
}

/// Finds the segment's Tracks among its children. A cluster means the picture has started, and a child of unknown
/// size can't be stepped over. `done` says the whole track list was read; otherwise the offset says where in the
/// segment to read it from.
fn segment(seg: &[u8]) -> (bool, bool, Option<usize>) {
    let mut at = None;
    let mut rest = seg;
    while !rest.is_empty() {
        let el = element(rest);
        match &el {
            Some(e) if e.id == TRACKS && e.size >= 0 && e.size as u64 > e.body.len() as u64 => {
                return (false, false, Some(seg.len() - rest.len()));
            }
            Some(e) if e.id == TRACKS => return (encodings(e.body, false, 0), true, None),
            Some(e) if e.id == SEEK_HEAD => {
                if let Some(pos) = seek_position(e.body, TRACKS) {
                    at = Some(pos);
                }
            }
            _ => {}
        }
        match el {
            Some(e) if e.id != CLUSTER && e.size >= 0 => rest = e.next,
            _ => return (false, false, at),
        }
    }
    (false, false, at)
}

/// Reads a track list where the file says it is, and looks in it.
fn tracks_at(src: &dyn Source, off: u64) -> bool {
    if off == 0 || off >= src.size() {
        return false;
    }
    let Some(buf) = read_up_to(src, off, MOOV_MAX) else { return false };
    element(&buf).is_some_and(|e| e.id == TRACKS && encodings(e.body, false, 0))
}

/// Where a seek index says an element is, from the segment's start.
fn seek_position(index: &[u8], want: u32) -> Option<usize> {
    let mut rest = index;
    while !rest.is_empty() {
        let el = element(rest)?;
        if el.id == SEEK {
            let mut target = 0u32;
            let mut pos = None;
            let mut inner = el.body;
            while !inner.is_empty() {
                let Some(e) = element(inner) else { break };
                if e.id == SEEK_ID && e.body.len() <= 4 {
                    target = e.body.iter().fold(0, |a, &c| a << 8 | u32::from(c));
                } else if e.id == SEEK_POS && e.body.len() <= 8 {
                    pos = Some(e.body.iter().fold(0u64, |a, &c| a << 8 | u64::from(c)));
                }
                if e.size < 0 {
                    break;
                }
                inner = e.next;
            }
            if target == want
                && let Some(p) = pos
            {
                return usize::try_from(p).ok();
            }
        }
        if el.size < 0 {
            return None;
        }
        rest = el.next;
    }
    None
}

/// Walks a track list. `inside` says it's within ContentEncodings, where encryption is written down. Only the
/// containers that lead there are opened.
fn encodings(b: &[u8], inside: bool, depth: u32) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let mut rest = b;
    while !rest.is_empty() {
        let Some(el) = element(rest) else { return false };
        let hit = match el.id {
            ENCRYPTION if inside => true,
            ENCODING_TYPE if inside && uint_is(el.body, 1) => true,
            ENCODINGS => encodings(el.body, true, depth + 1),
            TRACK_ENTRY => encodings(el.body, inside, depth + 1),
            ENCODING if inside => encodings(el.body, inside, depth + 1),
            _ => false,
        };
        if hit {
            return true;
        }
        if el.size < 0 {
            return false;
        }
        rest = el.next;
    }
    false
}
