// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Module stores: signed catalogues, this project's own and those an administrator adds.
//!
//! A catalogue is kept as it arrived, with its signature, in `<data>/module-stores/<id>`, and is read and checked
//! again whenever it's asked for, so nothing about a store stays in memory and a changed file is never believed.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use base64::prelude::{BASE64_STANDARD, Engine};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use witty_hostkit::{
    catalog::{Catalog, LARGEST, Module, read_catalog},
    withdrawals::{Withdrawals, read_withdrawals},
};

use wms_words::isolate;

use crate::{
    Error, Modules,
    fetch::{Reach, address},
    local_store::LOCAL,
    manage::{Actor, blocking, note},
    said,
};

/// The id of this project's own store.
pub const OFFICIAL: &str = "official";
const OFFICIAL_NAME: &str = "WittyMediaServer modules";
/// Format 7 has a release of its own, as servers before 0.10 read the older format at the older address.
const OFFICIAL_URL: &str = "https://github.com/wittywilla/WittyModuleCatalog/releases/download/catalog-7/catalog.json";
/// The key that signs modules, and can't sign a server.
pub(crate) const OFFICIAL_KEY: &str = "ed25519:oITeMfo/k0yM4l5saoL1ypTfXxdacZTfa0kg5PNmf6s=";

/// The test key this build trusts too. Only a debug build made with the feature `trust-test-key` has one.
#[cfg(feature = "trust-test-key")]
pub(crate) const TEST_KEY: Option<&str> = Some(env!("WITTY_TRUSTED_TEST_KEY"));
#[cfg(not(feature = "trust-test-key"))]
pub(crate) const TEST_KEY: Option<&str> = None;

#[cfg(all(feature = "trust-test-key", not(debug_assertions)))]
compile_error!("a build that trusts a test key is never one to give out: trust-test-key is for debug builds");

/// Whether this build trusts a test key.
pub const fn trusts_test_key() -> bool {
    TEST_KEY.is_some()
}

/// Whether what this key signed is this project's own.
pub(crate) fn projects(key: &str) -> bool {
    key == OFFICIAL_KEY || TEST_KEY == Some(key)
}

/// Why another's module is refused.
const ONLY_OFFICIAL: &str = "Whoever runs this computer allows only this project's own modules here. They can change that \
                             with only-official-modules in the server's settings file.";

/// The most stores.
const MOST: usize = 20;
/// The most of a signature that is read.
pub(crate) const SIGNATURE: usize = 4 << 10;
/// The most of a list of withdrawn versions that is read.
const WITHDRAWN: usize = 2 << 20;

/// A place modules come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    /// Its id.
    pub id: String,
    /// What it's called.
    pub name: String,
    /// Its catalogue's address, or the folder of the store that is one.
    pub url: String,
    /// The keys its catalogue may be signed with.
    pub keys: Vec<String>,
    /// Whether it may be on the home network, or this computer.
    pub private: bool,
    /// Whether it's used.
    pub enabled: bool,
    /// When it was last looked at.
    pub checked_at: Option<i64>,
    /// Why the last look failed.
    pub problem: Option<String>,
}

impl Store {
    /// Whether it's this project's own.
    pub fn official(&self) -> bool {
        self.id == OFFICIAL
    }

    /// Whether what it offers is vouched for by this project: its own store, or a folder whose catalogue has to be
    /// signed with its key.
    pub(crate) fn ours(&self) -> bool {
        self.official() || (self.id == LOCAL && matches!(&*self.keys, [key] if projects(key)))
    }

    /// Its first key, short enough to compare by eye.
    pub fn fingerprint(&self) -> String {
        self.keys.first().map(|k| fingerprint(k)).unwrap_or_default()
    }
}

/// A key in a form to compare by eye: groups of four of its digest.
pub fn fingerprint(key: &str) -> String {
    let hex: String = Sha256::digest(key.as_bytes()).iter().take(12).map(|b| format!("{b:02X}")).collect();
    let groups: Vec<&str> = (0..hex.len()).step_by(4).filter_map(|i| hex.get(i..i + 4)).collect();
    groups.join(" ")
}

