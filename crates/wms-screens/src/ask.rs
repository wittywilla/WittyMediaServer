// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who asks for a page, on what, and the render context made from it.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tokio::sync::OnceCell;
use witty_screens as ws;
use wms_core::{Feature, Library, LibraryKind, Role, Settings, Viewer};

/// Who asks for a page or the menu, and on what. The person comes from the session, never from the request.
#[derive(Debug, Clone)]
pub struct Ask {
    /// Who's signed in.
    pub viewer: Viewer,
    /// The app: web, tvos, ios, android, androidtv or desktop.
    pub platform: String,
    /// tv, phone, tablet, desktop, web or headset.
    pub form_factor: String,
    /// The window, in points.
    pub width: i64,
    /// The window, in points.
    pub height: i64,
    /// Pixels for each point, in hundredths.
    pub scale_percent: i64,
    /// A BCP 47 tag.
    pub locale: String,
    /// What the app can do, in WittyScreens' words.
    pub capabilities: Vec<String>,
    /// The built-in views the app can draw.
    pub native_views: Vec<String>,
    /// What the page is about (item, show, library…), from the routes table.
    pub params: BTreeMap<String, String>,
    /// Whether they are away from the home network, for the modules on the page. `None` when it isn't known.
    pub away: Option<bool>,
    /// Where the app reached this server, a name or address and a port, for the modules too. Only one the server
    /// accepts itself.
    pub reached: Option<(String, u16)>,
    /// What the server can do now.
    pub server: ServerCan,
    /// How the person reads times.
    pub clock: PersonClock,
    /// What was worked out for this request already.
    pub kept: Kept,
}

type Slot = Arc<OnceCell<Arc<dyn Any + Send + Sync>>>;

/// What several parts of one page need, worked out once. It lasts as long as the request and is only for the person who
/// asked, so nothing in it can be old or somebody else's.
#[derive(Clone, Default)]
pub struct Kept(Arc<Mutex<HashMap<String, Slot>>>);

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Kept")
    }
}

impl Kept {
    /// What is kept under a name, worked out by the first who asks; the others wait for it. A failure isn't kept.
    pub async fn once<T, E, F>(&self, name: String, work: F) -> Result<Arc<T>, E>
    where
        T: Any + Send + Sync,
        F: Future<Output = Result<T, E>>,
    {
        let slot = self.0.lock().unwrap_or_else(PoisonError::into_inner).entry(name).or_default().clone();
        let kept = slot
            .get_or_try_init(|| async move { work.await.map(|v| Arc::new(v) as Arc<dyn Any + Send + Sync>) })
            .await?;
        Ok(kept.clone().downcast().expect("a name stands for one type"))
    }
}

impl Kept {
    /// Has this request's section start at a letter.
    pub fn jump_to(&self, letter: char) {
        let jump: Arc<dyn Any + Send + Sync> = Arc::new(Jump { letter, found: OnceLock::new() });
        let slot = self.0.lock().unwrap_or_else(PoisonError::into_inner).entry(JUMP.into()).or_default().clone();
        // The first letter asked stands: there is one in a request.
        let _ = slot.set(jump);
    }

    /// The letter this request's section is to start at, when it was asked to.
    pub fn jump(&self) -> Option<Arc<Jump>> {
        let slot = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(JUMP).cloned()?;
        slot.get()?.clone().downcast().ok()
    }
}

/// The name a request's [`Jump`] is kept under.
const JUMP: &str = "jump";

/// A section that is to start at a letter. How far into the list that is, only the source of its items can say, so the
/// section is drawn twice: the first time its source looks the letter up and gives nothing.
#[derive(Debug)]
pub struct Jump {
    /// One letter, a to z, or `#`.
    pub letter: char,
    found: OnceLock<usize>,
}

impl Jump {
    /// How far into the list the letter begins, once a source has said. None for good when the list isn't in order of
    /// name.
    pub fn offset(&self) -> Option<usize> {
        self.found.get().copied()
    }

    /// Says how far into the list the letter begins.
    pub fn found_at(&self, offset: usize) {
        let _ = self.found.set(offset);
    }
}

/// How a person reads times, as their app says it, for the modules. Nothing where it doesn't.
#[derive(Debug, Clone, Default)]
pub struct PersonClock {
    /// The time zone, by its IANA name.
    pub zone: Option<String>,
    /// h12 or h24.
    pub hours: Option<String>,
}

/// What the server can do now, which pages show or leave out sections by.
#[derive(Debug, Clone, Default)]
pub struct ServerCan {
    /// Its features, in the words of its description: liveTv, games, sharing, karaoke.
    pub features: Vec<String>,
    /// The programs it can start for its modules: ffmpeg.
    pub tools: Vec<String>,
}

/// Every feature a profile can be kept from.
const FEATURES: [Feature; 12] = [
    Feature::Games,
    Feature::Recordings,
    Feature::Downloads,
    Feature::Sharing,
    Feature::Comments,
    Feature::WatchParties,
    Feature::RemoteControl,
    Feature::Away,
    Feature::EditProfile,
    Feature::EditLayout,
    Feature::Activity,
    Feature::SeePlaces,
];

/// The one kind a person is: adult, kids or guest. An administrator is an adult.
pub(crate) fn profile_kind(viewer: &Viewer) -> &'static str {
    match viewer.account.role {
        Role::Admin | Role::Adult => "adult",
        Role::Kids => "kids",
        Role::Guest => "guest",
    }
}

/// A kind of library in the catalogue's words.
pub(crate) fn library_kind(kind: LibraryKind) -> &'static str {
    kind.word()
}

/// The device's profile: a television's 4K one when its window is that many pixels across.
fn layout(ask: &Ask) -> ws::Layout {
    let pixels = ask.width * ask.scale_percent / 100;
    let class = if ask.form_factor == "tv" && pixels >= 3000 { "4k" } else { "" };
    ws::profile_for(&ask.form_factor, class).with_viewport(&viewport(ask))
}

fn viewport(ask: &Ask) -> ws::Viewport {
    ws::Viewport { width: ask.width, height: ask.height }
}

/// What a page or the menu is rendered with, before its data sources.
pub(crate) fn context<'a>(ask: &Ask, settings: &Settings, libraries: &[Library]) -> ws::RenderContext<'a> {
    let account = &ask.viewer.account;
    let mut kinds: Vec<String> = libraries.iter().map(|l| library_kind(l.kind).to_owned()).collect();
    kinds.sort();
    kinds.dedup();
    ws::RenderContext {
        platform: ask.platform.clone(),
        profile: layout(ask),
        viewport: viewport(ask),
        locale: ask.locale.clone(),
        capabilities: ask.capabilities.clone(),
        native_views: ask.native_views.clone(),
        profile_kind: profile_kind(&ask.viewer).into(),
        admin: ask.viewer.is_admin(),
        features: ask.server.features.clone(),
        tools: ask.server.tools.clone(),
        user_name: account.display_name.clone().unwrap_or_else(|| account.name.clone()),
        server_name: settings.server_name.clone(),
        cannot: FEATURES.into_iter().filter(|f| !ask.viewer.limits.can(*f)).map(|f| f.word().to_owned()).collect(),
        library_kinds: kinds,
        now: wms_settings::clock::now(),
        can_personalise: settings.page_personalisation && wms_core::may_rearrange(&ask.viewer),
        base_path: "/api/v2".into(),
        source: "builtin".into(),
        ..ws::RenderContext::default()
    }
}
