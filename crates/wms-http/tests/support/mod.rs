// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A real server on a free port, and what's needed to talk to it.

#![allow(dead_code, clippy::unwrap_used)]

pub mod people;

use std::net::SocketAddr;
use std::sync::Arc;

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
    /// The app itself, for what only code in the server calls.
    pub app: App,
    pub core: Core,
    /// The areas' services, when this server has them.
    pub notify: Option<wms_notify::Service>,
    pub remote: Option<wms_remote::service::Service>,
    /// Private connections, when the server was started with them.
    pub p2p: Option<wms_p2p::Service>,
    /// What the service's helper was told, when it was.
    pub helper: Option<wms_p2p::FakeHelper>,
    /// The installed modules.
    pub modules: wms_modules::Modules,
    /// The library, for what a test sets up through it.
    pub library: wms_library::Library,
    pub network: wms_http::Network,
    /// The server's data folder.
    pub data: std::path::PathBuf,
    /// The server's database.
    pub db: Db,
    /// Its doctor, so that a test can hold the one turn there is.
    pub repair: wms_diag::doctor::Service,
    _folder: TempDir,
    /// Its turn among the servers that run FFmpeg, kept until the test ends.
    _turn: Option<Turn>,
}

/// How many test servers may run FFmpeg at once. Windows starts each FFmpeg slowly, and a machine that is busy with
/// other work then runs past the waits of tests that all convert at the same time.
const TURNS: usize = if cfg!(windows) { 1 } else { 8 };

static TURN: (std::sync::Mutex<usize>, std::sync::Condvar) = (std::sync::Mutex::new(0), std::sync::Condvar::new());

/// One server's turn to run FFmpeg: given back when it is dropped.
struct Turn;

impl Turn {
    /// Waits for a turn. Each test has a thread of its own, so waiting here holds up nothing else.
    fn take() -> Turn {
        let mut busy = TURN.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while *busy >= TURNS {
            busy = TURN.1.wait(busy).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *busy += 1;
        Turn
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *TURN.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) -= 1;
        TURN.1.notify_one();
    }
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

/// What a proxy that encrypts adds to a request from the internet.
pub const AWAY: [(&str, &str); 2] = [("x-forwarded-for", "192.0.2.1"), ("x-forwarded-proto", "https")];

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

    /// Gives the server a film database key without what saving it through the settings does: asking at once about
    /// every film and show that has no poster. For a test about titles that are not matched yet.
    pub async fn keep_key(&self) {
        let change = wms_core::SettingsChange { tmdb_key: Some("a-test-key".into()), ..Default::default() };
        self.core.change_settings(change).await.unwrap();
    }

    pub async fn start() -> Server {
        Server::start_with(false).await
    }

    /// With `setup_from_home` as the config file can set it.
    pub async fn start_with(setup_from_home: bool) -> Server {
        Server::start_opts(Opts { setup_from_home, ..Opts::default() }).await
    }

    /// A server that can convert video, or nothing where this machine has no FFmpeg.
    pub async fn start_media() -> Option<Server> {
        let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()?;
        Some(Server::start_opts(Opts { tools: Some(tools), ..Opts::default() }).await)
    }

    /// As `start_media`, with statistics: what is being watched is read from them.
    #[allow(dead_code, reason = "not every test program asks who watches")]
    pub async fn start_media_diag() -> Option<Server> {
        let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()?;
        Some(Server::start_opts(Opts { tools: Some(tools), diag: true, ..Opts::default() }).await)
    }

    /// As `start_media`, with every module's process running `command`, and the modules converting with it too.
    pub async fn start_media_modules(command: Vec<String>) -> Option<Server> {
        Server::media_modules(command, false).await
    }

    /// As `start_media_modules`, with statistics: what is being watched is read from them.
    #[allow(dead_code, reason = "not every test program asks who watches")]
    pub async fn start_media_modules_diag(command: Vec<String>) -> Option<Server> {
        Server::media_modules(command, true).await
    }

    async fn media_modules(command: Vec<String>, diag: bool) -> Option<Server> {
        let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()?;
        let opts = Opts { tools: Some(tools.clone()), module_command: Some(command), diag, ..Opts::default() };
        let server = Server::start_opts(opts).await;
        let sessions = server.app.conversions().unwrap();
        server.modules.set_transcoding(wms_modules::Transcoding { tools, sessions }).unwrap();
        Some(server)
    }

