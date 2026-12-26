// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The guarded reader: a disc title's bytes, read as one stream, with every unit looked at before it is passed on.
//!
//! A disc module names a title as byte ranges of files (and runs of zero bytes). [`ExtentPlan`] checks the ranges
//! against the real file sizes; [`GuardedReader`] reads them in order and looks at each unit on the way through:
//!
//! - MPEG program streams (DVD): every 2048-byte pack's scrambling-control bits (CSS).
//! - MPEG transport streams: every packet's transport scrambling bits, on 188-byte packets and on the 192-byte source
//!   packets of a Blu-ray, and on those the AACS marks of every 6144-byte unit (an encrypted unit keeps only its first
//!   16 bytes in the clear and has no sync bytes after them).
//!
//! At the first scrambled unit the reader stops: what came before it is passed on, the unit and everything after it
//! are not, and the next read fails with [`Refused`]. Nothing here parses a disc, removes encryption or reads past it.
//! Zero-fill extents make zeros without reading anything. The reader holds a fixed buffer however long the stream is.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

use crate::stream::{self, ALIGNED_UNIT, SECTOR, SOURCE_PACKET};
use crate::{Mark, Refused};

/// How much is read from the files at a time.
const CHUNK: usize = 64 << 10;
/// The most that [`GuardedReader::peek`] holds.
pub const MAX_PEEK: usize = 8 << 20;
/// The most extents one title may have.
pub const MAX_EXTENTS: usize = 1 << 20;
/// The most zero bytes one title may ask for.
pub const MAX_ZERO_FILL: u64 = 4 << 30;
/// The pack header every DVD sector starts with.
const PACK_START: [u8; 4] = [0, 0, 1, 0xBA];

/// How a title's bytes are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// An MPEG program stream in 2048-byte packs (DVD).
    Mpeg,
    /// An MPEG transport stream: 188-byte packets, or a Blu-ray's 192-byte source packets.
    MpegTs,
}

