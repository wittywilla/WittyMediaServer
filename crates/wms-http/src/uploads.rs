// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files sent for a page's upload action: `POST /api/v2/uploads?action=<screen>/<name>`.
//!
//! The page last sent to the person for that screen has to have offered an upload action of that name. Its `accept`
//! says which types it takes (415 otherwise) and its `maxMb` is the most it takes, checked on the body as it arrives.
//! The file is written to a temporary folder as it comes, never held in memory, and the answer is a ticket. The
//! action's command is then run with that ticket as `params.upload`: the ticket is checked before the command runs,
//! and works once, within an hour, for the same account and the same command. The file is deleted when the command is
//! done with it, or after the hour.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, Method, StatusCode, header};
use tempfile::{NamedTempFile, TempDir};
use tokio::io::AsyncWriteExt;
use wms_api::{
    Host, OPERATIONS, Problem,
    rt::{DRAIN_MOST, Upload},
};
use wms_modules::{UploadMeta, UploadReader};

use crate::App;

/// How long a file waits for its command.
pub(crate) const KEPT: Duration = Duration::from_secs(3600);
/// How long a file a module's command was given stays readable to the module after the command answered. Never past
/// [`KEPT`] from when it was sent.
const AFTER_ANSWER: Duration = Duration::from_secs(600);
/// How many files one account can have waiting.
const PER_ACCOUNT: usize = 4;
/// How many files can wait in all.
const IN_ALL: usize = 64;
/// How long a sender may go without sending anything.
const SILENT: Duration = Duration::from_secs(60);
/// The longest a file's name is kept.
const NAME_MOST: usize = 200;

/// The files waiting, each under a ticket that only its account can take it with, for the command it was sent for.
#[derive(Debug, Clone, Default)]
pub(crate) struct Uploads {
    store: Arc<Mutex<Store>>,
    /// Seconds the clock is ahead, for tests to pass time without waiting. Nothing but a test changes it.
    skew: Arc<AtomicU64>,
}

#[derive(Debug, Default)]
struct Store {
    /// Made when the first file comes, in the system's place for temporary files, and gone with the server.
    dir: Option<TempDir>,
    waiting: HashMap<String, Waiting>,
}

#[derive(Debug)]
struct Waiting {
    account: i64,
    op: String,
    file: NamedTempFile,
    meta: UploadMeta,
    /// When it goes, whatever is left to do with it.
    until: Instant,
    /// The module whose command took it, once one has: only that module can read it. A server command's file is
    /// the command's own and isn't kept here once taken.
    module: Option<String>,
    taken: bool,
}

/// A file a command took. A server command's file is deleted when this is dropped. A module's stays for the module
/// to read, until ten minutes after the command answered (this being dropped).
#[derive(Debug)]
pub(crate) struct Taken {
    uploads: Uploads,
    ticket: String,
    module: Option<String>,
    /// A server command's file, deleted with this.
    _own: Option<NamedTempFile>,
    path: PathBuf,
    pub size: u64,
}

impl Taken {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        if self.module.is_some() {
            self.uploads.answered(&self.ticket);
        }
    }
}

/// Why a file can't be kept.
#[derive(Debug)]
pub(crate) enum Refused {
    /// This account already has as many waiting as it may, or too many wait in all.
    TooMany,
    Io(std::io::Error),
}

impl Uploads {
    fn now(&self) -> Instant {
        Instant::now() + Duration::from_secs(self.skew.load(Ordering::Relaxed))
    }

    #[cfg(test)]
    fn pass(&self, time: Duration) {
        self.skew.fetch_add(time.as_secs(), Ordering::Relaxed);
    }

    /// A new empty file to write an upload into, in the uploads folder. Old files go first, and an account with too
    /// many waiting (or a server with too many) is refused.
    pub fn file(&self, account: i64) -> Result<NamedTempFile, Refused> {
        let mut s = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.now();
        s.waiting.retain(|_, w| w.until > now);
        if crowded(&s, account) {
            return Err(Refused::TooMany);
        }
        if s.dir.is_none() {
            s.dir = Some(tempfile::Builder::new().prefix("wms-uploads-").tempdir().map_err(Refused::Io)?);
        }
        let dir: PathBuf = s.dir.as_ref().map(|d| d.path().to_owned()).unwrap_or_default();
        drop(s);
        NamedTempFile::new_in(dir).map_err(Refused::Io)
    }

