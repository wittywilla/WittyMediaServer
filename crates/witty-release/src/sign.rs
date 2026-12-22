// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The signing key's file, and signing checksum lists with it. The signature itself is `wms_update::verify`'s, so that
//! what is made here is what the updater checks.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{SigningKey, VerifyingKey};
use wms_update::verify;

/// The first line of a key file.
const HEADER: &str =
    "WittyMediaServer release signing key. PRIVATE: never share or commit this file; keep a backup somewhere safe.\n";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    File { path: PathBuf, source: std::io::Error },
    #[error("There's no home folder to keep the key in. Name it with --key.")]
    NoHome,
    #[error("{0} already exists; a new key would make earlier installs refuse your updates.")]
    Exists(PathBuf),
    #[error("No signing key at {0} (make one with: witty-release keygen).")]
    Missing(PathBuf),
    #[error("{0} isn't a signing key.")]
    NotAKey(PathBuf),
    #[error("The system gave no random numbers: {0}")]
    Random(getrandom::Error),
    #[error("{0}: the list names {1}, which isn't part of {2}.")]
    Foreign(PathBuf, String, String),
    #[error("{path}: {source}")]
    Release { path: PathBuf, source: wms_update::Error },
}

fn file(path: &Path) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::File { path, source }
}

/// Where the key is: what was named, else `WMS_SIGNING_KEY`, else `~/.wms-signing/release.key`.
pub fn key_path(named: Option<PathBuf>) -> Result<PathBuf, Error> {
    let from_env = || std::env::var_os("WMS_SIGNING_KEY").filter(|v| !v.is_empty()).map(PathBuf::from);
    match named.or_else(from_env) {
        Some(path) => Ok(path),
        None => std::env::home_dir().map(|h| h.join(".wms-signing").join("release.key")).ok_or(Error::NoHome),
    }
}

/// The public key, as it is written in the server.
pub fn public_text(key: &SigningKey) -> String {
    STANDARD.encode(key.verifying_key().to_bytes())
}

/// Makes a new key in `path`, which must not be there, and returns its public half.
pub fn keygen(path: &Path) -> Result<String, Error> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(Error::Random)?;
    let key = SigningKey::from_bytes(&seed);
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        let mut build = std::fs::DirBuilder::new();
        build.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut build, 0o700);
        build.create(folder).map_err(file(folder))?;
    }
    let mut options = std::fs::OpenOptions::new();
    // Never replaces a key, not even one that appeared meanwhile.
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = match options.open(path) {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(Error::Exists(path.to_owned())),
        Err(e) => return Err(file(path)(e)),
    };
    out.write_all(format!("{HEADER}{}\n", STANDARD.encode(seed)).as_bytes()).map_err(file(path))?;
    Ok(public_text(&key))
}

/// Reads a key file: the header, if there, and the base64 of the seed.
pub fn load(path: &Path) -> Result<SigningKey, Error> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Error::Missing(path.to_owned())),
        Err(e) => return Err(file(path)(e)),
    };
    let not_a_key = || Error::NotAKey(path.to_owned());
    let last = text.strip_prefix(HEADER).unwrap_or(&text).split_whitespace().last().ok_or_else(not_a_key)?;
    let seed: [u8; 32] = STANDARD.decode(last).ok().and_then(|s| s.try_into().ok()).ok_or_else(not_a_key)?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Writes `<list>.sig`. With `expect`, a list naming anything but that release's files is refused: a signature is what
/// makes an update trusted, so whatever produced the list doesn't get to say what it covers.
pub fn sign_file(key: &SigningKey, list: &Path, expect: Option<&str>) -> Result<PathBuf, Error> {
    let bytes = std::fs::read(list).map_err(file(list))?;
    if let Some(expect) = expect {
        let sums = verify::parse_sums(&bytes).map_err(|source| Error::Release { path: list.to_owned(), source })?;
        let prefix = format!("{expect}-");
        if let Some(name) = sums.keys().find(|n| !n.starts_with(&prefix)) {
            return Err(Error::Foreign(list.to_owned(), name.clone(), expect.to_owned()));
        }
    }
    let out = signature_of(list);
    std::fs::write(&out, verify::sign(key, &bytes)).map_err(file(&out))?;
    Ok(out)
}

