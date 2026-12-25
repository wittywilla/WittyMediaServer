// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Making a backup.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use wms_db::rusqlite::{Connection, OpenFlags, params};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    DB_ENTRY, Error, FORMAT_VERSION, Folders, Hooks, MANIFEST_NAME, PAYLOAD_NAME, README_NAME,
    crypt::{Key, SealWriter},
    module_data::{self, ModuleFiles},
    parts::{
        self, AUTO_PREFIX, FileEntry, Manifest, NAME_PREFIX, NAME_SUFFIX, Part, PartSummary, part_by_id, sources,
        table_part, walk_regular,
    },
    zipsafe,
};

/// What to make.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The folders it covers and keeps its archives in.
    pub folders: Option<Folders>,
    /// The parts to include (see [`crate::parts`]).
    pub parts: Vec<String>,
    /// Protects the archive. With neither this nor `key`, secrets are left out.
    pub password: Option<String>,
    /// A key made earlier from a password, for a schedule.
    pub key: Option<Key>,
    /// Settings that hold keys and passwords, on top of those that look like it by their name.
    pub secret_settings: Vec<String>,
    /// Settings that are kept, with the secrets inside them taken out by the function given for each.
    pub scrub_settings: Vec<(String, ScrubFn)>,
    /// The version of the server making it.
    pub server_version: String,
    /// Made by the schedule.
    pub auto: bool,
    /// What the modules of a running server said when they were told of this backup.
    pub module_files: Vec<ModuleFiles>,
    /// The archive's path. `None`: a new name in the backups folder.
    pub output: Option<PathBuf>,
    /// Progress, problems and stopping.
    pub hooks: Hooks,
}

/// An estimate for the page that asks what to include.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartSize {
    /// The part.
    #[serde(flatten)]
    pub part: Part,
    /// Files in it.
    pub files: u64,
    /// About how large, before compression.
    pub bytes: u64,
}

pub(crate) const MAX_ENTRIES: usize = 2_000_000;

/// Says about how large each part is, before compression. It reads no file contents, only the folder listings and the
/// database's size.
pub fn estimate(f: &Folders) -> Vec<PartSize> {
    let mut out: Vec<PartSize> =
        parts::parts().iter().map(|p| PartSize { part: p.clone(), files: 0, bytes: 0 }).collect();
    for src in sources() {
        if src.name() == module_data::NAME {
            let files = module_data::files(f, &[]);
            if let Some(p) = out.iter_mut().find(|p| p.part.id == src.part) {
                p.files += files.len() as u64;
                p.bytes += files.iter().map(|(_, size)| size).sum::<u64>();
            }
            continue;
        }
        let root = src.root(f);
        let _ = walk_regular(&root, |rel, size| {
            if !src.skips(rel)
                && let Some(p) = out.iter_mut().find(|p| p.part.id == src.part)
            {
                p.files += 1;
                p.bytes += size;
            }
            Ok(())
        });
    }
    let db = f.data.join(wms_db::FILE);
    let Ok(size) = fs::metadata(&db).map(|m| m.len()) else { return out };
    // The database is shared out by how many rows each part has, which is rough but says the right thing.
    let mut rows: HashMap<&str, u64> = HashMap::new();
    if let Ok(c) = open_read_only(&db) {
        for (table, part) in parts::TABLE_PARTS {
            if let Ok(n) = c.query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |r| r.get::<_, i64>(0)) {
                *rows.entry(part).or_default() += n as u64;
            }
        }
    }
    let total: u64 = rows.values().sum();
    for (part, n) in rows {
        if let Some(p) = out.iter_mut().find(|p| p.part.id == part) {
            p.bytes += (u128::from(size) * u128::from(n)).checked_div(u128::from(total)).unwrap_or(0) as u64;
        }
    }
    if total == 0
        && let Some(p) = out.iter_mut().find(|p| p.part.id == parts::LIBRARY)
    {
        p.bytes += size;
    }
    out
}

pub(crate) fn open_read_only(path: &Path) -> Result<Connection, Error> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // Waits up to two seconds if a server holds the file.
    c.busy_timeout(std::time::Duration::from_secs(2))?;
    c.pragma_update(None, "trusted_schema", false)?;
    Ok(c)
}

/// A consistent copy of a database that may be in use, made with SQLite's online backup so the server keeps running.
pub(crate) fn snapshot_to(from: &Path, to: &Path) -> Result<(), Error> {
    let source = open_read_only(from)?;
    source.backup(wms_db::rusqlite::MAIN_DB, to, None::<fn(wms_db::rusqlite::backup::Progress)>)?;
    Ok(())
}