    /// Keeps a written file for its command, and answers its ticket. `meta`'s size is what the file holds.
    pub fn keep(&self, account: i64, op: &str, file: NamedTempFile, mut meta: UploadMeta) -> Result<String, Refused> {
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes).map_err(|e| Refused::Io(std::io::Error::other(e.to_string())))?;
        let ticket: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        meta.size = file.as_file().metadata().map_or(0, |m| m.len());
        let mut s = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.now();
        s.waiting.retain(|_, w| w.until > now);
        if crowded(&s, account) {
            return Err(Refused::TooMany);
        }
        let waiting = Waiting { account, op: op.to_owned(), file, meta, until: now + KEPT, module: None, taken: false };
        s.waiting.insert(ticket.clone(), waiting);
        drop(s);
        self.sweep_in(KEPT);
        Ok(ticket)
    }

    /// Takes a waiting file, once: only for the account that sent it, and only for the command it was sent for. A
    /// module's command (`<module>:<op>`) leaves it where the module can read it.
    pub fn take(&self, account: i64, op: &str, ticket: &str) -> Option<Taken> {
        let mut s = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.now();
        s.waiting.retain(|_, w| w.until > now);
        let fits = s.waiting.get(ticket).is_some_and(|w| !w.taken && w.account == account && w.op == op);
        if !fits {
            return None;
        }
        let module = op.split_once(':').map(|(module, _)| module.to_owned());
        let (own, path, size) = if module.is_some() {
            let w = s.waiting.get_mut(ticket)?;
            w.taken = true;
            w.module.clone_from(&module);
            (None, w.file.path().to_owned(), w.meta.size)
        } else {
            let w = s.waiting.remove(ticket)?;
            (Some(w.file), PathBuf::new(), w.meta.size)
        };
        let path = own.as_ref().map_or(path, |f| f.path().to_owned());
        Some(Taken { uploads: self.clone(), ticket: ticket.to_owned(), module, _own: own, path, size })
    }

    /// A module's command answered: its file is kept ten minutes more, and never past its hour.
    fn answered(&self, ticket: &str) {
        let mut s = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let end = self.now() + AFTER_ANSWER;
        if let Some(w) = s.waiting.get_mut(ticket) {
            w.until = w.until.min(end);
        }
        drop(s);
        self.sweep_in(AFTER_ANSWER);
    }

    /// The file under `id`, opened for reading, for the module whose command took it, while it's kept.
    pub fn open_for_module(&self, module: &str, id: &str) -> Option<(File, UploadMeta)> {
        let mut s = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.now();
        s.waiting.retain(|_, w| w.until > now);
        let w = s.waiting.get(id).filter(|w| w.taken && w.module.as_deref() == Some(module))?;
        Some((w.file.reopen().ok()?, w.meta.clone()))
    }

    /// Deletes what is out of time, so a file doesn't sit on the disk until the next upload comes. One short timer for
    /// each; nothing runs while the server is idle.
    fn sweep_in(&self, after: Duration) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let (store, skew) = (Arc::downgrade(&self.store), Arc::downgrade(&self.skew));
        runtime.spawn(async move {
            tokio::time::sleep(after + Duration::from_secs(1)).await;
            if let (Some(store), Some(skew)) = (store.upgrade(), skew.upgrade()) {
                let now = Instant::now() + Duration::from_secs(skew.load(Ordering::Relaxed));
                store.lock().unwrap_or_else(PoisonError::into_inner).waiting.retain(|_, w| w.until > now);
            }
        });
    }
}

impl UploadReader for Uploads {
    fn open_for_module(&self, module: &str, id: &str) -> Option<(File, UploadMeta)> {
        Uploads::open_for_module(self, module, id)
    }
}