/// Why a list of extents was refused. The caller's own words; never shown to a person as they are.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExtentError {
    /// An extent names a file the title doesn't have.
    #[error("extent {index} names file {file}, and there are {files} files")]
    NoSuchFile {
        /// Which extent.
        index: usize,
        /// The index it named.
        file: i64,
        /// How many files there are.
        files: usize,
    },
    /// An extent has a negative length, an offset below -1, or reaches past the end of its file.
    #[error("extent {index} is outside its file")]
    OutOfRange {
        /// Which extent.
        index: usize,
    },
    /// Too many extents, or too many zero bytes.
    #[error("the title asks for too much")]
    TooMuch,
    /// A file can't be measured.
    #[error("file {file} can't be read: {why}")]
    Unreadable {
        /// Which file.
        file: usize,
        /// What the system said.
        why: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Piece {
    Zeros(u64),
    Range { file: usize, offset: u64, len: u64 },
}

impl Piece {
    fn len(self) -> u64 {
        match self {
            Piece::Zeros(n) => n,
            Piece::Range { len, .. } => len,
        }
    }
}

/// A title's bytes: byte ranges of files, checked against the files' real sizes. Only a plan that passed can be read.
#[derive(Debug, Clone)]
pub struct ExtentPlan {
    files: Arc<[PathBuf]>,
    pieces: Arc<[Piece]>,
    total: u64,
    container: Container,
}

impl ExtentPlan {
    /// Checks `extents` (`[file index, offset, length]`, offset -1 for that many zero bytes) against the files as they
    /// are on disk right now.
    ///
    /// # Errors
    /// [`ExtentError`] for an index with no file, a range outside its file, or too much asked for.
    pub fn new(container: Container, files: Vec<PathBuf>, extents: &[[i64; 3]]) -> Result<Self, ExtentError> {
        let mut sizes = Vec::with_capacity(files.len());
        for (i, f) in files.iter().enumerate() {
            let meta =
                std::fs::metadata(f).map_err(|e| ExtentError::Unreadable { file: i, why: e.kind().to_string() })?;
            if !meta.is_file() {
                return Err(ExtentError::Unreadable { file: i, why: "not a file".to_string() });
            }
            sizes.push(meta.len());
        }
        Self::with_sizes(container, files, &sizes, extents)
    }

    /// As [`ExtentPlan::new`], with the file sizes given.
    ///
    /// # Errors
    /// As [`ExtentPlan::new`].
    pub fn with_sizes(
        container: Container,
        files: Vec<PathBuf>,
        sizes: &[u64],
        extents: &[[i64; 3]],
    ) -> Result<Self, ExtentError> {
        if extents.len() > MAX_EXTENTS {
            return Err(ExtentError::TooMuch);
        }
        let mut pieces = Vec::with_capacity(extents.len());
        let (mut total, mut zeros) = (0u64, 0u64);
        for (index, &[file, offset, length]) in extents.iter().enumerate() {
            let len = u64::try_from(length).map_err(|_| ExtentError::OutOfRange { index })?;
            let piece = if offset == -1 {
                zeros = zeros.checked_add(len).filter(|z| *z <= MAX_ZERO_FILL).ok_or(ExtentError::TooMuch)?;
                Piece::Zeros(len)
            } else {
                let offset = u64::try_from(offset).map_err(|_| ExtentError::OutOfRange { index })?;
                let slot = usize::try_from(file).ok().filter(|f| *f < files.len() && *f < sizes.len());
                let Some(slot) = slot else {
                    return Err(ExtentError::NoSuchFile { index, file, files: files.len() });
                };
                let end = offset.checked_add(len).ok_or(ExtentError::OutOfRange { index })?;
                if end > sizes[slot] {
                    return Err(ExtentError::OutOfRange { index });
                }
                Piece::Range { file: slot, offset, len }
            };
            if len > 0 {
                total = total.checked_add(len).ok_or(ExtentError::TooMuch)?;
                pieces.push(piece);
            }
        }
        Ok(Self { files: files.into(), pieces: pieces.into(), total, container })
    }

    /// The stream's length in bytes.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.total
    }

    /// The layout the checks assume.
    #[must_use]
    pub fn container(&self) -> Container {
        self.container
    }

    /// Opens the stream at byte `from` (0 for the start). Units are counted from there, so `from` should be where a
    /// unit begins, as a segment's start is. What lies before it is not read.
    #[must_use]
    pub fn open(&self, from: u64) -> GuardedReader {
        let (mut idx, mut left) = (0usize, from.min(self.total));
        while let Some(p) = self.pieces.get(idx) {
            if left < p.len() {
                break;
            }
            left -= p.len();
            idx += 1;
        }
        GuardedReader {
            plan: self.clone(),
            piece: idx,
            piece_pos: left,
            handle: None,
            buf: Vec::with_capacity(CHUNK * 2),
            pos: 0,
            checked: 0,
            base: 0,
            mode: if self.container == Container::Mpeg { Mode::Ps } else { Mode::Unknown },
            aligned: false,
            eof: false,
            failed: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Transport stream whose packet size is not known yet.
    Unknown,
    /// Program stream: 2048-byte packs.
    Ps,
    /// Transport packets of `unit` bytes (188 or 192) starting `phase` bytes in, with sync bytes.
    Ts { unit: usize, phase: usize },
    /// 192-byte source packets with no sync bytes: a Blu-ray stream that may be encrypted.
    Aacs,
}

/// A title's bytes, read once, in order, every unit checked. See the module's description.
#[derive(Debug)]
pub struct GuardedReader {
    plan: ExtentPlan,
    piece: usize,
    piece_pos: u64,
    handle: Option<(usize, File)>,
    /// Bytes read so far and not yet passed on, with the checked ones first.
    buf: Vec<u8>,
    /// The start of what is not yet passed on.
    pos: usize,
    /// How far in `buf` the units were looked at and passed.
    checked: usize,
    /// The stream offset of `buf[0]`.
    base: u64,
    mode: Mode,
    /// The first packet's start has been passed.
    aligned: bool,
    eof: bool,
    failed: Option<Refused>,
}

impl GuardedReader {
    /// What stopped the stream, once it has stopped.
    #[must_use]
    pub fn refusal(&self) -> Option<Refused> {
        self.failed.clone()
    }

    /// How many bytes have been passed on or are checked and waiting.
    #[must_use]
    pub fn checked_len(&self) -> u64 {
        self.base + self.checked as u64
    }

    /// The next bytes, checked and not consumed: up to `n` of them (at most [`MAX_PEEK`]); fewer at the end of the
    /// stream or where a scrambled unit stopped it. A scrambled unit at the very start is an error.
    ///
    /// # Errors
    /// [`Refused`] (see [`refused_from`]) when nothing could be passed because of a scrambled unit; I/O errors.
    pub fn peek(&mut self, n: usize) -> io::Result<&[u8]> {
        let n = n.min(MAX_PEEK);
        while self.checked - self.pos < n && !self.eof {
            if self.failed.is_some() {
                break;
            }
            self.fill()?;
        }
        if self.checked == self.pos
            && let Some(r) = &self.failed
        {
            return Err(refusal_error(r.clone()));
        }
        let end = self.checked.min(self.pos + n);
        Ok(&self.buf[self.pos..end])
    }

    fn fill(&mut self) -> io::Result<()> {
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.base += self.pos as u64;
            self.checked -= self.pos;
            self.pos = 0;
        }
        let at = self.buf.len();
        self.buf.resize(at + CHUNK, 0);
        let n = match self.next_raw(at) {
            Ok(n) => n,
            Err(e) => {
                self.buf.truncate(at);
                return Err(e);
            }
        };
        self.buf.truncate(at + n);
        if n == 0 {
            self.eof = true;
        }
        self.verify(self.eof);
        Ok(())
    }

    /// Reads the next bytes of the extents into `buf[at..]`.
    fn next_raw(&mut self, at: usize) -> io::Result<usize> {
        let Some(piece) = self.plan.pieces.get(self.piece).copied() else { return Ok(0) };
        let left = piece.len() - self.piece_pos;
        let want = usize::try_from(left).unwrap_or(usize::MAX).min(self.buf.len() - at);
        let out = &mut self.buf[at..at + want];
        let n = match piece {
            Piece::Zeros(_) => {
                out.fill(0);
                want
            }
            Piece::Range { file, offset, .. } => {
                let reopen = self.handle.as_ref().is_none_or(|(i, _)| *i != file);
                if reopen {
                    self.handle = Some((file, File::open(&self.plan.files[file])?));
                }
                let Some((_, f)) = self.handle.as_mut() else { return Ok(0) };
                f.seek(SeekFrom::Start(offset + self.piece_pos))?;
                let n = loop {
                    match f.read(out) {
                        Ok(n) => break n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                        Err(e) => return Err(e),
                    }
                };
                if n == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "a file is shorter than it was"));
                }
                n
            }
        };
        self.piece_pos += n as u64;
        if self.piece_pos >= piece.len() {
            self.piece += 1;
            self.piece_pos = 0;
        }
        Ok(n)
    }

    /// Looks at the whole units that arrived since the last time, and moves `checked` over the clear ones. At the end
    /// of the stream the last part-unit is looked at too.
    fn verify(&mut self, last: bool) {
        if self.failed.is_some() {
            return;
        }
        loop {
            if self.mode == Mode::Unknown {
                match detect_ts(&self.buf[self.checked..], last) {
                    Some(m) => self.mode = m,
                    None => return,
                }
            }
            let rest = &self.buf[self.checked..];
            if rest.is_empty() {
                return;
            }
            if !self.aligned {
                // The bytes before the first packet's start belong to a packet that began earlier.
                let lead = if let Mode::Ts { phase, .. } = self.mode { phase } else { 0 };
                if rest.len() < lead {
                    if last {
                        self.checked = self.buf.len();
                    }
                    return;
                }
                self.checked += lead;
                self.aligned = true;
                continue;
            }
            // Packets are taken 32 at a time on a Blu-ray, where the encryption shows in the unit, one at a time otherwise.
            let step = match self.mode {
                Mode::Ps => SECTOR as usize,
                Mode::Aacs | Mode::Ts { unit: 192, .. } => ALIGNED_UNIT,
                Mode::Ts { unit, .. } => unit,
                Mode::Unknown => return,
            };
            let whole = rest.len() >= step;
            if !whole && !last {
                return;
            }
            let end = step.min(rest.len());
            if let Some(mark) = self.scrambled(&rest[..end], whole) {
                self.failed = Some(Refused::disc(mark));
                return;
            }
            self.checked += end;
        }
    }

    /// What is wrong with a unit, if anything. `whole` is false for a part-unit at the end.
    fn scrambled(&self, unit: &[u8], whole: bool) -> Option<Mark> {
        match self.mode {
            Mode::Ps => ps_unit_scrambled(unit).then_some(Mark::Css),
            Mode::Aacs => (whole && stream::unit_encrypted(unit)).then_some(Mark::Aacs).or_else(|| {
                unit.as_chunks::<SOURCE_PACKET>()
                    .0
                    .iter()
                    .any(|p| packet_scrambled(p, SOURCE_PACKET))
                    .then_some(Mark::TransportScrambling)
            }),
            Mode::Ts { unit: size, .. } => {
                if size == SOURCE_PACKET && whole && stream::unit_encrypted(unit) {
                    return Some(Mark::Aacs);
                }
                unit.chunks_exact(size).any(|p| packet_scrambled(p, size)).then_some(Mark::TransportScrambling)
            }
            Mode::Unknown => None,
        }
    }
}

