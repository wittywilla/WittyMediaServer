// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Protecting a backup with a password.
//!
//! A protected archive is an ordinary ZIP holding a manifest, a short README and one file, `payload.wmsenc`: the whole
//! inner archive, sealed with ChaCha20-Poly1305 in 1 MiB chunks. Each chunk's nonce holds its number and whether it is
//! the last, so chunks can't be reordered, dropped or cut off, and every chunk is tied to the header, so its numbers
//! can't be changed afterwards. The key comes from the password through Argon2id. ZIP's own passwords aren't used: the
//! old kind can be broken in minutes, and the newer kinds don't cover file names or work everywhere.

use std::io::{Read, Write};

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::Aead, aead::Payload};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{Error, PAYLOAD_NAME, refused};

/// The shortest password accepted.
pub const MIN_PASSWORD: usize = 8;

const CHUNK: usize = 1 << 20;
const NONCE_LEN: usize = 12;
const PREFIX_LEN: usize = 7;
const TAG_LEN: usize = 16;
/// What a new key costs: enough to hurt guessing, and possible on a small box.
const KDF_TIME: u32 = 3;
const KDF_MEMORY_KIB: u32 = 64 << 10;
const KDF_THREADS: u8 = 2;
/// The most an archive may ask for: its numbers are read before anything is proven.
const KDF_MAX_TIME: u32 = 10;
const KDF_MAX_MEMORY_KIB: u32 = 128 << 10;
const KDF_MAX_THREADS: u8 = 8;
const ALG: &str = "ChaCha20-Poly1305";
const KDF: &str = "argon2id";

/// How a payload is protected. It isn't secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CryptHeader {
    /// The cipher.
    pub alg: String,
    /// How the key comes from the password.
    pub kdf: String,
    /// Passes of the key derivation.
    pub time: u32,
    /// Memory of the key derivation, in KiB.
    #[serde(rename = "memoryKiB")]
    pub memory_kib: u32,
    /// Threads of the key derivation.
    pub threads: u8,
    /// The salt, in base 64.
    pub salt: String,
    /// The start of every chunk's nonce, in base 64.
    #[serde(rename = "noncePrefix")]
    pub nonce_prefix: String,
    /// Bytes in a chunk.
    pub chunk: usize,
}

/// What a password turned into, for use later without keeping the password. A schedule keeps one. It opens archives
/// made with it, so it's a secret like any other.
#[derive(Clone)]
pub struct Key {
    secret: Zeroizing<Vec<u8>>,
    salt: Vec<u8>,
    time: u32,
    memory_kib: u32,
    threads: u8,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key([hidden])")
    }
}

#[derive(Serialize, Deserialize)]
struct KeyText {
    secret: String,
    salt: String,
    time: u32,
    #[serde(rename = "memoryKiB")]
    memory_kib: u32,
    threads: u8,
}

fn random(bytes: usize) -> Result<Vec<u8>, Error> {
    let mut out = vec![0; bytes];
    getrandom::fill(&mut out).map_err(|e| Error::Failed(format!("the system gave no random numbers: {e}")))?;
    Ok(out)
}

