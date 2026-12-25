// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library's side of the pages: it answers the catalogue's data sources (what to continue, what is new, a show's
//! episodes, a title's cast) and says what a title's page is about, for whoever is asking, with their limits applied in
//! every query. It holds no questions of its own: each source reads the library through the functions the routes use.

mod about;
mod coming;
mod compare;
mod disc_places;
mod house;
mod morning;
mod music;
mod notes;
mod podcasts;
mod room;
mod shown;
mod sofa;
mod sources;
mod specials;
mod stock;
mod timeline;
mod titles;
pub mod transcode;
mod wishes;

pub use morning::Players;
pub use shown::{encode, kinds_for};
pub use sofa::{Looking, sofa_titles};

use std::collections::HashMap;
use std::sync::Arc;

use wms_core::Core;
use wms_library::{ArtistFacts, Library};
use wms_screens::{Ask, BoxFuture, Builder, Source, SourceError, SourceRequest, SourceResult};

/// An answer to one question.
pub(crate) type Answer<'a, T = SourceResult> = BoxFuture<'a, Result<T, SourceError>>;

/// One way to watch a title: a service, how it offers it, and where its logo is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchOffer {
    /// The service's name.
    pub name: String,
    /// Its logo, a web address.
    pub logo: String,
    /// `Stream`, `Free`, `Ads`, `Rent` or `Buy`.
    pub how: String,
}

/// Where a title can be streamed, rented or bought, asked of the metadata services, which only the server's scan has.
/// The answer is the page that lists the title's offers on the service's side (when there is one) and the offers.
pub trait WatchLookup: std::fmt::Debug + Send + Sync {
    /// The offers for a title, or nothing when they can't be found.
    fn offers<'a>(&'a self, target: wms_library::ListingTarget) -> BoxFuture<'a, Option<(String, Vec<WatchOffer>)>>;
}

/// One title a lookup found that somebody may mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Its name.
    pub title: String,
    /// The year it came out, when known.
    pub year: Option<i32>,
    /// Whether it is a show; otherwise a film.
    pub show: bool,
    /// Where its picture is on this server; empty when it has none.
    pub picture: String,
}

/// Looks up titles by name for someone about to wish for one, which only the server's metadata services can.
pub trait TitleLookup: std::fmt::Debug + Send + Sync {
    /// Whether any service can be asked.
    fn on(&self) -> BoxFuture<'_, bool>;
    /// What the words may mean, best first. An error says, in words for the page, why they couldn't be looked up.
    /// The caller has checked that this person may be shown titles nothing is known about.
    fn suggest<'a>(&'a self, account: i64, words: String) -> BoxFuture<'a, Vec<Suggestion>>;
}

/// A podcast found by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPodcast {
    /// Its name.
    pub title: String,
    /// Who makes it.
    pub author: String,
    /// The address of its feed.
    pub url: String,
    /// Where its picture is on this server; empty when it has none.
    pub picture: String,
}

/// Finds podcasts by name, which only the server can ask of the internet.
pub trait PodcastFinder: std::fmt::Debug + Send + Sync {
    /// Those the words may mean, best first. An error says, in words for the page, why they couldn't be looked up.
    fn find<'a>(&'a self, account: i64, words: String) -> BoxFuture<'a, Result<Vec<FoundPodcast>, String>>;
}

/// Whether a library is being scanned, which only the server's scan knows.
pub trait Scanning: std::fmt::Debug + Send + Sync {
    /// Whether a scan of this library is queued or under way.
    fn scanning(&self, library: i64) -> bool;
    /// Whether a kind of library waits for a module that is not there or turned off.
    fn waits_for_module(&self, kind: wms_core::LibraryKind) -> BoxFuture<'_, bool>;
    /// Where that scan is, and that somebody has the library's page open.
    fn opened(&self, library: i64) -> Option<wms_library::Stage>;
}

/// The pictures only the server has: logos it fetched, and stills it can take.
pub trait Art: std::fmt::Debug + Send + Sync {
    /// Whether a still can be taken from a video.
    fn stills(&self) -> bool;
    /// Where the logos of these studios, networks or services (`kind`) are on this server, by name, for those it has.
    /// It never looks for one.
    fn logos<'a>(&'a self, kind: &'static str, names: Vec<String>) -> BoxFuture<'a, HashMap<String, String>>;
    /// What is known online about an artist this person may see, when the owner has that looked up.
    fn artist<'a>(&'a self, viewer: &'a wms_core::Viewer, artist: i64) -> BoxFuture<'a, Option<ArtistFacts>>;
}

/// What answers for the library.
#[derive(Debug, Clone)]
pub struct LibrarySources {
    pub(crate) library: Library,
    pub(crate) core: Core,
    pub(crate) watch: Option<Arc<dyn WatchLookup>>,
    pub(crate) scanning: Option<Arc<dyn Scanning>>,
    pub(crate) art: Option<Arc<dyn Art>>,
    pub(crate) lookup: Option<Arc<dyn TitleLookup>>,
    pub(crate) podcasts: Option<Arc<dyn PodcastFinder>>,
    pub(crate) players: Option<Arc<dyn Players>>,
}