/// A name for an archive that isn't taken.
fn new_name(f: &Folders, auto: bool, at: i64) -> String {
    let mut prefix = NAME_PREFIX.to_owned();
    if auto {
        prefix = AUTO_PREFIX.to_owned();
        if let Some(owner) = &f.owner {
            prefix = format!("{prefix}{owner}-");
        }
    }
    let stamp = stamp(at);
    let mut name = format!("{prefix}{stamp}{NAME_SUFFIX}");
    let mut i = 2;
    while f.archive_dirs().iter().any(|d| fs::symlink_metadata(d.join(&name)).is_ok()) {
        name = format!("{prefix}{stamp}-{i}{NAME_SUFFIX}");
        i += 1;
    }
    name
}

/// `20260102-030405`, in UTC.
pub(crate) fn stamp(at: i64) -> String {
    let t = jiff::Timestamp::from_second(at).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    t.strftime("%Y%m%d-%H%M%S").to_string()
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Already as small as it gets, so nothing is gained trying.
fn stored(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(
        ext.as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "gif"
            | "zip"
            | "mp4"
            | "mkv"
            | "ts"
            | "m2ts"
            | "mov"
            | "webm"
            | "mp3"
            | "aac"
            | "flac"
            | "ogg"
            | "m4a"
            | "7z"
            | "gz"
    )
}

/// Lets the sealed writer be handed to the ZIP writer and still be finished afterwards.
struct Shared<W: Write>(Rc<RefCell<Option<W>>>);

impl<W: Write> Write for Shared<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self.0.borrow_mut().as_mut() {
            Some(w) => w.write(buf),
            None => Err(std::io::Error::other("already finished")),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

type Outer = Rc<RefCell<Option<ZipWriter<fs::File>>>>;
type Seal = Rc<RefCell<Option<SealWriter<Shared<ZipWriter<fs::File>>>>>>;

/// Takes the secrets out of one setting's value.
pub type ScrubFn = fn(&str) -> String;

/// The inner archive as it is written into the seal.
type SealedZip = ZipWriter<zip::write::StreamWriter<Shared<SealWriter<Shared<ZipWriter<fs::File>>>>>>;

/// Where the inner archive is written: straight to the file, or through the seal into the outer archive.
enum Sink {
    Plain(ZipWriter<fs::File>),
    Sealed { zip: SealedZip, seal: Seal, outer: Outer },
}

fn options(name: &str, method: CompressionMethod) -> SimpleFileOptions {
    let method = if stored(name) { CompressionMethod::Stored } else { method };
    SimpleFileOptions::default().compression_method(method).large_file(true).unix_permissions(0o600)
}

impl Sink {
    fn start(&mut self, name: &str) -> Result<(), Error> {
        let o = options(name, CompressionMethod::Deflated);
        match self {
            Sink::Plain(z) => z.start_file(name, o)?,
            Sink::Sealed { zip, .. } => zip.start_file(name, o)?,
        }
        Ok(())
    }

    fn write_all(&mut self, b: &[u8]) -> Result<(), Error> {
        match self {
            Sink::Plain(z) => z.write_all(b)?,
            Sink::Sealed { zip, .. } => zip.write_all(b)?,
        }
        Ok(())
    }
}

struct Writer<'a> {
    sink: Sink,
    hooks: &'a Hooks,
    files: Vec<FileEntry>,
    done: u64,
    total: u64,
}

impl Writer<'_> {
    /// Copies one file in, hashing what really went in.
    fn add_file(&mut self, part: &str, name: &str, src: &Path) -> Result<(), Error> {
        self.hooks.check()?;
        let mut file = match fs::File::open(src) {
            Ok(f) => f,
            Err(e) if name == DB_ENTRY => {
                // Anything else can be left out and said. Without this it isn't a backup, and a scheduled one that
                // "worked" would go on to prune the whole ones before it.
                return Err(Error::Failed(format!("The copy of the database couldn't be read: {e}.")));
            }
            Err(e) => {
                self.hooks.problem(name, &format!("it couldn't be read, so it was left out: {e}"));
                return Ok(());
            }
        };
        self.sink.start(name)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 256 << 10];
        let mut size = 0u64;
        loop {
            self.hooks.check()?;
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    self.sink.write_all(&buf[..n])?;
                    hash.update(&buf[..n]);
                    size += n as u64;
                    self.done += n as u64;
                }
                Err(e) if name == DB_ENTRY => {
                    return Err(Error::Failed(format!(
                        "The copy of the database stopped being readable part way: {e}."
                    )));
                }
                Err(e) => {
                    // The entry has started, and all that's left is to say it's short.
                    self.hooks.problem(name, &format!("it stopped being readable part way: {e}"));
                    break;
                }
            }
        }
        self.hooks.step("Writing the backup", self.done, self.total, name);
        self.files.push(FileEntry { path: name.into(), part: part.into(), size, sha256: hex(&hash.finalize()) });
        Ok(())
    }
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Settings named like they hold a secret, and the server's identity.
pub(crate) fn is_secret_setting(key: &str, listed: &[String]) -> bool {
    let k = key.to_lowercase();
    listed.iter().any(|l| l == key)
        || ["key", "secret", "token", "password", "passwd", "pin", "credential", "agents"]
            .iter()
            .any(|s| k.ends_with(s))
        || normal(&k) == "serverid"
}

