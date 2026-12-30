// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's HTTP side: the client API, and what applies to every request.

mod api;
mod asks;
mod brand;
mod channel_rows;
mod events;
mod files;
mod folders;
mod gate;
mod internet;
mod linger;
mod media;
mod midi;
pub mod module_jobs;
mod module_watching;
mod network;
mod offline;
mod page_sources;
mod pages;
mod place;
mod play;
mod play_tasks;
mod podcasts;
mod reach;
mod renders;
mod request_id;
mod scan;
mod scan_modules;
mod serve;
mod shared_streams;
mod specials_queue;
mod titles;
mod to_do;
mod trust;
mod uploads;
mod watching;
mod wish_lookup;
mod words;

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
pub use folders::{
    FolderPicker, FolderRights, Picked, Raising,
    admin::{FLAG as FOLDERS_AS_ADMIN, run_if_asked},
};
pub use internet::Fake;
pub use network::Network;
pub use place::DataPlace;
pub use play::{Playback, PlaybackEvent};
pub use scan::{Busy, Scan};
pub use serve::{MAX_CONNECTIONS, bind, open_port, serve};
pub use titles::Titles;

/// The number of this API's major version, which the server names itself with on the home network.
pub fn api_number() -> u32 {
    witty_client_api::types::CONTRACT_VERSION.split('.').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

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
    /// Where books read aloud are kept.
    read_aloud_dir: PathBuf,
    /// The way out to the sites of podcasts, and where their episodes are kept.
    podcasts: Arc<podcasts::Podcasts>,
    /// Made fresh at every start.
    instance: String,
    network: Network,
    /// Whether the first account can be made from the home network without the setup code.
    setup_from_home: bool,
    /// The installed modules, when they run.
    modules: Option<wms_modules::Modules>,
    /// What waits for administrators after an update.
    after_update: Arc<std::sync::OnceLock<wms_modules::AfterUpdate>>,
    /// The pages and the menu.
    screens: wms_screens::Screens,
    /// The pages lately sent, to say what changed since one.
    renders: Arc<renders::PastRenders>,
    /// What is playing.
    playbacks: Arc<play::Playbacks>,
    /// Who watches the streams modules started.
    module_watching: Arc<module_watching::ModuleWatching>,
    subtitle_cache: Arc<wms_scan::subtitles::SubtitleCache>,
    /// What converts video, when the server has FFmpeg.
    engine: Arc<std::sync::OnceLock<Arc<play::Engine>>>,
    midi: Arc<std::sync::OnceLock<midi::Midi>>,
    /// What is known of the canvases found, so a page that asks again costs nothing.
    canvases: Arc<api::Canvases>,
    /// What looks after the libraries' files; without it the routes for that answer that it isn't here.
    scan: Arc<Scan>,
    /// Looks for and installs new releases. Without it, the update operations answer 503.
    updater: Option<wms_update::Updater>,
    /// The modules again, for the pages' own figures.
    page_modules: Arc<std::sync::OnceLock<wms_modules::Modules>>,
    /// The same, for the pages' notices.
    page_updater: Arc<std::sync::OnceLock<wms_update::Updater>>,
    /// The rows of the pages about the server itself, for every set of screens built over it.
    page_sources: PageSources,
    /// Backups, when the server has them.
    backup: Option<wms_backup::Service>,
    /// Logs, crash reports, system facts and statistics, once the server has started them.
    diag: Option<wms_diag::service::Diag>,
    /// The doctor, for the repair page.
    repair: Option<wms_diag::doctor::Service>,
    /// What a reset starts over, for the reset page.
    reset: Option<wms_backup::reset::Folders>,
    /// Notifications. Without it their operations answer 503.
    notify: Option<wms_notify::Service>,
    /// Remote access. Without it its operations answer 503.
    remote: Option<wms_remote::service::Service>,
    /// Remote control and watch parties. Without it their operations answer 503.
    together: Option<wms_together::Service>,
    /// Private connections away from home. Without it their operations answer 503.
    p2p: Option<wms_p2p::Service>,
    /// WittyDiagnoser's storage and disc checks. It runs nothing until a check is asked for.
    diagnoser: Option<wms_diag::diagnoser::Diagnoser>,
    /// Who asked the server to prove who it is lately: a few a minute for each address.
    asks: std::sync::Arc<asks::Asks>,
    /// Files sent for pages' upload actions, waiting for their commands.
    uploads: uploads::Uploads,
    /// What was read of another server's file and waits to be taken in.
    bringing: Arc<api::Bringing>,
    /// An earlier server's data, to be brought over during setup.
    upgrading: Arc<api::Upgrading>,
    /// Folders about to be added that nothing is to be written into, and until when that is remembered.
    keep_off: Arc<std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>>,
    /// The signed addresses of outside streams and books' files.
    signed: std::sync::Arc<api::Signed>,
    /// Where the data is. Without it the operations that move it answer 503.
    place: Option<std::sync::Arc<KeptPlace>>,
    /// Whether an administrator on another device may name folders on other machines.
    allow_network_paths: bool,
    /// Searches the free sources for special features. None when the computer's certificates can't be read.
    finder: Option<Arc<wms_metadata::find_extras::Finder>>,
    /// The queue of special features being downloaded.
    downloads: Arc<specials_queue::Downloads>,
    /// Folders besides the libraries' that special features can be taken from (`import-folders`).
    import_folders: std::sync::Arc<[std::path::PathBuf]>,
    /// Asks for a folder with the desktop's own window. Without it there is no desktop to ask on.
    picker: Option<FolderPicker>,
    rights: Option<FolderRights>,
    /// Karaoke, when the server has it.
    karaoke: Arc<std::sync::OnceLock<Arc<api::Karaoke>>>,
    /// Song lyrics. Without them, the lyrics routes answer 503.
    lyrics: Option<wms_lyrics::Lyrics>,
    /// How the server reaches a transcode manager.
    manager_net: ManagerNet,
    web_folder: Option<std::sync::Arc<std::path::PathBuf>>,
    /// What FFmpeg can do.
    media: media::Media,
    /// Where metadata providers are asked, when that isn't the internet as usual.
    metadata: Option<Providers>,
    /// Share links, once the server has started them.
    shares: Option<wms_share::Shares>,
    /// The shared videos being converted.
    shared_streams: Arc<shared_streams::SharedStreams>,
    /// The libraries' figures for the statistics, by account: adding them up reads every title.
    figures: Arc<std::sync::Mutex<api::KeptFigures>>,
}

