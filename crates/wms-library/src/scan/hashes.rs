// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Hashes of whole files for the modules that ask for them (`extends.scan.hashes`): CRC-32, MD5 and SHA-1, in lower
//! case hex. A file is read once, in one pass, for however many are wanted, and the answers are kept by the file's path,
//! size and modified time, so a file that hasn't changed is never read again.

use std::io::Read;
use std::path::Path;

use md5::Md5;
use sha1::{Digest, Sha1};
use wms_db::rusqlite::{OptionalExtension, params};

use crate::Error;

/// A hash a module may ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashKind {
    /// CRC-32 (IEEE), eight hex digits.
    Crc32,
    /// MD5.
    Md5,
    /// SHA-1.
    Sha1,
}

impl HashKind {
    /// The word a manifest uses; `None` for any other.
    pub fn parse(word: &str) -> Option<HashKind> {
        match word {
            "crc32" => Some(HashKind::Crc32),
            "md5" => Some(HashKind::Md5),
            "sha1" => Some(HashKind::Sha1),
            _ => None,
        }
    }
}

/// The hashes of a file, the ones that were asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hashes {
    /// CRC-32.
    pub crc32: Option<String>,
    /// MD5.
    pub md5: Option<String>,
    /// SHA-1.
    pub sha1: Option<String>,
}

impl Hashes {
    fn has(&self, kind: HashKind) -> bool {
        match kind {
            HashKind::Crc32 => self.crc32.is_some(),
            HashKind::Md5 => self.md5.is_some(),
            HashKind::Sha1 => self.sha1.is_some(),
        }
    }

    /// Only the kinds in the list.
    fn only(&self, kinds: &[HashKind]) -> Hashes {
        let keep = |k: HashKind, v: &Option<String>| if kinds.contains(&k) { v.clone() } else { None };
        Hashes {
            crc32: keep(HashKind::Crc32, &self.crc32),
            md5: keep(HashKind::Md5, &self.md5),
            sha1: keep(HashKind::Sha1, &self.sha1),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Reads a file once and hashes it every way in the list.
pub fn hash_file(path: &Path, kinds: &[HashKind]) -> std::io::Result<Hashes> {
    let mut file = std::fs::File::open(path)?;
    let (mut crc, mut md5, mut sha1) = (crc32fast::Hasher::new(), Md5::new(), Sha1::new());
    let (want_crc, want_md5, want_sha1) =
        (kinds.contains(&HashKind::Crc32), kinds.contains(&HashKind::Md5), kinds.contains(&HashKind::Sha1));
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        if want_crc {
            crc.update(chunk);
        }
        if want_md5 {
            md5.update(chunk);
        }
        if want_sha1 {
            sha1.update(chunk);
        }
    }
    Ok(Hashes {
        crc32: want_crc.then(|| format!("{:08x}", crc.finalize())),
        md5: want_md5.then(|| hex(&md5.finalize())),
        sha1: want_sha1.then(|| hex(&sha1.finalize())),
    })
}

impl crate::Library {
    /// The hashes of a file, from what is kept when its size and time are still the same, else by reading it. A file
    /// that can't be read has none (`None`), which is not an error: the module is told what the host could.
    pub async fn file_hashes(
        &self,
        path: &Path,
        size: u64,
        mtime: i64,
        kinds: &[HashKind],
    ) -> Result<Option<Hashes>, Error> {
        if kinds.is_empty() {
            return Ok(None);
        }
        let key = path.to_string_lossy().into_owned();
        let size_i = i64::try_from(size).unwrap_or(i64::MAX);
        let kept: Option<Hashes> = {
            let key = key.clone();
            self.db
                .read(move |c| {
                    Ok::<_, Error>(
                        c.query_row(
                            "SELECT crc32, md5, sha1 FROM file_hashes WHERE path = ?1 AND size = ?2 AND mtime = ?3",
                            params![key, size_i, mtime],
                            |r| Ok(Hashes { crc32: r.get(0)?, md5: r.get(1)?, sha1: r.get(2)? }),
                        )
                        .optional()?,
                    )
                })
                .await?
        };
        if let Some(h) = &kept
            && kinds.iter().all(|k| h.has(*k))
        {
            return Ok(Some(h.only(kinds)));
        }
        // Everything kept and everything asked for, in one pass.
        let mut all: Vec<HashKind> = kinds.to_vec();
        for k in [HashKind::Crc32, HashKind::Md5, HashKind::Sha1] {
            if kept.as_ref().is_some_and(|h| h.has(k)) && !all.contains(&k) {
                all.push(k);
            }
        }
        let p = path.to_path_buf();
        let read = tokio::task::spawn_blocking(move || hash_file(&p, &all)).await;
        let Ok(Ok(h)) = read else { return Ok(None) };
        let stored = h.clone();
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO file_hashes (path, size, mtime, crc32, md5, sha1) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT (path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime,
                       crc32 = excluded.crc32, md5 = excluded.md5, sha1 = excluded.sha1",
                    params![key, size_i, mtime, stored.crc32, stored.md5, stored.sha1],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        Ok(Some(h.only(kinds)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_hashes_of_known_bytes_are_the_published_ones() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("abc.bin");
        std::fs::write(&p, b"abc").unwrap();
        let h = hash_file(&p, &[HashKind::Crc32, HashKind::Md5, HashKind::Sha1]).unwrap();
        assert_eq!(h.crc32.as_deref(), Some("352441c2"));
        assert_eq!(h.md5.as_deref(), Some("900150983cd24fb0d6963f7d28e17f72"));
        assert_eq!(h.sha1.as_deref(), Some("a9993e364706816aba3e25717850c26c9cd0d89d"));
        let one = hash_file(&p, &[HashKind::Md5]).unwrap();
        assert_eq!((one.crc32, one.sha1), (None, None));
    }
}