/// A setting's name with the dashes and underscores out, so every spelling is one.
pub(crate) fn normal(key: &str) -> String {
    key.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// Makes an archive and returns its path and manifest. Everything happens in a temporary file beside it, so a backup
/// that fails or is stopped leaves nothing that looks like one.
pub fn create(o: Options) -> Result<(PathBuf, Manifest), Error> {
    let folders = o.folders.clone().ok_or_else(|| Error::Failed("There's no folder to back up.".into()))?;
    let parts = parts::clean_parts(&o.parts)?;
    for id in &parts {
        let part = part_by_id(id).ok_or_else(|| Error::Failed("There's no such part.".into()))?;
        for need in part.needs {
            if !parts.contains(need) {
                let need = part_by_id(need).map_or(*need, |p| p.label);
                return Err(Error::Failed(format!("{} needs {need} too.", part.label)));
            }
        }
    }
    let key = match (&o.key, &o.password) {
        (Some(k), _) => Some(k.clone()),
        (None, Some(p)) if !p.is_empty() => Some(Key::derive(p)?),
        _ => None,
    };
    let at = now();
    let out = match &o.output {
        Some(p) => p.clone(),
        None => {
            // A chosen folder isn't made: it's checked, as it may be a drive that isn't there.
            folders.store_ready()?;
            if folders.store.is_none() {
                fs::create_dir_all(folders.dir())?;
            }
            folders.archive_dir().join(new_name(&folders, o.auto, at))
        }
    };
    let dir = crate::parent_of(&out).to_owned();
    let work = tempfile::Builder::new().prefix(".backup-work-").tempdir_in(&dir)?;
    o.hooks.step("Working out what to include", 0, 0, "");
    let total: u64 = estimate(&folders).iter().filter(|s| parts.contains(&s.part.id)).map(|s| s.bytes).sum();

    let mut man = Manifest {
        format: FORMAT_VERSION,
        app: "WittyMediaServer".into(),
        server_version: o.server_version.clone(),
        created: at,
        areas: BTreeMap::new(),
        protected: key.is_some(),
        auto: o.auto,
        parts: vec![],
        files: vec![],
        data_dir: folders.data.to_string_lossy().into_owned(),
        crypt: None,
    };
    let has_db = parts.iter().any(|p| part_by_id(p).is_some_and(|p| p.has_tables));
    let db_copy = work.path().join(wms_db::FILE);
    let db_path = folders.data.join(wms_db::FILE);
    if has_db {
        o.hooks.step("Copying the database", 0, 0, "");
        man.areas = copy_database(&o, &folders, &db_copy, &parts, key.is_some())?;
    } else if db_path.exists() {
        man.areas = area_steps(&open_read_only(&db_path)?).unwrap_or_default();
    }

    let tmp = tempfile::Builder::new().prefix(".backup-").suffix(".tmp").tempfile_in(&dir)?;
    let file = tmp.reopen()?;

    // Protected: the inner archive goes through the seal, into one entry of the outer one.
    let sink = match &key {
        None => Sink::Plain(ZipWriter::new(file)),
        Some(k) => {
            let header = k.header()?;
            man.crypt = Some(header.clone());
            let mut z = ZipWriter::new(file);
            z.start_file(README_NAME, SimpleFileOptions::default())?;
            z.write_all(PROTECTED_README.as_bytes())?;
            z.start_file(
                PAYLOAD_NAME,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true),
            )?;
            let outer: Outer = Rc::new(RefCell::new(Some(z)));
            let seal: Seal = Rc::new(RefCell::new(Some(SealWriter::new(Shared(Rc::clone(&outer)), &header, k)?)));
            Sink::Sealed { zip: ZipWriter::new_stream(Shared(Rc::clone(&seal))), seal, outer }
        }
    };
    let mut w = Writer { sink, hooks: &o.hooks, files: vec![], done: 0, total };
    let result = write_all(&mut w, &o, &folders, &parts, has_db.then_some(db_copy.as_path()), &mut man);
    let Writer { sink, files, .. } = w;
    result?;
    man.files = files;
    finish(sink, &man, &o.hooks)?;
    tmp.as_file().sync_all()?;
    drop(work);
    tmp.persist(&out).map_err(|e| Error::Io(e.error))?;
    Ok((out, man))
}