    /// As `start_media`, converting as a machine with two processors and 2 GB would.
    pub async fn start_media_small() -> Option<Server> {
        let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()?;
        Some(Server::start_opts(Opts { tools: Some(tools), small: true, ..Opts::default() }).await)
    }

    /// As `start_media`, converting as a large machine would, whatever this one is: the encoder's preset is left alone.
    pub async fn start_media_roomy() -> Option<Server> {
        let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()?;
        Some(Server::start_opts(Opts { tools: Some(tools), roomy: true, ..Opts::default() }).await)
    }

    /// As `start_media`, with playbacks that go after `idle` without being asked for.
    pub async fn start_media_idle(idle: std::time::Duration) -> Option<Server> {
        let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()?;
        Some(Server::start_opts(Opts { tools: Some(tools), idle: Some(idle), ..Opts::default() }).await)
    }

    /// With the internet answered by `answer`, so nothing leaves the test.
    pub async fn start_fake(answer: wms_http::Fake) -> Server {
        Server::start_opts(Opts { fake: Some(answer), ..Opts::default() }).await
    }

    /// With setup done and the first account made already, named `owner`, so a test signs in with `sign_in`.
    pub async fn start_scanning() -> Server {
        Server::start_opts(Opts { scanning: true, ..Opts::default() }).await
    }

    /// As `start_scanning`, on a server that nobody has set up yet.
    pub async fn start_scanning_unset() -> Server {
        Server::start_opts(Opts { scanning: true, unset: true, ..Opts::default() }).await
    }

    /// The same, with the metadata services answering from these fixtures.
    pub async fn start_describing(fetch: wms_metadata::FixtureFetch) -> Server {
        Server::start_describing_with(fetch, None).await
    }

    /// The same, with TVmaze answering too (from the fixtures), as a second source for shows.
    pub async fn start_describing_with_maze(fetch: wms_metadata::FixtureFetch) -> Server {
        Server::start_opts(Opts { scanning: true, fetch: Some(fetch), tvmaze: true, ..Opts::default() }).await
    }

    /// The same, with the programs that read and make pictures from video.
    pub async fn start_describing_with(fetch: wms_metadata::FixtureFetch, tools: Option<wms_media::Tools>) -> Server {
        Server::start_opts(Opts { scanning: true, fetch: Some(fetch), tools, ..Opts::default() }).await
    }

    /// With the programs to make copies for devices, which look again at who may keep one this often while it is made.
    pub async fn start_offline(tools: Option<wms_media::Tools>, look: std::time::Duration) -> Server {
        Server::start_opts(Opts { scanning: true, tools, offline_look: Some(look), ..Opts::default() }).await
    }

    /// With these data sources answering pages.
    pub async fn start_with_sources(sources: Vec<Arc<dyn wms_screens::Source>>) -> Server {
        Server::start_opts(Opts { sources, ..Opts::default() }).await
    }

    /// With these pages' titles and data sources.
    pub async fn start_with_titles(
        titles: Arc<dyn wms_screens::Titles>,
        sources: Vec<Arc<dyn wms_screens::Source>>,
    ) -> Server {
        Server::start_opts(Opts { sources, titles: Some(titles), ..Opts::default() }).await
    }

    /// With every module's process running this program, in place of its package's.
    pub async fn start_running(program: Vec<String>) -> Server {
        Server::start_opts(Opts { module_command: Some(program), ..Opts::default() }).await
    }

    /// Scanning, with the online lyrics sources answering from these fixtures.
    pub async fn start_lyrics(sources: wms_metadata::FixtureFetch, tools: Option<wms_media::Tools>) -> Server {
        Server::start_opts(Opts { scanning: true, lyrics_sources: Some(sources), tools, ..Opts::default() }).await
    }

    /// Whose owner said folders on other machines may be chosen from anywhere.
    pub async fn start_network_paths() -> Server {
        Server::start_opts(Opts { network_paths: true, ..Opts::default() }).await
    }

    /// With an updater, so the update operations work.
    pub async fn start_updating(updater: wms_update::Updater) -> Server {
        Server::start_opts(Opts { updater: Some(updater), ..Opts::default() }).await
    }