fn derive(password: &str, salt: &[u8], time: u32, memory_kib: u32, threads: u8) -> Result<Zeroizing<Vec<u8>>, Error> {
    let params = Params::new(memory_kib, time, u32::from(threads), Some(32))
        .map_err(|e| Error::Failed(format!("the key can't be made: {e}")))?;
    let mut out = Zeroizing::new(vec![0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| Error::Failed(format!("the key can't be made: {e}")))?;
    Ok(out)
}

impl Key {
    /// Makes a key from a password with a new salt.
    pub fn derive(password: &str) -> Result<Key, Error> {
        if password.chars().count() < MIN_PASSWORD {
            return Err(Error::Failed(format!("Use a password of at least {MIN_PASSWORD} characters.")));
        }
        let salt = random(16)?;
        let secret = derive(password, &salt, KDF_TIME, KDF_MEMORY_KIB, KDF_THREADS)?;
        Ok(Key { secret, salt, time: KDF_TIME, memory_kib: KDF_MEMORY_KIB, threads: KDF_THREADS })
    }

    /// The key as text, to keep as a setting. It is a secret.
    pub fn to_text(&self) -> String {
        let text = KeyText {
            secret: STANDARD.encode(&*self.secret),
            salt: STANDARD.encode(&self.salt),
            time: self.time,
            memory_kib: self.memory_kib,
            threads: self.threads,
        };
        serde_json::to_string(&text).unwrap_or_default()
    }

    /// A key from the text [`Key::to_text`] made. `None` if it isn't one.
    pub fn from_text(text: &str) -> Option<Key> {
        let text: KeyText = serde_json::from_str(text).ok()?;
        let secret = Zeroizing::new(STANDARD.decode(&text.secret).ok()?);
        (secret.len() == 32).then_some(Key {
            secret,
            salt: STANDARD.decode(&text.salt).ok()?,
            time: text.time,
            memory_kib: text.memory_kib,
            threads: text.threads,
        })
    }

    /// A header for one archive made with this key: the key's own numbers, and a new nonce.
    pub(crate) fn header(&self) -> Result<CryptHeader, Error> {
        Ok(CryptHeader {
            alg: ALG.into(),
            kdf: KDF.into(),
            time: self.time,
            memory_kib: self.memory_kib,
            threads: self.threads,
            salt: STANDARD.encode(&self.salt),
            nonce_prefix: STANDARD.encode(random(PREFIX_LEN)?),
            chunk: CHUNK,
        })
    }
}

impl CryptHeader {
    /// Refuses a header that asks for something odd, before any work is done.
    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.alg != ALG || self.kdf != KDF || self.chunk != CHUNK {
            return Err(refused(PAYLOAD_NAME, "it's protected in a way this version doesn't know"));
        }
        if self.time < 1
            || self.time > KDF_MAX_TIME
            || self.memory_kib < 8 << 10
            || self.memory_kib > KDF_MAX_MEMORY_KIB
            || self.threads < 1
            || self.threads > KDF_MAX_THREADS
        {
            return Err(refused(PAYLOAD_NAME, "it asks for an unreasonable amount of work to open"));
        }
        match STANDARD.decode(&self.salt) {
            Ok(salt) if (8..=64).contains(&salt.len()) => {}
            _ => return Err(refused(PAYLOAD_NAME, "its salt can't be read")),
        }
        match STANDARD.decode(&self.nonce_prefix) {
            Ok(prefix) if prefix.len() == PREFIX_LEN => {}
            _ => return Err(refused(PAYLOAD_NAME, "its nonce can't be read")),
        }
        Ok(())
    }

    /// Works the key out from a password and a checked header.
    pub(crate) fn key_for(&self, password: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
        let salt = STANDARD.decode(&self.salt).map_err(|_| refused(PAYLOAD_NAME, "its salt can't be read"))?;
        derive(password, &salt, self.time, self.memory_kib, self.threads)
    }

    /// Ties every chunk to this header, so its numbers can't be changed afterwards.
    fn aad(&self) -> Vec<u8> {
        let json = serde_json::to_vec(self).unwrap_or_default();
        Sha256::digest(json).to_vec()
    }

    fn prefix(&self) -> Result<Vec<u8>, Error> {
        STANDARD.decode(&self.nonce_prefix).map_err(|_| refused(PAYLOAD_NAME, "its nonce can't be read"))
    }
}

fn cipher(key: &[u8]) -> Result<ChaCha20Poly1305, Error> {
    ChaCha20Poly1305::new_from_slice(key).map_err(|_| Error::Failed("the key isn't the right size".into()))
}

fn nonce(prefix: &[u8], n: u32, last: bool) -> [u8; NONCE_LEN] {
    let mut out = [0; NONCE_LEN];
    out[..PREFIX_LEN].copy_from_slice(prefix);
    out[PREFIX_LEN..PREFIX_LEN + 4].copy_from_slice(&n.to_be_bytes());
    out[NONCE_LEN - 1] = u8::from(last);
    out
}

