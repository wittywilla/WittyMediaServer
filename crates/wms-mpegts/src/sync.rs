// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Cutting a byte stream into packets, the way every processor here does it.

use crate::packet::PACKET_SIZE;

/// The start of a packet that a read cut short, kept until the rest comes.
#[derive(Clone, Copy)]
pub(crate) struct Carry {
    buf: [u8; PACKET_SIZE],
    len: usize,
}

impl Default for Carry {
    fn default() -> Self {
        Self::new()
    }
}

impl Carry {
    pub(crate) const fn new() -> Self {
        Self { buf: [0; PACKET_SIZE], len: 0 }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Completes a held partial packet from the front of `b`, which moves past what was used.
    /// Returns the packet once whole; otherwise `b` is used up and `None` comes back.
    pub(crate) fn complete(&mut self, b: &mut &[u8]) -> Option<[u8; PACKET_SIZE]> {
        if self.len == 0 {
            return None;
        }
        let need = PACKET_SIZE - self.len;
        if b.len() < need {
            self.buf[self.len..self.len + b.len()].copy_from_slice(b);
            self.len += b.len();
            *b = &[];
            return None;
        }
        self.buf[self.len..].copy_from_slice(&b[..need]);
        self.len = 0;
        *b = &b[need..];
        Some(self.buf)
    }

    /// Keeps a remainder shorter than a packet.
    pub(crate) fn store(&mut self, b: &[u8]) {
        if !b.is_empty() && b.len() < PACKET_SIZE {
            self.buf[..b.len()].copy_from_slice(b);
            self.len = b.len();
        }
    }
}

/// Lost sync: the data from the next sync byte on (or nothing).
pub(crate) fn resync(b: &[u8]) -> &[u8] {
    let mut i = 1;
    while i < b.len() && b[i] != 0x47 {
        i += 1;
    }
    &b[i.min(b.len())..]
}