    /// Reaching a transcode manager through `transport`.
    pub async fn start_managing(transport: Arc<dyn wms_play::convert::manager::Transport>) -> Server {
        Server::start_opts(Opts { manager: Some(transport), ..Opts::default() }).await
    }

    /// As `start_scanning`, with every module's process running `command` in place of its package's program.
    pub async fn start_modules(command: Vec<String>) -> Server {
        Server::start_opts(Opts { scanning: true, module_command: Some(command), ..Opts::default() }).await
    }

    /// Told at its start of a module store that is a folder.
    pub async fn start_with_store(folder: &std::path::Path, key: Option<String>) -> Server {
        let local_store = Some(wms_modules::LocalStore { folder: folder.to_owned(), key });
        Server::start_opts(Opts { local_store, ..Opts::default() }).await
    }

    /// With the logs, system facts and statistics. Every server of one test program shares one log, since a
    /// program has only one place for it.
    pub async fn start_diag() -> Server {
        Server::start_opts(Opts { diag: true, ..Opts::default() }).await
    }

    /// As [`Server::start_diag`], with the app built further by `build`.
    pub async fn start_diag_built(build: impl FnOnce(App) -> App) -> Server {
        Server::start_with_app(Opts { diag: true, ..Opts::default() }, build).await
    }

    /// Without the areas' services (notifications, remote access): what they answer is 503.
    pub async fn start_bare() -> Server {
        Server::start_opts(Opts { bare: true, closed: true, ..Opts::default() }).await
    }

    /// With private connections, as every server has them; `helper` says what their helper was told.
    pub async fn start_p2p() -> Server {
        Server::start_opts(Opts::default()).await
    }

    /// With the app built further by `build`, such as an area's own service put in the place of the one it has.
    pub async fn start_built(build: impl FnOnce(App) -> App) -> Server {
        Server::start_with_app(Opts::default(), build).await
    }

    /// With WittyDiagnoser, and these modules to check discs. Its folders are in the server's data folder, and a
    /// storage check keeps to small limits.
    pub async fn start_diagnoser(checkers: std::sync::Arc<dyn wms_diag::diagnoser::DiscCheckers>) -> Server {
        Server::start_opts(Opts { checkers: Some(checkers), ..Opts::default() }).await
    }

    /// With the administrator's screens, over the areas this server has: `with_diag` adds the logs and system facts,
    /// `areas` the notifications, remote access and private connections. The app comes back too, as the screens read
    /// the server's areas through it.
    pub async fn start_admin(with_diag: bool, areas: bool) -> (Server, App) {
        Server::start_admin_and(with_diag, areas, Vec::new()).await
    }

    /// As [`Server::start_admin`], with `more` pages beside the server's own.
    pub async fn start_admin_and(
        with_diag: bool,
        areas: bool,
        more: Vec<std::sync::Arc<dyn wms_screens::Pages>>,
    ) -> (Server, App) {
        let kept = std::sync::Arc::new(std::sync::Mutex::new(None));
        let keep = kept.clone();
        let server = Server::start_with_app(
            Opts { closed: true, diag: with_diag, bare: !areas, ..Opts::default() },
            move |app| {
                *keep.lock().unwrap() = Some(app.clone());
                app.server_screens_and(more)
            },
        )
        .await;
        let app = kept.lock().unwrap().take().unwrap();
        (server, app)
    }

    /// With remote access as a new server has it: off.
    pub async fn start_closed() -> Server {
        Server::start_opts(Opts { closed: true, ..Opts::default() }).await
    }

    /// Looking for FFmpeg there.
    pub async fn start_ffmpeg(locate: wms_media::Locate) -> Server {
        Server::start_built(|app| app.ffmpeg(locate)).await
    }

    /// Asking metadata providers through `fetch`, at these addresses, when a key is tried.
    pub async fn start_metadata(fetch: std::sync::Arc<dyn wms_metadata::Fetch>, urls: wms_metadata::Urls) -> Server {
        Server::start_built(|app| app.metadata(fetch, urls)).await
    }

    /// A server whose search for special features is answered by `finding`.
    pub async fn start_finding(finding: Arc<dyn wms_metadata::Fetch>) -> Server {
        Server::start_opts(Opts { finding: Some(finding), ..Opts::default() }).await
    }

    /// The server's data folder.
    #[allow(dead_code, reason = "not every test program looks there")]
    pub fn data_folder(&self) -> &std::path::Path {
        self._folder.path()
    }