/// Encrypts as it's written. [`SealWriter::finish`] writes the last chunk, which is what marks the end, so a payload
/// cut short can't pass for a whole one.
pub(crate) struct SealWriter<W: Write> {
    out: W,
    cipher: ChaCha20Poly1305,
    prefix: Vec<u8>,
    aad: Vec<u8>,
    buf: Vec<u8>,
    n: u32,
}

impl<W: Write> SealWriter<W> {
    pub(crate) fn new(out: W, header: &CryptHeader, key: &Key) -> Result<Self, Error> {
        Ok(SealWriter {
            out,
            cipher: cipher(&key.secret)?,
            prefix: header.prefix()?,
            aad: header.aad(),
            buf: Vec::with_capacity(CHUNK),
            n: 0,
        })
    }

    fn flush(&mut self, last: bool) -> Result<(), Error> {
        if self.n == u32::MAX {
            return Err(Error::Failed("the archive is too large to protect".into()));
        }
        let nonce = nonce(&self.prefix, self.n, last);
        let sealed = self
            .cipher
            .encrypt((&nonce).into(), Payload { msg: &self.buf, aad: &self.aad })
            .map_err(|_| Error::Failed("sealing the backup failed".into()))?;
        self.buf.clear();
        self.n += 1;
        self.out.write_all(&(sealed.len() as u32).to_be_bytes())?;
        self.out.write_all(&sealed)?;
        Ok(())
    }

    /// Writes the last chunk and hands back what was written to.
    pub(crate) fn finish(mut self) -> Result<W, Error> {
        self.flush(true)?;
        Ok(self.out)
    }
}

