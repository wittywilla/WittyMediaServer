// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a module writes into a library's folder (`putLibraryFile`, `deleteLibraryFile`): into a library it holds, or
//! one an administrator picked for it in a setting of format `library` with `x-witty-access` `write`. A path stays
//! inside the folder, no link on the way is followed, a file that is there is never replaced, and a module deletes only
//! what it wrote itself.

use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    http::{HeaderMap, header},
};
use futures_util::StreamExt;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};
use tokio::io::AsyncWriteExt;
use witty_api::{
    Problem,
    host::{LibraryEntry, LibraryFileWritten, RatingValue},
};

use crate::{
    Inner,
    data::{self, Failed},
    folders::{library_folder, room_for},
    host::Call,
    manage::{Actor, note},
    scans::ScanAsker,
    server_calls::account,
};

/// How long a call waits for the scan of what it wrote before it answers that the item is still to come.
const QUICK: Duration = Duration::from_secs(30);

/// How often it looks meanwhile.
const STEP: Duration = Duration::from_millis(250);

/// The most names a path has.
const MOST_NAMES: usize = 8;

fn outside(why: &str) -> Problem {
    Problem::new(400, "WM4010", "Not a path inside the library", why)
        .fix("Give 1 to 8 plain names with / between them, none of them . or ..")
}

fn missing() -> Problem {
    Problem::new(404, "WM4001", "It isn't there", "there is no such file")
}

fn no_folder(why: &str) -> Problem {
    Problem::new(409, "WM4044", "The library takes no files", why)
}

fn no_such_file(file: &str) -> Problem {
    Problem::new(404, "WM4059", "The module wrote no such file", format!("{file:?}"))
        .fix("Write it with putLibraryFile first, and name it by the same path.")
}

fn exists() -> Problem {
    Problem::new(409, "WM4043", "That file is there already", "a file is never replaced")
}

/// How much arrives before the room left is looked at again: others write to the volume too.
const LOOK_AGAIN: u64 = 64 << 20;

fn too_full() -> Problem {
    let why = "it would leave the library's disk too little free space";
    Problem::new(507, "WM4045", "There is no room", why).fix("Free some space on that disk, then send it again.")
}

fn unwritten(e: &std::io::Error) -> Problem {
    if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) {
        return Problem::new(507, "WM4045", "There is no room", "the library's disk is full");
    }
    tracing::warn!(error = %e, "a module's file couldn't be written");
    Problem::new(
        500,
        "WM3004",
        "The server couldn't do that. Try again, or check Settings, Logs.",
        "the file couldn't be written",
    )
}

/// The names of a path, when it is one that stays inside a folder.
pub(crate) fn names(path: &str) -> Result<Vec<&str>, Problem> {
    let all: Vec<&str> = path.split('/').collect();
    if all.len() > MOST_NAMES {
        return Err(outside("the path has more than 8 names"));
    }
    let plain = |n: &&str| {
        !n.is_empty()
            && n.len() <= 255
            && !matches!(*n, "." | "..")
            && !n.contains(['\\', ':'])
            && !n.chars().any(char::is_control)
            // Windows takes these off the end of a name, so it would be another's, or `..`.
            && !(cfg!(windows) && n.ends_with(['.', ' ']))
    };
    if !all.iter().all(plain) {
        return Err(outside("a name in the path isn't a plain name"));
    }
    Ok(all)
}

/// Where `names` lead under `root`, going through real folders only. With `make`, those that aren't there are made.
/// What is at the end isn't looked at.
pub(crate) fn reach(root: &Path, names: &[&str], make: bool) -> Result<PathBuf, Problem> {
    let real_root = std::fs::canonicalize(root).map_err(|_| no_folder("its folder can't be opened now"))?;
    let Some((last, folders)) = names.split_last() else { return Err(outside("the path is empty")) };
    let mut at = root.to_path_buf();
    for name in folders {
        at.push(name);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(outside("something on the way is a link or a file")),
            Err(e) if e.kind() == ErrorKind::NotFound && make => match std::fs::create_dir(&at) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(unwritten(&e)),
                _ => {}
            },
            Err(_) => return Err(missing()),
        }
    }
    // Looked at again as the disk has it, so nothing that changed on the way leads out.
    let real = std::fs::canonicalize(&at).map_err(|_| missing())?;
    if !real.starts_with(&real_root) {
        return Err(outside("the path leads out of the library's folder"));
    }
    Ok(at.join(last))
}

