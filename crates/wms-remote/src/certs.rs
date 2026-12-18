// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading certificates: loading a chain and its key, checking they belong together, and telling
//! the owner what the certificate says (names, who issued it, when it ends).

use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use rustls::{
    crypto::ring::sign::any_supported_type,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    sign::CertifiedKey,
};
use serde::Serialize;

/// A certificate or key could not be used. The message says why in plain words.
#[derive(Debug, thiserror::Error)]
pub enum CertError {
    /// A file could not be read.
    #[error("{path} can't be read: {why}")]
    Read {
        /// Which file.
        path: String,
        /// What went wrong.
        why: String,
    },
    /// A file is too big or not a plain file.
    #[error("{0} isn't a certificate or key file")]
    NotAFile(String),
    /// The certificate file holds no certificate.
    #[error("the certificate file holds no certificate")]
    NoCertificate,
    /// The key file holds no usable private key.
    #[error("the key file holds no private key this server can use")]
    NoKey,
    /// The key is not the certificate's.
    #[error("the certificate and key can't be used together: {0}")]
    Mismatch(String),
    /// The certificate itself is unreadable.
    #[error("the certificate can't be read: it is not a valid certificate")]
    Unreadable,
}

/// More than any certificate chain or key. Named as one, `/dev/zero` would never end.
pub const MAX_CERT_FILE: u64 = 1 << 20;

/// What a certificate says, for Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CertInfo {
    /// The names it is valid for.
    pub names: Vec<String>,
    /// Who issued it.
    pub issuer: String,
    /// When it ends, in seconds since 1970.
    #[serde(rename = "notAfter")]
    pub not_after: i64,
    /// Whole days left (negative once it has ended).
    #[serde(rename = "daysLeft")]
    pub days_left: i64,
    /// Its issuer and subject are the same.
    #[serde(rename = "selfSigned")]
    pub self_signed: bool,
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Reads a file that has to be small and plain.
pub(crate) fn read_small(path: &Path) -> Result<Vec<u8>, CertError> {
    let name = path.display().to_string();
    let md = std::fs::metadata(path).map_err(|e| CertError::Read { path: name.clone(), why: e.to_string() })?;
    if !md.is_file() || md.len() > MAX_CERT_FILE {
        return Err(CertError::NotAFile(name));
    }
    std::fs::read(path).map_err(|e| CertError::Read { path: name, why: e.to_string() })
}

/// Makes a certificate ready for handshakes from PEM text, refusing a key that isn't its own.
pub fn certified_key(cert_pem: &[u8], key_pem: &[u8]) -> Result<CertifiedKey, CertError> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(cert_pem).filter_map(Result::ok).collect();
    if chain.is_empty() {
        return Err(CertError::NoCertificate);
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|_| CertError::NoKey)?;
    let signer = any_supported_type(&key).map_err(|_| CertError::NoKey)?;
    let ck = CertifiedKey::new(chain, signer);
    ck.keys_match().map_err(|e| CertError::Mismatch(e.to_string()))?;
    info_of(&ck).ok_or(CertError::Unreadable)?;
    Ok(ck)
}

/// Loads a certificate and key from two files.
pub fn load_files(cert: &Path, key: &Path) -> Result<CertifiedKey, CertError> {
    let c = read_small(cert);
    let k = read_small(key);
    certified_key(&c?, &k?)
}

/// What the first certificate of a key says.
pub fn info_of(ck: &CertifiedKey) -> Option<CertInfo> {
    cert_info(ck.cert.first()?.as_ref())
}

/// What the first certificate in PEM text says.
pub fn info_pem(pem: &[u8]) -> Option<CertInfo> {
    cert_info(CertificateDer::pem_slice_iter(pem).find_map(Result::ok)?.as_ref())
}

// ------------------------------------------------------------------ a small reader of DER

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// The next element: its tag and its content.
    fn next(&mut self) -> Option<(u8, &'a [u8])> {
        let (&tag, rest) = self.0.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let (len, rest) = if first < 0x80 {
            (usize::from(first), rest)
        } else {
            let n = usize::from(first & 0x7f);
            if n == 0 || n > 4 || rest.len() < n {
                return None;
            }
            (rest[..n].iter().fold(0usize, |a, &b| (a << 8) | usize::from(b)), &rest[n..])
        };
        if rest.len() < len {
            return None;
        }
        self.0 = &rest[len..];
        Some((tag, &rest[..len]))
    }
}

