// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A real server on a free port, and what's needed to talk to it.

#![allow(dead_code, clippy::unwrap_used)]

use std::{net::SocketAddr, sync::Arc};

use bytes::Bytes;
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_util::{
    client::legacy::{Client as Http, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::Value;
use tempfile::TempDir;
use witty_client_api::{Client, Secret, Transport, types::*};
use wms_core::{Core, Db};
use wms_http::App;

/// A password that's fine, and easy to look for where it shouldn't be.
pub const PASSWORD: &str = "correct-horse-battery";

pub struct Server {
    pub address: SocketAddr,
    pub core: Core,
    pub network: wms_http::Network,
    /// The server's data folder.
    pub data: std::path::PathBuf,
    /// The server's database.
    pub db: Db,
    /// The installed modules.
    pub modules: wms_modules::Modules,
    _folder: TempDir,
}

/// What a server under test reaches for outside itself.
#[derive(Default)]
struct Outside {
    media: Option<wms_media::Locate>,
    metadata: Option<(Arc<dyn wms_metadata::Fetch>, wms_metadata::Urls)>,
    /// The data sources that answer pages, in place of the bare ones.
    sources: Vec<Arc<dyn wms_screens::Source>>,
    /// What pages' titles are read from.
    titles: Option<Arc<dyn wms_screens::Titles>>,
    /// What every module's process runs, in place of its package's program.
    program: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct Wire {
    address: SocketAddr,
    http: Http<HttpConnector, Full<Bytes>>,
    extra: Vec<(&'static str, &'static str)>,
}

impl Transport for Wire {
    type Error = std::io::Error;

    async fn send(&self, request: Request<Bytes>) -> Result<Response<Bytes>, std::io::Error> {
        let (parts, body) = self.open(request).await?.into_parts();
        Ok(Response::from_parts(parts, body.collect().await.map_err(std::io::Error::other)?.to_bytes()))
    }
}

impl Wire {
    /// Sends a request, and leaves the answer's body to be read.
    pub async fn open(&self, request: Request<Bytes>) -> Result<Response<Incoming>, std::io::Error> {
        let (mut parts, body) = request.into_parts();
        parts.uri = format!("http://{}{}", self.address, parts.uri).parse().map_err(std::io::Error::other)?;
        for (name, value) in &self.extra {
            parts.headers.insert(*name, value.parse().unwrap());
        }
        self.http.request(Request::from_parts(parts, Full::new(body))).await.map_err(std::io::Error::other)
    }
}

/// One device's live events.
pub struct Listening {
    body: Incoming,
    text: String,
}

impl Listening {
    /// The next event and its id, or `None` once the stream is over.
    pub async fn next(&mut self) -> Option<(String, ServerEvent)> {
        loop {
            if let Some((message, rest)) = self.text.split_once("\n\n") {
                let (message, rest) = (message.to_owned(), rest.to_owned());
                self.text = rest;
                // A line that only shows the connection works.
                if message.starts_with(':') {
                    continue;
                }
                let (id, data) = message.strip_prefix("id: ").unwrap().split_once("\ndata: ").unwrap();
                return Some((id.to_owned(), serde_json::from_str(data).unwrap()));
            }
            let frame = tokio::time::timeout(std::time::Duration::from_secs(10), self.body.frame()).await;
            let frame = frame.expect("no event came").and_then(Result::ok)?;
            self.text.push_str(std::str::from_utf8(frame.data_ref().unwrap()).unwrap());
        }
    }

    /// What the next event is about.
    pub async fn kind(&mut self) -> Option<EventKind> {
        self.next().await.map(|(_, event)| event.kind)
    }
}

impl Server {
    /// Sets one of the server's shared settings, as the settings area does.
    pub async fn set_setting(&self, key: &'static str, value: &'static str) {
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                    [key, value],
                )
                .map(|_| ())
                .map_err(wms_db::Error::from)
            })
            .await
            .unwrap();
    }

    pub async fn start() -> Server {
        Server::start_with(false).await
    }

    /// With `setup_from_home` as the config file can set it.
    pub async fn start_with(setup_from_home: bool) -> Server {
        Server::start_app(setup_from_home, None, false, Outside::default()).await
    }

    /// With these data sources answering pages.
    pub async fn start_with_sources(sources: Vec<std::sync::Arc<dyn wms_screens::Source>>) -> Server {
        Server::start_app(false, None, false, Outside { sources, ..Outside::default() }).await
    }

    /// With these pages' titles and data sources.
    pub async fn start_with_titles(
        titles: std::sync::Arc<dyn wms_screens::Titles>,
        sources: Vec<std::sync::Arc<dyn wms_screens::Source>>,
    ) -> Server {
        Server::start_app(false, None, false, Outside { sources, titles: Some(titles), ..Outside::default() }).await
    }

    /// With every module's process running this program, in place of its package's.
    pub async fn start_with_module_program(program: Vec<String>) -> Server {
        Server::start_app(false, None, false, Outside { program: Some(program), ..Outside::default() }).await
    }

    /// With an updater, so the update operations work.
    pub async fn start_updating(updater: wms_update::Updater) -> Server {
        Server::start_app(false, Some(updater), false, Outside::default()).await
    }

    /// With the logs, system facts and statistics. Every server of one test program shares one log, since a
    /// program has only one place for it.
    pub async fn start_diag() -> Server {
        Server::start_app(false, None, true, Outside::default()).await
    }

    /// Looking for FFmpeg there.
    pub async fn start_media(locate: wms_media::Locate) -> Server {
        Server::start_app(false, None, false, Outside { media: Some(locate), ..Outside::default() }).await
    }

    /// Asking metadata providers through `fetch`, at these addresses.
    pub async fn start_metadata(fetch: Arc<dyn wms_metadata::Fetch>, urls: wms_metadata::Urls) -> Server {
        Server::start_app(false, None, false, Outside { metadata: Some((fetch, urls)), ..Outside::default() }).await
    }

    async fn start_app(
        setup_from_home: bool,
        updater: Option<wms_update::Updater>,
        with_diag: bool,
        outside: Outside,
    ) -> Server {
        let folder = tempfile::tempdir().unwrap();
        let db = Db::open(folder.path()).unwrap();
        let modules = wms_modules::Modules::open_running(db.clone(), folder.path(), "0.10.0-alpha", outside.program)
            .await
            .unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let listener = wms_http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = listener.local_addr().unwrap();
        let network = wms_http::Network::new(address, wms_config::SetBy::File, folder.path().join("config.toml"));
        // Uploads leave a megabyte free, so that a test drive is never "full".
        let rules = wms_backup::Rules { protect: Vec::new(), free_floor: 1 << 20 };
        let folders = wms_backup::Folders::new(folder.path());
        let backups = wms_backup::Service::open(db.clone(), folders, "test", rules).await.unwrap();
        let mut app = App::new(core.clone(), "test".into(), network.clone())
            .setup_from_home(setup_from_home)
            .backup(backups)
            .modules(modules.clone());
        // A test never asks the internet: unless it brings its own stand-in, every provider answers "not found".
        let (fetch, urls) = outside
            .metadata
            .unwrap_or_else(|| (Arc::new(wms_metadata::FixtureFetch::new()), wms_metadata::Urls::default()));
        app = app.metadata(fetch, urls);
        if let Some(locate) = outside.media {
            app = app.ffmpeg(locate);
        }
        if let Some(updater) = updater {
            app = app.updater(updater);
        }
        if with_diag {
            app = app.diag(diag(&folder, db.clone()).await);
        }
        if !outside.sources.is_empty() {
            let mut screens =
                outside.sources.into_iter().fold(wms_screens::Screens::builder(core.clone()), |b, s| b.source(s));
            if let Some(titles) = outside.titles {
                screens = screens.titles(titles);
            }
            app = app.screens(screens.build());
        }
        let router = app.router();
        tokio::spawn(wms_http::serve(listener, router, std::future::pending()));
        Server { address, core, network, data: folder.path().to_path_buf(), db, modules, _folder: folder }
    }

    pub fn wire(&self) -> Wire {
        Wire { address: self.address, http: Http::builder(TokioExecutor::new()).build_http(), extra: Vec::new() }
    }

    /// A client that isn't signed in.
    pub fn client(&self) -> Client<Wire> {
        Client::new(self.wire())
    }

    /// The same, from somewhere else: a request that was passed on is never from the server's own computer.
    pub fn away(&self) -> Client<Wire> {
        Client::new(Wire { extra: vec![("x-forwarded-for", "192.0.2.1")], ..self.wire() })
    }

    /// From another device on the home network: not the server's own computer.
    pub fn home(&self) -> Client<Wire> {
        Client::new(Wire { extra: vec![("host", "media-box.lan")], ..self.wire() })
    }

    /// Makes the first account, `owner`, and a client signed in as it.
    pub async fn owner(&self) -> Client<Wire> {
        let first = FirstAccount {
            name: "owner".into(),
            password: PASSWORD.into_secret(),
            device: "test".into(),
            setup_code: None,
            acknowledged_legal: None,
        };
        let made = self.client().create_first_account(&first).await.unwrap();
        self.client().with_token(made.token)
    }

    pub async fn sign_in(&self, name: &str) -> Client<Wire> {
        self.client().with_token(self.token(name).await)
    }

    /// Signs in, and gives the token itself.
    pub async fn token(&self, name: &str) -> Secret {
        let credentials = Credentials {
            name: name.into(),
            password: Some(PASSWORD.into_secret()),
            code: None,
            device: "test".into(),
        };
        self.client().create_session(&credentials).await.unwrap().token
    }

    /// One request, without the typed client.
    pub async fn raw(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<(&str, &str)>,
    ) -> (StatusCode, http::HeaderMap, String) {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some((kind, _)) = body {
            request = request.header(header::CONTENT_TYPE, kind);
        }
        let body = Bytes::from(body.map(|(_, text)| text.to_owned()).unwrap_or_default());
        let (parts, body) = self.wire().open(request.body(body).unwrap()).await.unwrap().into_parts();
        let endless = parts.headers.get(header::CONTENT_TYPE).is_some_and(|kind| kind == "text/event-stream");
        let body = if endless { Bytes::new() } else { body.collect().await.unwrap().to_bytes() };
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// One request with these headers and a JSON body.
    pub async fn json(
        &self,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, http::HeaderMap, String) {
        let request = Request::builder().method("POST").uri(path).header(header::CONTENT_TYPE, "application/json");
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let (parts, body) =
            self.wire().open(request.body(Bytes::from(body.to_owned())).unwrap()).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// One request with a body of bytes, and what came back as bytes.
    pub async fn bytes(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        headers: &[(&str, &str)],
        body: Bytes,
    ) -> (StatusCode, http::HeaderMap, Bytes) {
        let request = Request::builder().method(method).uri(path);
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let request = match token {
            Some(token) => request.header(header::AUTHORIZATION, format!("Bearer {token}")),
            None => request,
        };
        let (parts, body) = self.wire().open(request.body(body).unwrap()).await.unwrap().into_parts();
        (parts.status, parts.headers, body.collect().await.unwrap().to_bytes())
    }

    /// One request with these headers and no body, as a browser might send it.
    pub async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, http::HeaderMap, String) {
        let request = Request::builder().method(method).uri(path);
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let (parts, body) = self.wire().open(request.body(Bytes::new()).unwrap()).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// Listens to the live events.
    pub async fn listen(&self, token: &Secret, last: Option<&str>) -> Listening {
        let token = format!("Bearer {}", token.expose());
        let mut request = Request::get("/api/v2/events").header(header::AUTHORIZATION, token);
        if let Some(last) = last {
            request = request.header("last-event-id", last);
        }
        // A browser would take it compressed, and then nothing could be read until a block is full.
        let request = request.header(header::ACCEPT_ENCODING, "gzip").body(Bytes::new()).unwrap();
        let answer = self.wire().open(request).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(answer.headers().get(header::CONTENT_ENCODING), None);
        Listening { body: answer.into_body(), text: String::new() }
    }
}

pub trait IntoSecret {
    fn into_secret(self) -> witty_client_api::Secret;
}

impl IntoSecret for &str {
    fn into_secret(self) -> witty_client_api::Secret {
        witty_client_api::Secret::new(self)
    }
}

/// The contract, with every object closed: an answer with a field nobody wrote down fails.
pub fn contract() -> Value {
    let mut contract: Value = serde_json::from_str(wms_api::CONTRACT).unwrap();
    for schema in contract["components"]["schemas"].as_object_mut().unwrap().values_mut() {
        if schema["type"] == "object" {
            schema["additionalProperties"] = false.into();
        }
    }
    contract
}

/// The one log of this test program, kept for as long as it runs.
pub struct Logging {
    pub logger: wms_log::Logger,
    pub dir: std::path::PathBuf,
    _log: wms_log::Log,
    _dir: TempDir,
}

pub fn logging() -> &'static Logging {
    use tracing_subscriber::layer::SubscriberExt;
    static LOGGING: std::sync::OnceLock<Logging> = std::sync::OnceLock::new();
    LOGGING.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let (log, layer) = wms_log::build(dir.path(), "info", false).unwrap();
        let logger = log.logger();
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer)).unwrap();
        Logging { logger, dir: dir.path().to_path_buf(), _log: log, _dir: dir }
    })
}

/// Every server of one test program shares one logger, and each diag service sets its levels as it starts. A test
/// that changes the levels and reads them back holds this for writing, so no server starts in the middle of it.
pub static LOG_LEVELS: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

async fn diag(folder: &TempDir, db: wms_db::Db) -> wms_diag::service::Diag {
    let _starting = LOG_LEVELS.read().await;
    let log = logging();
    let setup = wms_diag::service::Setup {
        logger: log.logger.clone(),
        db,
        data_dir: folder.path().to_path_buf(),
        log_dir: log.dir.clone(),
        crash_dir: folder.path().join("crash"),
        folders: Vec::new(),
        ffmpeg: None,
        probe_hardware: false,
        roomy: false,
    };
    wms_diag::service::Diag::start(setup).await.unwrap()
}