fn write_all(
    w: &mut Writer<'_>,
    o: &Options,
    f: &Folders,
    parts: &[&'static str],
    db: Option<&Path>,
    man: &mut Manifest,
) -> Result<(), Error> {
    if let Some(db) = db {
        w.add_file("", DB_ENTRY, db)?;
    }
    let mut summary: Vec<PartSummary> =
        parts.iter().map(|p| PartSummary { id: (*p).into(), files: 0, bytes: 0 }).collect();
    let mut seen = std::collections::HashSet::new();
    for src in sources() {
        if !parts.contains(&src.part) {
            continue;
        }
        let root = src.root(f);
        let of_modules = src.name() == module_data::NAME;
        let mut found: Vec<String> = Vec::new();
        if of_modules {
            found = module_data::files(f, &o.module_files).into_iter().map(|(rel, _)| rel).collect();
            if !man.protected && !found.is_empty() {
                // They may be keys, sign-ins to other services or what people wrote: this can't know, so none is left
                // where anyone can read it.
                o.hooks.problem(
                    src.name(),
                    "what modules keep in their folders is only in a backup with a password, so it was left out",
                );
                continue;
            }
        } else {
            walk_regular(&root, |rel, _| {
                found.push(rel.to_owned());
                Ok(())
            })?;
        }
        for rel in found {
            if src.skips(&rel) || !seen.insert(root.join(&rel)) {
                continue;
            }
            let abs = root.join(&rel);
            // What a restore would refuse can't go in, or the whole backup would be refused.
            if let Err(why) = src.check(&rel, &parts::read_head(&abs)) {
                if of_modules {
                    o.hooks.problem(&format!("{}{rel}", src.prefix), &format!("{why}, so it was left out"));
                }
                continue;
            }
            let name = format!("{}{rel}", src.prefix);
            if zipsafe::unsafe_name(&name).is_some() {
                o.hooks.problem(&name, "its name can't be kept in a backup, so it was left out");
                continue;
            }
            let before = w.files.len();
            // A module may be writing to its database this moment, so a whole copy of it is made first.
            let copy =
                db.filter(|_| of_modules && module_data::is_database(&abs)).map(|db| db.with_extension("module"));
            let taken = match &copy {
                None => abs.clone(),
                Some(copy) => {
                    if let Err(e) = snapshot_to(&abs, copy) {
                        let _ = fs::remove_file(copy);
                        o.hooks.problem(&name, &format!("this database couldn't be copied, so it was left out: {e}"));
                        continue;
                    }
                    copy.clone()
                }
            };
            w.add_file(src.part, &name, &taken)?;
            if let Some(copy) = copy {
                let _ = fs::remove_file(copy);
            }
            if w.files.len() > before
                && let Some(s) = summary.iter_mut().find(|s| s.id == src.part)
            {
                s.files += 1;
                s.bytes += w.files.last().map_or(0, |e| e.size);
            }
        }
    }
    man.parts = summary;
    if w.files.len() > MAX_ENTRIES {
        return Err(Error::Failed("This backup would hold too many files.".into()));
    }
    Ok(())
}

/// Writes the manifest and README last, when every hash is known, and closes everything.
fn finish(mut sink: Sink, man: &Manifest, hooks: &Hooks) -> Result<(), Error> {
    hooks.step("Finishing", 0, 0, "");
    let mut inner = man.clone();
    inner.crypt = None;
    let json = serde_json::to_vec_pretty(&inner).map_err(|e| Error::Failed(e.to_string()))?;
    sink.start(MANIFEST_NAME)?;
    sink.write_all(&json)?;
    sink.start(README_NAME)?;
    sink.write_all(PLAIN_README.as_bytes())?;
    match sink {
        Sink::Plain(z) => {
            z.finish()?;
        }
        Sink::Sealed { zip, seal, outer } => {
            zip.finish()?;
            let gone = || Error::Failed("The archive was closed too soon.".into());
            seal.borrow_mut().take().ok_or_else(gone)?.finish()?;
            let mut outer = outer.borrow_mut().take().ok_or_else(gone)?;
            let mut outer_man = man.clone();
            outer_man.files = vec![];
            outer_man.data_dir = String::new();
            // How much of each says something too.
            outer_man.parts = man.parts.iter().map(|p| PartSummary { id: p.id.clone(), files: 0, bytes: 0 }).collect();
            outer.start_file(MANIFEST_NAME, SimpleFileOptions::default())?;
            outer.write_all(&serde_json::to_vec_pretty(&outer_man).map_err(|e| Error::Failed(e.to_string()))?)?;
            outer.finish()?;
        }
    }
    Ok(())
}

/// The newest step of each area of a server's database: the core's, the library's and every other area's. Each area
/// counts its own steps, so they are kept apart, and a restore checks them one by one.
pub(crate) fn area_steps(c: &Connection) -> Result<BTreeMap<String, i64>, Error> {
    let mut q = c.prepare("SELECT area, max(step) FROM migrations GROUP BY area")?;
    Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
}

/// Writes the working copy: only what was asked for, and no sign-ins. Without a password, nothing secret either. It
/// finishes with a `VACUUM INTO`, so what was deleted isn't still lying in free pages.
fn copy_database(
    o: &Options,
    f: &Folders,
    out: &Path,
    parts: &[&str],
    protected: bool,
) -> Result<BTreeMap<String, i64>, Error> {
    let raw = out.with_extension("raw");
    let live = f.data.join(wms_db::FILE);
    if !live.exists() {
        return Err(Error::Failed("The database can't be opened: this folder holds none.".into()));
    }
    snapshot_to(&live, &raw)?;
    let c = Connection::open(&raw)?;
    let steps = area_steps(&c)?;
    // A derived table, such as the search index, is left out: it is built again from the rest, and the tables it keeps
    // inside can't be emptied one by one without damaging it.
    let derived: Vec<String> = {
        let mut q = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL%'")?;
        q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for t in derived {
        c.execute_batch(&format!("DROP TABLE \"{}\"", t.replace('"', "\"\"")))?;
    }
    let tables: Vec<String> = {
        let mut q = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    let triggers: Vec<String> = {
        let mut q = c.prepare("SELECT name FROM sqlite_master WHERE type = 'trigger'")?;
        q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    c.pragma_update(None, "foreign_keys", false)?;
    // Triggers would fire while this deletes, and matter only to a live database.
    for t in triggers {
        c.execute_batch(&format!("DROP TRIGGER \"{}\"", t.replace('"', "\"\"")))?;
    }
    for t in &tables {
        if t == "migrations" || t == "sqlite_sequence" {
            continue;
        }
        let keep = table_part(t).is_some_and(|p| parts.contains(&p)) && !parts::never(t);
        if t == "settings" {
            if !keep {
                c.execute("DELETE FROM settings", [])?;
            }
        } else if !keep {
            c.execute_batch(&format!("DELETE FROM \"{t}\""))?;
        }
    }
    if !protected {
        strip_secrets(&c, &tables, &o.secret_settings, &o.scrub_settings)?;
    }
    c.execute("VACUUM INTO ?1", params![out.to_string_lossy()])?;
    drop(c);
    for ext in ["raw", "raw-wal", "raw-shm"] {
        let _ = fs::remove_file(out.with_extension(ext));
    }
    Ok(steps)
}

/// Leaves out what would let someone in or cost someone money.
fn strip_secrets(
    c: &Connection,
    tables: &[String],
    secret: &[String],
    scrub: &[(String, ScrubFn)],
) -> Result<(), Error> {
    if tables.iter().any(|t| t == "settings") {
        let all: Vec<(String, String)> = {
            let mut q = c.prepare("SELECT key, value FROM settings")?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
        };
        for (k, v) in all {
            if is_secret_setting(&k, secret) {
                c.execute("DELETE FROM settings WHERE key = ?1", [&k])?;
            } else if let Some((_, f)) = scrub.iter().find(|(n, _)| *n == k) {
                c.execute("UPDATE settings SET value = ?1 WHERE key = ?2", params![f(&v), k])?;
            } else {
                let clean = scrub_address(&v);
                if clean != v {
                    c.execute("UPDATE settings SET value = ?1 WHERE key = ?2", params![clean, k])?;
                }
            }
        }
    }
    if tables.iter().any(|t| t == "accounts") {
        c.execute("UPDATE accounts SET totp_secret = NULL, totp_on = 0, totp_last = 0, recovery_codes = NULL", [])?;
    }
    // A module's secrets are its API keys and passwords: an administrator enters them again.
    if tables.iter().any(|t| t == "module_settings") {
        c.execute("DELETE FROM module_settings WHERE secret = 1", [])?;
    }
    // The hub in the house: its address and secret are as good as a password.
    if tables.iter().any(|t| t == "notify_home") {
        c.execute("DELETE FROM notify_home", [])?;
    }
    // A webhook's address is often its password (the token is in the path), and its secret signs for this server. The
    // email address stays: it is only where the notes go.
    if tables.iter().any(|t| t == "notify_channels") {
        c.execute("UPDATE notify_channels SET webhook_on = 0, webhook_url = '', webhook_secret = ''", [])?;
    }
    // Push messages are signed with this server's own key; without it one is made, and devices ask for it again.
    if tables.iter().any(|t| t == "settings") {
        c.execute("DELETE FROM settings WHERE key = 'notify-push-key'", [])?;
    }
    if tables.iter().any(|t| t == "notify_devices") {
        c.execute("DELETE FROM notify_devices", [])?;
    }
    if tables.iter().any(|t| t == "convert_manager") {
        c.execute("UPDATE convert_manager SET api_key = ''", [])?;
    }
    // The relays' codes hold the keys that let this server in to them.
    if tables.iter().any(|t| t == "p2p_settings") {
        c.execute("UPDATE p2p_settings SET own_relays = '[]'", [])?;
    }
    // Without a password nothing that lets someone in is kept: links, whose rows go first as they point at them, and
    // the identity. The key other devices know this server by would let its holder stand in for it.
    for table in ["share_link_items", "share_links", "p2p_relay_servers", "p2p_relay_codes", "p2p_identity"] {
        if tables.iter().any(|t| t == table) {
            c.execute_batch(&format!("DELETE FROM {table}"))?;
        }
    }
    Ok(())
}

/// Takes a login out of an address, and values in its query that look like one.
pub(crate) fn scrub_address(v: &str) -> String {
    let Some(at) = v.find("://") else { return v.to_owned() };
    let (scheme, rest) = v.split_at(at + 3);
    // user:password@host
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let tail = match tail.split_once('?') {
        None => tail.to_owned(),
        Some((path, query)) => {
            let query: Vec<String> = query
                .split('&')
                .map(|pair| match pair.split_once('=') {
                    Some((k, _)) if secret_query_key(k) => format!("{k}="),
                    _ => pair.to_owned(),
                })
                .collect();
            format!("{path}?{}", query.join("&"))
        }
    };
    format!("{scheme}{authority}{tail}")
}

fn secret_query_key(k: &str) -> bool {
    let k = k.to_lowercase();
    ["token", "password", "passwd", "secret", "key", "auth"].iter().any(|s| k.ends_with(s))
        || matches!(k.as_str(), "pass" | "pwd" | "sig" | "st" | "username" | "user")
}

const PLAIN_README: &str = "WittyMediaServer backup

This holds your server's data and metadata, as of the date in manifest.json. To bring it
back, use Settings, Backup, or first-time setup, or: wittymediaserver backup restore <this file>

What isn't here, on purpose: your media files, modules' programs and the files they keep
(those are only in a backup with a password), game cores, BIOS files, logs, sign-ins, API keys, two-step sign-in secrets and share links. Passwords are
only ever kept as a hash, and it's still best to keep this file somewhere private.

metadata/ holds one plain text file for each title, if you made them. You can fix them by
hand, in this ZIP, before restoring. Anything else changed here stops the restore.
";

const PROTECTED_README: &str = "WittyMediaServer backup, protected with a password

Everything is inside payload.wmsenc, sealed with ChaCha20-Poly1305. It can't be opened or changed
without the password. To bring it back, use Settings, Backup, or first-time setup, or:
wittymediaserver backup restore <this file>

If you lose the password, nobody can open this file.
";