const OID_CN: &[u8] = &[0x55, 0x04, 0x03];
const OID_ORG: &[u8] = &[0x55, 0x04, 0x0a];
const OID_SAN: &[u8] = &[0x55, 0x1d, 0x11];

/// The text of one attribute of a distinguished name.
fn name_attr(name: &[u8], oid: &[u8]) -> Option<String> {
    let mut sets = Reader(name);
    while let Some((_, set)) = sets.next() {
        let mut atvs = Reader(set);
        while let Some((_, atv)) = atvs.next() {
            let mut r = Reader(atv);
            let (_, id) = r.next()?;
            let (_, val) = r.next()?;
            if id == oid {
                return Some(String::from_utf8_lossy(val).into_owned());
            }
        }
    }
    None
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Reads a UTCTime or GeneralizedTime.
fn read_time(tag: u8, v: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(v).ok()?;
    let (year, rest) = match tag {
        0x17 => {
            let yy: i64 = s.get(0..2)?.parse().ok()?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, s.get(2..)?)
        }
        0x18 => (s.get(0..4)?.parse().ok()?, s.get(4..)?),
        _ => return None,
    };
    let part = |i: usize| -> Option<i64> { rest.get(i..i + 2)?.parse().ok() };
    let (mo, d, h, mi) = (part(0)?, part(2)?, part(4)?, part(6)?);
    let sec = part(8).unwrap_or(0);
    Some(days_from_civil(year, mo, d) * 86_400 + h * 3600 + mi * 60 + sec)
}

/// What a DER certificate says. `None` when it can't be read.
pub fn cert_info(der: &[u8]) -> Option<CertInfo> {
    let (_, cert) = Reader(der).next()?;
    let (_, tbs) = Reader(cert).next()?;
    let mut r = Reader(tbs);
    let (tag, _) = r.next()?;
    if tag == 0xa0 {
        r.next()?; // the version came first; now the serial number
    }
    r.next()?; // signature algorithm
    let (_, issuer) = r.next()?;
    let (_, validity) = r.next()?;
    let (_, subject) = r.next()?;
    r.next()?; // public key
    let mut v = Reader(validity);
    v.next()?;
    let (tag, after) = v.next()?;
    let not_after = read_time(tag, after)?;
    let mut names = Vec::new();
    while let Some((tag, ext)) = r.next() {
        if tag != 0xa3 {
            continue;
        }
        let (_, exts) = Reader(ext).next()?;
        let mut list = Reader(exts);
        while let Some((_, e)) = list.next() {
            let mut f = Reader(e);
            let Some((_, id)) = f.next() else { continue };
            if id != OID_SAN {
                continue;
            }
            let mut value = None;
            while let Some((t, body)) = f.next() {
                if t == 0x04 {
                    value = Some(body);
                }
            }
            let Some(value) = value else { continue };
            let (_, general) = Reader(value).next()?;
            let mut g = Reader(general);
            while let Some((t, body)) = g.next() {
                match (t, body.len()) {
                    (0x82, _) => names.push(String::from_utf8_lossy(body).into_owned()),
                    (0x87, 4) => names.push(std::net::Ipv4Addr::new(body[0], body[1], body[2], body[3]).to_string()),
                    (0x87, 16) => names.push(std::net::Ipv6Addr::from(<[u8; 16]>::try_from(body).ok()?).to_string()),
                    _ => {}
                }
            }
        }
    }
    if names.is_empty()
        && let Some(cn) = name_attr(subject, OID_CN)
        && !cn.is_empty()
    {
        names.push(cn);
    }
    let issuer_name =
        name_attr(issuer, OID_CN).filter(|s| !s.is_empty()).or_else(|| name_attr(issuer, OID_ORG)).unwrap_or_default();
    Some(CertInfo {
        names,
        issuer: issuer_name,
        not_after,
        days_left: (not_after - now_unix()).div_euclid(86_400),
        self_signed: issuer == subject,
    })
}
