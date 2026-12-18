// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where bytes come from: a file on disk, or the head of a stream held in memory. Every check reads through this, so
//! the same code looks at both, and every read is bounded.

use std::fs::File;
use std::io;

/// Something that can be read at any position.
pub(crate) trait Source {
    /// Total length in bytes.
    fn size(&self) -> u64;
    /// Reads at `off`, as `read` does: it may return fewer bytes than asked.
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize>;
}

/// A file with its length.
pub(crate) struct FileSource {
    file: File,
    size: u64,
}

impl FileSource {
    /// Opens a file. None when it can't be opened or measured.
    pub(crate) fn open(path: &std::path::Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let size = file.metadata().ok()?.len();
        Some(Self { file, size })
    }
}

impl Source for FileSource {
    fn size(&self) -> u64 {
        self.size
    }

    #[cfg(unix)]
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(&self.file, buf, off)
    }

    #[cfg(windows)]
    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(&self.file, buf, off)
    }
}

impl Source for &[u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Ok(off) = usize::try_from(off) else { return Ok(0) };
        let Some(rest) = self.get(off..) else { return Ok(0) };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

/// Reads up to `len` bytes at `off`, as many as the source really has. The buffer grows as bytes arrive, so a size
/// that a hostile header made up costs nothing. None when a read fails.
pub(crate) fn read_up_to(src: &dyn Source, off: u64, len: u64) -> Option<Vec<u8>> {
    let want = len.min(src.size().saturating_sub(off));
    let mut out = Vec::with_capacity(usize::try_from(want.min(1 << 20)).ok()?);
    let mut chunk = vec![0u8; 64 << 10];
    while (out.len() as u64) < want {
        let at = off + out.len() as u64;
        let ask = usize::try_from((want - out.len() as u64).min(chunk.len() as u64)).ok()?;
        match src.read_at(at, &mut chunk[..ask]) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(out)
}
