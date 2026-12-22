// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's HTTP side: the client API, and what applies to every request.

mod api;
mod events;
mod folders;
mod host_media;
mod internet;
mod live;
mod midi;
pub use live::{Audio, LiveOptions, SmallMachine, ToneMapPolicy};
mod media;
mod network;
mod offline;
mod pages;
mod play;
mod scan;
mod scan_modules;
mod serve;

use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};

use axum::{
    Router,
    extract::Request,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing,
};
use http::{HeaderMap, HeaderValue, Method, StatusCode, header, request::Parts};
use tower_http::compression::{CompressionLayer, Predicate};
use witty_client_api::{BASE_PATH, Secret};
use wms_api::{Auth, Host, Operation, Problem};
use wms_core::{Core, Origin, Viewer};
use wms_library::Library;

pub use api::{KaraokeSetup, StartedDisc, module_person};
pub use host_media::{
    Backoff, FileOptions, FileSource, LiveSource, ModuleBody, ModuleReader, PlayoutItem, ReadError, StartedStream,
};
pub use internet::Fake;
pub use network::Network;
pub use play::{Playback, PlaybackEvent};
pub use scan::{Busy, Scan};
pub use serve::{MAX_CONNECTIONS, bind, open_port, serve};

/// Where metadata providers are asked.
#[derive(Clone)]
pub(crate) struct Providers {
    pub(crate) fetch: Arc<dyn wms_metadata::Fetch>,
    pub(crate) urls: wms_metadata::Urls,
}

impl std::fmt::Debug for Providers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Providers")
    }
}

/// The server, as its handlers see it.
#[derive(Debug, Clone)]
pub struct App {
    core: Core,
    /// Titles, progress and search.
    library: Library,
    /// Logos of studios, networks and services.
    logos: Arc<internet::LogoService>,
    /// What the server asks of the internet for logos.
    internet: internet::Internet,
    logo_dir: PathBuf,
    /// Made fresh at every start.
    instance: String,
    network: Network,
    /// Whether the first account can be made from the home network without the setup code.
    setup_from_home: bool,
    /// What is playing.
    playbacks: Arc<play::Playbacks>,
    subtitle_cache: Arc<wms_scan::subtitles::SubtitleCache>,
    /// What converts video, when the server has FFmpeg.
    engine: Arc<std::sync::OnceLock<Arc<play::Engine>>>,
    midi: Arc<std::sync::OnceLock<midi::Midi>>,
    /// How routes of modules are read, for the streams that come from one.
    module_reader: Arc<std::sync::OnceLock<Arc<dyn host_media::ModuleReader>>>,
    /// What looks after the libraries' files; without it the routes for that answer that it isn't here.
    scan: Arc<Scan>,
    /// Looks for and installs new releases. Without it, the update operations answer 503.
    updater: Option<wms_update::Updater>,
    /// Backups, when the server has them.
    backup: Option<wms_backup::Service>,
    /// Logs, crash reports, system facts and statistics, once the server has started them.
    diag: Option<wms_diag::service::Diag>,
    /// The installed modules, when they run.
    modules: Option<wms_modules::Modules>,
    /// Karaoke, when the server has it.
    karaoke: Arc<std::sync::OnceLock<Arc<api::Karaoke>>>,
    /// Song lyrics. Without them, the lyrics routes answer 503.
    lyrics: Option<wms_lyrics::Lyrics>,
    /// How the server reaches a transcode manager.
    manager_net: ManagerNet,
    /// What FFmpeg can do.
    media: media::Media,
    /// Where metadata providers are asked, when that isn't the internet as usual.
    metadata: Option<Providers>,
    /// The pages and the menu.
    screens: wms_screens::Screens,
}

/// How the server reaches a transcode manager.
#[derive(Clone)]
pub(crate) struct ManagerNet(pub(crate) Arc<dyn wms_play::convert::manager::Transport>);

impl std::fmt::Debug for ManagerNet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ManagerNet")
    }
}

