// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A tuner joins a broadcast wherever it is: part way through a group of pictures, and with the picture sent up to a
//! second and a half ahead of its sound. So the first sound comes one to three seconds before the first picture that
//! anything can decode, and a viewer would hear it over no picture, or one that stands still.
//!
//! The stream starts here where a set-top box starts it: at the first picture that can be decoded on its own. What
//! comes before that picture is left out, and every other stream waits until its own times reach the picture's. Tables
//! always pass, and after the start everything does. What can't be made out passes as it came, after a short wait.

use std::collections::{HashMap, HashSet};

use super::{
    Es, FAR, JOIN_GIVE_UP, JOIN_SLACK, KEYFRAME_GIVE_UP, PAT, PSIP, Packet, STUFFING, Tables, decodable_start,
    is_picture, later, parse, pes_data, pes_time, programmes, random_access, streams,
};

/// Leaves out what comes before the first picture that can be decoded.
#[derive(Debug, Default)]
pub(super) struct KeyframeStart {
    /// Everything passes from now on.
    done: bool,
    tables: Tables,
    /// The PIDs of the programmes' tables.
    maps: HashSet<u16>,
    picture: Option<Es>,
    /// The other streams of the programme, and whether each passes.
    others: HashMap<u16, bool>,
    started: bool,
    /// The time of the first picture.
    first: Option<i64>,
    /// The pictures seen while looking for the start, then those since.
    pictures: u32,
}

impl KeyframeStart {
    /// Takes one packet and adds it to `out` when it passes.
    pub(super) fn packet(&mut self, p: &[u8], out: &mut Vec<u8>) {
        if self.done {
            out.extend_from_slice(p);
            return;
        }
        // One that is damaged is left out: FFmpeg would drop it too.
        let Some(h) = parse(p) else { return };
        let passes = if h.pid == PAT || self.maps.contains(&h.pid) {
            self.table(&h);
            true
        } else if h.pid < 0x20 || h.pid == PSIP || h.pid == STUFFING {
            true
        } else {
            let passes = match self.picture {
                Some(picture) if picture.pid == h.pid => self.picture(p, &h, picture.kind),
                picture => match self.others.get(&h.pid) {
                    Some(true) => true,
                    Some(false) => self.other(&h),
                    // Before the tables come, a stream may be of the programme; after, it isn't.
                    None => picture.is_some(),
                },
            };
            self.check();
            passes
        };
        if passes {
            out.extend_from_slice(p);
        }
    }

    fn table(&mut self, h: &Packet<'_>) {
        self.tables.wanted.insert(h.pid);
        for table in self.tables.feed(h) {
            match table[0] {
                0x00 => self.maps.extend(programmes(&table)),
                0x02 => {
                    for es in streams(&table) {
                        if self.picture.is_none() && is_picture(es.kind) && !self.others.contains_key(&es.pid) {
                            self.picture = Some(es);
                        } else if self.picture.is_none_or(|p| p.pid != es.pid) {
                            self.others.entry(es.pid).or_insert(false);
                        }
                    }
                    // Sound alone (radio): there is nothing to wait for.
                    self.done |= self.picture.is_none() && !self.others.is_empty();
                }
                _ => {}
            }
        }
    }

    fn picture(&mut self, p: &[u8], h: &Packet<'_>, kind: u8) -> bool {
        let Some(data) = h.payload.filter(|_| h.start) else { return self.started };
        self.pictures += 1;
        if !self.started && (random_access(p) || decodable_start(kind, pes_data(data))) {
            self.started = true;
            self.first = pes_time(data);
            self.pictures = 0;
        }
        self.started
    }

    fn other(&mut self, h: &Packet<'_>) -> bool {
        let Some(data) = h.payload.filter(|_| self.started && h.start) else { return false };
        let passes = match (pes_time(data), self.first) {
            (Some(time), Some(first)) => {
                let d = later(time, first);
                !(-FAR..-JOIN_SLACK).contains(&d)
            }
            _ => true,
        };
        if passes {
            self.others.insert(h.pid, true);
        }
        passes
    }

    /// Gives up waiting where waiting no longer makes sense.
    fn check(&mut self) {
        self.done = if self.started {
            self.pictures > JOIN_GIVE_UP || self.others.values().all(|passes| *passes)
        } else {
            self.pictures > KEYFRAME_GIVE_UP
        };
    }
}
