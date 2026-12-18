// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Something a look-alike can't copy: a random ID, which only names the server, and an Ed25519 key, which proves it.
//!
//! An app pins the public key the first time it connects and has the server sign a fresh challenge before it sends a
//! token again, so another machine answering at the same address, or announcing the same name, is noticed.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

const ID_KEY: &str = "serverId";
const SEED_KEY: &str = "serverKey";
/// The signed text starts with this, so a signature can't be taken for anything but an answer to this question.
const DOMAIN: &str = "WittyMediaServer identity v1\n";

/// What can go wrong with the identity.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The ID or key couldn't be made or kept.
    #[error("The server's identity couldn't be saved: {0}")]
    Save(#[from] std::io::Error),
    /// A challenge isn't acceptable.
    #[error("The challenge must be base64 of 16 to 64 random bytes")]
    Nonce,
}

/// Where the identity is kept. The server's settings in the database, so that a backup carries it, or a [`FileStore`].
pub trait Store {
    /// The value kept under `key`, if any.
    fn get(&self, key: &str) -> Option<String>;
    /// Keeps `value` under `key`.
    fn set(&self, key: &str, value: &str) -> std::io::Result<()>;
}

/// An identity kept in a file of its own in the data folder, readable by the server's account only.
#[derive(Debug)]
pub struct FileStore {
    path: PathBuf,
    values: Mutex<BTreeMap<String, String>>,
}

impl FileStore {
    /// The file `identity.json` in `data_dir`.
    pub fn in_folder(data_dir: &Path) -> FileStore {
        let path = data_dir.join("identity.json");
        let values =
            std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        FileStore { path, values: Mutex::new(values) }
    }
}

impl Store for FileStore {
    fn get(&self, key: &str) -> Option<String> {
        self.values.lock().ok()?.get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> std::io::Result<()> {
        let mut values = self.values.lock().map_err(|_| std::io::Error::other("the identity is in use"))?;
        values.insert(key.to_owned(), value.to_owned());
        let text = serde_json::to_vec_pretty(&*values).map_err(std::io::Error::other)?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_private(&self.path, &text)
    }
}

/// Writes a file that only the server's own account can read.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}

/// This server's ID and key.
pub struct Identity {
    id: String,
    key: SigningKey,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The key never goes into a log.
        f.debug_struct("Identity").field("id", &self.id).field("fingerprint", &self.fingerprint()).finish()
    }
}

impl Identity {
    /// Reads the identity, making one the first time.
    pub fn load(store: &dyn Store) -> Result<Identity, Error> {
        let id = store.get(ID_KEY).filter(|id| !id.is_empty());
        let seed = store
            .get(SEED_KEY)
            .and_then(|text| STANDARD.decode(text).ok())
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok());
        let (id, seed) = match (id, seed) {
            (Some(id), Some(seed)) => (id, seed),
            _ => {
                let id = crate::random_hex(16)?;
                let mut seed = [0u8; 32];
                getrandom::fill(&mut seed).map_err(|e| std::io::Error::other(e.to_string()))?;
                // The key first: an ID with no key would be a half-made identity.
                store.set(SEED_KEY, &STANDARD.encode(seed))?;
                store.set(ID_KEY, &id)?;
                (id, seed)
            }
        };
        Ok(Identity { id, key: SigningKey::from_bytes(&seed) })
    }

    /// The server's ID.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The key to pin, in base64.
    pub fn public_key(&self) -> String {
        STANDARD.encode(self.key.verifying_key().to_bytes())
    }

    /// A short form of the key, for people to compare by eye: `ABCD-EF01-2345`.
    pub fn fingerprint(&self) -> String {
        let sum = Sha256::digest(self.key.verifying_key().to_bytes());
        let h = crate::hex(&sum[..6]).to_uppercase();
        format!("{}-{}-{}", &h[..4], &h[4..8], &h[8..])
    }

    /// Answers a challenge. The nonce is signed as the text it was sent as.
    pub fn sign(&self, nonce: &str) -> String {
        STANDARD.encode(self.key.sign(&message(&self.id, nonce)).to_bytes())
    }
}

/// Whether a challenge is acceptable: base64 of 16 to 64 bytes.
pub fn check_nonce(nonce: &str) -> Result<(), Error> {
    match STANDARD.decode(nonce) {
        Ok(bytes) if (16..=64).contains(&bytes.len()) => Ok(()),
        _ => Err(Error::Nonce),
    }
}

fn message(id: &str, nonce: &str) -> Vec<u8> {
    format!("{DOMAIN}{id}\n{nonce}").into_bytes()
}

/// What a client does with the answer: whether `signature` is `public_key`'s signature of this challenge.
pub fn verify(public_key: &str, id: &str, nonce: &str, signature: &str) -> bool {
    let Some(key) = STANDARD
        .decode(public_key)
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b).ok())
        .and_then(|b| VerifyingKey::from_bytes(&b).ok())
    else {
        return false;
    };
    let Some(signature) =
        STANDARD.decode(signature).ok().and_then(|b| <[u8; 64]>::try_from(b).ok()).map(|b| Signature::from_bytes(&b))
    else {
        return false;
    };
    key.verify(&message(id, nonce), &signature).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_keeps_the_identity() {
        let dir = tempfile::tempdir().unwrap();
        let first = Identity::load(&FileStore::in_folder(dir.path())).unwrap();
        assert_eq!(first.id().len(), 32);
        let again = Identity::load(&FileStore::in_folder(dir.path())).unwrap();
        assert_eq!(first.id(), again.id());
        assert_eq!(first.public_key(), again.public_key());
        let fingerprint = first.fingerprint();
        assert_eq!(fingerprint.len(), 14);
        assert_eq!(fingerprint, again.fingerprint());
        // A half-made identity (an ID with no key) is made again whole.
        std::fs::write(dir.path().join("identity.json"), r#"{"serverId":"abc"}"#).unwrap();
        let third = Identity::load(&FileStore::in_folder(dir.path())).unwrap();
        assert_ne!(third.id(), "abc");
    }

    #[cfg(unix)]
    #[test]
    fn the_key_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        Identity::load(&FileStore::in_folder(dir.path())).unwrap();
        let mode = std::fs::metadata(dir.path().join("identity.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn sign_and_verify() {
        let dir = tempfile::tempdir().unwrap();
        let me = Identity::load(&FileStore::in_folder(dir.path())).unwrap();
        let nonce = STANDARD.encode([7u8; 24]);
        let signature = me.sign(&nonce);
        assert!(verify(&me.public_key(), me.id(), &nonce, &signature));
        assert!(!verify(&me.public_key(), me.id(), &STANDARD.encode([8u8; 24]), &signature), "another challenge");
        assert!(!verify(&me.public_key(), "someone-else", &nonce, &signature), "another server's id");
        let elsewhere = tempfile::tempdir().unwrap();
        let other = Identity::load(&FileStore::in_folder(elsewhere.path())).unwrap();
        assert!(!verify(&other.public_key(), me.id(), &nonce, &signature), "another key");
        assert!(!verify("not base64!", me.id(), &nonce, &signature));
        assert!(!verify(&me.public_key(), me.id(), &nonce, "short"));
    }

    #[test]
    fn check_nonce_limits() {
        for (len, ok) in [(15, false), (16, true), (64, true), (65, false), (0, false)] {
            assert_eq!(check_nonce(&STANDARD.encode(vec![1u8; len])).is_ok(), ok, "{len} bytes");
        }
        assert!(check_nonce("!!!").is_err());
    }
}
