// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Libraries of a kind a module scans (LIB-001), and files modules take in those the server scans itself: the
//! scanner's questions, put to the module host.
//!
//! Module API 7 asks about one file at a time (`scanIdentify`) and takes no hashes or pictures, so a batch of files is
//! as many calls, a few of them at once, and what the module claimed is kept until the scan asks for the items.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use futures_util::StreamExt;
use wms_core::Core;
use wms_library::{Boxed, Claimer, ModuleFile, ModuleInfo, ModuleItem, ScanModules, ScanNotes};
use wms_modules::{Folders, Identified, Identify, Modules, Unidentified};

/// How many files a module is asked about at once.
const AT_ONCE: usize = 8;

/// The longest a module may take to say what one file is.
const ANSWER_TIME: Duration = Duration::from_secs(30);

/// How many files in a row may go without an answer before the scan stops asking.
const SILENT_FILES: usize = 16;

/// The most files of one group in one item.
const GROUP_FILES: usize = 64;

/// The installed modules, as the scanner asks them.
pub(crate) struct ModuleScans {
    core: Core,
    /// The modules, once the server gives them.
    modules: Arc<OnceLock<Modules>>,
    /// What modules said so far in the scans going on, by library.
    scans: Mutex<HashMap<i64, Arc<Asking>>>,
}

/// One library's scan.
struct Asking {
    kind: &'static str,
    folders: Vec<PathBuf>,
    claims: Mutex<Vec<Claim>>,
    /// How many files in a row went without an answer.
    silent: AtomicUsize,
}

/// A file the module took, and what it said of it.
struct Claim {
    file: ModuleFile,
    /// The file's folder, relative to the library's folder.
    folder: String,
    said: Identified,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The library's folder a file is in, and where it is in it, with `/` between the parts.
fn relative<'a>(folders: &'a [PathBuf], path: &Path) -> Option<(&'a Path, String)> {
    let (folder, rel) = folders.iter().find_map(|f| Some((f.as_path(), path.strip_prefix(f).ok()?)))?;
    Some((folder, rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")))
}

/// What went wrong, for the owner.
fn words(why: &Unidentified) -> String {
    let p = why.problem();
    if p.detail.is_empty() { p.title.clone() } else { format!("{} ({})", p.title, p.detail) }
}

impl ModuleScans {
    pub(crate) fn new(core: Core, modules: Arc<OnceLock<Modules>>) -> ModuleScans {
        ModuleScans { core, modules, scans: Mutex::default() }
    }

    /// The scan of a library, begun with the first files asked about.
    async fn asking(&self, library: i64) -> Result<Arc<Asking>, String> {
        if let Some(a) = lock(&self.scans).get(&library) {
            return Ok(Arc::clone(a));
        }
        let lib = self.core.library_for_server(library).await.map_err(|e| e.to_string())?;
        let begun = Arc::new(Asking {
            kind: lib.kind.word(),
            folders: lib.folders.iter().map(PathBuf::from).collect(),
            claims: Mutex::default(),
            silent: AtomicUsize::new(0),
        });
        lock(&self.scans).insert(library, Arc::clone(&begun));
        Ok(begun)
    }
}

impl ScanModules for ModuleScans {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        Box::pin(async move {
            let Some(modules) = self.modules.get() else { return Ok(None) };
            let found = modules.scanned_by(kind).await.map_err(|e| e.to_string())?;
            Ok(found.map(|m| ModuleInfo { id: m.id, name: m.name, on: m.on, batch: false, hashes: Vec::new() }))
        })
    }

    fn claimers<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Vec<Claimer>, String>> {
        Box::pin(async move {
            let Some(modules) = self.modules.get() else { return Ok(Vec::new()) };
            let found = modules.claims(kind).await.map_err(|e| e.to_string())?;
            let claimer = |c: wms_modules::ScanClaims| Claimer {
                module: ModuleInfo { id: c.by.id, name: c.by.name, on: true, batch: false, hashes: Vec::new() },
                endings: c.endings,
            };
            Ok(found.into_iter().map(claimer).collect())
        })
    }

    fn identify<'a>(
        &'a self,
        module: &'a str,
        library: i64,
        _folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        Box::pin(async move {
            let modules = self.modules.get().ok_or("modules aren't running on this server")?;
            let scan = self.asking(library).await?;
            if done {
                return Ok(items(std::mem::take(&mut *lock(&scan.claims)), scan.kind));
            }
            let call = |file: &ModuleFile| {
                let (from, path) = relative(&scan.folders, &file.path).unwrap_or((Path::new(""), String::new()));
                let at = Folders { from, all: &scan.folders };
                let ask = Identify {
                    library: library.to_string(),
                    kind: scan.kind.to_owned(),
                    path,
                    size: i64::try_from(file.size).ok(),
                    // A time the file system doesn't have is 0.
                    modified: (file.mtime > 0).then(|| jiff::Timestamp::from_second(file.mtime).ok()).flatten(),
                    // None is worked out yet for a module that asks for them.
                    hashes: None,
                };
                async move { modules.identify(module, &ask, at, ANSWER_TIME).await }
            };
            let answers = ask(files, &scan.silent, heard, call).await?;
            let claimed = answers.into_iter().filter(|(_, said)| said.claim).map(|(file, said)| {
                let folder =
                    file.path.parent().and_then(|p| relative(&scan.folders, p)).map_or_else(String::new, |(_, p)| p);
                Claim { file, folder, said }
            });
            lock(&scan.claims).extend(claimed);
            Ok(Vec::new())
        })
    }

    fn ended(&self, library: i64) {
        lock(&self.scans).remove(&library);
        if let Some(modules) = self.modules.get() {
            modules.scan_ended(&library.to_string());
        }
    }
}