/// Puts what was written at `part` in place as `target`, which must not be there.
fn place(part: &Path, target: &Path) -> Result<(), Problem> {
    let done = match std::fs::hard_link(part, target) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(exists()),
        // A file system with no hard links: the name is taken first, so nothing that is there is written over.
        Err(_) => match std::fs::OpenOptions::new().write(true).create_new(true).open(target) {
            Ok(_) => std::fs::rename(part, target).map_err(|e| unwritten(&e)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(exists()),
            Err(e) => Err(unwritten(&e)),
        },
        Ok(()) => Ok(()),
    };
    let _ = std::fs::remove_file(part);
    done
}

/// Writes exactly `length` bytes of `data` to a new file.
async fn receive(part: &Path, data: Body, length: u64) -> Result<(), Problem> {
    let wrong = || Problem::mismatch("the body isn't as long as Content-Length says");
    let mut file =
        tokio::fs::OpenOptions::new().write(true).create_new(true).open(part).await.map_err(|e| unwritten(&e))?;
    let (mut stream, mut got, mut look) = (data.into_data_stream(), 0_u64, LOOK_AGAIN);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| wrong())?;
        got = got.saturating_add(chunk.len() as u64);
        if got > length {
            return Err(wrong());
        }
        if got >= look {
            look = got.saturating_add(LOOK_AGAIN);
            let (folder, left) = (part.parent().map(Path::to_path_buf), length - got + chunk.len() as u64);
            if !apart(move || Ok(folder.is_some_and(|f| room_for(&f, left)))).await? {
                return Err(too_full());
            }
        }
        file.write_all(&chunk).await.map_err(|e| unwritten(&e))?;
    }
    if got != length {
        return Err(wrong());
    }
    file.flush().await.map_err(|e| unwritten(&e))?;
    file.sync_all().await.map_err(|e| unwritten(&e))
}

async fn apart<T: Send + 'static>(work: impl FnOnce() -> Result<T, Problem> + Send + 'static) -> Result<T, Problem> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|e| {
        Problem::new(500, "WM3004", "The server couldn't do that. Try again, or check Settings, Logs.", e.to_string())
    })?
}

