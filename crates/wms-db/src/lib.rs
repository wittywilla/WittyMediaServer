// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's SQLite database.
//!
//! Writes go through one connection, one after another, each in a transaction of its own. Reads run beside them on a
//! few connections that can't write. So a write never fails because another one is under way, and nothing outside
//! this crate has to know about locks.

mod areas;
mod logged;
mod migrate;

pub use logged::{failure_level, report};

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

pub use areas::{Area, Rebuild, build, core_area, newest};
pub use rusqlite;

/// The database's file in the data folder.
pub const FILE: &str = "server.db";

/// Marks a file as this server's: "WITY".
const APPLICATION_ID: i32 = 0x5749_5459;

/// How many reads run at once.
const READERS: usize = 4;

/// Why the database can't be used.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// SQLite refused something.
    #[error("the database: {0}")]
    Sqlite(rusqlite::Error),
    /// A file or folder couldn't be used.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The folder belongs to a 0.9 server.
    #[error(
        "{0} holds the data of a WittyMediaServer from before 0.10, which this version can't use. Nothing in it was \
         changed. Choose another folder with --data."
    )]
    OldServer(PathBuf),
    /// The file is some other program's.
    #[error("{0} is a database, but not one of WittyMediaServer's. Nothing in it was changed.")]
    Foreign(PathBuf),
    /// The database was used by a newer server.
    #[error(
        "The database was made by a newer WittyMediaServer ({area} step {found}; this one knows {known}). Update the \
         server."
    )]
    Newer {
        /// Whose tables.
        area: &'static str,
        /// The step the database is at.
        found: i64,
        /// The newest step this server has.
        known: i64,
    },
    /// The steps in the database aren't the ones this server has.
    #[error("Step {1} of the database's {0} tables isn't the one this server knows. It was made by a test version.")]
    Changed(&'static str, i64),
    /// Another server has the folder open.
    #[error("Another WittyMediaServer is already using {0}.")]
    InUse(PathBuf),
    /// The work was cut off because the server is stopping, or it panicked.
    #[error("the database's work was cut off")]
    Stopped,
}

/// The open database. Cloning it is cheap, and every clone is the same database.
#[derive(Debug, Clone)]
pub struct Db {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    path: PathBuf,
    writer: Arc<tokio::sync::Mutex<Connection>>,
    readers: Mutex<Vec<Connection>>,
    turns: tokio::sync::Semaphore,
    /// The areas whose steps have run on this database, the core's first: what this server knows.
    areas: Mutex<Vec<Area>>,
    /// Held for as long as the database is open, so that no other server uses the folder.
    _lock: std::fs::File,
}

/// Makes the data folder, closed to other accounts, if it isn't there. Refuses one that belongs to a 0.9 server.
/// Nothing may be written in the folder before this.
pub fn prepare_folder(folder: &Path) -> Result<(), Error> {
    if folder.join("wms.db").exists() {
        return Err(Error::OldServer(folder.into()));
    }
    private_folder(folder)
}

/// The area of the tables every server has: accounts, sessions, settings, libraries and tasks.
pub const CORE: &str = "core";

impl Db {
    /// Opens the database in `folder`, making both if they aren't there, and brings it up to date.
    pub fn open(folder: &Path) -> Result<Db, Error> {
        prepare_folder(folder)?;
        let lock = lock(folder)?;
        let path = folder.join(FILE);
        let new = !path.exists();
        if new {
            private_file(&path)?;
        }
        let mut writer = Connection::open(&path)?;
        let id: i32 = writer.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let tables: i64 = writer.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
        if tables > 0 && id != APPLICATION_ID {
            return Err(Error::Foreign(path));
        }
        if id != APPLICATION_ID {
            writer.pragma_update(None, "application_id", APPLICATION_ID)?;
        }
        writer.pragma_update(None, "journal_mode", "WAL")?;
        prepare(&writer)?;
        migrate::run(&mut writer, CORE, migrate::STEPS, (!new).then_some(folder))?;
        Ok(Db {
            inner: Arc::new(Inner {
                path,
                writer: Arc::new(tokio::sync::Mutex::new(writer)),
                readers: Mutex::new(Vec::new()),
                turns: tokio::sync::Semaphore::new(READERS),
                areas: Mutex::new(vec![core_area()]),
                _lock: lock,
            }),
        })
    }