/// Asks about each file, a few at once, and gives those answered. One that got no answer is asked about once more, by
/// itself: a module that stops or hangs on one file takes down the others it was asked about with it. A file without
/// an answer after that, or that the module had a problem with, is told to `heard`.
///
/// # Errors
/// Why the module can't be asked any more: it is off, or [`SILENT_FILES`] files in a row got no answer.
async fn ask<A>(
    files: Vec<ModuleFile>,
    silent: &AtomicUsize,
    heard: &dyn ScanNotes,
    call: impl Fn(&ModuleFile) -> A,
) -> Result<Vec<(ModuleFile, Identified)>, String>
where
    A: Future<Output = Result<Identified, Unidentified>> + Send,
{
    let mut answers = Vec::new();
    let mut again = Vec::new();
    // What to do with one answer; the file comes back when there was none.
    let mut take = |file: ModuleFile, answer: Result<Identified, Unidentified>| {
        heard.answered();
        match answer {
            Ok(said) => {
                silent.store(0, Ordering::Relaxed);
                answers.push((file, said));
                Ok(None)
            }
            Err(why @ Unidentified::Off(_)) => Err(words(&why)),
            Err(why @ Unidentified::Refused(_)) => {
                silent.store(0, Ordering::Relaxed);
                heard.left(&file.path, &words(&why));
                Ok(None)
            }
            Err(why @ Unidentified::Silent(_)) => {
                if silent.fetch_add(1, Ordering::Relaxed) + 1 >= SILENT_FILES {
                    return Err(format!("it gave no answer for {SILENT_FILES} files in a row: {}", words(&why)));
                }
                Ok(Some((file, why)))
            }
        }
    };
    let calls: Vec<_> = files
        .into_iter()
        .map(|file| {
            let answer = call(&file);
            async move { (file, answer.await) }
        })
        .collect();
    let mut calls = futures_util::stream::iter(calls).buffer_unordered(AT_ONCE);
    while let Some((file, answer)) = calls.next().await {
        again.extend(take(file, answer)?.map(|(file, _)| file));
    }
    for file in again {
        let answer = call(&file).await;
        if let Some((file, why)) = take(file, answer)? {
            heard.left(&file.path, &words(&why));
        }
    }
    Ok(answers)
}

