// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittyinfo edit`: a small web page on this computer for one file, with its video or song playing beside it when the
//! browser can play it.
//!
//! Only 127.0.0.1 listens. The address the program prints starts with a random key, every address the page uses is
//! under it, and a request without it is refused. So is one for any other host name (a web page can't reach the editor
//! by giving 127.0.0.1 a name of its own) and one another site's page sends (its Origin).

use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use subtle::ConstantTimeEq;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::files::{self, FileError};
use crate::identity::{Video, match_video};
use crate::probe::{Probe, probe};
use crate::{EXT, EXT_AUDIO, ImageChange, Info, MAX_FILE, MAX_IMAGE, MAX_MANIFEST, MAX_SUBTITLE, VERSION};

const PAGE: &str = include_str!("page.html");
const STYLE: &str = include_str!("page.css");
const SCRIPT: &str = include_str!("page.js");

const VIDEO_EXTS: [&str; 10] = ["mkv", "mp4", "m4v", "webm", "mov", "avi", "ts", "m2ts", "wmv", "mpg"];
const SONG_EXTS: [&str; 8] = ["flac", "mp3", "m4a", "m4b", "ogg", "opus", "wav", "aac"];

/// What `edit` was asked to do.
#[derive(Debug, Clone)]
pub struct Options {
    /// A video, a song, or a `.wittyinfo` or `.wittyaudio`.
    pub target: PathBuf,
    /// The port; 0 for any free one.
    pub port: u16,
    /// Open a browser.
    pub open: bool,
    /// The ffprobe program.
    pub ffprobe: Option<PathBuf>,
}

/// The video or song the file is for, looked at once.
struct Media {
    path: PathBuf,
    video: Video,
    probe: Probe,
}

struct Editor {
    file: PathBuf,
    media: Option<Media>,
    /// Why the length isn't known.
    probe_said: Option<String>,
    key: String,
    host: String,
    /// One change at a time.
    lock: Mutex<()>,
}