/// Held while a module's file is put in its place with its rating.
static PLACING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Inner {
    /// Whether an administrator picked this library for the module to write into.
    async fn picked_library(&self, c: &Call, library: i64) -> Result<bool, Problem> {
        let m = self.module_of(c)?;
        let Some(schema) = m.settings.clone() else { return Ok(false) };
        let module = c.module.clone();
        let kept = self.db.read(move |db| data::server_kept(db, &module)).await?;
        Ok(kept.iter().any(|(key, value)| {
            let p = &schema.0["properties"][key];
            p["format"] == "library"
                && p["x-witty-access"] == "write"
                && (value.as_i64() == Some(library) || value.as_str() == Some(library.to_string().as_str()))
        }))
    }

    /// A library the calling module may write files into: its number, and its folders.
    async fn writable(&self, c: &Call, library: &str) -> Result<(i64, Vec<PathBuf>), Problem> {
        let none = || Problem::new(404, "WM4001", "It isn't there", format!("there is no library {library:?}"));
        let id = library.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == library).ok_or_else(none)?;
        let held = self.holder(library).await?.as_deref() == Some(c.module.as_str());
        let picked = !held && self.picked_library(c, id).await?;
        let place = self.catalogue()?.place(id).await?.ok_or_else(none)?;
        if !held && !picked {
            let why = "the module neither holds this library nor was given it";
            return Err(Problem::new(403, "WM4048", "Not the module's library", why));
        }
        if place.read_only {
            return Err(no_folder("the library is read-only"));
        }
        if place.folders.is_empty() {
            return Err(no_folder("the library has no folder"));
        }
        // Never into the server's own folder, whatever an administrator made a library of.
        let (folders, own) = (place.folders, self.own_folder());
        let folders: Vec<PathBuf> = apart(move || {
            let all = folders.into_iter().map(PathBuf::from);
            // One whose drive is away is refused where it is used.
            Ok(all.filter(|f| !f.exists() || library_folder(f, &own).is_some()).collect())
        })
        .await?;
        if folders.is_empty() {
            return Err(no_folder("its folder is the server's own"));
        }
        Ok((id, folders))
    }

    /// Keeps a line of the module manager's log of what a module did with a file.
    pub(crate) async fn note_file(&self, c: &Call, what: &'static str, detail: String) -> Result<(), Problem> {
        let (module, by) = (c.module.clone(), Actor(c.person.as_ref().map(|p| p.name.clone())));
        let write = self.db.write(move |tx| note(tx, &module, what, None, &by, Some(&detail)).map_err(Failed::Db));
        Ok(write.await?)
    }

    /// `putLibraryFile`.
    pub(crate) async fn put_library_file(
        &self,
        c: &Call,
        headers: &HeaderMap,
        library: &str,
        path: &str,
        rating: Option<RatingValue>,
        data: Body,
    ) -> Result<(u16, LibraryFileWritten), Problem> {
        let length = headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let length = length
            .ok_or_else(|| Problem::new(411, "WM4047", "Say how long the file is", "Content-Length is needed"))?;
        let most = self.module_of(c)?.manifest.library_file_most();
        if length > most {
            let why = format!("a file of this module's is at most {most} bytes");
            return Err(Problem::new(413, "WM4046", "The file is too large", why));
        }
        let parts: Vec<String> = names(path)?.into_iter().map(str::to_owned).collect();
        let (id, folders) = self.writable(c, library).await?;
        let root = folders[0].clone();
        let (at, inside) = (root.clone(), parts.clone());
        let target = apart(move || {
            let inside: Vec<&str> = inside.iter().map(String::as_str).collect();
            let target = reach(&at, &inside, true)?;
            if std::fs::symlink_metadata(&target).is_ok() {
                return Err(exists());
            }
            if !target.parent().is_some_and(|folder| room_for(folder, length)) {
                return Err(too_full());
            }
            Ok(target)
        })
        .await?;
        let part = target.with_file_name(format!(".wms-part-{}", &witty_hostkit::secret()[..12]));
        if let Err(e) = receive(&part, data, length).await {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(e);
        }
        // What a file is rated is known before it is there, or a scan could make an item of it that anyone sees. One is
        // placed at a time, so that nobody else's rating is taken for its own.
        let placing = PLACING.lock().await;
        let there = target.clone();
        let taken = apart(move || Ok(std::fs::symlink_metadata(&there).is_ok())).await;
        let rate = match taken {
            Ok(true) => Err(exists()),
            Ok(false) => self.catalogue()?.rate_file(target.clone(), rating).await,
            Err(e) => Err(e),
        };
        if let Err(e) = rate {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(e);
        }
        let (from, to, at, inside) = (part, target.clone(), root.clone(), parts.clone());
        apart(move || {
            // The body may have taken long: the way there is looked at again.
            let inside: Vec<&str> = inside.iter().map(String::as_str).collect();
            if let Err(e) = reach(&at, &inside, false) {
                let _ = std::fs::remove_file(&from);
                return Err(e);
            }
            place(&from, &to)
        })
        .await?;
        drop(placing);
        let (module, rel) = (c.module.clone(), parts.join("/"));
        let (row, folder) = (rel.clone(), root.to_string_lossy().into_owned());
        let kept = self.db.write(move |tx| {
            tx.execute(
                "INSERT INTO module_files (library, path, root, module, written_at) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (library, path) DO UPDATE SET root = ?3, module = ?4, written_at = ?5",
                params![id, row, folder, module, Timestamp::now().as_second()],
            )?;
            Ok::<_, Failed>(())
        });
        if let Err(e) = kept.await {
            // A file nobody is known to have written could never be taken away by the module.
            let _ = tokio::fs::remove_file(&target).await;
            return Err(e.into());
        }
        self.note_file(c, "file-written", format!("library {id}: {rel}")).await?;
        self.scanned(c, id, &target).await
    }

    /// The files this module wrote into a library: each by its place in it, with the folder it went into.
    async fn written(&self, c: &Call, library: i64) -> Result<HashMap<String, String>, Problem> {
        let module = c.module.clone();
        let read = self.db.read(move |db| {
            let sql = "SELECT path, root FROM module_files WHERE library = ?1 AND module = ?2";
            let mut q = db.prepare_cached(sql)?;
            let rows = q.query_map(params![library, module], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok::<_, Failed>(rows.collect::<Result<_, _>>()?)
        });
        Ok(read.await?)
    }

    /// Makes the `file` of each entry of `putLibraryItems` the whole path of the file it names, which must be one this
    /// module wrote into the library and that is still there.
    pub(crate) async fn find_entry_files(
        &self,
        c: &Call,
        library: &str,
        entries: &mut [LibraryEntry],
    ) -> Result<(), Problem> {
        if entries.iter().all(|e| e.file.is_none()) {
            return Ok(());
        }
        let id: i64 = library.parse().map_err(|_| no_such_file(library))?;
        let place = self.catalogue()?.place(id).await?.ok_or_else(|| no_such_file(library))?;
        let written = self.written(c, id).await?;
        let mut asked: Vec<Option<String>> = entries.iter().map(|e| e.file.clone()).collect();
        let found = apart(move || {
            for file in &mut asked {
                let Some(rel) = file else { continue };
                let root = written.get(rel.as_str()).filter(|root| place.folders.contains(root));
                let parts = names(rel).ok();
                let target = root.zip(parts).and_then(|(root, parts)| reach(Path::new(root), &parts, false).ok());
                let target = target.filter(|t| std::fs::symlink_metadata(t).is_ok_and(|m| m.is_file()));
                *rel = target.ok_or_else(|| no_such_file(rel))?.to_string_lossy().into_owned();
            }
            Ok(asked)
        })
        .await?;
        entries.iter_mut().zip(found).for_each(|(e, file)| e.file = file);
        Ok(())
    }

    /// Has the library scanned when a file the module wrote there is no item's.
    pub(crate) async fn scan_loose_files(&self, c: &Call, library: &str) -> Result<(), Problem> {
        let Ok(id) = library.parse::<i64>() else { return Ok(()) };
        for (rel, root) in self.written(c, id).await? {
            let mut file = PathBuf::from(root);
            rel.split('/').for_each(|name| file.push(name));
            if file.is_file() && self.catalogue()?.item_at(file).await?.is_none() {
                let Some(scans) = self.scans.get() else { return Ok(()) };
                let name = self.module_of(c)?.manifest.name.clone();
                let person = c.person.as_ref().map(|p| account(&p.id)).transpose()?;
                if let Err(error) = scans.start(id, ScanAsker { module: c.module.clone(), name, person }).await {
                    tracing::warn!(module = c.module, library = id, %error, "what a module let go of couldn't be scanned now");
                }
                return Ok(());
            }
        }
        Ok(())
    }

    /// Has the library scanned, and answers with the item when that doesn't take long.
    async fn scanned(&self, c: &Call, library: i64, file: &Path) -> Result<(u16, LibraryFileWritten), Problem> {
        let pending = || Ok((202, LibraryFileWritten { item: None, pending: Some(true) }));
        let Some(scans) = self.scans.get() else { return pending() };
        let name = self.module_of(c)?.manifest.name.clone();
        let person = c.person.as_ref().map(|p| account(&p.id)).transpose()?;
        if let Err(error) = scans.start(library, ScanAsker { module: c.module.clone(), name, person }).await {
            tracing::warn!(module = c.module, library, %error, "what a module wrote couldn't be scanned now");
            return pending();
        }
        let began = Instant::now();
        loop {
            let running = scans.now(library).running;
            if let Some(id) = self.catalogue()?.item_at(file.to_path_buf()).await? {
                let item = self.get_item(c, &id, false).await?;
                return Ok((201, LibraryFileWritten { item: Some(item), pending: None }));
            }
            if !running || began.elapsed() >= QUICK {
                return pending();
            }
            tokio::time::sleep(STEP).await;
        }
    }

    /// `deleteLibraryFile`. Whatever the module didn't write answers as what isn't there.
    pub(crate) async fn delete_library_file(&self, c: &Call, library: &str, path: &str) -> Result<(), Problem> {
        let parts: Vec<String> = names(path)?.into_iter().map(str::to_owned).collect();
        let (id, folders) = self.writable(c, library).await?;
        let rel = parts.join("/");
        let row = rel.clone();
        let wrote = self.db.read(move |db| {
            let sql = "SELECT module, root FROM module_files WHERE library = ?1 AND path = ?2";
            let found = db.query_row(sql, params![id, row], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
            Ok::<_, Failed>(found.optional()?)
        });
        let root = match wrote.await? {
            Some((module, root)) if module == c.module => PathBuf::from(root),
            _ => return Err(missing()),
        };
        // The folder it went into must still be the library's.
        if !folders.contains(&root) {
            return Err(missing());
        }
        let target = apart(move || {
            let inside: Vec<&str> = parts.iter().map(String::as_str).collect();
            let target = reach(&root, &inside, false)?;
            if !std::fs::symlink_metadata(&target).is_ok_and(|m| m.is_file()) {
                return Err(missing());
            }
            std::fs::remove_file(&target).map_err(|e| unwritten(&e))?;
            Ok(target)
        })
        .await?;
        let row = rel.clone();
        let gone = self.db.write(move |tx| {
            tx.execute("DELETE FROM module_files WHERE library = ?1 AND path = ?2", params![id, row])?;
            Ok::<_, Failed>(())
        });
        gone.await?;
        self.note_file(c, "file-deleted", format!("library {id}: {rel}")).await?;
        let placing = PLACING.lock().await;
        let there = target.clone();
        if !apart(move || Ok(std::fs::symlink_metadata(&there).is_ok())).await? {
            self.catalogue()?.rate_file(target.clone(), None).await?;
        }
        drop(placing);
        self.catalogue()?.take_out_at(target).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_path_inside_is_one() {
        assert_eq!(names("a/b c/d.mp3").unwrap(), ["a", "b c", "d.mp3"]);
        for bad in ["", "/a", "a/", "a//b", ".", "..", "a/../b", "a\\b", "c:x", "a\0b", "1/2/3/4/5/6/7/8/9"] {
            assert_eq!(names(bad).unwrap_err().code, "WM4010", "{bad:?}");
        }
    }

    #[test]
    fn a_path_goes_through_real_folders_and_nothing_is_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(&root).unwrap();
        let target = reach(&root, &["show", "one.mp3"], true).unwrap();
        assert!(root.join("show").is_dir() && target == root.join("show").join("one.mp3"));
        assert_eq!(reach(&root, &["gone", "one.mp3"], false).unwrap_err().status, 404);
        std::fs::write(&target, b"theirs").unwrap();
        let part = root.join("show").join(".part");
        std::fs::write(&part, b"mine").unwrap();
        assert_eq!(place(&part, &target).unwrap_err().code, "WM4043");
        assert_eq!(std::fs::read(&target).unwrap(), b"theirs");
        assert!(!part.exists());
        assert_eq!(reach(&dir.path().join("nothing"), &["a"], true).unwrap_err().code, "WM4044");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), root.join("out")).unwrap();
            assert_eq!(reach(&root, &["out", "one.mp3"], true).unwrap_err().code, "WM4010");
        }
    }
}