/// A failure of the library, told to the page without the details: they are for the log.
pub(crate) fn failed(error: wms_library::Error) -> SourceError {
    match error {
        wms_library::Error::NotFound => SourceError::NotFound,
        other => {
            tracing::warn!(%other, "a page's data source failed");
            SourceError::Failed("The library couldn't answer this just now.".into())
        }
    }
}

impl LibrarySources {
    /// Answers for this library, for people of this server's rules.
    pub fn new(library: Library, core: Core) -> LibrarySources {
        LibrarySources {
            library,
            core,
            watch: None,
            scanning: None,
            art: None,
            lookup: None,
            podcasts: None,
            players: None,
        }
    }

    /// Says how to ask where a title can be watched. Without it `watchOptions` is empty.
    #[must_use]
    pub fn with_watch(mut self, watch: Arc<dyn WatchLookup>) -> LibrarySources {
        self.watch = Some(watch);
        self
    }

    /// Says how to tell whether a library is being scanned. Without it, none is.
    #[must_use]
    pub fn with_scanning(mut self, scanning: Arc<dyn Scanning>) -> LibrarySources {
        self.scanning = Some(scanning);
        self
    }

    /// Says where logos are and whether stills can be taken. Without it there are neither.
    #[must_use]
    pub fn with_art(mut self, art: Arc<dyn Art>) -> LibrarySources {
        self.art = Some(art);
        self
    }

    /// Finds podcasts by name with `podcasts`.
    #[must_use]
    pub fn with_podcasts(mut self, podcasts: Arc<dyn PodcastFinder>) -> LibrarySources {
        self.podcasts = Some(podcasts);
        self
    }

    /// Says how to look a title up by name. Without it the wishes page suggests nothing.
    #[must_use]
    pub fn with_lookup(mut self, lookup: Arc<dyn TitleLookup>) -> LibrarySources {
        self.lookup = Some(lookup);
        self
    }

    /// Says which devices music can be started on. Without it there are none.
    #[must_use]
    pub fn with_players(mut self, players: Arc<dyn Players>) -> LibrarySources {
        self.players = Some(players);
        self
    }

    /// Registers what the library answers where the pages are put together.
    #[must_use]
    pub fn register(self, builder: Builder) -> Builder {
        let this = Arc::new(self);
        let about = Arc::new(about::TitleSources(this.clone()));
        builder
            .source(this.clone())
            .source(about)
            .titles(this.clone())
            .pages(Arc::new(sofa::SofaPages(this.clone())))
            .declare(sofa::declaration())
            .pages(Arc::new(house::HousePages(this.clone())))
            .declare(house::declaration())
            .pages(Arc::new(wishes::WishPages(this.clone())))
            .declare(wishes::declaration())
            .pages(Arc::new(podcasts::PodcastPages(this.clone())))
            .declare(podcasts::declaration())
            .pages(Arc::new(coming::ComingPages(this.clone())))
            .declare(coming::declaration())
            .pages(Arc::new(room::RoomPages(this.clone())))
            .declare(room::declaration())
            .pages(Arc::new(notes::NotePages(this.clone())))
            .declare(notes::declaration())
            .pages(Arc::new(disc_places::DiscPages(this.clone())))
            .declare(disc_places::declaration())
            .pages(Arc::new(specials::SpecialPages(this.clone())))
            .pages(Arc::new(morning::MorningPages(this.clone())))
            .declare(morning::declaration())
            .pages(Arc::new(timeline::TimelinePages(this.clone())))
            .declare(timeline::declaration())
            .pages(this)
    }
}

impl Source for LibrarySources {
    fn types(&self) -> &[&'static str] {
        static ALL: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| {
            sources::TYPES
                .iter()
                .chain(transcode::TYPES)
                .chain(sofa::TYPES)
                .chain(music::TYPES)
                .chain(wishes::TYPES)
                .chain(podcasts::TYPES)
                .chain(house::TYPES)
                .chain(coming::TYPES)
                .chain(room::TYPES)
                .chain(notes::TYPES)
                .chain(disc_places::TYPES)
                .chain(morning::TYPES)
                .chain(specials::TYPES)
                .chain(timeline::TYPES)
                .copied()
                .collect()
        })
    }

    fn items<'a>(&'a self, ask: &'a Ask, mut req: SourceRequest) -> Answer<'a> {
        // A source's own `limit` is how many it gives in all; the device still pages them.
        let cap = usize::try_from(wms_library_cap(&req)).unwrap_or(0);
        if cap > 0 {
            if req.offset >= cap {
                return Box::pin(async { Ok(SourceResult::default()) });
            }
            req.limit = req.limit.min(cap - req.offset);
        }
        let offset = req.offset;
        let fut = self.dispatch(ask, req);
        Box::pin(async move {
            let mut result = match fut.await {
                // What isn't this person's to see is the same as nothing.
                Err(SourceError::NotFound) => SourceResult::default(),
                other => other?,
            };
            if cap > 0 {
                if offset + result.items.len() >= cap {
                    result.more = false;
                }
                if result.total > cap {
                    result.total = cap;
                }
            }
            Ok(result)
        })
    }
}

fn wms_library_cap(req: &SourceRequest) -> i64 {
    use witty_screens::PropsExt;
    req.source.int("limit", 0).max(0)
}