/// The data folder's place, and whether someone chose it since the server started.
#[derive(Debug)]
pub(crate) struct KeptPlace {
    pub(crate) place: DataPlace,
    pub(crate) chosen: std::sync::atomic::AtomicBool,
}

/// How the server reaches a transcode manager.
#[derive(Clone)]
pub(crate) struct ManagerNet(pub(crate) Arc<dyn wms_play::convert::manager::Transport>);

impl std::fmt::Debug for ManagerNet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ManagerNet")
    }
}

/// What answers the pages about the server itself. One is shared by every set of screens built over the server.
#[derive(Clone)]
pub(crate) struct PageSources(Arc<page_sources::ServerSources>, Arc<channel_rows::ChannelSources>);

impl PageSources {
    fn add_to(&self, screens: wms_screens::Builder) -> wms_screens::Builder {
        screens.source(self.0.clone()).source(self.1.clone())
    }
}

impl std::fmt::Debug for PageSources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PageSources")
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
    /// The name the request used for this server, when it came from the home network: one a phone there can open.
    home_host: Option<String>,
    /// The setup code a request carried in `X-Setup-Code`, for the few things allowed before there is an account.
    setup_code: Option<String>,
    /// What the program that asked calls itself.
    agent: Option<String>,
    /// The languages the device asks for, most wanted first, as `Accept-Language` says them.
    languages: Option<String>,
    /// Whether the request came over the encrypted port.
    secure: bool,
    /// The server's address as the request named it, such as `http://media-box.lan:9797`.
    site: Option<String>,
    /// The connection ID of the device, when the request came through the connection helper.
    device_key: Option<String>,
    /// How it came, for the modules.
    road: gate::Road,
    /// The time zone and clock the app says its person goes by, as `X-Witty-Time-Zone` and `X-Witty-Clock` say them.
    person_clock: wms_screens::PersonClock,
}

/// A clock of twelve hours or of twenty-four, by its word: h12 or h24.
fn hours(word: &str) -> Option<wms_modules::Clock> {
    serde_json::from_value(word.into()).ok()
}

impl Caller {
    /// Who's signed in. The router has let nobody else through, so this fails only if a handler asks on an operation
    /// that's open to anyone.
    fn viewer(&self) -> Result<&Viewer, Problem> {
        self.viewer.as_ref().ok_or_else(Problem::signed_out)
    }

    /// The words of the language the server is set to, or when it is set to none, of the one the device asks for.
    fn words(&self, core: &Core) -> wms_words::Words {
        wms_words::Words::of(wms_words::chosen(core.ui_language(), self.languages.as_deref().unwrap_or_default()))
    }

    /// The languages a title's own words are wanted in, most wanted first.
    fn reads(&self, core: &Core) -> Vec<String> {
        wms_words::wanted(core.ui_language(), self.languages.as_deref().unwrap_or_default())
    }