    /// The same, with downloads taken through `pull` and FFmpeg to check them with, where there is one.
    #[allow(dead_code, reason = "not every test program downloads")]
    pub async fn start_downloading(
        finding: Arc<dyn wms_metadata::Fetch>,
        pull: Arc<dyn wms_metadata::pull::Pull>,
        tools: Option<wms_media::Tools>,
    ) -> Server {
        let opts = Opts { finding: Some(finding), pull: Some(pull), tools, ..Opts::default() };
        Server::start_opts(opts).await
    }

    async fn start_opts(opts: Opts) -> Server {
        Server::start_with_app(opts, |app| app).await
    }

    async fn start_with_app(opts: Opts, build: impl FnOnce(App) -> App) -> Server {
        let Opts {
            setup_from_home,
            finding,
            pull,
            network_paths,
            fake,
            scanning,
            unset,
            fetch,
            tools,
            tvmaze,
            idle,
            updater,
            diag: with_diag,
            offline_look,
            manager,
            small,
            roomy,
            module_command,
            local_store,
            closed,
            bare,
            checkers,
            sources,
            titles,
            lyrics_sources,
        } = opts;
        let turn = tools.is_some().then(Turn::take);
        let folder = tempfile::tempdir().unwrap();
        let db = Db::open(folder.path()).unwrap();
        let noted = db.clone();
        let knows = wms_modules::Knows::new(move |switches| {
            let db = noted.clone();
            async move { wms_core::know_module_switches(&db, switches).await.map_err(|e| e.to_string()) }
        });
        let setup = wms_modules::Setup {
            command: module_command,
            // Whatever this system lacks: these tests run no module in a box.
            layers: Some(wms_modules::Layers::ALL),
            local_store,
            knows: Some(knows),
            ..Default::default()
        };
        let modules = wms_modules::Modules::open_with(db.clone(), folder.path(), "0.10.0-alpha", setup);
        let modules = modules.await.unwrap();
        let after = wms_modules::AfterUpdate::look(modules.clone()).await.unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = wms_library::Library::start(db.clone(), core.clone()).await.unwrap();
        library.keep_specials_in(folder.path());
        // The folder the scan keeps its artwork in, below.
        let images = folder.path().join("artwork");
        let shares = wms_share::Shares::start(db.clone(), core.clone(), library.clone(), images).await.unwrap();
        let listener = wms_http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = listener.local_addr().unwrap();
        let network = wms_http::Network::new(address, wms_config::SetBy::File, folder.path().join("config.toml"));
        let here = wms_core::Origin {
            address: std::net::Ipv4Addr::LOCALHOST.into(),
            here: true,
            home: true,
            secure: false,
            proxied: false,
        };
        if scanning && !unset {
            core.create_first_account("owner", PASSWORD.into(), "test".into(), None, here).await.unwrap();
            // Until setup is finished nobody but the owner can sign in.
            core.finish_first_run("test").await.unwrap();
        }
        // Nothing here asks the internet: the services answer from fixtures.
        let fetch = std::sync::Arc::new(fetch.unwrap_or_default());
        let base = wms_metadata::Config {
            tvmaze_on: tvmaze,
            wikidata_on: false,
            pacing: wms_metadata::config::Pacing::off(),
            ..Default::default()
        };
        let scan = wms_http::Scan::build(
            core.clone(),
            library.clone(),
            folder.path(),
            &folder.path().join("artwork"),
            fetch,
            tools.clone(),
            base,
        );
        db.area(wms_notify::area()).await.unwrap();
        scan.give_notes(wms_notify::Notifications::new(db.clone()));
        let scan = match offline_look {
            Some(every) => scan.offline_looks_every(every),
            None => scan,
        };
        // Uploads leave a megabyte free, so that a test drive is never "full".
        let rules = wms_backup::Rules { protect: Vec::new(), free_floor: 1 << 20 };
        let folders = wms_backup::Folders::new(folder.path());
        let backups = wms_backup::Service::open(db.clone(), folders, "test", rules).await.unwrap();
        let mut settings = wms_diag::doctor::Settings::new(folder.path(), "0.10.0-alpha");
        settings.areas = vec![wms_db::core_area(), wms_core::activity_area(), wms_library::area(), wms_modules::area()];
        let repair = wms_diag::doctor::Service::new(settings);
        let reset = wms_backup::reset::Folders { data: folder.path().to_path_buf(), ..Default::default() };
        let mut app =
            App::new(core.clone(), library.clone(), folder.path().join("logos"), "test".into(), network.clone(), scan)
                .from_old(folder.path().to_path_buf(), 9)
                .repair(repair.clone())
                .reset(reset)
                .setup_from_home(setup_from_home)
                .allow_network_paths(network_paths)
                .backup(backups)
                .modules(modules.clone())
                .shares(shares)
                // A test never asks the internet: unless it brings its own stand-in, every provider answers "not found".
                .metadata(std::sync::Arc::new(wms_metadata::FixtureFetch::new()), wms_metadata::Urls::default())
                .find_specials_with(finding.unwrap_or_else(|| Arc::new(wms_metadata::FixtureFetch::new())));
        if let Some(pull) = pull {
            app = app.download_specials_with(pull);
        }
        // Online sources answer from fixtures, like everything else here.
        let lyrics_sources = std::sync::Arc::new(lyrics_sources.unwrap_or_default());
        let online = wms_lyrics::online::Online::new(lyrics_sources.clone(), lyrics_sources);
        let lyrics = wms_lyrics::Lyrics::start(db.clone(), online).await.unwrap();
        if let Some(tools) = &tools {
            lyrics.use_tools(tools.clone());
        }
        app = app.lyrics(lyrics);
        if let Some(updater) = updater {
            app = app.updater(updater);
        }
        if with_diag {
            app = app.diag(diag(&folder, db.clone()).await);
        }
        if let Some(checkers) = checkers {
            app = app.diagnoser(diagnoser(&folder, checkers));
        }
        let (mut notify, mut remote, mut p2p, mut helper) = (None, None, None, None);
        if !bare {
            db.steps(wms_notify::AREA, wms_notify::STEPS).await.unwrap();
            let service = wms_notify::Service::new(db.clone());
            app = app.notify(service.clone());
            notify = Some(service);
            let service = wms_remote::service::Service::new(
                db.clone(),
                folder.path(),
                address,
                wms_remote::settings::RemoteConfig {
                    remote_access: (!closed).then_some(true),
                    ..wms_remote::settings::RemoteConfig::default()
                },
            );
            service.start().await.unwrap();
            // Nothing in a test asks the network for a router.
            let none: wms_remote::service::Finder = std::sync::Arc::new(|| {
                Box::pin(async {
                    wms_remote::portmap::Probe { error: "no router in a test".into(), ..Default::default() }
                })
            });
            service.set_router_finder(none);
            // Nor does what it says depend on a VPN this machine is on.
            service.set_vpn_finder(std::sync::Arc::new(Vec::new));
            app = app.remote(service.clone());
            remote = Some(service);
            let together =
                wms_together::Service::new(wms_together::Fixed::default(), wms_http::Titles(library.clone()));
            together.start();
            app = app.together(together);
            let fake = wms_p2p::FakeHelper::new();
            let service = wms_p2p::Service::start(db.clone(), std::sync::Arc::new(fake.clone())).await.unwrap();
            app = app.p2p(service.clone());
            p2p = Some(service);
            helper = Some(fake);
        }
        if let Some(transport) = manager {
            app = app.with_manager_transport(transport);
        }
        if let Some(answer) = fake {
            app = app.with_fake_internet(answer);
        }
        app = match tools {
            Some(tools) if !scanning => {
                let mut playback = wms_http::Playback::new(tools, folder.path().join("transcode"), 2);
                if small {
                    let class = wms_media::hw::Class::Small;
                    let machine = wms_media::hw::Machine { class, cores: 2, host_cores: 2, memory_mb: 2048 };
                    playback = playback.with_machine(machine);
                }
                if roomy {
                    let class = wms_media::hw::Class::Roomy;
                    let machine = wms_media::hw::Machine { class, cores: 8, host_cores: 8, memory_mb: 16_384 };
                    playback = playback.with_machine(machine);
                }
                app.with_playback(playback)
            }
            _ => app,
        };
        if let Some(idle) = idle {
            app = app.playback_idle(idle);
        }
        if !sources.is_empty() {
            let mut screens = sources.into_iter().fold(wms_screens::Screens::builder(core.clone()), |b, s| b.source(s));
            if let Some(titles) = titles {
                screens = screens.titles(titles);
            }
            app = app.screens(screens.build());
        }
        // The first one given counts: a test's own, when it brings one.
        let app = build(app).after_update(after);
        // As the server's own program does: what modules have open for a person is looked at again when they change.
        let told = modules.clone();
        core.listen(move |h| {
            if let wms_core::Happened::AccountChanged(id) = h {
                told.person_changed(*id);
            }
        });
        let limits = app.connections();
        tokio::spawn(wms_http::serve(listener, app.clone().router(), limits, std::future::pending()));
        Server {
            address,
            app,
            core,
            modules,
            library,
            notify,
            remote,
            p2p,
            helper,
            network,
            data: folder.path().to_path_buf(),
            db,
            repair,
            _folder: folder,
            _turn: turn,
        }
    }

