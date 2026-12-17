// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Release checks: a checksum list signed with Ed25519, and files that match it.
//!
//! Nothing is installed unless the release's checksum list carries a valid signature from a key built into this
//! program, and each downloaded file matches its line in that list.

use std::{collections::HashMap, io::Read, path::Path};

use base64::{Engine, engine::general_purpose::STANDARD};
use data_encoding::HEXLOWER;
use ed25519_dalek::{Signature, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::Error;

/// The public half of the key that signs releases of the server (base64, 32 bytes). The private half stays with the
/// project owner, outside the repository.
const RELEASE_KEY: &str = "VsPm/CW2lhxXrMSbWZJYwAGtT420DWVEbTB3ub47CHE=";

/// The public half of a key that signs modules' releases and can't sign a server. If it leaks, it still can't.
const MODULE_KEY: &str = "oITeMfo/k0yM4l5saoL1ypTfXxdacZTfa0kg5PNmf6s=";

/// Decodes a base64 public key.
pub fn public_key(text: &str) -> Option<VerifyingKey> {
    let bytes = STANDARD.decode(text.trim()).ok()?;
    VerifyingKey::from_bytes(&bytes.try_into().ok()?).ok()
}

/// The keys a release of the server must be signed with. To rotate, add the new key a release before signing with it.
pub fn trusted_keys() -> Vec<VerifyingKey> {
    public_key(RELEASE_KEY).into_iter().collect()
}

/// The keys a module's release may be signed with: the module key, and the release key for what it signed before.
pub fn module_keys() -> Vec<VerifyingKey> {
    public_key(MODULE_KEY).into_iter().chain(trusted_keys()).collect()
}

/// Checks `sig` (the `.sig` file: base64 of an Ed25519 signature) against the exact bytes of the checksum list.
pub fn verify_sums(sums: &[u8], sig: &[u8], keys: &[VerifyingKey]) -> Result<(), Error> {
    let text = std::str::from_utf8(sig).map_err(|_| Error::BadSignature)?;
    let raw = STANDARD.decode(text.trim()).map_err(|_| Error::BadSignature)?;
    let signature = Signature::from_slice(&raw).map_err(|_| Error::BadSignature)?;
    if keys.iter().any(|key| key.verify(sums, &signature).is_ok()) { Ok(()) } else { Err(Error::BadSignature) }
}

/// The `.sig` file contents for a checksum list. The release tooling and the tests sign with it.
pub fn sign(key: &SigningKey, sums: &[u8]) -> Vec<u8> {
    use ed25519_dalek::Signer;
    format!("{}\n", STANDARD.encode(key.sign(sums).to_bytes())).into_bytes()
}

/// Reads a `sha256sum` list (`<hex>  <name>` or `<hex> *<name>`) into name to lowercase hex digest.
pub fn parse_sums(list: &[u8]) -> Result<HashMap<String, String>, Error> {
    let text = std::str::from_utf8(list).map_err(|_| Error::say("The checksum list can't be read."))?;
    let mut out = HashMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let bad = || Error::Unreadable(format!("The checksum list has a line that can't be read: {line}"));
        let (sum, name) = line.split_once(' ').ok_or_else(bad)?;
        let name = name.trim().trim_start_matches('*');
        if sum.len() != 64 || HEXLOWER.decode(sum.to_ascii_lowercase().as_bytes()).is_err() || name.is_empty() {
            return Err(bad());
        }
        out.insert(name.to_owned(), sum.to_ascii_lowercase());
    }
    if out.is_empty() {
        return Err(Error::say("The checksum list is empty."));
    }
    Ok(out)
}

/// The lowercase hex SHA-256 of a file, read in pieces.
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(HEXLOWER.encode(&hash.finalize()))
}

/// The lowercase hex SHA-256 of some bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    HEXLOWER.encode(&Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn throwaway() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    #[test]
    fn a_signed_list_checks_and_a_changed_one_does_not() {
        let key = throwaway();
        let sums = b"abc";
        let sig = sign(&key, sums);
        assert!(verify_sums(sums, &sig, &[key.verifying_key()]).is_ok());
        assert!(matches!(verify_sums(b"abd", &sig, &[key.verifying_key()]), Err(Error::BadSignature)));
        let other = SigningKey::from_bytes(&[8u8; 32]);
        assert!(matches!(verify_sums(sums, &sig, &[other.verifying_key()]), Err(Error::BadSignature)));
        assert!(matches!(verify_sums(sums, b"not base64!", &[key.verifying_key()]), Err(Error::BadSignature)));
        assert!(matches!(verify_sums(sums, b"AAAA", &[key.verifying_key()]), Err(Error::BadSignature)));
        assert!(matches!(verify_sums(sums, &sig, &[]), Err(Error::BadSignature)));
    }

    #[test]
    fn the_built_in_keys_are_real_keys() {
        assert_eq!(trusted_keys().len(), 1);
        assert_eq!(module_keys().len(), 2);
    }

    #[test]
    fn a_checksum_list_is_read_with_both_spellings() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let list = format!("# a comment\n{a}  one.tar.gz\n\n{b} *two.zip\n");
        let sums = parse_sums(list.as_bytes()).expect("list");
        assert_eq!(sums["one.tar.gz"], a);
        assert_eq!(sums["two.zip"], "b".repeat(64));
        for bad in ["", "# only a comment\n", "zz  x\n", &format!("{a}\n"), &format!("{}  x\n", "a".repeat(63))] {
            assert!(parse_sums(bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn hashes_match_the_known_one() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let dir = tempfile::tempdir().expect("folder");
        let file = dir.path().join("f");
        std::fs::write(&file, b"abc").expect("write");
        assert_eq!(file_sha256(&file).expect("hash"), sha256_hex(b"abc"));
    }
}