/// What a handler is told about the caller.
#[derive(Debug, Clone)]
pub struct Caller {
    viewer: Option<Viewer>,
    origin: Origin,
    /// What the request was signed with, when that was a header.
    token: Option<Secret>,
    /// Where the request's page came from, when that's this server.
    page: Option<String>,
    /// The last live event the device saw.
    last_event: Option<String>,
    /// The Range header, when a player asks for a piece of a file.
    range: Option<String>,
    /// The tags of the answer the caller already holds (`If-None-Match`).
    if_none_match: Option<String>,
    /// The setup code a request carried in `X-Setup-Code`, for the few things allowed before there is an account.
    setup_code: Option<String>,
    /// What the program that asked calls itself.
    agent: Option<String>,
}

impl Caller {
    /// Who's signed in. The router has let nobody else through, so this fails only if a handler asks on an operation
    /// that's open to anyone.
    fn viewer(&self) -> Result<&Viewer, Problem> {
        self.viewer.as_ref().ok_or_else(Problem::signed_out)
    }

    /// What the request's Range header says, if it has one.
    fn range(&self) -> Option<&str> {
        self.range.as_deref()
    }
}

/// Lyrics as the server runs them: online sources are reached on the internet only, the owner's mirror also on the
/// home network.
pub async fn lyrics_for_server(db: wms_db::Db) -> Result<wms_lyrics::Lyrics, String> {
    let words = |e: wms_metadata::FetchError| e.to_string();
    let public = wms_metadata::HttpFetch::new(wms_lyrics::online::USER_AGENT).map_err(words)?;
    let home = wms_metadata::HttpFetch::home_network(wms_lyrics::online::USER_AGENT).map_err(words)?;
    let online = wms_lyrics::online::Online::new(Arc::new(public), Arc::new(home));
    wms_lyrics::Lyrics::start(db, online).await.map_err(|e| e.to_string())
}

/// The address a connection came from. [`serve`] adds it to every request.
#[derive(Debug, Clone, Copy)]
pub struct Peer(pub SocketAddr);

impl App {
    /// A server over these rules and this library. Logos are kept in `logo_dir`.
    pub fn new(core: Core, library: Library, logo_dir: PathBuf, instance: String, network: Network, scan: Scan) -> App {
        let scan = Arc::new(scan);
        let screens = wms_library_screens::LibrarySources::new(library.clone(), core.clone())
            .with_watch(Arc::new(scan::WatchOffers(Arc::clone(&scan))))
            .register(wms_screens::Screens::builder(core.clone()))
            .build();
        let internet = internet::Internet::new();
        let logos = internet::logos(&library, logo_dir.clone(), internet.clone());
        scan.give_logos(logos.clone());
        let engine: Arc<std::sync::OnceLock<Arc<play::Engine>>> = Arc::default();
        let _ = scan.shared.playing.set(Arc::clone(&engine));
        App {
            core,
            library,
            logos,
            internet,
            logo_dir,
            instance,
            network,
            setup_from_home: false,
            scan,
            playbacks: Arc::default(),
            subtitle_cache: Arc::new(wms_scan::subtitles::SubtitleCache::new(64, 32 << 20)),
            engine,
            module_reader: Arc::default(),
            modules: None,
            screens,
            lyrics: None,
            midi: Arc::default(),
            karaoke: Arc::default(),
            updater: None,
            backup: None,
            diag: None,
            manager_net: ManagerNet(Arc::new(internet::ManagerNet::new())),
            media: media::Media::new(wms_media::Locate::from_env()),
            metadata: None,
        }
    }

    /// For tests: health checks started from now on wait until the returned gate is notified, so a test can hold one
    /// open while it asks again.
    #[doc(hidden)]
    pub fn hold_health_checks(&self) -> Arc<tokio::sync::Notify> {
        let gate = Arc::new(tokio::sync::Notify::new());
        if let Ok(mut held) = self.scan.check_gate.lock() {
            *held = Some(Arc::clone(&gate));
        }
        gate
    }

    /// Carries on the scans a restart cut short, and scans every library now and then, until the returned task is
    /// aborted.
    pub fn keep_scanning(&self) -> tokio::task::JoinHandle<()> {
        self.scan.keep_going()
    }

    /// For tests: searches for suggested matches started after this wait until the returned gate is notified.
    #[doc(hidden)]
    pub fn hold_suggestions(&self) -> Arc<tokio::sync::Notify> {
        let gate = Arc::new(tokio::sync::Notify::new());
        if let Ok(mut held) = self.scan.suggest_gate.lock() {
            *held = Some(Arc::clone(&gate));
        }
        gate
    }