    /// The image cache the server keeps pictures in.
    pub fn images(&self) -> wms_pictures::ImageCache {
        wms_pictures::ImageCache::new(self._folder.path().join("artwork"))
    }

    pub fn wire(&self) -> Wire {
        Wire { address: self.address, http: Http::builder(TokioExecutor::new()).build_http(), extra: Vec::new() }
    }

    /// A client that isn't signed in.
    pub fn client(&self) -> Client<Wire> {
        Client::new(self.wire())
    }

    /// The same, from the internet through a proxy that encrypts: a request that was passed on is never from the
    /// server's own computer. The server has to let in who is away, as [`Server::start`] does.
    pub fn away(&self) -> Client<Wire> {
        Client::new(Wire { extra: AWAY.to_vec(), ..self.wire() })
    }

    /// From another device on the home network: not the server's own computer.
    pub fn home(&self) -> Client<Wire> {
        Client::new(Wire { extra: vec![("host", "media-box.lan")], ..self.wire() })
    }

    /// A client that isn't signed in, whose requests also say this.
    pub fn saying(&self, extra: &[(&'static str, &'static str)]) -> Client<Wire> {
        Client::new(Wire { extra: extra.to_vec(), ..self.wire() })
    }

    /// From the internet with nothing hiding it: a name the internet can find, no proxy and no encryption.
    pub fn elsewhere(&self) -> Client<Wire> {
        Client::new(Wire { extra: vec![("host", "media.example.com")], ..self.wire() })
    }

