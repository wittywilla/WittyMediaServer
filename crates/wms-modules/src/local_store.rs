// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module store that is a folder on this computer: `catalog.json`, its signature `catalog.json.sig`, and the
//! packages, which the catalogue names by paths inside the folder or by addresses ending in their file names. For a computer that can't reach a store on the network,
//! and for trying modules before they're published.
//!
//! Only whoever starts the server names the folder, in its settings file or on its command line, never anyone through
//! the web API. Nothing else is different: the catalogue has to be signed with the key given (this project's own when
//! none is), every package has to be the size and digest the catalogue says, and installing asks what it always asks.

use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use rusqlite::params;
use sha2::{Digest, Sha256};
use witty_hostkit::catalog;

use crate::{
    Error, Modules,
    fetch::Reach,
    manage::blocking,
    stores::{OFFICIAL_KEY, Store},
};

/// The id of the store that is a folder.
pub const LOCAL: &str = "local";
const LOCAL_NAME: &str = "Modules from a folder";
/// The catalogue's name in the folder.
const CATALOG: &str = "catalog.json";

/// The folder, as whoever starts the server names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalStore {
    /// The folder with `catalog.json` in it.
    pub folder: PathBuf,
    /// The key the catalogue has to be signed with. This project's own when none is given.
    pub key: Option<String>,
}