/// What adding a store would mean.
#[derive(Debug, Clone)]
pub struct Preview {
    /// The key its catalogue is signed with.
    pub key: String,
    /// The same, to compare by eye.
    pub fingerprint: String,
    /// The modules it offers, by name.
    pub modules: Vec<String>,
}

/// A store to add.
#[derive(Debug, Clone, Default)]
pub struct NewStore {
    /// What to call it.
    pub name: String,
    /// Its catalogue's address.
    pub url: String,
    /// The key it has to be signed with.
    pub key: String,
    /// Whether it may be on the home network, or this computer.
    pub private: bool,
}

/// How new a catalogue is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Age {
    /// Its number, when it has one.
    number: Option<i64>,
    /// Its date, or its newest release's.
    date: Option<Timestamp>,
}

impl Age {
    fn of(c: &Catalog) -> Age {
        let date = |v: &serde_json::Value| v.as_str().and_then(|t| t.parse::<Timestamp>().ok());
        let released = || c.modules.iter().flat_map(|m| &m.versions).filter_map(|v| v.published.parse().ok()).max();
        Age {
            number: c.extra.get("number").and_then(serde_json::Value::as_i64),
            date: ["date", "generated"].iter().find_map(|k| c.extra.get(*k).and_then(date)).or_else(released),
        }
    }

    /// Why a catalogue this old isn't taken after one of the age `last`, when it isn't. What only one of them says
    /// can't be compared; but one that had a number, a date or a release and has none now is older.
    fn older_than(&self, last: &Age) -> Option<String> {
        let number = last.number.filter(|n| self.number.is_none_or(|is| is < *n));
        // The number says it better: a store may take its newest release back.
        let date = last.date.filter(|d| last.number.is_none() && self.date.is_none_or(|is| is < *d));
        let than = number.map(|n| format!("number {n}")).or_else(|| date.map(|d| format!("the one of {d}")))?;
        Some(format!(
            "The store answered with an older catalogue than {than}, which this server has already. That one is still \
             used."
        ))
    }
}