    /// Makes the first account, `owner`, finishes first-run setup, and gives a client signed in as it.
    pub async fn owner(&self) -> Client<Wire> {
        let owner = self.founder().await;
        owner.finish_first_run().await.unwrap();
        owner
    }

    /// The same, with first-run setup still going on.
    pub async fn founder(&self) -> Client<Wire> {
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
        (parts.status, parts.headers, String::from_utf8_lossy(&body).into_owned())
    }

    /// One request, with the answer's body as it came.
    pub async fn fetch_bytes(&self, method: &str, path: &str, token: &str) -> (StatusCode, http::HeaderMap, Bytes) {
        let request =
            Request::builder().method(method).uri(path).header(header::AUTHORIZATION, format!("Bearer {token}"));
        let (parts, body) = self.wire().open(request.body(Bytes::new()).unwrap()).await.unwrap().into_parts();
        (parts.status, parts.headers, body.collect().await.unwrap().to_bytes())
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

    /// The same, with the answer's body as it came.
    pub async fn send_bytes(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, http::HeaderMap, Bytes) {
        let request = Request::builder().method(method).uri(path);
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let (parts, body) = self.wire().open(request.body(Bytes::new()).unwrap()).await.unwrap().into_parts();
        (parts.status, parts.headers, body.collect().await.unwrap().to_bytes())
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

    /// One request with these headers and a JSON body.
    pub async fn send_json(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, http::HeaderMap, String) {
        let request = Request::builder().method(method).uri(path).header(header::CONTENT_TYPE, "application/json");
        let request = headers.iter().fold(request, |request, (name, value)| request.header(*name, *value));
        let (parts, body) =
            self.wire().open(request.body(Bytes::from(body.to_owned())).unwrap()).await.unwrap().into_parts();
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

/// Runs a program that makes a test file, and fails with a clear message when it takes longer than `secs`, instead of
/// leaving the test waiting for ever. The program is killed when time is up.
pub fn run_timed(mut command: std::process::Command, secs: u64) -> std::process::Output {
    use std::io::Read;
    use std::process::Stdio;
    let mut child =
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("the program starts");
    let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    // Each is read on its own: a program that fills one while the other is waited for would never end.
    let out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        bytes
    });
    let err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = err.read_to_end(&mut bytes);
        bytes
    });
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed().as_secs() >= secs {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{command:?} took longer than {secs} s and was stopped");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let (stdout, stderr) = (out.join().unwrap(), err.join().unwrap());
    std::process::Output { status, stdout, stderr }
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
        // A test program that listens to the log itself has set its own already; it reads nothing from this one.
        let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer));
        Logging { logger, dir: dir.path().to_path_buf(), _log: log, _dir: dir }
    })
}