    /// For tests: the scan job, so that a test can hold every scan back.
    #[doc(hidden)]
    pub fn scanner(&self) -> wms_library::Scanner {
        self.scan.scanner.clone()
    }

    /// Starts watching the libraries' folders, without the periodic scan: what [`App::keep_scanning`] starts too.
    pub fn start_watching(&self) {
        self.scan.start_watching();
    }

    /// The server is stopping: scans end so that they carry on at the next start.
    pub fn stop_scanning(&self) {
        self.scan.stopping();
    }

    /// Answers every ask of the internet for logos with `answer`, so tests never use the network.
    pub fn with_fake_internet(self, answer: Fake) -> App {
        let internet = internet::Internet::fake(answer);
        let logos = internet::logos(&self.library, self.logo_dir.clone(), internet.clone());
        self.scan.give_logos(logos.clone());
        App { logos, internet, ..self }
    }

    /// Reaches the transcode manager through `transport`, so tests never leave the machine.
    pub fn with_manager_transport(self, transport: Arc<dyn wms_play::convert::manager::Transport>) -> App {
        App { manager_net: ManagerNet(transport), ..self }
    }

    /// Serves these pages and this menu, with the data sources the areas registered, in place of the bare ones.
    pub fn screens(self, screens: wms_screens::Screens) -> App {
        App { screens, ..self }
    }

    /// Serves the installed modules: their routes, and installing and turning them on. Libraries of a kind a module
    /// scans are scanned by it from now on.
    pub fn modules(self, modules: wms_modules::Modules) -> App {
        self.scan.give_modules(modules.clone());
        let core = self.core.clone();
        modules.on_change(move |c| {
            core.tell(match c {
                wms_modules::Changed::Module(id) => wms_core::Change::Module(id),
                wms_modules::Changed::Settings { module, account } => {
                    wms_core::Change::ModuleSettings { module, account }
                }
            });
        });
        App { modules: Some(modules), ..self }
    }

    /// Serves song lyrics.
    #[must_use]
    pub fn lyrics(self, lyrics: wms_lyrics::Lyrics) -> App {
        App { lyrics: Some(lyrics), ..self }
    }

    /// Looks for FFmpeg there, instead of beside the server and on the `PATH`.
    pub fn ffmpeg(self, locate: wms_media::Locate) -> App {
        App { media: media::Media::new(locate), ..self }
    }

    /// Asks metadata providers through `fetch`, at these addresses.
    pub fn metadata(self, fetch: Arc<dyn wms_metadata::Fetch>, urls: wms_metadata::Urls) -> App {
        App { metadata: Some(Providers { fetch, urls }), ..self }
    }

    /// Lets the first account be made from the home network without the setup code, as the config file can say.
    pub fn setup_from_home(self, on: bool) -> App {
        App { setup_from_home: on, ..self }
    }

    /// Lets the server convert video. Without it, only what a device can play as it is can be played. Needs a runtime.
    #[must_use]
    pub fn with_playback(self, playback: Playback) -> App {
        self.enable_playback(playback);
        self
    }

    /// Sets the folder MIDI songs are played into; without it they can't be heard.
    pub fn enable_midi(&self, dir: PathBuf) {
        let _ = self.midi.set(midi::Midi::new(dir));
    }

    /// Lets the server convert video from now on, once, for every clone of this app: FFmpeg can be looked for after the
    /// server is answering. Needs a runtime.
    pub fn enable_playback(&self, playback: Playback) {
        let mut first = false;
        let _ = self.engine.get_or_init(|| {
            first = true;
            if let Some(lyrics) = &self.lyrics {
                lyrics.use_tools(playback.tools.clone());
            }
            Arc::new(play::Engine::start(playback))
        });
        if first {
            // What is kept for a title goes when the title does: looked over at the start, and when titles are removed.
            let (app, removed) = (self.clone(), self.library.removals());
            tokio::spawn(async move {
                app.sweep_canvases().await;
                loop {
                    removed.notified().await;
                    app.sweep_canvases().await;
                }
            });
        }
    }