/// The video or song a file is for, when it is beside it.
fn media_beside(file: &Path) -> Option<PathBuf> {
    let name = file.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    let exts: &[&str] = if ext.eq_ignore_ascii_case("wittyaudio") { &SONG_EXTS } else { &VIDEO_EXTS };
    for e in exts {
        for e in [(*e).to_owned(), e.to_ascii_uppercase()] {
            let p = file.with_file_name(format!("{stem}.{e}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // Film.mkv.wittyinfo: the whole name of the video, with the extension added.
    let whole = file.with_file_name(stem);
    let known =
        whole.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)));
    (known && whole.is_file()).then_some(whole)
}

/// The scope a file that isn't there yet gets, from its name.
fn scope_for(file: &Path) -> (&'static str, Option<u64>) {
    let name = file.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if let Some(stem) = name.strip_suffix(EXT_AUDIO) {
        return match stem {
            "album" => ("album", None),
            "artist" => ("artist", None),
            _ => ("song", None),
        };
    }
    let stem = name.strip_suffix(EXT).unwrap_or(&name);
    if stem == "show" {
        return ("show", None);
    }
    if let Some(n) = stem.strip_prefix("season") {
        if !n.is_empty()
            && n.len() <= 4
            && let Ok(n) = n.parse()
        {
            return ("season", Some(n));
        }
        // season.wittyinfo in a season's own folder: the number is the folder's.
        if n.is_empty() {
            let folder =
                file.parent().and_then(Path::file_name).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            let digits: String = folder.chars().filter(char::is_ascii_digit).collect();
            return ("season", Some(digits.parse().ok().filter(|n| *n <= 9999).unwrap_or(1)));
        }
    }
    ("item", None)
}

/// What went wrong with a request.
struct Refusal(StatusCode, Value);

fn refuse(code: StatusCode, what: impl std::fmt::Display) -> Refusal {
    Refusal(code, json!({ "error": what.to_string() }))
}

impl From<crate::Error> for Refusal {
    fn from(e: crate::Error) -> Self {
        let problems: Vec<Value> = e.problems.iter().map(|p| json!({ "where": p.place, "what": p.what })).collect();
        Refusal(StatusCode::BAD_REQUEST, json!({ "error": e.to_string(), "problems": problems }))
    }
}

impl From<FileError> for Refusal {
    fn from(e: FileError) -> Self {
        match e {
            FileError::Info(e) => e.into(),
            other => refuse(StatusCode::BAD_REQUEST, other),
        }
    }
}

impl Editor {
    fn open(options: &Options, host: String, key: String) -> Result<Editor, FileError> {
        let target = std::path::absolute(&options.target)
            .map_err(|source| FileError::Io { path: options.target.clone(), source })?;
        let (file, media) = if files::is_info_path(&target) {
            let media = media_beside(&target);
            (target, media)
        } else {
            std::fs::metadata(&target).map_err(|source| FileError::Io { path: target.clone(), source })?;
            (files::sidecar_for(&target), Some(target))
        };
        let mut probe_said = None;
        let media = media.and_then(|path| {
            let video = Video::look(&path).map_err(|e| probe_said = Some(e.to_string())).ok()?;
            let probe = probe(options.ffprobe.as_deref(), &path).unwrap_or_else(|e| {
                probe_said = Some(e.to_string());
                Probe::default()
            });
            let video = Video { duration: probe.duration, ..video };
            Some(Media { path, video, probe })
        });
        Ok(Editor { file, media, probe_said, key, host, lock: Mutex::new(()) })
    }

    /// The file as it is on disk now: what it reads as, and whether it is there.
    fn load(&self) -> (Option<Result<Info, FileError>>, bool) {
        if self.file.symlink_metadata().is_err() {
            return (None, false);
        }
        (Some(files::read_info(&self.file)), true)
    }

    /// The file to change: the one on disk, or a new one.
    fn current(&self) -> Info {
        if let (Some(Ok(x)), _) = self.load() {
            return x;
        }
        let (scope, season) = scope_for(&self.file);
        let mut x = Info::new(scope);
        if let Some(n) = season {
            x.manifest.insert("season".into(), n.into());
        }
        if x.single()
            && let Some(id) = self.media.as_ref().and_then(|m| m.video.identity())
        {
            x.manifest.insert("identity".into(), id.into());
        }
        x
    }

    /// Writes the file; one there that can't be read is kept with .bak on the end first.
    fn save(&self, x: &mut Info) -> Result<(), Refusal> {
        if let (Some(Err(_)), _) = self.load() {
            self.backup()?;
        }
        files::write_info(&self.file, x, None)?;
        Ok(())
    }

    /// Copies the file to <name>.bak.
    fn backup(&self) -> Result<(), Refusal> {
        let data = files::read_bytes(&self.file, MAX_FILE)?;
        let mut name = self.file.clone().into_os_string();
        name.push(".bak");
        files::write_atomic(Path::new(&name), &data)?;
        Ok(())
    }

    fn state(&self) -> Value {
        let (loaded, found) = self.load();
        let current = self.current();
        let mut out = Map::new();
        let mut put = |k: &str, v: Value| {
            out.insert(k.into(), v);
        };
        put("path", self.file.display().to_string().into());
        put("fileFound", found.into());
        put("format", current.text("format").into());
        put("scope", current.scope().into());
        put("version", VERSION.into());
        put("probeSaid", self.probe_said.clone().into());
        match loaded {
            Some(Ok(x)) => {
                put("newer", (x.version() > VERSION).into());
                let files: Vec<Value> = x.files.iter().map(|(n, d)| json!({ "name": n, "size": d.len() })).collect();
                put("files", files.into());
                if let Some(m) = &self.media
                    && x.single()
                {
                    let m = match_video(&x, &m.video);
                    put("match", json!({ "result": m.result, "usable": m.usable, "message": m.message }));
                }
                put("info", Value::Object(x.manifest));
            }
            Some(Err(e)) => {
                put("fileError", e.to_string().into());
                if let FileError::Info(e) = e {
                    put("problems", e.problems.iter().map(|p| json!({ "where": p.place, "what": p.what })).collect());
                }
            }
            None => {}
        }
        if let Some(m) = &self.media {
            put("mediaName", m.video.name.clone().into());
            put("song", files::is_song(&m.path).into());
            put("durationSec", m.video.duration.into());
            put("chapters", m.probe.chapters.iter().map(|c| json!({ "start": c.start, "title": c.title })).collect());
        }
        out.into()
    }

    /// One change or question under /api/. Runs on a blocking thread.
    fn api(&self, method: &Method, path: &str, query: &str, body: &[u8]) -> Result<Response, Refusal> {
        let _one = self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let query: std::collections::HashMap<String, String> =
            url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
        let state = || Ok(json_response(StatusCode::OK, &self.state()));
        match (method.as_str(), path) {
            ("GET", "info") => state(),
            ("PUT", "info") => {
                let sent: Value = serde_json::from_slice(body).map_err(|e| refuse(StatusCode::BAD_REQUEST, e))?;
                let Some(sent) = sent.get("info").and_then(Value::as_object) else {
                    return Err(refuse(StatusCode::BAD_REQUEST, "expected {\"info\": the manifest}"));
                };
                let current = self.current();
                let mut next = Info { manifest: sent.clone(), files: current.files.clone() };
                // What the file is for isn't the page's to change.
                for key in ["format", "scope", "season", "identity"] {
                    match current.manifest.get(key) {
                        Some(v) => next.manifest.insert(key.into(), v.clone()),
                        None => next.manifest.shift_remove(key),
                    };
                }
                self.save(&mut next)?;
                state()
            }
            ("DELETE", "info") => {
                if self.file.symlink_metadata().is_ok() {
                    self.backup()?;
                    std::fs::remove_file(&self.file).map_err(|e| refuse(StatusCode::BAD_REQUEST, e))?;
                }
                state()
            }
            ("GET", "export") => {
                let data = self.current().encode()?;
                let name: String = self
                    .file
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .chars()
                    .map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' })
                    .collect();
                let mut r = bytes_response("application/zip", data);
                if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
                    r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
                }
                Ok(r)
            }
            ("POST", "import") => {
                let mut x = Info::parse(body)?;
                if x.is_audio() != self.current().is_audio() {
                    return Err(refuse(
                        StatusCode::BAD_REQUEST,
                        "A .wittyinfo is for video and a .wittyaudio for music.",
                    ));
                }
                self.save(&mut x)?;
                state()
            }
            _ => {
                if let Some(role) = path.strip_prefix("images/") {
                    let mut x = self.current();
                    let change = match method.as_str() {
                        "PUT" if !body.is_empty() => {
                            ImageChange::Put { data: body.to_vec(), add: query.get("add").is_some_and(|v| v == "1") }
                        }
                        "PUT" => ImageChange::First(query.get("first").cloned().unwrap_or_default()),
                        "DELETE" => ImageChange::Remove(query.get("name").cloned()),
                        _ => return Err(refuse(StatusCode::METHOD_NOT_ALLOWED, "not that way")),
                    };
                    x.change_images(role, change)?;
                    self.save(&mut x)?;
                    state()
                } else if let Some(name) = path.strip_prefix("subtitles/") {
                    let mut x = self.current();
                    match method.as_str() {
                        "PUT" => {
                            let on = |k: &str| query.get(k).is_some_and(|v| v == "1");
                            let language = query.get("language").map_or("", String::as_str);
                            x.put_subtitle(name, body.to_vec(), language, on("forced"), on("sdh"))?;
                        }
                        "DELETE" => x.remove_subtitle(name),
                        _ => return Err(refuse(StatusCode::METHOD_NOT_ALLOWED, "not that way")),
                    }
                    self.save(&mut x)?;
                    state()
                } else if let Some(name) = path.strip_prefix("files/")
                    && method == Method::GET
                {
                    // Only pictures are ever served from a file, with their own type.
                    let not_here = || refuse(StatusCode::NOT_FOUND, "not found");
                    let kind = match name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref() {
                        Some("jpg" | "jpeg") => "image/jpeg",
                        Some("png") => "image/png",
                        Some("webp") => "image/webp",
                        _ => return Err(not_here()),
                    };
                    let name = percent_decode(name);
                    let data = self.current().files.remove(&name).filter(|_| name.starts_with("images/"));
                    Ok(bytes_response(kind, data.ok_or_else(not_here)?))
                } else {
                    Err(refuse(StatusCode::NOT_FOUND, "not found"))
                }
            }
        }
    }
}