/// A server of only these rules, with an empty library and nothing else given to it, for a test that builds its own
/// router.
#[allow(dead_code, reason = "not every test program builds its own")]
pub async fn bare_app(core: Core, db: Db, folder: &std::path::Path, instance: &str, network: wms_http::Network) -> App {
    let library = wms_library::Library::start(db, core.clone()).await.unwrap();
    let base = wms_metadata::Config {
        tvmaze_on: false,
        wikidata_on: false,
        pacing: wms_metadata::config::Pacing::off(),
        ..Default::default()
    };
    let fetch = Arc::new(wms_metadata::FixtureFetch::default());
    let scan = wms_http::Scan::build(core.clone(), library.clone(), folder, &folder.join("artwork"), fetch, None, base);
    App::new(core, library, folder.join("logos"), instance.into(), network, scan)
}

/// Every server of one test program shares one logger, and each diag service sets its levels as it starts. A test
/// that changes the levels and reads them back holds this for writing, so no server starts in the middle of it.
pub static LOG_LEVELS: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

fn diagnoser(
    folder: &TempDir,
    checkers: std::sync::Arc<dyn wms_diag::diagnoser::DiscCheckers>,
) -> wms_diag::diagnoser::Diagnoser {
    use std::time::Duration;
    let own = |name: &str| {
        let path = folder.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let folders = wms_diag::diagnoser::ServerFolders {
        data: folder.path().to_path_buf(),
        transcode: own("transcode"),
        cache: own("cache"),
        images: own("images"),
        logs: own("logs"),
    };
    wms_diag::diagnoser::Diagnoser::new(wms_diag::diagnoser::Setup {
        folders,
        version: "test".into(),
        busy: None,
        storage: wms_diag::storage::StorageContext::default(),
        checkers,
        limits: wms_diag::storage::Limits {
            walk_entries: 50,
            walk_budget: Duration::from_secs(5),
            speed_bytes: 1 << 20,
            speed_budget: Duration::from_secs(5),
            write_bytes: 1 << 20,
        },
    })
}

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

/// What a test server is started with.
#[derive(Default)]
struct Opts {
    lyrics_sources: Option<wms_metadata::FixtureFetch>,
    setup_from_home: bool,
    network_paths: bool,
    fake: Option<wms_http::Fake>,
    scanning: bool,
    /// Leaves the server without its first account.
    unset: bool,
    fetch: Option<wms_metadata::FixtureFetch>,
    tools: Option<wms_media::Tools>,
    tvmaze: bool,
    idle: Option<std::time::Duration>,
    updater: Option<wms_update::Updater>,
    diag: bool,
    small: bool,
    roomy: bool,
    offline_look: Option<std::time::Duration>,
    manager: Option<Arc<dyn wms_play::convert::manager::Transport>>,
    module_command: Option<Vec<String>>,
    /// A module store that is a folder.
    local_store: Option<wms_modules::LocalStore>,
    /// Remote access is off, as on a new server.
    closed: bool,
    /// Without the areas' services.
    bare: bool,
    /// The modules that check discs, for WittyDiagnoser.
    checkers: Option<std::sync::Arc<dyn wms_diag::diagnoser::DiscCheckers>>,
    /// Data sources answering pages, in place of the library's.
    sources: Vec<Arc<dyn wms_screens::Source>>,
    /// What the search for special features is answered with.
    finding: Option<Arc<dyn wms_metadata::Fetch>>,
    /// Where downloads of special features come from.
    pull: Option<Arc<dyn wms_metadata::pull::Pull>>,
    /// What the pages are about, with `sources`.
    titles: Option<Arc<dyn wms_screens::Titles>>,
}