/// Checks `<list>.sig` against these keys.
pub fn verify_file(list: &Path, keys: &[VerifyingKey]) -> Result<(), Error> {
    let bytes = std::fs::read(list).map_err(file(list))?;
    let sig = signature_of(list);
    let signature = std::fs::read(&sig).map_err(file(&sig))?;
    verify::verify_sums(&bytes, &signature, keys).map_err(|source| Error::Release { path: list.to_owned(), source })
}

fn signature_of(list: &Path) -> PathBuf {
    let mut name = list.as_os_str().to_owned();
    name.push(".sig");
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn made(dir: &Path, name: &str) -> SigningKey {
        let path = dir.join(name).join("release.key");
        let public = keygen(&path).expect("a key");
        let key = load(&path).expect("read back");
        assert_eq!(public_text(&key), public);
        key
    }

    #[test]
    fn a_signed_list_verifies_and_a_wrong_key_or_changed_file_does_not() {
        let dir = tempfile::tempdir().expect("folder");
        let (key, other) = (made(dir.path(), "a"), made(dir.path(), "b"));
        let list = dir.path().join("sums.txt");
        let text = format!("{SUM}  wittymediaserver-1.0.0-linux-amd64.tar.gz\n");
        std::fs::write(&list, &text).expect("write");
        let sig = sign_file(&key, &list, Some("wittymediaserver-1.0.0")).expect("signed");
        assert_eq!(sig, dir.path().join("sums.txt.sig"));
        verify_file(&list, &[key.verifying_key()]).expect("good");
        assert!(verify_file(&list, &[other.verifying_key()]).is_err());
        std::fs::write(&list, text.replace('0', "1")).expect("change");
        assert!(verify_file(&list, &[key.verifying_key()]).is_err());
    }

    #[test]
    fn a_list_for_another_release_is_not_signed() {
        let dir = tempfile::tempdir().expect("folder");
        let key = made(dir.path(), "a");
        let list = dir.path().join("sums.txt");
        let good = format!("{SUM}  wittymediaserver-1.0.0-linux-amd64.tar.gz\n");
        for bad in [
            format!("{SUM}  wittymediaserver-9.9.9-linux-amd64.tar.gz\n"),
            format!("{good}{SUM}  wittymediaserver-9.9.9-linux-amd64.tar.gz\n"),
            format!("{SUM}  wittymediaserver-1.0.01-linux-amd64.tar.gz\n"),
            format!("{SUM}  wittydvd-1.0.0-linux-amd64.tar.gz\n"),
            String::new(),
        ] {
            std::fs::write(&list, &bad).expect("write");
            assert!(sign_file(&key, &list, Some("wittymediaserver-1.0.0")).is_err(), "{bad}");
            assert!(!dir.path().join("sums.txt.sig").exists());
        }
    }

    #[test]
    fn a_key_is_never_replaced_and_is_the_owners_alone() {
        let dir = tempfile::tempdir().expect("folder");
        made(dir.path(), "a");
        let path = dir.path().join("a/release.key");
        assert!(matches!(keygen(&path), Err(Error::Exists(_))));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).expect("there").permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(&path, "nonsense").expect("write");
        assert!(matches!(load(&path), Err(Error::NotAKey(_))));
        assert!(matches!(load(&dir.path().join("none")), Err(Error::Missing(_))));
    }

    /// RFC 8032's first test: the key file holds the seed, so keys made before still sign the same way. The second
    /// form is a file with the seed alone, as a CI secret may hold it.
    #[test]
    fn the_key_and_signature_format_is_unchanged() {
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("release.key");
        let seed = "nWGxne/9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A=";
        for text in [format!("{HEADER}{seed}\n"), format!("{seed}\n")] {
            std::fs::write(&path, text).expect("write");
            let key = load(&path).expect("a key");
            assert_eq!(public_text(&key), "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=");
            let signature = verify::sign(&key, b"");
            assert_eq!(
                std::str::from_utf8(&signature).expect("text"),
                "5VZDAMNgrHKQhuLMgG6CioSHfx645dl02HPgZSJJAVVfuIIVkKM7rMYeOXAc+bRr0lv18FlbviRlUUFDjnoQCw==\n"
            );
        }
    }
}