/// Whether a sector of a program stream is scrambled; a sector that doesn't begin with a pack header is searched for
/// one, so data that is not on a sector boundary is not a way round the check.
fn ps_unit_scrambled(unit: &[u8]) -> bool {
    if unit.starts_with(&PACK_START) {
        return stream::pack_scrambled(unit);
    }
    if unit.iter().all(|b| *b == 0) {
        return false;
    }
    unit.windows(4).enumerate().any(|(i, w)| w == PACK_START && stream::pack_scrambled(&unit[i..]))
}

/// Whether a transport packet of `size` bytes (188, or 192 with its four-byte time stamp) has its scrambling bits
/// set. Packets of the null PID and packets with no sync byte carry nothing and are not looked at.
fn packet_scrambled(p: &[u8], size: usize) -> bool {
    let t = &p[size - 188..];
    if t[0] != 0x47 {
        return false;
    }
    let pid = (u16::from(t[1] & 0x1F) << 8) | u16::from(t[2]);
    pid != 0x1FFF && t[3] & 0xC0 != 0
}

/// Finds a transport stream's packet size and where its packets start, from the first bytes. What shows no sync
/// bytes at all is taken for a Blu-ray stream whose units are encrypted. None until there are enough bytes.
fn detect_ts(b: &[u8], last: bool) -> Option<Mode> {
    const NEED: usize = 4 * 192 + 192;
    if b.len() < NEED && !last {
        return None;
    }
    for unit in [192usize, 188] {
        let lead = unit - 188;
        for phase in 0..unit {
            let hits = (0..4).filter(|i| b.get(phase + lead + i * unit) == Some(&0x47)).count();
            if hits >= 3 {
                return Some(Mode::Ts { unit, phase });
            }
        }
    }
    Some(Mode::Aacs)
}