    /// Told when a title starts or stops playing (not for live streams or recordings). The server announces them to
    /// modules as `playback.started` and `playback.stopped`.
    #[must_use]
    pub fn playback_events(&self) -> tokio::sync::broadcast::Receiver<PlaybackEvent> {
        self.playbacks.events()
    }

    /// The ways of using the graphics chip that conversions leave alone now. For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn gpu_paths_off(&self) -> Vec<&'static str> {
        let Some(engine) = self.engine.get() else { return Vec::new() };
        engine.selector.gpu_paths().into_iter().filter(|p| p.off).map(|p| p.id).collect()
    }

    /// How many subtitle files are converted and kept ready (LIB-073). For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn cached_subtitles(&self) -> usize {
        self.subtitle_cache.len()
    }

    /// Lets playbacks go after `idle` without being asked for, instead of the default five minutes. For tests.
    #[must_use]
    pub fn playback_idle(self, idle: std::time::Duration) -> App {
        App { playbacks: Arc::new(play::Playbacks::idle_after(idle)), ..self }
    }

    /// The hardware encoders that were tried and work, such as `h264_nvenc`. Nothing until the tests at the start have
    /// finished, and nothing when no hardware encoder is allowed.
    pub fn working_encoders(&self) -> Vec<String> {
        self.engine.get().map(|engine| engine.working_encoders()).unwrap_or_default()
    }

    /// Lets the update operations reach the server's updater. Cloning an updater shares it.
    pub fn updater(self, updater: wms_update::Updater) -> App {
        App { updater: Some(updater), ..self }
    }

    /// Gives the server its backups: the routes under `/backup` answer through this.
    pub fn backup(mut self, service: wms_backup::Service) -> App {
        self.backup = Some(service);
        self
    }

    /// Answers for logs, crash reports, system facts and statistics.
    pub fn diag(mut self, service: wms_diag::service::Diag) -> App {
        self.diag = Some(service);
        self
    }

    /// Everything the server answers.
    pub fn router(self) -> Router {
        // Routes the contract can't describe: a package as the body, a module's own routes (api/client/modules.yaml) and
        // the streams modules start.
        let (install, route, upload, stream) = (self.clone(), self.clone(), self.clone(), self.clone());
        let api = wms_api::router(self)
            .route("/modules/install", routing::post(move |r| install.clone().install_module(r)))
            .route("/modules/{moduleId}/{*path}", routing::any(move |p, r| route.clone().module_route(p, r)))
            .route("/module-transcodes/{stream}/{file}", routing::get(move |p, r| stream.clone().module_stream(p, r)))
            .layer(middleware::from_fn_with_state(upload, api::backup::upload_before_router))
            .fallback(async || Problem::not_found())
            .method_not_allowed_fallback(async || {
                Problem::new(StatusCode::METHOD_NOT_ALLOWED, "wrong_method", "That can't be done here")
            });
        Router::new()
            .nest(BASE_PATH, api)
            .route("/api/kit/{file}", routing::get(pages::kit))
            .fallback(pages::answer)
            .layer(middleware::from_fn(every_answer))
            .layer(
                CompressionLayer::new().compress_when(
                    tower_http::compression::DefaultPredicate::new()
                        .and(tower_http::compression::predicate::NotForContentType::const_new("application/zip")),
                ),
            )
    }
}

impl Host for App {
    type Ctx = Caller;

