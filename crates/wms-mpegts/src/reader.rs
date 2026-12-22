// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The `Read` adapter that runs a packet processor over a byte source.

use std::io::{self, Read};

use crate::packet::PACKET_SIZE;

/// Something that takes a transport stream in pieces of any size and gives it out, changed.
pub trait PacketProcessor {
    /// Takes the next bytes of the stream and appends what goes out to `out`.
    fn push(&mut self, data: &[u8], out: &mut Vec<u8>);
}

/// Reads packets of `R` through a [`PacketProcessor`], as an [`io::Read`].
pub struct ProcessReader<R, P> {
    inner: R,
    proc: P,
    buf: Box<[u8]>,
    out: Vec<u8>,
    pos: usize,
}

impl<R: Read, P: PacketProcessor> ProcessReader<R, P> {
    /// Runs `proc` over everything `inner` gives.
    pub fn new(inner: R, proc: P) -> Self {
        Self {
            inner,
            proc,
            buf: vec![0; 64 * PACKET_SIZE].into_boxed_slice(),
            out: Vec::with_capacity(64 * PACKET_SIZE),
            pos: 0,
        }
    }

    /// The source being read.
    pub const fn get_ref(&self) -> &R {
        &self.inner
    }

    /// The processor, for what it knows.
    pub const fn processor(&self) -> &P {
        &self.proc
    }

    /// Gives back the source being read; whatever was held back is dropped.
    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: Read, P: PacketProcessor> Read for ProcessReader<R, P> {
    fn read(&mut self, p: &mut [u8]) -> io::Result<usize> {
        if p.is_empty() {
            return Ok(0);
        }
        while self.pos >= self.out.len() {
            self.out.clear();
            self.pos = 0;
            match self.inner.read(&mut self.buf) {
                Ok(0) => return Ok(0),
                Ok(n) => self.proc.push(&self.buf[..n], &mut self.out),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let n = p.len().min(self.out.len() - self.pos);
        p[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}