fn refusal_error(r: Refused) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, r)
}

/// The refusal inside an I/O error from a [`GuardedReader`], if that is what it is.
#[must_use]
pub fn refused_from(e: &io::Error) -> Option<Refused> {
    e.get_ref().and_then(|i| i.downcast_ref::<Refused>()).cloned()
}

impl Read for GuardedReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            if self.pos < self.checked {
                let n = (self.checked - self.pos).min(out.len());
                out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if let Some(r) = &self.failed {
                return Err(refusal_error(r.clone()));
            }
            if self.eof {
                return Ok(0);
            }
            self.fill()?;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::{DISC_REFUSAL, Mark};

    /// A 2048-byte DVD pack with one video PES; `scramble` is the PES scrambling-control field (0 is clear).
    fn pack(fill: u8, scramble: u8) -> Vec<u8> {
        let mut p = vec![fill; 2048];
        p[..14].copy_from_slice(&[0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 0x01, 0x89, 0xC3, 0xF8]);
        p[14..20].copy_from_slice(&[0, 0, 1, 0xE0, 0x07, 0xEA]);
        p[20] = 0x80 | (scramble << 4);
        p
    }

    /// One 188-byte transport packet.
    fn ts(pid: u16, scramble: u8, fill: u8) -> Vec<u8> {
        let mut p = vec![fill; 188];
        p[0] = 0x47;
        p[1] = (pid >> 8) as u8 & 0x1F;
        p[2] = pid as u8;
        p[3] = (scramble << 6) | 0x10;
        p
    }

    /// A source packet: four bytes of time stamp, then the transport packet.
    fn m2ts(pid: u16, scramble: u8) -> Vec<u8> {
        let mut p = vec![0, 0, 0, 1];
        p.extend(ts(pid, scramble, 0x55));
        p
    }