/// Member names can hold spaces, which arrive as %20.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| char::from(c).to_digit(16);
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex))
        {
            out.push(u8::try_from(h * 16 + l).unwrap_or(b'?'));
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn bytes_response(kind: &'static str, data: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-store")], data).into_response()
}

fn json_response(code: StatusCode, v: &Value) -> Response {
    (
        code,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8"), (header::CACHE_CONTROL, "no-store")],
        v.to_string(),
    )
        .into_response()
}

async fn answer(editor: Arc<Editor>, request: Request) -> Response {
    let headers = request.headers();
    // Only this computer's own address, by the name it was given: another name pointed here is refused.
    let mut hosts = headers.get_all(header::HOST).iter();
    let host_ok = hosts.next().is_some_and(|h| h.as_bytes() == editor.host.as_bytes()) && hosts.next().is_none();
    if !host_ok || request.uri().authority().is_some_and(|a| a.as_str() != editor.host) {
        return (StatusCode::MISDIRECTED_REQUEST, "wrong host").into_response();
    }
    let origin = format!("http://{}", editor.host);
    if headers.get_all(header::ORIGIN).iter().any(|o| o.as_bytes() != origin.as_bytes()) {
        return (StatusCode::FORBIDDEN, "wrong origin").into_response();
    }
    // Every address starts with the key.
    let path = request.uri().path().to_owned();
    let (key, rest) = path.trim_start_matches('/').split_once('/').unwrap_or((path.trim_start_matches('/'), ""));
    if !bool::from(key.as_bytes().ct_eq(editor.key.as_bytes())) {
        return (StatusCode::FORBIDDEN, "Open the address wittyinfo printed, key and all.").into_response();
    }
    let method = request.method().clone();
    let reading = method == Method::GET || method == Method::HEAD;
    let asset = |kind, text: &'static str| bytes_response(kind, text.as_bytes().to_vec());
    match rest {
        "" if reading && path.ends_with('/') => asset("text/html; charset=utf-8", PAGE),
        "" if reading => (StatusCode::SEE_OTHER, [(header::LOCATION, format!("/{key}/"))]).into_response(),
        "page.css" if reading => asset("text/css; charset=utf-8", STYLE),
        "page.js" if reading => asset("text/javascript; charset=utf-8", SCRIPT),
        "api/media" if reading => match &editor.media {
            Some(m) if m.path.is_file() => match ServeFile::new(&m.path).oneshot(request).await {
                Ok(r) => r.map(Body::new),
                Err(never) => match never {},
            },
            _ => (StatusCode::NOT_FOUND, "no video").into_response(),
        },
        _ => {
            let Some(api) = rest.strip_prefix("api/").map(str::to_owned) else {
                return (StatusCode::NOT_FOUND, "not found").into_response();
            };
            let query = request.uri().query().unwrap_or("").to_owned();
            let limit = match (api.as_str(), api.split('/').next()) {
                ("import", _) => MAX_FILE,
                (_, Some("images")) => MAX_IMAGE,
                (_, Some("subtitles")) => MAX_SUBTITLE,
                _ => MAX_MANIFEST + 1024,
            };
            let Ok(body) = to_bytes(request.into_body(), usize::try_from(limit).unwrap_or(usize::MAX)).await else {
                let words = format!("That is too large: {} MB at most.", limit >> 20);
                return json_response(StatusCode::PAYLOAD_TOO_LARGE, &json!({ "error": words }));
            };
            let done = tokio::task::spawn_blocking(move || editor.api(&method, &api, &query, &body)).await;
            match done {
                Ok(Ok(r)) => r,
                Ok(Err(Refusal(code, v))) => json_response(code, &v),
                Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "something went wrong").into_response(),
            }
        }
    }
}