    /// How the request came, as a module is told of it. No password came with it as far as this knows.
    fn came(&self) -> wms_modules::Came {
        let reached = self.road.reached.clone();
        wms_modules::Came {
            session: self.viewer.as_ref().map(|v| v.session),
            away: Some(self.road.away),
            reached: reached.map(|(host, port)| wms_modules::Reached { host, port: port.into() }),
            confirmed: false,
            zone: self.person_clock.zone.clone(),
            clock: self.person_clock.hours.as_deref().and_then(hours),
        }
    }

    /// What the request's Range header says, if it has one.
    fn range(&self) -> Option<&str> {
        self.range.as_deref()
    }
}

/// What a request for a share link's page says, taken from it before anything is waited for.
struct LinkAsked {
    secret: String,
    from: Option<IpAddr>,
    site: Option<String>,
    languages: String,
}

impl LinkAsked {
    /// None for any other address.
    fn of(request: &Request) -> Option<LinkAsked> {
        let secret = pages::share_secret(request.uri().path())?.to_owned();
        if !matches!(*request.method(), Method::GET | Method::HEAD) {
            return None;
        }
        let secure = request.extensions().get::<Secure>().is_some();
        let asks = request.headers().get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok());
        Some(LinkAsked {
            secret,
            from: request.extensions().get::<gate::Sender>().map(|sender| sender.0.address),
            site: api::site(request.headers(), secure),
            languages: asks.unwrap_or_default().to_owned(),
        })
    }
}

/// Added to the requests that came over the encrypted port.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Secure;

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

/// The pages over the library: Home, a library's, a title's. Every set of screens starts from these.
fn library_screens(
    core: &Core,
    library: &Library,
    scan: &Arc<Scan>,
    podcasts: &Arc<podcasts::Podcasts>,
    together: Option<&wms_together::Service>,
) -> wms_screens::Builder {
    let mut sources = wms_library_screens::LibrarySources::new(library.clone(), core.clone());
    if let Some(together) = together {
        sources = sources.with_players(Arc::new(api::SignedInPlayers(together.clone())));
    }
    sources
        .with_watch(Arc::new(scan::WatchOffers(Arc::clone(scan))))
        .with_scanning(Arc::new(scan::Scans(Arc::clone(scan))))
        .with_art(Arc::new(scan::PageArt(Arc::clone(scan))))
        .with_lookup(Arc::new(wish_lookup::Lookups(Arc::clone(scan))))
        .with_podcasts(Arc::new(podcasts::Directory { podcasts: Arc::clone(podcasts), scan: Arc::clone(scan) }))
        .register(wms_screens::Screens::builder(core.clone()))
}

impl App {
    /// What every set of this server's screens starts from: the library's pages, and the rows about the server itself.
    pub(crate) fn page_screens(&self) -> wms_screens::Builder {
        self.page_sources.add_to(library_screens(
            &self.core,
            &self.library,
            &self.scan,
            &self.podcasts,
            self.together.as_ref(),
        ))
    }