/// A file of the folder, which has to be there and be no more than `most` bytes.
fn read(path: &Path, most: usize) -> Result<Vec<u8>, Error> {
    let file = open(path)?;
    let mut bytes = Vec::new();
    file.take(most as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > most {
        return Err(Error::Package(format!("{} is larger than it may be", path.display())));
    }
    Ok(bytes)
}

/// An ordinary file: never a pipe or a device, which would never end.
fn open(path: &Path) -> Result<File, Error> {
    if !path.metadata().is_ok_and(|m| m.is_file()) {
        return Err(Error::Network(format!("there's nothing at {}", path.display())));
    }
    Ok(File::open(path)?)
}

/// Copies a package to `to`, which has to be `size` bytes with that digest.
fn copy(from: &Path, (size, sha256): (u64, &str), to: &Path) -> Result<(), Error> {
    let other = || Error::Package("what arrived isn't the file the store's catalogue describes".into());
    let mut from = open(from)?.take(size.saturating_add(1));
    let mut file = File::create(to)?;
    let (mut hash, mut done, mut piece) = (Sha256::new(), 0u64, vec![0; 64 << 10]);
    loop {
        let n = from.read(&mut piece)?;
        let Some(read) = piece.get(..n).filter(|read| !read.is_empty()) else { break };
        hash.update(read);
        file.write_all(read)?;
        done += n as u64;
    }
    file.flush()?;
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if done != size || !got.eq_ignore_ascii_case(sha256) {
        return Err(other());
    }
    Ok(())
}

/// Where a name in `folder` really is, with every link followed. One that leads out of the folder is refused.
fn within(folder: &Path, name: &str) -> Result<PathBuf, Error> {
    let file = folder.join(name);
    let nothing = |_| Error::Network(format!("there's nothing at {}", file.display()));
    let real = file.canonicalize().map_err(nothing)?;
    if !real.starts_with(folder.canonicalize().map_err(nothing)?) {
        return Err(Error::Package(format!("{name} leads out of the store's folder")));
    }
    Ok(real)
}

/// The file in `folder` that a catalogue means: by a path inside the folder, or, for an address (as `witty catalog add`
/// writes them), by the same name in the folder, when there is one. `None` is an `https` address of something the folder
/// hasn't got. Whatever is read is checked against the signed catalogue's size and digest, wherever it came from.
/// [`catalog::valid_url`] refuses names that lead out of the folder, and [`within`] links that do.
fn inside(folder: &str, reference: &str) -> Result<Option<PathBuf>, Error> {
    let folder = Path::new(folder);
    let refused = || Error::Package(format!("{reference} isn't a file in the store's folder"));
    let address = reference.starts_with("https://") || reference.starts_with("file://");
    if !address {
        return if catalog::valid_url(reference) { within(folder, reference).map(Some) } else { Err(refused()) };
    }
    let name = reference.rsplit('/').next().unwrap_or_default();
    let here = catalog::valid_url(name).then(|| folder.join(name)).filter(|file| file.is_file());
    match here {
        Some(_) => within(folder, name).map(Some),
        None if reference.starts_with("https://") => Ok(None),
        None => Err(refused()),
    }
}

/// The address of something a catalogue on the network names.
fn on_the_network(store: &Store, reference: &str) -> String {
    catalog::resolve(&store.url, reference).unwrap_or_else(|| reference.to_owned())
}

impl Modules {
    /// Puts the folder's store in place, or takes it off the list when none is named any more. What came from it
    /// stays. `forget` is false while the server isn't running, as a command may not have been told of the folder.
    pub(crate) async fn keep_local_store(&self, local: Option<LocalStore>, forget: bool) -> Result<(), Error> {
        let Some(local) = local else {
            if forget {
                let write = self.0.db.write(|tx| {
                    tx.execute("DELETE FROM module_stores WHERE id = ?1", [LOCAL])?;
                    tx.execute("UPDATE modules SET store = NULL, auto_update = 0 WHERE store = ?1", [LOCAL])?;
                    Ok::<_, Error>(())
                });
                write.await?;
                crate::stores::cleared(self.0.stores.join(LOCAL)).await?;
            }
            return Ok(());
        };
        let folder = std::path::absolute(&local.folder)?.to_string_lossy().into_owned();
        let key = local.key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty());
        let key = key.unwrap_or_else(|| OFFICIAL_KEY.to_owned());
        // Another folder with the same key goes on from the last catalogue: an older one isn't taken. With another key it
        // is somebody else's, whose numbers and dates say nothing about the ones before.
        let write = self.0.db.write(move |tx| {
            tx.execute(
                "INSERT INTO module_stores (id, name, url, keys) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET name = ?2, url = ?3, keys = ?4,
                 catalog_number = CASE WHEN keys = ?4 THEN catalog_number END,
                 catalog_date = CASE WHEN keys = ?4 THEN catalog_date END",
                params![LOCAL, LOCAL_NAME, folder, key],
            )?;
            Ok::<_, Error>(())
        });
        write.await?;
        // Reading a folder is quick, so what it offers is there from the start.
        self.check_store(LOCAL).await?;
        Ok(())
    }

    /// A store's catalogue and its signature, as they are now.
    pub(crate) async fn catalog_now(&self, store: &Store) -> Result<(Vec<u8>, Vec<u8>), Error> {
        if store.id != LOCAL {
            return self.fetch_catalog(&store.url, store.private).await;
        }
        let file = Path::new(&store.url).join(CATALOG);
        blocking(move || {
            let sig = file.with_extension("json.sig");
            Ok((read(&file, catalog::LARGEST)?, read(&sig, crate::stores::SIGNATURE)?))
        })
        .await
    }

    /// A small file a store's catalogue names, whole.
    pub(crate) async fn small_from(&self, store: &Store, reference: &str, most: usize) -> Result<Vec<u8>, Error> {
        if store.id != LOCAL {
            let url = on_the_network(store, reference);
            return self.0.fetcher.small(&url, Reach::of(&store.url, store.private), most).await;
        }
        match inside(&store.url, reference)? {
            Some(file) => blocking(move || read(&file, most)).await,
            None => self.0.fetcher.small(reference, Reach::Internet, most).await,
        }
    }

    /// A package a store's catalogue names, into `to`, which has to be that size with that digest.
    pub(crate) async fn package_from(
        &self,
        store: &Store,
        reference: &str,
        (size, sha256): (u64, &str),
        to: &Path,
        report: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<(), Error> {
        if store.id != LOCAL {
            let url = on_the_network(store, reference);
            let reach = Reach::of(&store.url, store.private);
            return self.0.fetcher.file(&url, reach, (size, sha256), to, report).await;
        }
        let Some(from) = inside(&store.url, reference)? else {
            return self.0.fetcher.file(reference, Reach::Internet, (size, sha256), to, report).await;
        };
        let (to, sha256) = (to.to_owned(), sha256.to_owned());
        blocking(move || copy(&from, (size, &sha256), &to)).await?;
        report(size);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store's folder with a package, beside a file that isn't the store's.
    fn shelf() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().expect("a folder");
        let shelf = dir.path().join("shelf");
        std::fs::create_dir_all(shelf.join("sub")).expect("made");
        for file in ["shelf/one.wmod", "shelf/sub/two.wmod", "secret"] {
            std::fs::write(dir.path().join(file), file).expect("written");
        }
        let folder = shelf.to_string_lossy().into_owned();
        (dir, folder)
    }

    fn text(folder: &str, reference: &str) -> String {
        let file = inside(folder, reference).expect(reference).expect("it's in the folder");
        std::fs::read_to_string(file).expect("read")
    }

    #[test]
    fn a_catalogue_names_only_what_is_in_its_folder() {
        let (dir, folder) = shelf();
        assert_eq!(text(&folder, "one.wmod"), "shelf/one.wmod");
        assert_eq!(text(&folder, "sub/two.wmod"), "shelf/sub/two.wmod");
        assert_eq!(text(&folder, "https://example.invalid/v1/one.wmod"), "shelf/one.wmod");
        assert_eq!(inside(&folder, "https://example.invalid/v1/none.wmod").expect("an address"), None);
        let whole = dir.path().join("secret").to_string_lossy().into_owned();
        for out in [
            "../secret",
            "sub/../../secret",
            "%2e%2e/secret",
            "..%2fsecret",
            "..\\secret",
            "sub\\two.wmod",
            "/etc/hostname",
            "//server/share/secret",
            "C:/secret",
            "C:secret",
            "C:\\secret",
            "./one.wmod",
            "",
            "file:///etc/hostname",
            whole.as_str(),
        ] {
            assert!(inside(&folder, out).is_err(), "{out}");
        }
        assert!(inside(&folder, "https://example.invalid/..").is_ok_and(|f| f.is_none()), "never a file");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_folder_does_not_lead_out_of_it() {
        use std::os::unix::fs::symlink;
        let (dir, folder) = shelf();
        let at = |name: &str| dir.path().join("shelf").join(name);
        symlink(dir.path().join("secret"), at("out.wmod")).expect("a link");
        symlink(dir.path(), at("up")).expect("a link");
        symlink(at("one.wmod"), at("same.wmod")).expect("a link");
        for out in ["out.wmod", "up/secret", "https://example.invalid/out.wmod", "file:///x/out.wmod"] {
            assert!(matches!(inside(&folder, out), Err(Error::Package(_))), "{out}");
        }
        assert_eq!(text(&folder, "same.wmod"), "shelf/one.wmod", "a link that stays inside is followed");

        // The folder itself may be reached by a link.
        let door = dir.path().join("door");
        symlink(dir.path().join("shelf"), &door).expect("a link");
        assert_eq!(text(&door.to_string_lossy(), "one.wmod"), "shelf/one.wmod");
    }
}