    async fn authorize(&self, operation: &'static Operation, request: &Parts) -> Result<Caller, Problem> {
        // Without an address nobody can tell who's asking, so nobody is let in as being here.
        let Some(Peer(peer)) = request.extensions.get::<Peer>() else {
            return Err(Problem::internal(&"a request came without the address it's from"));
        };
        let address = peer.ip().to_canonical();
        let here = is_here(address, &request.headers);
        let origin = Origin { address, here, home: here || is_home(address, &request.headers) };
        let page = own_page(&request.headers).map(str::to_owned);
        let token = bearer(&request.headers).map(Secret::new);
        let cookie = match token {
            Some(_) => None,
            // A browser adds the cookie whoever made the request, so a change also has to come from our own page.
            None if page.is_none() && !matches!(request.method, Method::GET | Method::HEAD) => None,
            None => cookie(&request.headers, &cookie_name(self.core.server_id())),
        };
        let viewer = match token.as_ref().map(Secret::expose).or(cookie) {
            Some(token) => self.core.viewer(token).await.map_err(api::problem)?,
            None => None,
        };
        let allowed = match (operation.auth, &viewer) {
            (Auth::Public, _) => true,
            (_, None) => return Err(Problem::signed_out()),
            (Auth::User, Some(_)) => true,
            (Auth::Adult, Some(v)) => v.account.role.is_adult(),
            (Auth::Admin, Some(v)) => v.is_admin(),
        };
        if !allowed {
            return Err(Problem::forbidden());
        }
        let last_event = request.headers.get("last-event-id").and_then(|v| v.to_str().ok()).map(str::to_owned);
        let header = |name: &str| request.headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let (setup_code, if_none_match) = (header("x-setup-code"), header("if-none-match"));
        // A player that is told to start somewhere else than the start of a file doesn't ask for the rest of it.
        let range = header("range").filter(|_| !request.headers.contains_key(header::IF_RANGE));
        let agent = request.headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(str::to_owned);
        Ok(Caller { viewer, origin, token, page, last_event, setup_code, range, agent, if_none_match })
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers.get(header::AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token.trim())
}

/// The cookie a browser keeps its sign-in in. Cookies are shared by every port of a computer, so each server has a name
/// of its own.
fn cookie_name(server: &str) -> String {
    format!("witty_{}", server.get(..8).unwrap_or(server))
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let pairs = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'));
    pairs.filter_map(|pair| pair.trim().split_once('=')).find(|(n, _)| *n == name).map(|(_, value)| value)
}

/// The `Origin` of a request made by a page of this server's own, such as `http://media.example:8080`.
fn own_page(headers: &HeaderMap) -> Option<&str> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let origin = headers.get(header::ORIGIN)?.to_str().ok()?;
    let (scheme, name) = origin.split_once("://")?;
    (matches!(scheme, "http" | "https") && name == host).then_some(origin)
}

/// Whether a request was made at the server's own computer, by its own page or by a program there.
///
/// The address isn't enough. A reverse proxy's requests come from this computer too, and so do those of a page from
/// anywhere that made its own name lead here. So the name asked for has to be this computer's, nothing may say the
/// request was passed on, and a browser has to say it comes from the same page.
fn is_here(address: IpAddr, headers: &HeaderMap) -> bool {
    const PASSED_ON: [&str; 5] = ["forwarded", "x-forwarded-for", "x-forwarded-host", "x-real-ip", "via"];
    if !address.is_loopback() || PASSED_ON.iter().any(|h| headers.contains_key(*h)) {
        return false;
    }
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else { return false };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    if !matches!(name, "localhost" | "127.0.0.1" | "[::1]") {
        return false;
    }
    match headers.get(header::ORIGIN) {
        None => true,
        Some(origin) => origin.to_str().is_ok_and(|o| o.strip_prefix("http://") == Some(host)),
    }
}

/// Whether a request was made on the home network: straight from an address only a home network has, naming the
/// server by a name only a home network can find.
///
/// A proxy's requests could come from anywhere, so nothing passed on counts; RS7 adds proxies the owner trusts. The
/// name matters because a page on the internet can make its own name lead to this server (DNS rebinding) and reach it
/// from a visitor's browser at home. It can't do that with an address or a name like these.
fn is_home(address: IpAddr, headers: &HeaderMap) -> bool {
    const PASSED_ON: [&str; 5] = ["forwarded", "x-forwarded-for", "x-forwarded-host", "x-real-ip", "via"];
    let private = match address {
        IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
    };
    if !private || PASSED_ON.iter().any(|h| headers.contains_key(*h)) {
        return false;
    }
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else { return false };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    let name = name.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
    const LOCAL: [&str; 9] =
        [".localhost", ".local", ".localdomain", ".lan", ".home", ".home.arpa", ".fritz.box", ".internal", ".intranet"];
    let local = name.parse::<IpAddr>().is_ok()
        || (!name.is_empty() && !name.contains('.'))
        || LOCAL.iter().any(|end| name.ends_with(end));
    // A browser says which page asked. It has to be this server's own.
    local && (!headers.contains_key(header::ORIGIN) || own_page(headers).is_some())
}