    /// A server over these rules and this library. Logos are kept in `logo_dir`.
    pub fn new(core: Core, library: Library, logo_dir: PathBuf, instance: String, network: Network, scan: Scan) -> App {
        let scan = Arc::new(scan);
        let engine: Arc<std::sync::OnceLock<Arc<play::Engine>>> = Arc::default();
        let playbacks: Arc<play::Playbacks> = Arc::default();
        playbacks.end_with_limits(&core);
        let page_updater = Arc::default();
        let page_modules = Arc::default();
        let module_watching: Arc<module_watching::ModuleWatching> = Arc::default();
        let canvases: Arc<api::Canvases> = Arc::default();
        let channels = Arc::new(channel_rows::ChannelSources::new(core.clone()));
        let rows = Arc::new(page_sources::ServerSources {
            core: core.clone(),
            library: library.clone(),
            scan: Arc::clone(&scan),
            playbacks: Arc::clone(&playbacks),
            engine: Arc::clone(&engine),
            canvases: Arc::clone(&canvases),
            updater: Arc::clone(&page_updater),
            modules: Arc::clone(&page_modules),
            module_watching: Arc::clone(&module_watching),
            started: std::time::Instant::now(),
        });
        let page_sources = PageSources(rows, channels);
        let podcasts = Arc::new(podcasts::Podcasts::new(logo_dir.with_file_name("podcasts")));
        let screens = page_sources.add_to(library_screens(&core, &library, &scan, &podcasts, None)).build();
        let internet = internet::Internet::new();
        let logos = internet::logos(&library, logo_dir.clone(), internet.clone());
        scan.give_logos(logos.clone());
        let _ = scan.shared.playing.set(Arc::clone(&engine));
        // Guarded: it reaches internet addresses only, and names nothing but the program and its version.
        let free_sources = wms_metadata::HttpFetch::new(concat!("WittyMediaServer/", env!("CARGO_PKG_VERSION")));
        let free_sources = free_sources.ok().map(Arc::new);
        let downloads = Arc::new(specials_queue::Downloads::new(
            free_sources.clone().map(|f| f as Arc<dyn wms_metadata::pull::Pull>),
        ));
        let app = App {
            core,
            library,
            logos,
            internet,
            podcasts,
            read_aloud_dir: logo_dir.with_file_name("read-aloud"),
            logo_dir,
            instance,
            network,
            setup_from_home: false,
            scan,
            playbacks,
            module_watching,
            subtitle_cache: Arc::new(wms_scan::subtitles::SubtitleCache::new(64, 32 << 20)),
            engine,
            canvases,
            modules: None,
            after_update: Arc::default(),
            screens,
            renders: Arc::default(),
            lyrics: None,
            midi: Arc::default(),
            karaoke: Arc::default(),
            updater: None,
            page_updater,
            page_modules,
            page_sources,
            backup: None,
            diag: None,
            repair: None,
            reset: None,
            diagnoser: None,
            notify: None,
            remote: None,
            together: None,
            p2p: None,
            asks: std::sync::Arc::default(),
            uploads: uploads::Uploads::default(),
            bringing: Arc::default(),
            upgrading: Arc::default(),
            keep_off: Arc::default(),
            signed: Arc::default(),
            place: None,
            allow_network_paths: false,
            finder: free_sources.map(|fetch| {
                use wms_metadata::find_extras::{Finder, PAUSE};
                Arc::new(Finder::new(fetch, PAUSE))
            }),
            downloads,
            import_folders: std::sync::Arc::default(),
            picker: None,
            rights: None,
            web_folder: None,
            manager_net: ManagerNet(Arc::new(internet::ManagerNet::new())),
            media: media::Media::new(wms_media::Locate::from_env()),
            metadata: None,
            shares: None,
            shared_streams: Arc::default(),
            figures: Arc::default(),
        };
        app.bring_matters();
        app.screens.set_outside_streams(app.signed.clone());
        app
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

    /// Lets the pages tell administrators what waits for them. Every set of screens needs it, the first and one given later.
    fn bring_matters(&self) {
        let waiting = to_do::Waiting {
            updater: Arc::clone(&self.page_updater),
            after: Arc::clone(&self.after_update),
            core: self.core.clone(),
        };
        self.screens.set_matters(Arc::new(waiting));
    }

    /// Serves these pages and this menu, with the data sources the areas registered, in place of the bare ones.
    pub fn screens(self, screens: wms_screens::Screens) -> App {
        let app = App { screens, ..self };
        app.screens.set_outside_streams(app.signed.clone());
        app.bring_matters();
        app.bring_module_pages();
        app
    }

    /// Serves the installed modules: their routes, and installing and turning them on. Libraries of a kind a module
    /// scans are scanned by it from now on.
    pub fn modules(self, modules: wms_modules::Modules) -> App {
        let core = self.core.clone();
        modules.on_change(move |c| {
            core.tell(match c {
                wms_modules::Changed::Module(id) => wms_core::Change::Module(id),
                wms_modules::Changed::Settings { module, account } => {
                    wms_core::Change::ModuleSettings { module, account }
                }
            });
        });
        self.scan.give_modules(modules.clone());
        self.page_sources.1.give_modules(modules.clone());
        let _ = self.page_modules.set(modules.clone());
        let playing = modules.clone();
        self.playbacks.watching.count_games(move || playing.games_going());
        let app = App { modules: Some(modules), ..self };
        app.bring_module_pages();
        app
    }

    /// Lets the installed modules bring their pages, once there are both.
    fn bring_module_pages(&self) {
        if let Some(m) = &self.modules {
            let pages =
                std::sync::Arc::new(api::module_pages::ModulePages(m.clone(), self.core.clone(), self.library.clone()));
            self.screens.set_modules(pages.clone());
            self.screens.set_settings(pages);
        }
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

    /// Searches for special features through `fetch`, without pauses, so tests never use the network.
    #[doc(hidden)]
    pub fn find_specials_with(self, fetch: Arc<dyn wms_metadata::Fetch>) -> App {
        let finder = wms_metadata::find_extras::Finder::new(fetch, std::time::Duration::ZERO);
        App { finder: Some(Arc::new(finder)), ..self }
    }

    /// Serves notifications from this service.
    pub fn notify(self, service: wms_notify::Service) -> App {
        api::connect_notifications(&service, &self.core, &self.library);
        App { notify: Some(service), ..self }
    }

    /// Serves remote access from this service. Its encrypted port, once the owner opens it, answers with this
    /// server's routes.
    pub fn remote(self, service: wms_remote::service::Service) -> App {
        App { remote: Some(service), ..self }
    }

    /// The limits on open connections that [`serve`] should keep to: remote access's, which the encrypted port also
    /// counts against, or none without remote access.
    pub fn connections(&self) -> Option<wms_remote::connlimit::ConnLimit> {
        self.remote.as_ref().map(|remote| remote.connections().clone())
    }

    /// Keeps books read aloud in `dir`.
    pub fn read_aloud_in(self, dir: PathBuf) -> App {
        App { read_aloud_dir: dir, ..self }
    }

    /// Lets the first account be made from the home network without the setup code, as the config file can say.
    pub fn setup_from_home(self, on: bool) -> App {
        App { setup_from_home: on, ..self }
    }

    /// Offers, during setup, to bring over the data an earlier (Go) server left in this data folder. `address` is
    /// where this server answers.
    #[must_use]
    pub fn from_old(self, data: PathBuf, port: u16) -> App {
        App { upgrading: Arc::new(api::Upgrading::new(data, port)), ..self }
    }

    /// Lets the data folder be moved from Settings.
    pub fn data_place(self, place: DataPlace) -> App {
        App { place: Some(std::sync::Arc::new(KeptPlace { place, chosen: false.into() })), ..self }
    }

    /// Lets someone at the server's own computer choose folders with the desktop's window, which `ask` shows and waits for.
    pub fn folder_picker(self, ask: impl Fn() -> Picked + Send + Sync + 'static) -> App {
        App { picker: Some(FolderPicker::new(ask)), ..self }
    }

    /// Lets an administrator at the server's own computer look into folders the server may not open, with rights that
    /// `raise` asks the system for: it starts this program with [`FOLDERS_AS_ADMIN`] and the file it is given.
    pub fn folder_rights(self, raise: impl Fn(&std::path::Path) -> Raising + Send + Sync + 'static) -> App {
        App { rights: Some(FolderRights::new(raise)), ..self }
    }

    /// Lets administrators on other devices name network shares and device paths, as the config file can say.
    pub fn allow_network_paths(self, on: bool) -> App {
        App { allow_network_paths: on, ..self }
    }

    /// Lets special features be taken from these folders too, as the config file can say.
    #[must_use]
    pub fn import_folders(self, folders: Vec<std::path::PathBuf>) -> App {
        App { import_folders: folders.into(), ..self }
    }

    /// Serves the web app from a folder instead of the copy inside the program, for working on it.
    #[must_use]
    pub fn web_folder(self, folder: Option<std::path::PathBuf>) -> App {
        App { web_folder: folder.map(std::sync::Arc::new), ..self }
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
            // Canvases are looked over at the start and after each scan, as a clip may have come or gone beside the media.
            let (app, removed) = (self.clone(), self.library.removals());
            let mut happens = self.library.events();
            tokio::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                app.sweep_canvases().await;
                app.sweep_read_alouds().await;
                app.discover_canvases().await;
                loop {
                    tokio::select! {
                        () = removed.notified() => {
                            app.sweep_canvases().await;
                            app.sweep_read_alouds().await;
                        }
                        event = happens.recv() => match event {
                            Ok(e) if matches!(*e, wms_library::LibraryEvent::ScanFinished { .. }) => {
                                app.discover_canvases().await;
                            }
                            Err(RecvError::Lagged(_)) => app.discover_canvases().await,
                            Err(RecvError::Closed) => break,
                            Ok(_) => {}
                        },
                    }
                }
            });
        }
    }

    /// What converts video, once playback is enabled: modules' streams are made by it too, so that one limit counts for
    /// both.
    #[must_use]
    pub fn conversions(&self) -> Option<wms_play::hls::Sessions> {
        self.engine.get().map(|e| e.sessions.clone())
    }

    /// Told when a title starts or stops playing (not for modules' live streams or recordings). The server announces them to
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
        let playbacks = Arc::new(play::Playbacks::idle_after(idle));
        playbacks.end_with_limits(&self.core);
        App { playbacks, ..self }
    }

    /// The hardware encoders that were tried and work, such as `h264_nvenc`. Nothing until the tests at the start have
    /// finished, and nothing when no hardware encoder is allowed.
    pub fn working_encoders(&self) -> Vec<String> {
        self.engine.get().map(|engine| engine.working_encoders()).unwrap_or_default()
    }

    /// Lets the update operations reach the server's updater. Cloning an updater shares it.
    pub fn updater(self, updater: wms_update::Updater) -> App {
        let _ = self.page_updater.set(updater.clone());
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

    /// Adds remote control and watch parties. The service's own tasks are started by whoever builds it.
    pub fn together(self, service: wms_together::Service) -> App {
        App { together: Some(service), ..self }
    }

    /// Adds private connections away from home. The service stays idle until the owner turns them on.
    pub fn p2p(self, service: wms_p2p::Service) -> App {
        let core = self.core.clone();
        service.signs_in_with(std::sync::Arc::new(move |account, by, device: &str| {
            match core.invite_listed_device(account, by, device) {
                Ok(code) => Some(code),
                Err(error) => {
                    tracing::warn!(%error, "a device was put on the list without a code to sign in with");
                    None
                }
            }
        }));
        if let Some(notes) = self.notify.clone() {
            let core = self.core.clone();
            service.tells_with(std::sync::Arc::new(move |news| {
                let (core, notes) = (core.clone(), notes.clone());
                tokio::spawn(async move {
                    if let Err(error) = api::p2p::tell_of_arrival(&core, &notes, news).await {
                        tracing::warn!(target: "p2p", %error, "nobody could be told of a device");
                    }
                });
            }));
        }
        App { p2p: Some(service), ..self }
    }

    /// Keeps everyone but administrators out while something waits for them after an update.
    pub fn after_update(self, after: wms_modules::AfterUpdate) -> App {
        // The pages have the same place to look. Given once.
        let _ = self.after_update.set(after);
        self
    }

    /// Whether only administrators can use the server.
    pub(crate) async fn held_up(&self) -> bool {
        match self.after_update.get() {
            Some(after) => after.waits().await,
            None => false,
        }
    }

    /// Answers for WittyDiagnoser: storage checks, disc checks by the installed modules, and their reports.
    pub fn diagnoser(mut self, diagnoser: wms_diag::diagnoser::Diagnoser) -> App {
        self.diagnoser = Some(diagnoser);
        self
    }

    /// Where a module reads the files sent for its commands, for the host route that serves them.
    pub fn module_uploads(&self) -> std::sync::Arc<dyn wms_modules::UploadReader> {
        std::sync::Arc::new(self.uploads.clone())
    }

    /// Lets the routes under `/repair` look at and fix this server.
    pub fn repair(mut self, service: wms_diag::doctor::Service) -> App {
        self.repair = Some(service);
        self
    }

    /// Lets the routes under `/reset` start the server's data over.
    pub fn reset(mut self, folders: wms_backup::reset::Folders) -> App {
        self.reset = Some(folders);
        self
    }

    /// Serves share links, and what their visitors ask.
    pub fn shares(mut self, shares: wms_share::Shares) -> App {
        self.shares = Some(shares);
        self
    }

    /// Writes down how much was streamed, before the server stops.
    pub async fn save_statistics(&self) {
        self.playbacks.watching.save().await;
        if let Some(diag) = &self.diag {
            diag.save_stats().await;
        }
    }

    /// A share link's page, with what a messenger shows of the link. None on a server without the web app.
    async fn link_page(&self, asked: LinkAsked, folder: Option<std::sync::Arc<PathBuf>>) -> Option<Response> {
        let page = pages::page_text(folder.as_deref().map(PathBuf::as_path)).await?;
        let preview = match asked.from {
            Some(from) => self.share_preview(from, &asked.secret, asked.site.as_deref(), &asked.languages).await,
            None => None,
        };
        Some(pages::share_page(&page, preview.as_ref()))
    }

    /// Everything the server answers.
    pub fn router(self) -> Router {
        if let Some(diag) = &self.diag {
            self.playbacks.watching.tell(diag);
        }
        // Routes the contract can't describe: a package as the body, a module's own routes (api/client/modules.yaml), the
        // streams modules start, the reach check, and the uploads (a backup's, and a page's upload action's).
        let (install, route) = (self.clone(), self.clone());
        let (upload, sent, stream) = (self.clone(), self.clone(), self.clone());
        let remote = self.remote.clone();
        let p2p = self.p2p.clone();
        let core = self.core.clone();
        let (reaching, web_folder) = (self.clone(), self.web_folder.clone());
        let previews_of = self.clone();
        let api = wms_api::router(self)
            .route("/modules/install", routing::post(move |r| install.clone().install_module(r)))
            .route("/modules/{moduleId}/{*path}", routing::any(move |p, r| route.clone().module_route(p, r)))
            .route("/module-transcodes/{stream}/{file}", routing::get(move |p, r| stream.clone().module_stream(p, r)))
            .route(
                "/reach/{nonce}",
                axum::routing::get(move |axum::extract::Path(nonce): axum::extract::Path<String>, request: Request| {
                    reach::answer(reaching.clone(), nonce, request)
                }),
            )
            .layer(middleware::from_fn_with_state(upload, api::backup::upload_before_router))
            .layer(middleware::from_fn_with_state(sent, uploads::before_router))
            .fallback(async || Problem::not_found())
            .method_not_allowed_fallback(async || {
                Problem::new(StatusCode::METHOD_NOT_ALLOWED, "wrong_method", "That can't be done here")
            });
        let kit_folder = web_folder.clone();
        let previews = previews_of;
        let router = Router::new()
            .nest(BASE_PATH, api)
            .route(
                "/api/kit/{file}",
                routing::get(move |name: axum::extract::Path<String>, request: Request| {
                    pages::kit(kit_folder.clone(), name, request)
                }),
            )
            .fallback(move |request: Request| {
                let folder = web_folder.clone();
                let previews = previews.clone();
                async move {
                    if let Some(asked) = LinkAsked::of(&request)
                        && let Some(page) = previews.link_page(asked, folder.clone()).await
                    {
                        return page;
                    }
                    match folder {
                        Some(folder) => pages::answer_from(folder, request).await,
                        None => pages::answer(request).await,
                    }
                }
            })
            // Inside the gate, so it lets in nobody the gate wouldn't.
            .layer(middleware::from_fn(any_origin_reads_what_we_are))
            // Inside the answer headers, so a refusal gets them too. The last one here runs first.
            .layer(middleware::from_fn_with_state(gate::Rules::new(remote.clone()), gate::keep))
            .layer(middleware::from_fn_with_state(p2p, trust::device_key))
            .layer(middleware::from_fn_with_state(core, words::problems))
            .layer(middleware::from_fn(request_id::around))
            .layer(
                CompressionLayer::new().compress_when(
                    tower_http::compression::DefaultPredicate::new()
                        .and(tower_http::compression::predicate::NotForContentType::const_new("application/zip"))
                        // The speed test's zeros would shrink to nothing.
                        .and(tower_http::compression::predicate::NotForContentType::const_new(
                            "application/octet-stream",
                        )),
                ),
            );
        if let Some(remote) = remote {
            remote.set_handler(serve::https_handler(router.clone()));
        }
        router
    }
}