    /// Brings one area's tables up to date: a crate that keeps tables of its own calls this once, as it starts, with
    /// its own steps. Each area counts its steps apart, so areas never take each other's numbers. `area` is the crate's
    /// name without `wms-`, such as `library`. A copy of the database is kept first if there's anything to run.
    pub async fn steps(&self, area: &'static str, steps: &'static [&'static str]) -> Result<(), Error> {
        self.area(Area::new(area, steps)).await
    }

    /// The same as [`Db::steps`], for an area with more to say about itself, such as how its search index is filled
    /// again. The area is remembered: a backup restored into this server is built from every area that has started,
    /// see [`Db::areas`].
    pub async fn area(&self, area: Area) -> Result<(), Error> {
        let mut writer = Arc::clone(&self.inner.writer).lock_owned().await;
        let folder = self.inner.path.parent().map(Path::to_path_buf);
        blocking(move || migrate::run(&mut writer, area.name, area.steps, folder.as_deref())).await?;
        let mut known = self.inner.areas.lock().unwrap_or_else(PoisonError::into_inner);
        match known.iter_mut().find(|a| a.name == area.name) {
            Some(same) => *same = area,
            None => known.push(area),
        }
        Ok(())
    }

    /// The areas this server knows, the core's first: every one whose steps have run on this database. A backup is
    /// only restored into a server that knows all the areas in it.
    pub fn areas(&self) -> Vec<Area> {
        self.inner.areas.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Reads, without waiting for writes.
    pub async fn read<T, E>(&self, work: impl FnOnce(&Connection) -> Result<T, E> + Send + 'static) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<Error> + Send + 'static,
    {
        let erased: Box<dyn FnOnce(&Connection) -> Erased + Send> = Box::new(move |c| erase(work(c)));
        match self.read_erased(erased).await {
            Ok(done) => unerase(done),
            Err(error) => Err(error.into()),
        }
    }

    /// Writes, in a transaction that's kept only if `work` succeeds. Writes happen in the order they're asked for.
    pub async fn write<T, E>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<Error> + Send + 'static,
    {
        let erased: Box<dyn FnOnce(&Transaction<'_>) -> Erased + Send> = Box::new(move |tx| erase(work(tx)));
        match self.write_erased(erased).await {
            Ok(done) => unerase(done),
            Err(error) => Err(error.into()),
        }
    }

    // What `read` and `write` do, once for every kind of work: the code isn't repeated for each caller.
    #[inline(never)]
    async fn read_erased(&self, work: Box<dyn FnOnce(&Connection) -> Erased + Send>) -> Result<Erased, Error> {
        let _turn = self.inner.turns.acquire().await.map_err(|_| Error::Stopped)?;
        let db = self.clone();
        blocking(move || db.read_now(|c| Ok(work(c)))).await
    }

    /// Reads on this thread, for a question that can't wait: one row or two, found by their key. Everything else is
    /// [`Db::read`]'s, which keeps a long question off the threads that answer requests.
    pub fn read_now<T, E: From<Error>>(&self, work: impl FnOnce(&Connection) -> Result<T, E>) -> Result<T, E> {
        let idle = || self.inner.readers.lock().unwrap_or_else(PoisonError::into_inner);
        // Taken out in a statement of its own, so the list isn't locked while a connection is opened.
        let kept = idle().pop();
        let connection = match kept {
            Some(connection) => connection,
            None => reader(&self.inner.path)?,
        };
        let result = work(&connection);
        let mut idle = idle();
        if idle.len() < READERS {
            idle.push(connection);
        }
        drop(idle);
        result
    }

    #[inline(never)]
    async fn write_erased(&self, work: Box<dyn FnOnce(&Transaction<'_>) -> Erased + Send>) -> Result<Erased, Error> {
        let mut writer = Arc::clone(&self.inner.writer).lock_owned().await;
        blocking(move || {
            let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate).map_err(Error::from)?;
            let value = work(&tx);
            if value.is_ok() {
                tx.commit().map_err(Error::from)?;
            }
            Ok(value)
        })
        .await
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        logged::report(&error);
        Error::Sqlite(error)
    }
}

/// What work answered, without its types: its value, or its error.
type Erased = Result<Box<dyn std::any::Any + Send>, Box<dyn std::any::Any + Send>>;

fn erase<T: Send + 'static, E: Send + 'static>(done: Result<T, E>) -> Erased {
    match done {
        Ok(value) => Ok(Box::new(value)),
        Err(error) => Err(Box::new(error)),
    }
}

fn unerase<T: 'static, E: From<Error> + 'static>(done: Erased) -> Result<T, E> {
    match done {
        Ok(value) => value.downcast::<T>().map(|v| *v).map_err(|_| Error::Stopped.into()),
        Err(error) => Err(error.downcast::<E>().map_or_else(|_| Error::Stopped.into(), |e| *e)),
    }
}

async fn blocking<T, E>(work: impl FnOnce() -> Result<T, E> + Send + 'static) -> Result<T, E>
where
    T: Send + 'static,
    E: From<Error> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => {
            tracing::error!(%error, "work on the database was cut off");
            Err(Error::Stopped.into())
        }
    }
}

fn reader(path: &Path) -> Result<Connection, Error> {
    let connection =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    prepare(&connection)?;
    Ok(connection)
}

fn prepare(connection: &Connection) -> Result<(), Error> {
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    // Don't believe the file: a crafted one could otherwise run functions from its schema.
    connection.pragma_update(None, "trusted_schema", false)?;
    // 1 MB each. The system already keeps the file in memory as well, and small machines have little to spare.
    connection.pragma_update(None, "cache_size", -1024)?;
    Ok(())
}

fn lock(folder: &Path) -> Result<std::fs::File, Error> {
    let path = folder.join("server.lock");
    let io = |source| Error::Io { path: path.clone(), source };
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(io)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::InUse(folder.into())),
        Err(std::fs::TryLockError::Error(source)) => Err(io(source)),
    }
}

/// Makes the folder if needed, and keeps other accounts of this computer out of a new one. On Windows the folder it's
/// in decides who gets in.
fn private_folder(folder: &Path) -> Result<(), Error> {
    if folder.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder).map_err(|source| Error::Io { path: folder.into(), source })
}