/// The headers every answer carries: nothing is loaded from anywhere else, no page can frame it, and the address with
/// its key is never sent on.
async fn handle(State(editor): State<Arc<Editor>>, request: Request) -> Response {
    let mut r = answer(editor, request).await;
    let h = r.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; media-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    r
}

/// Opens the address in the browser, without a shell.
fn open_browser(url: &str) {
    let (program, first): (&str, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    // Without one, the address is there to be opened by hand.
    let _ = std::process::Command::new(program)
        .args(first)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// Serves the editor until the program is stopped.
pub fn run(options: &Options) -> Result<(), FileError> {
    let said = |e: std::io::Error| FileError::Said(format!("the editor can't start: {e}"));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(said)?;
    runtime.block_on(async {
        let listener =
            tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, options.port))).await.map_err(said)?;
        let host = listener.local_addr().map_err(said)?.to_string();
        let mut key = [0u8; 24];
        getrandom::fill(&mut key).map_err(|e| FileError::Said(format!("no randomness for a key: {e}")))?;
        let key: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let url = format!("http://{host}/{key}/");
        let editor = Editor::open(options, host, key)?;
        let mut out = std::io::stdout();
        let mut lines = format!("Editing {}\n", editor.file.display());
        if let Some(m) = &editor.media {
            lines.push_str(&format!("For {}\n", m.path.display()));
        }
        if let Some(why) = &editor.probe_said {
            lines.push_str(&format!("The length isn't known: {why}\n"));
        }
        lines.push_str(&format!("Open this address in a browser on this computer:\n   {url}\nPress Ctrl+C to stop.\n"));
        // Nobody reading what is printed doesn't stop the editor.
        let _ = out.write_all(lines.as_bytes()).and_then(|()| out.flush());
        if options.open {
            open_browser(&url);
        }
        let app = Router::new().fallback(handle).with_state(Arc::new(editor));
        axum::serve(listener, app).await.map_err(said)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_from_names() {
        for (name, want) in [
            ("/s/show.wittyinfo", ("show", None)),
            ("/s/season02.wittyinfo", ("season", Some(2))),
            ("/s/Season 3/season.wittyinfo", ("season", Some(3))),
            ("/s/seasonal story.wittyinfo", ("item", None)),
            ("/m/album.wittyaudio", ("album", None)),
            ("/m/artist.wittyaudio", ("artist", None)),
            ("/m/tune.wittyaudio", ("song", None)),
        ] {
            assert_eq!(scope_for(Path::new(name)), want, "{name}");
        }
    }
}