    fn clear_unit() -> Vec<u8> {
        (0..32).flat_map(|_| m2ts(0x1011, 0)).collect()
    }

    /// An encrypted unit as AACS leaves it: copy bits set, the first packet header kept, the rest noise.
    fn aacs_unit() -> Vec<u8> {
        let mut u: Vec<u8> = (0..ALIGNED_UNIT).map(|i| (i * 7 % 251) as u8 | 1).collect();
        u.iter_mut().enumerate().for_each(|(i, b)| {
            if i % SOURCE_PACKET == 4 {
                *b = 0x12;
            }
        });
        u[0] |= 0xC0;
        u[4] = 0x47;
        u
    }

    fn write(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.path().join(name);
        std::fs::File::create(&p).unwrap().write_all(bytes).unwrap();
        p
    }

    fn read_all(r: &mut GuardedReader) -> (Vec<u8>, Option<Refused>) {
        let mut out = Vec::new();
        let mut buf = [0u8; 5000];
        loop {
            match r.read(&mut buf) {
                Ok(0) => return (out, None),
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(e) => return (out, Some(refused_from(&e).expect("a refusal, not another error"))),
            }
        }
    }

    fn plan(c: Container, files: Vec<PathBuf>, extents: &[[i64; 3]]) -> ExtentPlan {
        ExtentPlan::new(c, files, extents).unwrap()
    }