/// Makes an empty file that only the server's own account can read, as it will hold password hashes. SQLite gives the
/// files it keeps beside it the same permissions.
fn private_file(path: &Path) -> Result<(), Error> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map(drop).map_err(|source| Error::Io { path: path.into(), source })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn set(db: &Db, key: &'static str, fail: bool) -> Result<(), Error> {
        db.write(move |tx| {
            tx.execute("INSERT INTO settings (key, value) VALUES (?1, 'x')", [key])?;
            if fail { Err(Error::Stopped) } else { Ok(()) }
        })
        .await
    }

    async fn count(db: &Db) -> i64 {
        let read = db.read(|c| Ok::<i64, Error>(c.query_row("SELECT count(*) FROM settings", [], |r| r.get(0))?));
        read.await.expect("count")
    }

    #[tokio::test]
    async fn a_write_that_fails_leaves_nothing() {
        let dir = tempfile::tempdir().expect("folder");
        let db = Db::open(dir.path()).expect("open");
        set(&db, "a", false).await.expect("write");
        set(&db, "b", true).await.expect_err("fails");
        assert_eq!(count(&db).await, 1);
    }

    #[tokio::test]
    async fn many_writers_and_readers_never_meet_a_lock() {
        let dir = tempfile::tempdir().expect("folder");
        let db = Db::open(dir.path()).expect("open");
        let mut tasks = tokio::task::JoinSet::new();
        for n in 0..200 {
            let db = db.clone();
            tasks.spawn(async move {
                let write = db.write(move |tx| {
                    tx.execute("INSERT INTO settings (key, value) VALUES (?1, '')", [n.to_string()])?;
                    Ok::<(), Error>(())
                });
                write.await.expect("write");
                count(&db).await;
            });
        }
        while let Some(done) = tasks.join_next().await {
            done.expect("no panic");
        }
        assert_eq!(count(&db).await, 200);
    }

    #[tokio::test]
    async fn every_connection_keeps_to_the_same_settings() {
        fn settings(c: &Connection) -> Result<(String, i64, i64, i64), Error> {
            let number = |name: &str| c.pragma_query_value(None, name, |r| r.get::<_, i64>(0)).map_err(Error::from);
            let journal = c.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
            Ok((journal, number("busy_timeout")?, number("foreign_keys")?, number("synchronous")?))
        }
        let folder = tempfile::tempdir().expect("folder");
        let db = Db::open(folder.path()).expect("database");
        // A write-ahead log, five seconds of patience, foreign keys on, and NORMAL (1) syncing.
        let expected = ("wal".to_owned(), 5000, 1, 1);
        assert_eq!(db.write(|tx| settings(tx)).await.expect("the writer"), expected);
        assert_eq!(db.read(settings).await.expect("a reader"), expected);
        assert!(folder.path().join(FILE).is_file());
    }

    #[tokio::test]
    async fn a_reader_cannot_write() {
        let dir = tempfile::tempdir().expect("folder");
        let db = Db::open(dir.path()).expect("open");
        let result = db.read(|c| Ok::<usize, Error>(c.execute("DELETE FROM settings", [])?)).await;
        assert!(result.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn other_accounts_cannot_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("folder");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).expect("an open folder");
        let db = Db::open(dir.path()).expect("open");
        set(&db, "a", false).await.expect("write");
        for file in ["server.db", "server.db-wal", "server.db-shm"] {
            let mode = std::fs::metadata(dir.path().join(file)).expect("file").permissions().mode();
            assert_eq!(mode & 0o077, 0, "{file}");
        }
    }

    #[test]
    fn only_one_server_uses_a_folder() {
        let dir = tempfile::tempdir().expect("folder");
        let first = Db::open(dir.path()).expect("open");
        assert!(matches!(Db::open(dir.path()), Err(Error::InUse(_))));
        drop(first);
        Db::open(dir.path()).expect("open again");
    }

    #[test]
    fn other_databases_are_left_alone() {
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join(FILE);
        Connection::open(&path).expect("open").execute_batch("CREATE TABLE theirs (x)").expect("make");
        let before = std::fs::read(&path).expect("read");
        assert!(matches!(Db::open(dir.path()), Err(Error::Foreign(_))));
        assert_eq!(std::fs::read(&path).expect("read"), before);

        let old = tempfile::tempdir().expect("folder");
        std::fs::write(old.path().join("wms.db"), "0.9").expect("write");
        assert!(matches!(Db::open(old.path()), Err(Error::OldServer(_))));
        assert_eq!(std::fs::read_dir(old.path()).expect("list").count(), 1, "nothing was added");
    }
}