/// The items of what a module claimed: a file each, and one for the files of a group, in the order of their paths.
fn items(mut claims: Vec<Claim>, library_kind: &str) -> Vec<ModuleItem> {
    claims.sort_by(|a, b| a.file.path.cmp(&b.file.path));
    let mut out: Vec<ModuleItem> = Vec::new();
    let mut groups: HashMap<String, usize> = HashMap::new();
    for Claim { file, folder, said } in claims {
        // A name alone is a file beside this one. The folder is said too, as a group's files may be in several.
        let members = said.files.into_iter().map(|n| if n.contains('/') { n } else { format!("{folder}/{n}") });
        let title = said.title.unwrap_or_default();
        let group = said.group.filter(|g| !g.is_empty());
        let joined = group.as_ref().and_then(|g| groups.get(g).copied());
        // A group too large for an item goes on in another, so that no file is lost.
        if let Some(it) = joined.and_then(|n| out.get_mut(n)).filter(|it| it.files.len() < GROUP_FILES) {
            it.files.push(file.path);
            it.members.extend(members);
            if it.title.is_empty() {
                it.title = title;
            }
            continue;
        }
        if let Some(g) = &group {
            groups.insert(g.clone(), out.len());
        }
        let container = file.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        out.push(ModuleItem {
            // A module that scans one kind of thing may leave the kind out.
            kind: said.kind.filter(|k| !k.is_empty()).unwrap_or_else(|| library_kind.to_owned()),
            module_kind: said.module_kind.filter(|k| !k.is_empty()),
            title,
            size: file.size,
            mtime: file.mtime,
            container,
            members: members.collect(),
            files: vec![file.path],
            group,
            ..ModuleItem::default()
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use wms_modules::ModuleProblem;

    #[derive(Default)]
    struct Notes(AtomicUsize, Mutex<Vec<(PathBuf, String)>>);

    impl ScanNotes for Notes {
        fn answered(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        fn left(&self, file: &Path, why: &str) {
            lock(&self.1).push((file.to_owned(), why.to_owned()));
        }
    }

    fn file(name: &str) -> ModuleFile {
        ModuleFile { path: Path::new("/games").join(name), size: 1, mtime: 1, hashes: None }
    }

    fn silent() -> Unidentified {
        Unidentified::Silent(ModuleProblem::unreachable("gone"))
    }

    fn claim(path: &str, group: Option<&str>, files: &[&str]) -> Claim {
        let file = file(path);
        let folder = path.rsplit_once('/').map_or("", |(f, _)| f).to_owned();
        let files = files.iter().map(|f| (*f).to_owned()).collect();
        let said = Identified { claim: true, group: group.map(Into::into), files, ..Identified::default() };
        Claim { file, folder, said }
    }

    #[tokio::test]
    async fn a_file_without_an_answer_is_asked_about_once_more_by_itself_and_then_left() {
        let (notes, count) = (Notes::default(), AtomicUsize::new(0));
        let asked: Mutex<HashMap<PathBuf, usize>> = Mutex::default();
        let files = ["good.rom", "neighbour.rom", "bad.rom", "refused.rom"].map(file).to_vec();
        let answers = ask(files, &count, &notes, |f| {
            let times = {
                let mut all = lock(&asked);
                let n = all.entry(f.path.clone()).or_default();
                *n += 1;
                *n
            };
            let answer = match f.path.file_name().unwrap().to_str().unwrap() {
                "bad.rom" => Err(silent()),
                "neighbour.rom" if times == 1 => Err(silent()),
                "refused.rom" => Err(Unidentified::Refused(ModuleProblem::mismatch("not mine"))),
                _ => Ok(Identified { claim: true, ..Identified::default() }),
            };
            async move { answer }
        })
        .await
        .unwrap();
        let mut good: Vec<_> = answers.iter().map(|(f, _)| f.path.file_name().unwrap().to_str().unwrap()).collect();
        good.sort_unstable();
        assert_eq!(good, ["good.rom", "neighbour.rom"]);
        let left: Vec<_> = lock(&notes.1).iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(left, [PathBuf::from("/games/refused.rom"), PathBuf::from("/games/bad.rom")]);
        assert_eq!(notes.0.load(Ordering::Relaxed), 6, "each answer, or the lack of one, moves the scan");
        assert_eq!(lock(&asked)[Path::new("/games/refused.rom")], 1, "its own answer is its answer");
    }

    #[tokio::test]
    async fn a_module_that_is_off_or_never_answers_is_not_asked_about_every_file() {
        let asked = AtomicUsize::new(0);
        let files = || (0..500).map(|n| file(&format!("{n}.rom"))).collect::<Vec<_>>();
        let call = |why: Unidentified| {
            let asked = &asked;
            move |_: &ModuleFile| {
                let why = why.clone();
                async move {
                    asked.fetch_add(1, Ordering::Relaxed);
                    Err(why)
                }
            }
        };
        let (notes, count) = (Notes::default(), AtomicUsize::new(0));
        let why = ask(files(), &count, &notes, call(silent())).await.unwrap_err();
        assert!(why.contains("16 files in a row"), "{why}");
        assert!(asked.swap(0, Ordering::Relaxed) < SILENT_FILES + AT_ONCE);
        let off = Unidentified::Off(ModuleProblem::new(404, "WM5004", "The module is off", ""));
        assert_eq!(ask(files(), &AtomicUsize::new(0), &notes, call(off)).await.unwrap_err(), "The module is off");
        assert!(asked.load(Ordering::Relaxed) <= AT_ONCE);
    }

    #[test]
    fn a_group_is_one_item_with_the_files_each_of_its_files_named() {
        let out = items(
            vec![
                claim("b/two.bin", Some("quay"), &["two.cue"]),
                claim("a/one.bin", Some("quay"), &["a/one.cue"]),
                claim("lone.bin", Some(""), &["lone.cue"]),
            ],
            "games",
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].files, [PathBuf::from("/games/a/one.bin"), PathBuf::from("/games/b/two.bin")]);
        assert_eq!(out[0].members, ["a/one.cue", "b/two.cue"]);
        assert_eq!((out[0].kind.as_str(), out[0].container.as_str()), ("games", "bin"));
        assert_eq!(out[1].members, ["/lone.cue"], "beside a file in the library's own folder");
    }

    #[test]
    fn a_group_too_large_for_an_item_goes_on_in_another() {
        let many = (0..GROUP_FILES + 3).map(|n| claim(&format!("{n:03}.bin"), Some("all"), &[])).collect();
        let sizes: Vec<_> = items(many, "games").iter().map(|i| i.files.len()).collect();
        assert_eq!(sizes, [GROUP_FILES, 3]);
    }
}