fn read(c: &Connection, id: Option<&str>) -> Result<Vec<Store>, Error> {
    let mut q = c.prepare(
        "SELECT id, name, url, keys, private, enabled, checked_at, problem FROM module_stores
         WHERE ?1 IS NULL OR id = ?1 ORDER BY id <> 'official', name, id",
    )?;
    let rows = q.query_map([id], |r| {
        let keys: String = r.get(3)?;
        Ok(Store {
            id: r.get(0)?,
            name: r.get(1)?,
            url: r.get(2)?,
            keys: keys.split(' ').filter(|k| !k.is_empty()).map(str::to_owned).collect(),
            private: r.get(4)?,
            enabled: r.get(5)?,
            checked_at: r.get(6)?,
            problem: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The key that signed something, from its signature line, without believing it.
fn key_of(sig: &[u8]) -> Option<String> {
    let key = std::str::from_utf8(sig).ok()?.split_whitespace().next()?;
    good_key(key).then(|| key.to_owned())
}

fn good_key(key: &str) -> bool {
    key.strip_prefix("ed25519:").is_some_and(|k| BASE64_STANDARD.decode(k).is_ok_and(|b| b.len() == 32))
}

impl Modules {
    /// Puts this project's own store in place, at the address and key this version of the server knows.
    pub(crate) async fn keep_official_store(&self) -> Result<(), Error> {
        let write = self.0.db.write(|tx| {
            tx.execute(
                "INSERT INTO module_stores (id, name, url, keys) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET name = ?2, url = ?3, keys = ?4",
                params![OFFICIAL, OFFICIAL_NAME, OFFICIAL_URL, OFFICIAL_KEY],
            )?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// Whether another store may be used here.
    fn others_may(&self) -> Result<(), Error> {
        if self.0.only_official { Err(Error::Invalid(ONLY_OFFICIAL.into())) } else { Ok(()) }
    }

    /// Refuses a module this project's own store doesn't vouch for, when whoever runs the computer wants only those.
    pub(crate) async fn vouched(&self, id: &str, key: &str) -> Result<(), Error> {
        if !self.0.only_official || projects(key) {
            return Ok(());
        }
        let listed = |c: Catalog| c.modules.iter().any(|m| m.id == id && m.publisher == key);
        let ours = self.stores().await?.into_iter().filter(Store::ours);
        let mut in_use = ours.filter(|s| s.official() || s.enabled);
        if in_use.any(|s| self.catalog(&s).is_ok_and(listed)) { Ok(()) } else { self.others_may() }
    }

    /// Every store, this project's own first.
    pub async fn stores(&self) -> Result<Vec<Store>, Error> {
        self.0.db.read(|c| read(c, None)).await
    }

    /// One store.
    pub async fn store(&self, id: &str) -> Result<Store, Error> {
        let asked = id.to_owned();
        let found = self.0.db.read(move |c| read(c, Some(&asked))).await?.pop();
        found.ok_or_else(|| Error::NotFound(id.into()))
    }

    /// Looks at a store without adding it: who signs it, and what it offers.
    pub async fn preview_store(&self, url: &str, private: bool) -> Result<Preview, Error> {
        self.others_may()?;
        let (bytes, sig) = self.fetch_catalog(url, private).await?;
        let key = key_of(&sig).ok_or_else(|| Error::Package("the store's catalogue isn't signed".into()))?;
        let catalog = read_catalog(&bytes, &sig, &[&key]).map_err(said)?;
        let modules = catalog.modules.into_iter().map(|m| m.name).collect();
        Ok(Preview { fingerprint: fingerprint(&key), key, modules })
    }

    /// Adds a store, once its catalogue could be read and is signed with the key given.
    pub async fn add_store(&self, new: NewStore, by: Actor) -> Result<Store, Error> {
        self.others_may()?;
        let url = address(&new.url, new.private)?.to_string();
        let (name, key) = (new.name.trim().to_owned(), new.key.trim().to_owned());
        if name.is_empty() || name.chars().count() > 100 {
            return Err(Error::Invalid("Give the store a name of 1 to 100 characters.".into()));
        }
        if !good_key(&key) {
            return Err(Error::Invalid("A store's key looks like ed25519: and 44 letters and digits.".into()));
        }
        let there = self.stores().await?;
        if there.len() >= MOST {
            return Err(Error::Invalid(format!("There are {MOST} stores already, which is the most there can be.")));
        }
        if there.iter().any(|s| s.url == url) {
            return Err(Error::Invalid("That store is on the list already.".into()));
        }
        let (bytes, sig) = self.fetch_catalog(&url, new.private).await?;
        let age = Age::of(&read_catalog(&bytes, &sig, &[&key]).map_err(said)?);
        let id = format!("s{}", &witty_hostkit::secret()[..10]);
        self.keep_catalog(&id, &bytes, &sig)?;
        let row = id.clone();
        let write = self.0.db.write(move |tx| {
            tx.execute(
                "INSERT INTO module_stores (id, name, url, keys, private, checked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![row, name, url, key, new.private, Timestamp::now().as_second()],
            )?;
            note(tx, "", "store-added", None, &by, Some(&url))
        });
        write.await?;
        self.keep_age(&id, age).await?;
        self.store(&id).await
    }

    /// Uses a store, or stops using it. What came from it stays.
    pub async fn set_store(&self, id: &str, enabled: bool, by: Actor) -> Result<Store, Error> {
        let store = self.store(id).await?;
        if enabled && !store.ours() {
            self.others_may()?;
        }
        let write = self.0.db.write(move |tx| {
            tx.execute("UPDATE module_stores SET enabled = ?2 WHERE id = ?1", params![store.id, enabled])?;
            note(tx, "", if enabled { "store-on" } else { "store-off" }, None, &by, Some(&store.url))
        });
        write.await?;
        self.store(id).await
    }

    /// Takes a store off the list. What came from it stays, and isn't updated any more.
    pub async fn remove_store(&self, id: &str, by: Actor) -> Result<(), Error> {
        let store = self.store(id).await?;
        if store.official() {
            return Err(Error::Invalid("This store comes with the server. It can be turned off.".into()));
        }
        if store.id == LOCAL {
            let why = "This folder is named where the server is started, and is taken off the list there. It can be \
                       turned off.";
            return Err(Error::Invalid(why.into()));
        }
        let row = id.to_owned();
        let write = self.0.db.write(move |tx| {
            tx.execute("DELETE FROM module_stores WHERE id = ?1", [&row])?;
            tx.execute("UPDATE modules SET store = NULL, auto_update = 0 WHERE store = ?1", [&row])?;
            note(tx, "", "store-removed", None, &by, Some(&store.url))
        });
        write.await?;
        cleared(self.store_folder(id)).await
    }

    /// Looks at a store now. Why it failed, when it does, is kept with the store.
    pub async fn check_store(&self, id: &str) -> Result<Store, Error> {
        let store = self.store(id).await?;
        let failed = self.look(&store).await.err();
        let older = matches!(failed, Some(Error::Older(_)));
        let problem = failed.map(|e| e.to_string());
        if let Some(why) = &problem {
            tracing::warn!(store = store.url, why, "a module store couldn't be read");
        }
        if let Some(why) = problem.as_ref().filter(|why| older && store.problem.as_ref() != Some(*why)) {
            let title = format!("The module store {} went back in time", isolate(&store.name));
            let about = format!("module-store-older:{id}:{}", Timestamp::now().as_second());
            self.tell(title, why.clone(), &about).await;
        }
        let (row, now) = (id.to_owned(), Timestamp::now().as_second());
        let write = self.0.db.write(move |tx| {
            let sql = "UPDATE module_stores SET checked_at = ?2, problem = ?3 WHERE id = ?1";
            tx.execute(sql, params![row, now, problem])?;
            Ok::<_, Error>(())
        });
        write.await?;
        self.store(id).await
    }

    async fn look(&self, store: &Store) -> Result<(), Error> {
        let (bytes, sig) = self.catalog_now(store).await?;
        let keys: Vec<&str> = store.keys.iter().map(String::as_str).collect();
        let catalog = read_catalog(&bytes, &sig, &keys).map_err(said)?;
        let age = Age::of(&catalog);
        if let Some(why) = age.older_than(&self.last_age(store).await?) {
            return Err(Error::Older(why));
        }
        self.keep_catalog(&store.id, &bytes, &sig)?;
        self.keep_age(&store.id, age).await?;
        // Only of what is installed: the rest is asked for when it's installed.
        for module in catalog.modules.iter().filter(|m| self.0.root.join(&m.id).is_dir()) {
            if let Err(error) = self.look_withdrawn(store, module).await {
                tracing::warn!(module = module.id, %error, "a module's list of withdrawn versions couldn't be read");
            }
        }
        Ok(())
    }

    /// How new the last catalogue taken from a store was: as kept, or as the file from before it was kept says.
    async fn last_age(&self, store: &Store) -> Result<Age, Error> {
        let id = store.id.clone();
        let read = self.0.db.read(move |c| {
            let sql = "SELECT catalog_number, catalog_date FROM module_stores WHERE id = ?1";
            let kept = c.query_row(sql, [id], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?))).optional()?;
            Ok::<_, Error>(kept.unwrap_or_default())
        });
        let (number, date) = read.await?;
        let kept = Age { number, date: date.and_then(|d| d.parse().ok()) };
        // A file that was changed since is no word on it.
        Ok(if kept == Age::default() { self.catalog(store).map(|c| Age::of(&c)).unwrap_or_default() } else { kept })
    }

    async fn keep_age(&self, id: &str, age: Age) -> Result<(), Error> {
        let id = id.to_owned();
        let write = self.0.db.write(move |tx| {
            let sql = "UPDATE module_stores SET catalog_number = ?2, catalog_date = ?3 WHERE id = ?1";
            tx.execute(sql, params![id, age.number, age.date.map(|d| d.to_string())])?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// Fetches a module's list of withdrawn versions, checks it, and keeps it.
    pub(crate) async fn look_withdrawn(&self, store: &Store, module: &Module) -> Result<Option<Withdrawals>, Error> {
        let Some(url) = &module.withdrawn else { return Ok(None) };
        let bytes = self.small_from(store, url, WITHDRAWN).await?;
        let sig = self.small_from(store, &format!("{url}.sig"), SIGNATURE).await?;
        let list = read_withdrawals(&bytes, &sig, Some(&module.publisher)).map_err(said)?;
        if list.module != module.id {
            return Err(Error::Package(format!("the list of withdrawn versions is of {}", list.module)));
        }
        let name = format!("{}.withdrawn.json", module.id);
        self.keep(&store.id, &[(name.clone(), &bytes), (format!("{name}.sig"), &sig)])?;
        Ok(Some(list))
    }

    /// The list of withdrawn versions kept from the last look, when there is one.
    pub(crate) fn withdrawn(&self, store: &str, module: &Module) -> Option<Withdrawals> {
        let file = self.store_folder(store).join(format!("{}.withdrawn.json", module.id));
        let (bytes, sig) = both(&file).ok()??;
        read_withdrawals(&bytes, &sig, Some(&module.publisher)).ok().filter(|w| w.module == module.id)
    }

    /// A store's catalogue as of the last look. Empty before the first.
    pub(crate) fn catalog(&self, store: &Store) -> Result<Catalog, Error> {
        let Some((bytes, sig)) = both(&self.store_folder(&store.id).join("catalog.json"))? else {
            return Ok(Catalog::new());
        };
        let keys: Vec<&str> = store.keys.iter().map(String::as_str).collect();
        read_catalog(&bytes, &sig, &keys).map_err(said)
    }

    /// The catalogues of every store in use. One that can't be read is logged and left out.
    pub(crate) async fn catalogs(&self) -> Result<Vec<(Store, Catalog)>, Error> {
        let stores = self.stores().await?;
        let read = |s: Store| match self.catalog(&s) {
            Ok(c) => Some((s, c)),
            Err(error) => {
                tracing::warn!(store = s.url, %error, "a module store's catalogue can't be read");
                None
            }
        };
        let use_it = |s: &Store| s.enabled && (s.ours() || !self.0.only_official);
        let mut all: Vec<_> = stores.into_iter().filter(use_it).filter_map(read).collect();
        if self.0.no_forks
            && let Some(ours) = all.iter().find(|(s, _)| s.official()).map(|(_, c)| c.clone())
        {
            let fork = |m: &Module| ours.modules.iter().any(|o| o.id == m.id && o.publisher != m.publisher);
            all.iter_mut().for_each(|(_, c)| c.modules.retain(|m| !fork(m)));
        }
        Ok(all)
    }

    /// Whether this project's own store has this module from someone else than `by`, and forks are kept out.
    pub(crate) async fn is_kept_out(&self, id: &str, by: &str) -> Result<bool, Error> {
        if !self.0.no_forks {
            return Ok(false);
        }
        let catalogs = self.catalogs().await?;
        let ours = catalogs.iter().find(|(s, _)| s.official());
        Ok(ours.is_some_and(|(_, c)| c.modules.iter().any(|m| m.id == id && m.publisher != by)))
    }

    pub(crate) async fn fetch_catalog(&self, url: &str, private: bool) -> Result<(Vec<u8>, Vec<u8>), Error> {
        let reach = Reach::of(url, private);
        let bytes = self.0.fetcher.small(url, reach, LARGEST).await?;
        let sig = self.0.fetcher.small(&format!("{url}.sig"), reach, SIGNATURE).await?;
        Ok((bytes, sig))
    }

    fn keep_catalog(&self, id: &str, bytes: &[u8], sig: &[u8]) -> Result<(), Error> {
        self.keep(id, &[("catalog.json".into(), bytes), ("catalog.json.sig".into(), sig)])
    }

    /// Writes files whole: a file half written is never read, as the signature wouldn't match.
    fn keep(&self, id: &str, files: &[(String, &[u8])]) -> Result<(), Error> {
        let folder = self.store_folder(id);
        std::fs::create_dir_all(&folder)?;
        for (name, bytes) in files {
            let mut f = tempfile::NamedTempFile::new_in(&folder)?;
            std::io::Write::write_all(&mut f, bytes)?;
            f.persist(folder.join(name)).map_err(|e| e.error)?;
        }
        Ok(())
    }

    fn store_folder(&self, id: &str) -> PathBuf {
        self.0.stores.join(id)
    }
}

/// A list and its signature.
type Signed = (Vec<u8>, Vec<u8>);

/// A file and its signature, when both are there.
fn both(file: &Path) -> Result<Option<Signed>, Error> {
    let mut sig = file.as_os_str().to_owned();
    sig.push(".sig");
    match (std::fs::read(file), std::fs::read(sig)) {
        (Ok(a), Ok(b)) => Ok(Some((a, b))),
        (Err(e), _) | (_, Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        (Err(e), _) | (_, Err(e)) => Err(e.into()),
    }
}

/// How long Windows gets to let go of a folder that a program ended in.
const LET_GO: Duration = Duration::from_secs(3);

/// Whether something still has the file open. Only Windows minds, and for a moment after a program ended too.
fn held(e: &std::io::Error) -> bool {
    // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION and ERROR_DIR_NOT_EMPTY
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 145))
}

/// Removes a folder, if it's there. It can wait, so it isn't for the async runtime's own threads: see [`cleared`].
pub(crate) fn gone(folder: &Path) -> Result<(), Error> {
    let since = Instant::now();
    loop {
        match std::fs::remove_dir_all(folder) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if held(&e) && since.elapsed() < LET_GO => std::thread::sleep(Duration::from_millis(50)),
            other => return Ok(other?),
        }
    }
}

/// Removes a folder, if it's there, without holding anything else up.
pub(crate) async fn cleared(folder: PathBuf) -> Result<(), Error> {
    blocking(move || gone(&folder)).await
}

/// The name an administrator gave a kind of library, when there is one.
pub(crate) fn label(c: &Connection, kind: &str) -> Result<Option<String>, Error> {
    let sql = "SELECT label FROM module_kind_labels WHERE kind = ?1";
    Ok(c.query_row(sql, [kind], |r| r.get(0)).optional()?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn age(more: serde_json::Value) -> Age {
        let mut c = Catalog::new();
        c.extra = more.as_object().unwrap().clone();
        Age::of(&c)
    }

    #[test]
    fn an_older_catalogue_is_told_by_its_number_or_its_date() {
        let (one, two) = (json!({"date": "2026-12-01T00:00:00Z"}), json!({"date": "2026-12-02T01:00:00+02:00"}));
        assert!(age(one.clone()).older_than(&age(two.clone())).is_some());
        assert!(age(two.clone()).older_than(&age(one.clone())).is_none());
        assert!(age(one.clone()).older_than(&age(one.clone())).is_none(), "the same one again");
        assert!(age(json!({})).older_than(&age(one.clone())).is_some(), "one that stopped saying");
        assert!(age(one).older_than(&Age::default()).is_none(), "the first");
        let numbered = |n: i64, day: &str| age(json!({"number": n, "date": format!("2026-12-{day}T00:00:00Z")}));
        assert!(numbered(6, "09").older_than(&numbered(7, "01")).unwrap().contains("number 7"));
        assert!(numbered(8, "01").older_than(&numbered(7, "09")).is_none(), "the number says it");
    }
}