impl Host for App {
    type Ctx = Caller;

    async fn authorize(&self, operation: &'static Operation, request: &Parts) -> Result<Caller, Problem> {
        // The gate settled where it's from. Without that nobody is let in.
        let Some(gate::Sender(origin)) = request.extensions.get().copied() else {
            return Err(Problem::internal(&"a request came round the gate"));
        };
        // Away until the gate says otherwise.
        let road = request.extensions.get::<gate::Road>().cloned().unwrap_or_default();
        let secure = request.extensions.get::<Secure>().is_some();
        let page = own_page(&request.headers).map(str::to_owned);
        let token = bearer(&request.headers).map(Secret::new);
        let cookie = match token {
            Some(_) => None,
            // A browser adds the cookie whoever made the request, so a change also has to come from our own page.
            None if page.is_none() && !matches!(request.method, Method::GET | Method::HEAD) => None,
            None => cookie(&request.headers, &cookie_name(self.core.server_id())),
        };
        // A page can't send a header for a picture or a video, so these may carry a token in the address, to read only.
        let path = request.uri.path().strip_prefix(BASE_PATH).unwrap_or(request.uri.path());
        let in_address = match request.method {
            Method::GET | Method::HEAD if wms_core::media_path(path) => query_token(&request.uri),
            _ => None,
        };
        let mut viewer = match (token.as_ref().map(Secret::expose).or(cookie), in_address) {
            (Some(token), _) => self.core.viewer(token).await.map_err(api::problem)?,
            (None, Some(token)) if Core::is_stream_token(token) => {
                self.core.stream_viewer(token, path).await.map_err(api::problem)?
            }
            (None, Some(token)) => self.core.viewer(token).await.map_err(api::problem)?,
            (None, None) => None,
        };
        // A sign-in made by a web page away from home is that page's alone.
        let device = request.extensions.get::<trust::DeviceKey>().map(|k| k.0.as_str());
        if let Some(v) = &viewer {
            let web = request.extensions.get::<trust::WebPage>().is_some();
            if !self.core.may_use_from(v, device, web).await.map_err(api::problem)? {
                viewer = None;
            }
        }
        if let Some(viewer) = &viewer {
            let streaming = path.split('/').any(|part| matches!(part, "stream" | "hls" | "file"));
            if let Err(error) = self.core.touch(viewer.session, &origin, streaming).await {
                tracing::warn!(%error, "a sign-in's use couldn't be noted");
            }
            // A sign-in used through the helper remembers which device it was used from.
            if let Some(key) = device
                && let Err(error) = self.core.mark_p2p_device(viewer.session, key).await
            {
                tracing::warn!(%error, "a device of a sign-in couldn't be noted");
            }
        }
        // Someone the server's rules ask for two-factor sign-in, and who hasn't set it up, may only do that. What is open
        // to anyone is answered as to anyone.
        if let Some(Err(owed)) = viewer.as_ref().map(|v| v.two_factor_met(&origin)) {
            if operation.auth == Auth::Public {
                viewer = None;
            } else if !api::security::sets_up(operation, path) {
                return Err(api::problem(owed));
            }
        }
        may_use(operation.auth, viewer.as_ref())?;
        let admin = viewer.as_ref().is_some_and(wms_core::Viewer::is_admin);
        if operation.auth != Auth::Public && !admin && !api::after_update::always(operation) && self.held_up().await {
            return Err(api::after_update::held_up());
        }
        let last_event = request.headers.get("last-event-id").and_then(|v| v.to_str().ok()).map(str::to_owned);
        let if_none_match =
            request.headers.get(http::header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let header = |name: &str| request.headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let setup_code = header("x-setup-code");
        // A player that is told to start somewhere else than the start of a file doesn't ask for the rest of it.
        let range = header("range").filter(|_| !request.headers.contains_key(http::header::IF_RANGE));
        let (agent, languages) = (header("user-agent"), header("accept-language"));
        let zone = header("x-witty-time-zone").filter(|z| z.len() <= 64);
        let person_clock = wms_screens::PersonClock { zone, hours: header("x-witty-clock") };
        let home_host = if origin.home && !origin.here { header("host") } else { None };
        let site = api::site(&request.headers, secure);
        let device_key = request.extensions.get::<trust::DeviceKey>().map(|key| key.0.clone());
        Ok(Caller {
            viewer,
            device_key,
            origin,
            token,
            page,
            last_event,
            if_none_match,
            home_host,
            setup_code,
            range,
            agent,
            languages,
            secure,
            site,
            road,
            person_clock,
        })
    }
}

/// The `token` of an address, which only a request for a picture or a video may carry there.
fn query_token(uri: &http::Uri) -> Option<&str> {
    uri.query()?.split('&').find_map(|pair| pair.strip_prefix("token=")).filter(|t| !t.is_empty())
}

/// Whether someone may use an operation with this rule.
fn may_use(auth: Auth, viewer: Option<&wms_core::Viewer>) -> Result<(), Problem> {
    let allowed = match (auth, viewer) {
        (Auth::Public, _) => true,
        (_, None) => return Err(Problem::signed_out()),
        (Auth::User, Some(_)) => true,
        (Auth::Adult, Some(v)) => v.account.role.is_adult(),
        (Auth::Admin, Some(v)) => v.is_admin(),
    };
    if allowed { Ok(()) } else { Err(Problem::forbidden()) }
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

/// Whether a request from an address at home names the server as only someone at home, or the owner, would.
///
/// The name matters because a page on the internet can make its own name lead to this server (DNS rebinding) and reach
/// it from a visitor's browser at home. It can't do that with an address, with a name like these, or with the server's
/// own public one (`public_host`).
fn is_home(headers: &HeaderMap, public_host: &str) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else { return false };
    // A browser says which page asked. It has to be this server's own.
    our_name(host, public_host) && (!headers.contains_key(header::ORIGIN) || own_page(headers).is_some())
}

/// Whether a name and port are ones this server is known by: an address, a name of a home network, or its own public
/// one.
fn our_name(host: &str, public_host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    let name = name.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
    const LOCAL: [&str; 9] =
        [".localhost", ".local", ".localdomain", ".lan", ".home", ".home.arpa", ".fritz.box", ".internal", ".intranet"];
    name.parse::<IpAddr>().is_ok()
        || (!name.is_empty() && !name.contains('.'))
        || LOCAL.iter().any(|end| name.ends_with(end))
        || (!public_host.is_empty() && host.eq_ignore_ascii_case(public_host))
}

/// `GET /server` alone may be read by a page from any origin, so that a web page elsewhere can tell what is at an
/// address before anyone signs in. Never with credentials.
async fn any_origin_reads_what_we_are(request: Request, next: Next) -> Response {
    let ours = request.uri().path().strip_prefix(BASE_PATH) == Some("/server");
    if !ours || !matches!(*request.method(), Method::GET | Method::OPTIONS) {
        return next.run(request).await;
    }
    let mut response = if request.method() == Method::OPTIONS {
        (StatusCode::NO_CONTENT, [(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, OPTIONS")]).into_response()
    } else {
        next.run(request).await
    };
    response.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    response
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
    fn only_names_of_a_home_network_are_home() {
        let home = |headers: &[(&'static str, &'static str)]| {
            let headers =
                headers.iter().map(|(k, v)| (k.parse().expect("name"), HeaderValue::from_static(v))).collect();
            is_home(&headers, "media.example.com")
        };
        assert!(home(&[("host", "192.168.1.2:9797")]));
        assert!(home(&[("host", "media.lan"), ("origin", "http://media.lan")]));
        assert!(home(&[("host", "[fd00::2]:9797")]));
        assert!(home(&[("host", "nas:9797")]), "a computer's own name");
        assert!(home(&[("host", "media.example.com")]), "the server's own public name");
        assert!(!home(&[("host", "other.example.com")]), "another name the internet can find");
        assert!(!home(&[("host", "192.168.1.2"), ("origin", "http://evil.example")]), "another page");
        assert!(!home(&[]), "no name at all");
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
