// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What looks after the libraries' files: the scan job, what a scan hands to describing, and the check of sidecar
//! files that runs on its own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use wms_core::Core;
use wms_library::{DescribeSettings, Ffmpeg, Library, PictureStore, ScanConfig, ScanHooks, Scanner, Sources};
use wms_media::{Locate, Tools};
use wms_metadata::{Config, Fetch, HttpFetch, Secret};
use wms_pictures::ImageCache;

use crate::internet::LogoService;

/// What a scan's hooks and the routes both need.
struct Shared {
    core: Core,
    library: Library,
    fetch: Arc<dyn Fetch>,
    images: ImageCache,
    base: Config,
    ffmpeg: Option<Ffmpeg>,
    tools: Option<Tools>,
    /// The logo service, once the app has made it: a scan ending tells it to look for the logos it now knows names of.
    logos: OnceLock<Arc<LogoService>>,
    /// The pictures served; a scan ending trims what they made to its limits.
    pictures: Arc<PictureStore>,
}

impl Shared {
    /// Describing's way to the outside, with the keys and switches as the settings have them now.
    async fn sources(&self) -> Result<Sources, wms_core::Error> {
        let settings = self.core.settings().await?;
        let keys = self.core.metadata_keys().await?;
        let mut config = self.base.clone();
        config.rating_country = settings.rating_country.to_owned();
        config.tmdb_key = keys.tmdb.map(Secret::new);
        config.tvdb = keys.tvdb.map(|key| (Secret::new(key), Secret::new(keys.tvdb_pin.unwrap_or_default())));
        let meta =
            wms_metadata::Sources::new(config, Arc::clone(&self.fetch)).with_watch_store(self.library.watch_store());
        let meta = Arc::new(meta);
        let switches = DescribeSettings {
            save_metadata: settings.save_metadata,
            save_wittyinfo: settings.save_wittyinfo,
            no_poster: wms_pictures::NoPoster::parse(settings.no_poster),
        };
        Ok(Sources::new(meta, Arc::clone(&self.fetch), self.images.clone()).with_settings(switches))
    }
}

/// What a scan hands on: new titles to be identified and described, posters to be made, and the end of a scan.
/// Whatever is written beside the media follows the settings and the library being read-only, inside the library.
#[derive(Clone)]
struct Describing(Arc<Shared>);

impl ScanHooks for Describing {
    async fn describe(&self, library: i64, items: Vec<i64>, full: bool) {
        let Ok(sources) =
            self.0.sources().await.inspect_err(|e| tracing::warn!(error = %e, "describing has no sources"))
        else {
            return;
        };
        match self.0.library.describe_items(library, &items, full, &sources).await {
            Ok(report) => tracing::debug!(library, ?report, "described what a scan found"),
            Err(error) => tracing::warn!(library, %error, "what a scan found couldn't be described"),
        }
    }

    async fn pictures(&self, library: i64, _items: Vec<i64>) {
        let Ok(sources) =
            self.0.sources().await.inspect_err(|e| tracing::warn!(error = %e, "describing has no sources"))
        else {
            return;
        };
        if let Err(error) = self.0.library.make_posters(library, &sources, self.0.ffmpeg.clone()).await {
            tracing::warn!(library, %error, "posters couldn't be made");
        }
    }

    async fn finished(&self, library: i64) {
        if let Err(error) = self.0.library.fix_stale_art(library).await {
            tracing::warn!(library, %error, "stale pictures couldn't be put right");
        }
        // What can be made again (small copies, stills, lists) is kept to its limits; artwork never is.
        let pictures = Arc::clone(&self.0.pictures);
        if let Ok(report) = tokio::task::spawn_blocking(move || pictures.trim()).await {
            tracing::debug!(library, ?report, "the picture caches were trimmed");
        }
        if let Some(logos) = self.0.logos.get() {
            logos.after_scan();
        }
    }
}

/// FFmpeg run with some arguments, as describing wants it.
fn ffmpeg_of(tools: &Tools) -> Ffmpeg {
    let program = tools.ffmpeg.clone();
    Arc::new(move |args: &[String]| {
        let out = std::process::Command::new(&program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            let said = String::from_utf8_lossy(&out.stderr);
            Err(said.lines().last().unwrap_or("FFmpeg failed").to_owned())
        }
    })
}

/// Tells whether anyone is being served right now.
pub type Busy = Arc<dyn Fn() -> bool + Send + Sync>;

/// What looks after the libraries' files.
pub struct Scan {
    /// Scans, one library at a time.
    pub scanner: Scanner,
    shared: Arc<Shared>,
    /// What the lyrics service answered, kept here and never shared.
    lyrics_dir: PathBuf,
    /// The pictures served, and the small copies and video stills made for them.
    pictures: Arc<PictureStore>,
    /// Whether people are being served; set by the server once it knows (LIB-009).
    busy: Arc<OnceLock<Busy>>,
    pub(crate) check: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Ends the search for suggestions that is running, if one is.
    pub(crate) suggesting: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
}