/// Whether this account, or the server, has as many as it may take: files already used by a module's command don't
/// count against the account.
fn crowded(s: &Store, account: i64) -> bool {
    s.waiting.values().filter(|w| !w.taken && w.account == account).count() >= PER_ACCOUNT || s.waiting.len() >= IN_ALL
}

/// A name a sender gave a file, as it is kept: no folders, no control characters, not long.
pub(crate) fn clean_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = last.chars().filter(|c| !c.is_control()).take(NAME_MOST).collect();
    name.trim().to_owned()
}

/// The file name in a `Content-Disposition` header (`filename="a.png"` or `filename*=UTF-8''a.png`), cleaned.
fn name_in(value: &str) -> String {
    let mut found = String::new();
    for part in value.split(';').skip(1) {
        let Some((key, text)) = part.trim().split_once('=') else { continue };
        let text = text.trim().trim_matches('"');
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => return clean_name(&unescape(text.rsplit('\'').next().unwrap_or_default())),
            "filename" => found = clean_name(text),
            _ => {}
        }
    }
    found
}

/// The answer to too many files waiting.
fn too_many() -> Problem {
    Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many", "Too many files are waiting")
        .detail("Finish what the files sent already are for, or wait an hour.")
}

fn refused(r: Refused) -> Problem {
    match r {
        Refused::TooMany => too_many(),
        Refused::Io(e) => Problem::internal(&e),
    }
}

/// Takes an upload before the router does: the generated routes can only hand a handler a JSON body, and this one is a
/// file of any size, written to disk as it arrives.
pub(crate) async fn before_router(State(app): State<App>, request: Request, next: Next) -> Response {
    if request.method() != Method::POST || !request.uri().path().ends_with("/uploads") {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    let length = parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let kind = parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let mut upload = Upload::of(kind, body, length, SILENT);
    match app.receive(&parts, &mut upload).await {
        Ok(answer) => answer,
        Err(problem) => {
            // Whatever the reason, what is left of the body is read first, or the connection is closed after the answer.
            let all = upload.drain(DRAIN_MOST).await;
            let mut answer = problem.into_response();
            if !all {
                answer.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
            }
            answer
        }
    }
}

impl App {
    async fn receive(&self, parts: &http::request::Parts, upload: &mut Upload) -> Result<Response, Problem> {
        let operation = OPERATIONS
            .iter()
            .find(|o| o.id == "uploadForCommand")
            .ok_or_else(|| Problem::internal(&"no upload operation"))?;
        let caller = self.authorize(operation, parts).await?;
        let viewer = caller.viewer()?;
        let action = parts.uri.query().and_then(|q| query_value(q, "action")).unwrap_or_default();
        let Some((screen, name)) = action.rsplit_once('/').filter(|(s, n)| !s.is_empty() && !n.is_empty()) else {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                .detail("`action` is the page and the upload's name: <screen>/<name>.")
                .field("/action"));
        };
        let Some(offered) = self.screens.upload_offered(viewer.session, screen, name) else {
            return Err(Problem::new(StatusCode::FORBIDDEN, "not_offered", "That page didn't offer this upload")
                .detail("Ask for the page again: the upload has to be on the page this device was last sent."));
        };
        if !offered.takes(&upload.kind) {
            return Err(Problem::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "wrong_type",
                "This kind of file isn't taken here",
            )
            .detail(format!("Send one of: {}.", offered.accept.join(", "))));
        }
        // Too much is refused here when the request says so, and on the body as it arrives when it doesn't.
        let most = usize::try_from(offered.max_bytes).unwrap_or(usize::MAX);
        upload.at_most(most).map_err(|_| too_large(offered.max_mb()))?;
        let account = viewer.account.id;
        let file = self.uploads.file(account).map_err(refused)?;
        let mut out = tokio::fs::File::from_std(file.reopen().map_err(|e| Problem::internal(&e))?);
        let big = |p: Problem| if p.status() == 413 { too_large(offered.max_mb()) } else { p };
        while let Some(piece) = upload.chunk().await.map_err(big)? {
            out.write_all(&piece).await.map_err(|e| Problem::internal(&e))?;
        }
        out.flush().await.map_err(|e| Problem::internal(&e))?;
        drop(out);
        let name = parts.headers.get(header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()).map(name_in);
        let meta = UploadMeta { content_type: upload.kind.clone(), size: 0, name: name.unwrap_or_default() };
        let ticket = self.uploads.keep(account, &offered.op, file, meta).map_err(refused)?;
        let json = serde_json::json!({ "upload": ticket });
        let mut answer = (StatusCode::CREATED, json.to_string()).into_response();
        answer.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        answer.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(answer)
    }
}