    /// A clear stream across two files and a run of zeros comes out as one stream, byte for byte.
    #[test]
    fn extents_read_as_one_stream() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = ([pack(1, 0), pack(2, 0), pack(3, 0)].concat(), [pack(4, 0), pack(5, 0)].concat());
        let fa = write(&dir, "a.vob", &a);
        let fb = write(&dir, "b.vob", &b);
        let p = plan(
            Container::Mpeg,
            vec![fa, fb],
            &[[0, 2048, 4096], [1, 0, 2048], [0, -1, 2048], [1, 2048, 2048], [0, 0, 0]],
        );
        let mut want = a[2048..].to_vec();
        want.extend(&b[..2048]);
        want.extend(vec![0u8; 2048]);
        want.extend(&b[2048..]);
        assert_eq!(p.total(), want.len() as u64);
        let (got, refused) = read_all(&mut p.open(0));
        assert_eq!(refused, None);
        assert_eq!(got, want);
        // Opened part-way, it starts there.
        let (tail, refused) = read_all(&mut p.open(2048 * 3));
        assert_eq!((tail.as_slice(), refused), (&want[2048 * 3..], None));
    }

    /// A pack scrambled in the middle of the stream stops it there: the packs before it are passed on, it and what
    /// follows are not, and the person is told the fixed sentence.
    #[test]
    fn a_pack_scrambled_mid_stream_stops_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes: Vec<u8> = (0..200).flat_map(|i| pack(i as u8, 0)).collect();
        bytes.extend(pack(9, 1)); // pack 200, scrambled
        bytes.extend((0..50).flat_map(|i| pack(i, 0)));
        let f = write(&dir, "t.vob", &bytes);
        let p = plan(Container::Mpeg, vec![f], &[[0, 0, bytes.len() as i64]]);
        let (got, refused) = read_all(&mut p.open(0));
        assert_eq!(got.len(), 200 * 2048, "everything before the pack, nothing from it");
        let r = refused.unwrap();
        assert_eq!(r.mark(), Mark::Css);
        assert_eq!(r.message(), DISC_REFUSAL);
        // Asking again gets the same answer, and no byte.
        let mut again = p.open(0);
        let _ = read_all(&mut again);
        assert_eq!(again.read(&mut [0u8; 8]).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(again.refusal().is_some());
        // Every value of the scrambling field except zero refuses.
        for field in 1..=3 {
            let f = write(&dir, "s.vob", &[pack(1, 0), pack(1, field)].concat());
            let p = plan(Container::Mpeg, vec![f], &[[0, 0, 4096]]);
            assert_eq!(read_all(&mut p.open(0)).0.len(), 2048);
        }
    }

    #[test]
    fn a_scrambled_first_pack_gives_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let f = write(&dir, "t.vob", &[pack(1, 2), pack(1, 0)].concat());
        let p = plan(Container::Mpeg, vec![f], &[[0, 0, 4096]]);
        let mut r = p.open(0);
        assert!(refused_from(&r.peek(100).unwrap_err()).is_some());
        assert!(read_all(&mut r).0.is_empty());
    }

    /// Data that is not on a pack boundary is no way round the check.
    #[test]
    fn a_shifted_scrambled_pack_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0xAA; 100];
        bytes.extend(pack(1, 1));
        let f = write(&dir, "t.vob", &bytes);
        let p = plan(Container::Mpeg, vec![f], &[[0, 0, bytes.len() as i64]]);
        assert!(read_all(&mut p.open(0)).1.is_some());
    }

    /// A part-pack at the end is looked at too.
    #[test]
    fn a_short_last_pack_is_checked() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = pack(1, 0);
        bytes.extend(&pack(1, 1)[..600]);
        let f = write(&dir, "t.vob", &bytes);
        let p = plan(Container::Mpeg, vec![f], &[[0, 0, bytes.len() as i64]]);
        let (got, refused) = read_all(&mut p.open(0));
        assert_eq!((got.len(), refused.is_some()), (2048, true));
    }

    /// Plain transport packets: clear ones pass, one scrambled mid-stream stops it, null packets are ignored.
    #[test]
    fn transport_packets() {
        let dir = tempfile::tempdir().unwrap();
        let clear: Vec<u8> = (0..400).flat_map(|i| ts(0x100 + i % 3, 0, 0x20)).collect();
        let mut with_null = clear.clone();
        with_null.extend(ts(0x1FFF, 3, 0)); // a null packet with its bits set carries nothing
        let f = write(&dir, "c.ts", &with_null);
        let p = plan(Container::MpegTs, vec![f], &[[0, 0, with_null.len() as i64]]);
        let (got, refused) = read_all(&mut p.open(0));
        assert_eq!((got.len(), refused), (with_null.len(), None));

        let mut bad = clear.clone();
        bad.extend(ts(0x100, 2, 0x20));
        bad.extend((0..40).flat_map(|_| ts(0x100, 0, 0x20)));
        let f = write(&dir, "b.ts", &bad);
        let p = plan(Container::MpegTs, vec![f], &[[0, 0, bad.len() as i64]]);
        let (got, refused) = read_all(&mut p.open(0));
        assert_eq!(got.len(), clear.len());
        assert_eq!(refused.unwrap().mark(), Mark::TransportScrambling);
    }

    /// A stream whose extents start part-way into a packet is lined up on its sync bytes.
    #[test]
    fn transport_packets_off_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0x11; 77];
        bytes.extend((0..100).flat_map(|_| ts(0x100, 0, 0x20)));
        bytes.extend(ts(0x100, 1, 0x20));
        let f = write(&dir, "o.ts", &bytes);
        let p = plan(Container::MpegTs, vec![f], &[[0, 0, bytes.len() as i64]]);
        let (got, refused) = read_all(&mut p.open(0));
        assert_eq!(got.len(), 77 + 100 * 188);
        assert!(refused.is_some());
    }

    /// Blu-ray source packets: clear units pass; scrambling bits and AACS units stop the stream.
    #[test]
    fn source_packets_and_aacs() {
        let dir = tempfile::tempdir().unwrap();
        let clear = [clear_unit(), clear_unit(), clear_unit()].concat();
        let f = write(&dir, "c.m2ts", &clear);
        let p = plan(Container::MpegTs, vec![f], &[[0, 0, clear.len() as i64]]);
        assert_eq!(read_all(&mut p.open(0)), (clear.clone(), None));

        // Scrambling bits on one packet of the third unit.
        let mut scr = clear.clone();
        scr[2 * ALIGNED_UNIT + 5 * SOURCE_PACKET + 7] |= 0x80;
        let f = write(&dir, "s.m2ts", &scr);
        let p = plan(Container::MpegTs, vec![f], &[[0, 0, scr.len() as i64]]);
        let (got, refused) = read_all(&mut p.open(0));
        assert_eq!(got.len(), 2 * ALIGNED_UNIT);
        assert_eq!(refused.unwrap().mark(), Mark::TransportScrambling);

        // Wholly encrypted, and clear first and encrypted after.
        for (name, bytes, clear_units) in [
            ("e.m2ts", [aacs_unit(), aacs_unit()].concat(), 0),
            ("m.m2ts", [clear_unit(), clear_unit(), aacs_unit(), clear_unit()].concat(), 2),
        ] {
            let f = write(&dir, name, &bytes);
            let p = plan(Container::MpegTs, vec![f], &[[0, 0, bytes.len() as i64]]);
            let (got, refused) = read_all(&mut p.open(0));
            assert_eq!(got.len(), clear_units * ALIGNED_UNIT, "{name}");
            assert_eq!(refused.unwrap().mark(), Mark::Aacs, "{name}");
        }
    }

    /// The reader's buffer stays small however long the stream is: sixty-four megabytes of zeros go through it.
    #[test]
    fn memory_stays_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let f = write(&dir, "a.vob", &pack(1, 0));
        let n = 64 << 20;
        let p = plan(Container::Mpeg, vec![f], &[[0, 0, 2048], [0, -1, n]]);
        let mut r = p.open(0);
        let (mut total, mut buf, mut most) = (0u64, vec![0u8; 100_000], 0usize);
        loop {
            let got = r.read(&mut buf).unwrap();
            if got == 0 {
                break;
            }
            total += got as u64;
            most = most.max(r.buf.capacity());
        }
        assert_eq!(total, 2048 + n as u64);
        assert!(most <= 4 * CHUNK + 2 * ALIGNED_UNIT, "buffer grew to {most}");
    }

    /// `peek` shows the start without taking it.
    #[test]
    fn peek_does_not_consume() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = [pack(1, 0), pack(2, 0)].concat();
        let f = write(&dir, "a.vob", &bytes);
        let p = plan(Container::Mpeg, vec![f], &[[0, 0, 4096]]);
        let mut r = p.open(0);
        assert_eq!(r.peek(3000).unwrap(), &bytes[..3000]);
        assert_eq!(read_all(&mut r).0, bytes);
    }

    /// Every extent is held to the real size of its file.
    #[test]
    fn extents_outside_their_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let f = write(&dir, "a.vob", &[0u8; 5000]);
        let files = || vec![f.clone()];
        let new = |e: &[[i64; 3]]| ExtentPlan::new(Container::Mpeg, files(), e).unwrap_err();
        assert_eq!(new(&[[0, 0, 5001]]), ExtentError::OutOfRange { index: 0 });
        assert_eq!(new(&[[0, 0, 10], [0, 4999, 2]]), ExtentError::OutOfRange { index: 1 });
        assert_eq!(new(&[[0, 5000, 1]]), ExtentError::OutOfRange { index: 0 });
        assert_eq!(new(&[[0, 0, -1]]), ExtentError::OutOfRange { index: 0 });
        assert_eq!(new(&[[0, -2, 10]]), ExtentError::OutOfRange { index: 0 });
        assert_eq!(new(&[[0, i64::MAX, i64::MAX]]), ExtentError::OutOfRange { index: 0 });
        assert_eq!(new(&[[1, 0, 10]]), ExtentError::NoSuchFile { index: 0, file: 1, files: 1 });
        assert_eq!(new(&[[-1, 0, 10]]), ExtentError::NoSuchFile { index: 0, file: -1, files: 1 });
        assert_eq!(new(&[[0, -1, i64::MAX]]), ExtentError::TooMuch);
        assert_eq!(new(&[[0, -1, 3 << 30], [0, -1, 3 << 30]]), ExtentError::TooMuch);
        // Zeros need no file; the whole of a file, and nothing at its end, are fine.
        assert!(ExtentPlan::new(Container::Mpeg, vec![], &[[7, -1, 100]]).is_ok());
        assert!(ExtentPlan::new(Container::Mpeg, files(), &[[0, 0, 5000], [0, 5000, 0]]).is_ok());
        let missing = dir.path().join("nope");
        assert!(matches!(
            ExtentPlan::new(Container::Mpeg, vec![missing], &[]),
            Err(ExtentError::Unreadable { file: 0, .. })
        ));
    }

    /// A file that shrinks after the plan was made is an error, not a short stream.
    #[test]
    fn a_shrunk_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let f = write(&dir, "a.vob", &[pack(1, 0), pack(1, 0)].concat());
        let p = plan(Container::Mpeg, vec![f.clone()], &[[0, 0, 4096]]);
        std::fs::OpenOptions::new().write(true).open(&f).unwrap().set_len(2048).unwrap();
        let mut r = p.open(0);
        let mut out = Vec::new();
        let err = r.read_to_end(&mut out).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }
}