impl Scan {
    /// A scan job that describes what it finds, asking the metadata services through `fetch`, with pictures kept
    /// under `metadata_dir`. `base` is what the services' settings start from, before the keys in the settings.
    pub fn build(
        core: Core,
        library: Library,
        metadata_dir: &Path,
        fetch: Arc<dyn Fetch>,
        tools: Option<Tools>,
        base: Config,
    ) -> Scan {
        let ffmpeg = tools.as_ref().map(ffmpeg_of);
        let images = ImageCache::new(metadata_dir.join("images"));
        // Two pictures are made at once at most: each holds a decoded picture, which is a lot on a small machine.
        let pictures = Arc::new(PictureStore::new(metadata_dir.join("cache"), images.clone(), 2));
        let shared = Arc::new(Shared {
            core,
            library: library.clone(),
            fetch,
            images,
            base,
            ffmpeg,
            tools: tools.clone(),
            logos: OnceLock::new(),
            pictures: Arc::clone(&pictures),
        });
        let busy: Arc<OnceLock<Busy>> = Arc::new(OnceLock::new());
        let asked = Arc::clone(&busy);
        let config = ScanConfig {
            tools,
            busy: Arc::new(move || asked.get().is_some_and(|busy| busy())),
            ..ScanConfig::default()
        };
        let scanner = Scanner::new(library, Describing(Arc::clone(&shared)), config);
        Scan {
            scanner,
            shared,
            lyrics_dir: metadata_dir.join("lyrics"),
            pictures,
            busy,
            check: Mutex::new(None),
            suggesting: Mutex::new(None),
        }
    }

    /// Says how to tell that people are being served; a scan waits a little while they are. The first answer stays.
    pub fn give_busy(&self, busy: Busy) {
        let _ = self.busy.set(busy);
    }

    /// What a server runs with: files read with the tools found on this machine, and the metadata services reached
    /// through the guarded fetch.
    pub async fn for_server(core: Core, library: Library, metadata_dir: &Path) -> Scan {
        let tools = Tools::locate(Locate::from_env()).await.ok();
        let fetch: Arc<dyn Fetch> = match HttpFetch::new("WittyMediaServer") {
            Ok(fetch) => Arc::new(fetch),
            // Without a way out, describing finds nothing; scanning still works.
            Err(error) => {
                tracing::warn!(%error, "no way to reach the metadata services");
                Arc::new(wms_metadata::FixtureFetch::default())
            }
        };
        Scan::build(core, library, metadata_dir, fetch, tools, Config::default())
    }

    /// Reads a file's details again with ffprobe. `None` when there is no ffprobe here.
    pub(crate) async fn probe(&self, path: &Path) -> Option<Result<wms_media::MediaInfo, String>> {
        let tools = self.shared.tools.as_ref()?;
        Some(tools.probe(path).await.map_err(|e| e.to_string()))
    }

    /// Where a song's online lyrics are kept.
    pub(crate) fn lyrics_dir(&self) -> &Path {
        &self.lyrics_dir
    }

    /// One look-up on a web service for its JSON, through the guarded transport. The status, and the body when it was 200.
    pub(crate) async fn fetch_json(&self, url: &str, max: usize) -> Option<(u16, Vec<u8>)> {
        let req = wms_metadata::Request::get(url)
            .timeout(std::time::Duration::from_secs(12))
            .max_bytes(max)
            .header("User-Agent", "WittyMediaServer (https://github.com/wittywilla/WittyMediaServer)")
            .header("Accept", "application/json");
        let res = self.shared.fetch.fetch(req).await.ok()?;
        Some((res.status, res.body))
    }

    /// A picture at a web address, fetched through the guarded transport and kept in the image cache (`cache:NAME`).
    pub(crate) async fn fetch_picture(&self, url: &str) -> Option<String> {
        use wms_pictures::{MAX_PICTURE_BYTES, store_fetched, web_address};
        let url = web_address(url).ok()?;
        let req = wms_metadata::Request::get(url)
            .timeout(std::time::Duration::from_secs(20))
            .max_bytes(MAX_PICTURE_BYTES + 1);
        let res = self.shared.fetch.fetch(req).await.ok()?;
        if res.status != 200 {
            return None;
        }
        let (cache, body) = (self.shared.images.clone(), res.body);
        tokio::task::spawn_blocking(move || store_fetched(&cache, &body, true).ok().map(|p| p.reference))
            .await
            .ok()
            .flatten()
    }

    /// The pictures served: the image cache, small copies and video stills.
    pub(crate) fn pictures(&self) -> &PictureStore {
        &self.pictures
    }

    /// The same, to take onto a blocking thread.
    pub(crate) fn pictures_handle(&self) -> Arc<PictureStore> {
        Arc::clone(&self.pictures)
    }

    /// Runs FFmpeg, when there is one here.
    pub(crate) fn ffmpeg(&self) -> Option<Ffmpeg> {
        self.shared.ffmpeg.clone()
    }

    pub(crate) fn give_logos(&self, logos: Arc<LogoService>) {
        // The first one stays: a test that swaps the internet makes a second.
        let _ = self.shared.logos.set(logos);
    }

    /// Describing's way to the outside, as the settings have it now.
    pub(crate) async fn sources(&self) -> Result<Sources, wms_core::Error> {
        self.shared.sources().await
    }

    /// Carries on the scans a restart cut short, and scans every library for changes every few hours, until the
    /// returned task is aborted.
    pub fn keep_going(&self) -> tokio::task::JoinHandle<()> {
        self.scanner.keep_going(wms_library::RESCAN_EVERY)
    }

    /// The server is stopping: scans end so that they carry on at the next start.
    pub fn stopping(&self) {
        self.scanner.stopping();
    }
}

impl std::fmt::Debug for Scan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Scan")
    }
}