impl<W: Write> Write for SealWriter<W> {
    fn write(&mut self, mut p: &[u8]) -> std::io::Result<usize> {
        let total = p.len();
        while !p.is_empty() {
            if self.buf.len() == CHUNK {
                self.flush(false).map_err(std::io::Error::other)?;
            }
            let n = (CHUNK - self.buf.len()).min(p.len());
            self.buf.extend_from_slice(&p[..n]);
            p = &p[n..];
        }
        Ok(total)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Decrypts `input` into `out`, at most `limit` bytes. It stops at the first chunk that doesn't prove itself: a wrong
/// password, or anything changed, dropped or cut off. `tick` is told how many bytes of the sealed payload were read.
pub(crate) fn open_payload(
    out: &mut impl Write,
    input: &mut impl Read,
    header: &CryptHeader,
    password: &str,
    limit: u64,
    mut tick: impl FnMut(u64) -> Result<(), Error>,
) -> Result<(), Error> {
    let key = header.key_for(password)?;
    let cipher = cipher(&key)?;
    let prefix = header.prefix()?;
    let aad = header.aad();
    let short = || refused(PAYLOAD_NAME, "it ends too soon, so part of it is missing");
    let mut buf = vec![0; CHUNK + TAG_LEN];
    let (mut n, mut total) = (0u32, 0u64);
    loop {
        let mut size = [0; 4];
        input.read_exact(&mut size).map_err(|_| short())?;
        let len = u32::from_be_bytes(size) as usize;
        if !(TAG_LEN..=CHUNK + TAG_LEN).contains(&len) {
            return Err(refused(PAYLOAD_NAME, "a part of it has an impossible size"));
        }
        input.read_exact(&mut buf[..len]).map_err(|_| short())?;
        // Which of the two it is depends on what follows, and the seal says which.
        let try_open = |last: bool| {
            let nonce = nonce(&prefix, n, last);
            cipher.decrypt((&nonce).into(), Payload { msg: &buf[..len], aad: &aad }).ok()
        };
        let (plain, last) = match try_open(false) {
            Some(plain) => (plain, false),
            None => match try_open(true) {
                Some(plain) => (plain, true),
                None if n == 0 => return Err(Error::WrongPassword),
                None => return Err(refused(PAYLOAD_NAME, "part of it has been changed, or is damaged")),
            },
        };
        total += plain.len() as u64;
        if total > limit {
            return Err(refused(PAYLOAD_NAME, "it's larger than a backup may be"));
        }
        out.write_all(&plain)?;
        tick(len as u64 + 4)?;
        n += 1;
        if last {
            let mut extra = [0; 1];
            if input.read(&mut extra)? != 0 {
                return Err(refused(PAYLOAD_NAME, "there's something after its end"));
            }
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sealed(data: &[u8], key: &Key) -> (CryptHeader, Vec<u8>) {
        let header = key.header().expect("header");
        let mut seal = SealWriter::new(Vec::new(), &header, key).expect("seal");
        seal.write_all(data).expect("write");
        (header, seal.finish().expect("finish"))
    }

    fn open(header: &CryptHeader, bytes: &[u8], password: &str) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        open_payload(&mut out, &mut &bytes[..], header, password, 1 << 30, |_| Ok(())).map(|()| out)
    }

    #[test]
    fn a_sealed_payload_opens_only_with_the_password() {
        let key = Key::derive("correct horse").expect("key");
        let data: Vec<u8> = (0..(CHUNK * 2 + 5)).map(|i| (i % 251) as u8).collect();
        let (header, bytes) = sealed(&data, &key);
        assert!(!bytes.windows(64).any(|w| data[..64] == *w), "the plain text is not in it");
        assert_eq!(open(&header, &bytes, "correct horse").expect("opens"), data);
        assert!(matches!(open(&header, &bytes, "wrong password"), Err(Error::WrongPassword)));
        // An empty payload still has its last chunk.
        let (header, bytes) = sealed(b"", &key);
        assert_eq!(open(&header, &bytes, "correct horse").expect("opens"), b"");
    }

    #[test]
    fn a_payload_that_was_changed_cut_or_extended_is_refused() {
        let key = Key::derive("correct horse").expect("key");
        let data = vec![7u8; CHUNK + 100];
        let (header, bytes) = sealed(&data, &key);
        let mut flipped = bytes.clone();
        let at = bytes.len() - 30;
        flipped[at] ^= 1;
        assert!(matches!(open(&header, &flipped, "correct horse"), Err(Error::Refused { .. })));
        // Cut after the first whole chunk: the last-chunk mark is missing.
        let first = 4 + u32::from_be_bytes(bytes[..4].try_into().expect("size")) as usize;
        assert!(matches!(open(&header, &bytes[..first], "correct horse"), Err(Error::Refused { .. })));
        assert!(matches!(open(&header, &bytes[..bytes.len() - 1], "correct horse"), Err(Error::Refused { .. })));
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(matches!(open(&header, &longer, "correct horse"), Err(Error::Refused { .. })));
        // The header's numbers are part of what each chunk proves.
        let mut other = header.clone();
        other.nonce_prefix = STANDARD.encode([9u8; PREFIX_LEN]);
        assert!(open(&other, &bytes, "correct horse").is_err());
        // The limit stops what is larger than a backup may be.
        let mut out = Vec::new();
        let limit = open_payload(&mut out, &mut &bytes[..], &header, "correct horse", 10, |_| Ok(()));
        assert!(matches!(limit, Err(Error::Refused { .. })));
    }

    #[test]
    fn a_header_that_asks_for_too_much_is_refused_before_any_work() {
        let key = Key::derive("correct horse").expect("key");
        let mut header = key.header().expect("header");
        assert!(header.check().is_ok());
        header.memory_kib = 4 << 20;
        assert!(header.check().is_err());
        header.memory_kib = KDF_MEMORY_KIB;
        header.alg = "AES-256-GCM".into();
        assert!(header.check().is_err());
    }

    #[test]
    fn a_key_survives_being_kept_and_never_prints() {
        let key = Key::derive("correct horse").expect("key");
        assert_eq!(format!("{key:?}"), "Key([hidden])");
        let again = Key::from_text(&key.to_text()).expect("read back");
        assert_eq!(*again.secret, *key.secret);
        assert!(Key::from_text("nonsense").is_none());
        assert!(Key::derive("short").is_err());
    }
}