/// An upload over its action's size.
pub(crate) fn too_large(most_mb: u64) -> Problem {
    Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The file is too large")
        .detail(format!("This takes files of up to {most_mb} MB."))
}

/// One value of a query string, with its `%xx` and `+` read back.
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').filter_map(|pair| pair.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| unescape(v))
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn meta() -> UploadMeta {
        UploadMeta { content_type: "image/png".into(), size: 0, name: "a.png".into() }
    }

    /// A sent file with `text` in it, kept for `op`.
    fn sent(uploads: &Uploads, op: &str, text: &str) -> (String, PathBuf) {
        let mut file = uploads.file(1).unwrap();
        file.write_all(text.as_bytes()).unwrap();
        let path = file.path().to_owned();
        (uploads.keep(1, op, file, meta()).unwrap(), path)
    }

    fn read(mut file: File) -> String {
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn only_the_module_whose_command_took_the_file_reads_it() {
        let uploads = Uploads::default();
        let (ticket, _) = sent(&uploads, "pics:add", "picture");
        assert!(uploads.open_for_module("pics", &ticket).is_none(), "not before its command takes it");
        let taken = uploads.take(1, "pics:add", &ticket).unwrap();
        assert!(uploads.take(1, "pics:add", &ticket).is_none(), "still only once");
        let (file, info) = uploads.open_for_module("pics", &ticket).unwrap();
        assert_eq!(read(file), "picture");
        assert_eq!(info, UploadMeta { size: 7, ..meta() });
        assert!(uploads.open_for_module("other", &ticket).is_none(), "another module can't");
        assert!(uploads.open_for_module("pics", "nonsense").is_none(), "an id nobody has");
        drop(taken);
    }

    #[test]
    fn a_module_s_file_stays_ten_minutes_after_its_command_answers() {
        let uploads = Uploads::default();
        let (ticket, path) = sent(&uploads, "pics:add", "x");
        let taken = uploads.take(1, "pics:add", &ticket).unwrap();
        uploads.pass(Duration::from_secs(1800));
        assert!(uploads.open_for_module("pics", &ticket).is_some(), "readable while the command works");
        drop(taken);
        uploads.pass(AFTER_ANSWER - Duration::from_secs(1));
        assert!(uploads.open_for_module("pics", &ticket).is_some(), "just under ten minutes");
        uploads.pass(Duration::from_secs(2));
        assert!(uploads.open_for_module("pics", &ticket).is_none(), "ten minutes");
        assert!(!path.exists(), "and then the file is deleted");
    }

    #[test]
    fn a_module_s_file_never_outlasts_its_hour() {
        let uploads = Uploads::default();
        let (ticket, path) = sent(&uploads, "pics:add", "x");
        uploads.pass(Duration::from_secs(3300));
        let taken = uploads.take(1, "pics:add", &ticket).unwrap();
        drop(taken);
        uploads.pass(Duration::from_secs(250));
        assert!(uploads.open_for_module("pics", &ticket).is_some(), "inside both");
        uploads.pass(Duration::from_secs(100));
        assert!(uploads.open_for_module("pics", &ticket).is_none(), "ten minutes were not owed past the hour");
        assert!(!path.exists());
    }

    #[test]
    fn a_server_command_s_file_is_gone_when_it_finishes() {
        let uploads = Uploads::default();
        let (ticket, path) = sent(&uploads, "backup.check", "x");
        let taken = uploads.take(1, "backup.check", &ticket).unwrap();
        assert!(path.exists());
        assert!(uploads.open_for_module("backup", &ticket).is_none(), "a module can't read a server command's");
        drop(taken);
        assert!(!path.exists());
        assert!(uploads.open_for_module("backup", &ticket).is_none());
    }

    #[test]
    fn a_file_s_name_has_no_folders_or_control_characters() {
        assert_eq!(clean_name("../../etc/pass\nwd"), "passwd");
        assert_eq!(clean_name("C:\\x\\a\tb.png"), "ab.png");
        assert_eq!(name_in("attachment; filename=\"pic one.png\""), "pic one.png");
        assert_eq!(name_in("attachment; filename*=UTF-8''caf%C3%A9.png"), "café.png");
        assert_eq!(name_in("inline"), "");
        assert_eq!(clean_name(&"a".repeat(500)).len(), NAME_MOST);
    }

    #[test]
    fn a_query_value_is_read_back() {
        assert_eq!(
            query_value("action=admin%2Fbackup%2Fbackup-file", "action").as_deref(),
            Some("admin/backup/backup-file")
        );
        assert_eq!(query_value("x=1&action=a/b", "action").as_deref(), Some("a/b"));
        assert_eq!(query_value("action=100%", "action").as_deref(), Some("100%"));
        assert_eq!(query_value("action=a+b", "action").as_deref(), Some("a b"));
        assert_eq!(query_value("other=1", "action"), None);
    }

    #[test]
    fn a_file_is_taken_once_by_its_account_for_its_command() {
        let uploads = Uploads::default();
        let mut file = uploads.file(1).unwrap();
        file.write_all(b"hello").unwrap();
        let path = file.path().to_owned();
        let ticket = uploads.keep(1, "backup.restore", file, meta()).unwrap();
        assert!(uploads.take(2, "backup.restore", &ticket).is_none(), "another account can't");
        assert!(uploads.take(1, "other.op", &ticket).is_none(), "another command can't");
        let taken = uploads.take(1, "backup.restore", &ticket).unwrap();
        assert_eq!(taken.size, 5);
        assert!(uploads.take(1, "backup.restore", &ticket).is_none(), "only once");
        drop(taken);
        assert!(!path.exists(), "the file goes when its command is done with it");
    }

    #[test]
    fn an_account_has_only_a_few_waiting() {
        let uploads = Uploads::default();
        for _ in 0..PER_ACCOUNT {
            let file = uploads.file(1).unwrap();
            uploads.keep(1, "x", file, meta()).unwrap();
        }
        assert!(matches!(uploads.file(1), Err(Refused::TooMany)));
        assert!(uploads.file(2).is_ok());
    }

    #[test]
    fn only_so_many_wait_in_all() {
        let uploads = Uploads::default();
        for account in 0..IN_ALL as i64 {
            let file = uploads.file(account).unwrap();
            uploads.keep(account, "x", file, meta()).unwrap();
        }
        assert!(matches!(uploads.file(1000), Err(Refused::TooMany)));
    }

    #[test]
    fn a_file_waits_an_hour_and_is_then_deleted() {
        let uploads = Uploads::default();
        let file = uploads.file(1).unwrap();
        let path = file.path().to_owned();
        let ticket = uploads.keep(1, "x", file, meta()).unwrap();
        uploads.pass(KEPT + Duration::from_secs(1));
        assert!(uploads.take(1, "x", &ticket).is_none(), "too late");
        assert!(!path.exists(), "an old file is deleted");
    }

    #[test]
    fn files_sit_in_a_temporary_folder_of_their_own() {
        let uploads = Uploads::default();
        let file = uploads.file(1).unwrap();
        let parent = file.path().parent().unwrap().to_owned();
        drop(file);
        assert!(parent.file_name().unwrap().to_string_lossy().starts_with("wms-uploads-"));
        drop(uploads);
        assert!(!parent.exists(), "the folder goes with the server");
    }
}