/// Headers that go on every answer.
async fn every_answer(request: Request, next: Next) -> Response {
    // A playback's address is a credential, so the log never has it.
    let note = tracing::enabled!(target: "wms_http::request", tracing::Level::DEBUG)
        .then(|| (request.method().clone(), play::redact(request.uri().path()).into_owned()));
    let mut response = next.run(request).await.into_response();
    if let Some((method, path)) = note {
        tracing::debug!(target: "wms_http::request", %method, %path, status = response.status().as_u16(), "answered");
    }
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    // The API's answers are never pages. The web app's files bring a policy of their own.
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(address: &str, headers: &[(&'static str, &'static str)]) -> bool {
        let headers = headers.iter().map(|(k, v)| (k.parse().expect("name"), HeaderValue::from_static(v))).collect();
        is_here(address.parse().expect("address"), &headers)
    }

    #[test]
    fn our_own_page_has_our_name() {
        let page = |host: &'static str, origin: &'static str| {
            let pairs = [(header::HOST, host), (header::ORIGIN, origin)];
            own_page(&pairs.map(|(k, v)| (k, HeaderValue::from_static(v))).into_iter().collect()).is_some()
        };
        assert!(page("media.example:8080", "http://media.example:8080"));
        assert!(page("media.example", "https://media.example"), "behind a proxy that does HTTPS");
        assert!(!page("media.example:8080", "http://media.example:9090"), "another program on the same computer");
        assert!(!page("media.example", "http://media.example.evil.example"));
        assert!(!page("media.example", "null"), "a page without a home");
    }

    #[test]
    fn only_our_cookie_counts() {
        let headers =
            HeaderMap::from_iter([(header::COOKIE, HeaderValue::from_static("a=1; witty_12=no; witty_1=yes"))]);
        assert_eq!(cookie(&headers, "witty_1"), Some("yes"));
        assert_eq!(cookie(&headers, "witty_3"), None);
    }

    #[test]
    fn only_the_home_network_is_home() {
        let home = |address: &str, headers: &[(&'static str, &'static str)]| {
            let headers =
                headers.iter().map(|(k, v)| (k.parse().expect("name"), HeaderValue::from_static(v))).collect();
            is_home(address.parse().expect("address"), &headers)
        };
        assert!(home("192.168.1.20", &[("host", "192.168.1.2:9797")]));
        assert!(home("10.0.0.5", &[("host", "media.lan"), ("origin", "http://media.lan")]));
        assert!(home("fd00::5", &[("host", "[fd00::2]:9797")]));
        assert!(home("fe80::1", &[("host", "nas:9797")]), "a computer's own name");
        assert!(!home("203.0.113.9", &[("host", "192.168.1.2:9797")]), "the internet");
        assert!(!home("100.64.0.7", &[("host", "192.168.1.2:9797")]), "a VPN's shared addresses");
        assert!(!home("192.168.1.20", &[("host", "media.example.com")]), "a name the internet can find");
        assert!(!home("192.168.1.20", &[("host", "192.168.1.2"), ("origin", "http://evil.example")]), "another page");
        assert!(!home("192.168.1.20", &[("host", "192.168.1.2"), ("x-forwarded-for", "203.0.113.9")]), "a proxy");
        assert!(!home("192.168.1.20", &[]), "no name at all");
    }

    #[test]
    fn only_this_computer_is_here() {
        assert!(here("127.0.0.1", &[("host", "localhost:9797")]));
        assert!(here("::1", &[("host", "[::1]:9797"), ("origin", "http://[::1]:9797")]));
        assert!(!here("192.0.2.1", &[("host", "localhost:9797")]), "another computer");
        assert!(!here("127.0.0.1", &[("host", "evil.example:9797")]), "a page that renamed itself");
        assert!(!here("127.0.0.1", &[("host", "localhost:9797"), ("origin", "http://evil.example")]), "another page");
        assert!(!here("127.0.0.1", &[("host", "localhost:9797"), ("x-forwarded-for", "192.0.2.1")]), "a proxy");
        assert!(!here("127.0.0.1", &[]), "no name at all");
    }
}
