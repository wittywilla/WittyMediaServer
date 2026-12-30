// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library's records and jobs: scanning, items, progress, search. The library's SQL lives here.
//!
//! Everything a person asks goes through their `Viewer`: what their limits don't allow doesn't exist for them.

mod activity;
mod album_extras;
mod album_lookups;
mod among;
mod artist_facts;
mod begun;
mod beside;
mod bookmarks;
mod bring;
mod browse;
mod browse_music;
mod canvases;
mod categories;
mod collections;
mod coming;
mod comments;
mod convert;
mod convert_auto;
mod convert_runs;
mod convert_store;
mod creators;
mod credits;
mod describe;
mod disc_places;
mod disc_titles;
mod events;
mod extras;
mod facets;
mod figures;
mod for_modules;
mod genres;
mod history;
mod history_file;
mod house;
mod items;
mod karaoke_ahead;
mod links;
mod list_file;
mod logos;
mod loudness;
mod matching;
mod module_covers;
mod module_describe;
mod module_rating;
mod modules;
mod morning;
mod music_edit;
mod music_files;
mod music_links;
mod music_tidy;
mod neighbours;
mod next;
mod notes;
mod options;
mod originals;
mod other_titles;
mod people;
mod photos;
mod playing;
mod podcasts;
mod previews;
mod progress;
mod proposals;
mod queue;
mod read_aloud;
mod repair;
mod room;
mod rules;
mod scan;
mod search;
mod sofa;
mod songs;
mod special_auto;
mod special_downloads;
mod specials;
mod stock;
mod timeline;
mod title_cast;
mod title_reactions;
mod told;
mod upload;
mod versions;
mod videos;
mod watch;
mod wishes;
mod wittyinfo;
mod wittyinfo_play;

use std::time::SystemTime;

pub use activity::{Feed, FeedCard, ReviewEntry, WatchBy, WatchQuery, WatchTotal, YearReview, day_number};
pub use album_extras::AlbumExtraOpened;
pub use artist_facts::{ArtistFacts, Online};
pub use begun::Begun;
pub use beside::{BesidePatterns, MAX_BESIDE_BYTES};
pub use bookmarks::{Bookmark, Place as BookmarkPlace};
pub use bring::{
    BringSource, Brought, BroughtCounts, BroughtMatches, BroughtPerson, BroughtRun, GoPlan, GoReport, MOST_LIST_BYTES,
    OldLibrary, OldPerson, OldServer, TakeIn, Undone, Unread, old_database, old_port, pack_old, read_brought, read_old,
};
pub use browse::{
    Browse, BrowseSort, Counts, Credit, Found, Home, Letter, MAX_BROWSE, Marker, OnDisc, OnlyBooks, Person, SeasonRow,
    credit_group, credit_in_part,
};
pub use browse_music::{
    Album, AlbumQuery, AlbumSort, Artist, ArtistPage, DailyMix, FrontMix, Listing, Mix, MusicHome, Song, SongQuery,
    SongSort, SongView,
};
pub use canvases::{CanvasFrom, CanvasMark, CanvasPlace, CanvasRow};
pub use categories::{Category, CategoryChange};
pub use collections::{Collection, CollectionChange, CollectionKind, CollectionRule, MAX_BATCH, NewCollection};
pub use coming::{CalendarLink, Coming, MissingEpisode, MissingOf};
pub use comments::{Comment, ImportedComment, MAX_COMMENT_CHARS};
pub use convert::{ConvertCounts, ConvertOptions, ConvertReport, Left};
pub use convert_auto::ConvertHooks;
pub use convert_runs::{ConvertBlock, ConvertItem, ConvertLook, ConvertStarted, ConvertedFile, RunAsk, RunNews};
pub use convert_store::SavedReport;
pub use creators::{Creator, CreatorChange, CreatorPlaylist, CreatorQuery};
pub use credits::{Heard, Listening};
pub use describe::backfill::BACKFILL_TITLES;
pub use describe::editor::{
    ArtChoice, ArtChoices, ArtCredit, BulkEdit, BulkReport, HistoryEntry, MAX_BULK, MoveInfo, MoveOption, RemovedTitle,
    TitleEdit, TitleInfo, TitleListings, UndoneBatch,
};
pub use describe::forget::ForgetWhat;
pub use describe::health::{HealthQuery, problem_kinds};
pub use describe::listings::{ListedService, ListingSettings, ListingTarget, WATCH_CREDIT};
pub use describe::metafolder::{Applied, StopFlag};
pub use describe::nfo_out::SaveReport;
pub use describe::pictures::{Ffmpeg, PictureStore, PosterReport, StillOf, mtime_secs, picture_path};
pub use describe::watching::{Here, NoOffers, OfferProvider, TmdbTitle, Watching};
pub use describe::{DescribeReport, Settings as DescribeSettings, Sources, StoredCredit};
pub use disc_places::{DiscPlace, MAX_DISC_WORDS};
pub use disc_titles::{DiscTitle, DiscTitleInput, MOST_TITLE_NUMBER, MOST_TITLES, next_title, title_route};
pub use events::{ChangedItem, ItemChange, LibraryEvent};
pub use facets::{Facet, Facets, ShelfCard, Shelves};
pub use figures::{Amount, Duplicate, Duplicates, Figures, LibraryFigures};
pub use for_modules::{Asked, Edit, Entry, ListsOf, Marks, Told, ToldExtra, ToldFacet, ToldSort, Watched};
pub use genres::Genre;
pub use history::{History, HistoryQuery, WatchedEntry};
pub use history_file::{Kept, TakenIn};
pub use house::{HouseAdded, HouseEntry, HouseState, MOST_HOUSE};
pub use items::{Item, ItemKind, Page, Query, Size, Sort, WholeDisc};
pub use items::{ItemFile, ItemPicture, ItemSource};
pub use karaoke_ahead::{Ahead, AheadSong, MAX_AHEAD};
pub use links::{Attached, Link};
pub use logos::LogoRows;
pub use matching::{
    EpisodeListing, EpisodeMap, EpisodeRow, FieldRow, MatchApplied, MatchPage, MatchQueue, QueueQuery, QueueRow,
    RefreshReport, SuggestReport, SuggestStatus, UndoneStep,
};
pub use module_describe::{Description, ToDescribe};
pub use modules::ItemModules;
pub use morning::{Morning, MorningDays, may_have_morning};
pub use music_edit::{MusicDetails, MusicEdited, MusicField, MusicKind, MusicPlace, MusicTouched};
pub use music_files::{Extra, ExtraKind, ExtraOpened, Loudness, PictureData, song_cover};
pub use music_links::{MAX_LINKS, Matched, MusicLink, MusicRole, MusicSide};
pub use music_tidy::{MusicTidy, TidyItem, TidyKind, TidyLeft, TidyProposal};
pub use neighbours::{NeighbourOrder, NeighbourPlace};
pub use notes::{MAX_NOTE_LINE, MOST_WAITING, NotePerson, TitleNote};
pub use options::LibrarySwitches;
pub use people::{CreditGroup, FoundPerson, PersonFacts, PersonPage, PersonTitle};
pub use photos::PhotoPerson;
pub use playing::{MediaFile, SideFile};
pub use podcasts::{EpisodeSource, FeedEpisode, MOST_KEPT, Podcast, PodcastEpisode, PodcastFeed, read_feed};
pub use progress::{Progress, ProgressInput, RESUME_FLOOR_MS, WATCHED_SHARE, counts_as_watched, resume_at};
pub use proposals::{CollectionProposal, ProposalKind, ProposedMovie};
pub use queue::{
    Advance, CollectionPlay, Direction, MAX_ENTRIES as MAX_QUEUE_ENTRIES, NextUp, OtherQueue, Place, PlayAll, Queue,
    QueueCurrent, QueueEntry, Reason, Repeat, Start as QueueStart,
};
pub use read_aloud::{ReadAloud, ReadAloudChange, Turn};
pub use repair::Repair;
pub use room::{HELD_FOR, HeldTitle, Moved, RoomTitle, RoomView};
pub use rules::TRY_FILES;
pub use scan::{
    Boxed, Claimer, DiscKind, Ending, HashKind, Hashes, HealthGuard, Held, MAX_FOLDER_BATCH, ModuleArtwork, ModuleFile,
    ModuleInfo, ModuleItem, NoHooks, OneAtATime, Phase, PhotoFacts, Problem, Progress as ScanProgress, Protection,
    RESCAN_EVERY, STUCK_AFTER, ScanConfig, ScanHooks, ScanMode, ScanModules, ScanNotes, ScanNow, Scanner, Scope, Stage,
    Started, State, Status, disc_source_of, image_kind, own_scan, parse_comic_name, pdf_title, protection, rescan_due,
};
pub use search::fts_query;
pub use sofa::SofaWish;
pub use special_auto::AutoTitle;
pub use special_downloads::{MOST_QUEUED, NewDownload, SpecialDownload};
pub use specials::{
    Addition, Guess, How, MOST_AT_ONCE, Provenance, SPECIAL_GROUPS, Special, SpecialUpload, allowed_file,
    is_special_file, special_kind,
};
pub use stock::TitleExtras;
pub use timeline::{TimelineCard, TimelinePart};
pub use title_cast::{CastLine, CastRole, MAX_CAST};
pub use title_reactions::MAX_REACTIONS;
pub use told::{DescribedBy, Told as ItemTold};
pub use upload::{Incoming, Sender as UploadSender, UploadError};
pub use versions::{VersionCopy, VersionsOverview};
pub use videos::{CreatorMark, Video, VideoChange, VideoQuery, VideoSort};
pub use watch::{Fallback, SETTLE, Watch, WatchConfig, WatchState, default_max_folders, scope_of};
pub use wishes::{NewWish, Wish, Wished};
pub use wittyinfo::{InfoOrigin, InfoSaved, InfoTarget, LoadedInfo};
pub use wittyinfo_play::{FileChapter, InfoFilter, InfoPlayback, InfoScene, InfoSubtitle, InfoSummary, ItemInfos};
use wms_core::Core;
use wms_db::Db;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// There's no such thing, or the viewer may not see it.
    #[error("there's nothing there")]
    NotFound,
    /// The queue changed since the version the caller wrote to: here it is as it is now.
    #[error("the queue was changed first")]
    Stale(Box<Queue>),
    /// The queue holds as many as it may.
    #[error("the queue is full")]
    Full,
    /// What was asked can't be done to how things are now.
    #[error("{0}")]
    Conflict(String),
    /// An administrator chose what a module wants to change, and it stays.
    #[error("{0}")]
    Fixed(&'static str),
    /// What was asked isn't right.
    #[error("{message}")]
    Invalid {
        /// Which part of the request.
        field: String,
        /// What's wrong, in plain words.
        message: String,
    },
    /// A metadata source couldn't answer, or refused.
    #[error("{0}")]
    Source(String),
    /// The database failed.
    #[error(transparent)]
    Database(wms_db::rusqlite::Error),
    /// The database's work was cut off.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
    /// The account couldn't be read.
    #[error(transparent)]
    Core(#[from] wms_core::Error),
}

impl From<wms_db::rusqlite::Error> for Error {
    fn from(error: wms_db::rusqlite::Error) -> Self {
        wms_db::report(&error);
        Error::Database(error)
    }
}

impl Error {
    /// An input that is wrong, and the field it was in.
    pub fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        Error::Invalid { field: field.into(), message: message.into() }
    }
}

/// The library, over the server's database. Cloning it is cheap.
#[derive(Debug, Clone)]
pub struct Library {
    pub(crate) db: Db,
    pub(crate) core: Core,
    /// What describing keeps between calls: this instance's progress and kept answers.
    pub(crate) state: std::sync::Arc<describe::State>,
    /// Told when titles have been removed, so what is kept for them elsewhere can go too.
    removed: std::sync::Arc<tokio::sync::Notify>,
    /// Scans that wait for uploads to settle.
    pub(crate) uploads: std::sync::Arc<upload::Waiting>,
    /// What listeners are told (`events.rs`).
    pub(crate) events: events::Sender,
    /// The folder the pictures modules give are kept in (`module_covers.rs`).
    module_pictures: std::sync::Arc<std::sync::OnceLock<std::path::PathBuf>>,
    /// The server's own folder for special features that can't go beside their title (`specials.rs`).
    pub(crate) specials: std::sync::Arc<std::sync::OnceLock<std::path::PathBuf>>,
}

impl Library {
    /// The library over an open database and the server's rules. Brings the library's tables up to date first.
    pub async fn start(db: Db, core: Core) -> Result<Library, Error> {
        db.area(area()).await?;
        let country = core.settings().await?.rating_country;
        db.write(move |tx| module_rating::settle_unknown(tx, country)).await?;
        let state = std::sync::Arc::new(describe::State::new(db.clone()));
        state.watch.load().await?;
        Ok(Library {
            db,
            core,
            state,
            removed: std::sync::Arc::default(),
            uploads: std::sync::Arc::default(),
            events: events::channel(),
            module_pictures: std::sync::Arc::default(),
            specials: std::sync::Arc::default(),
        })
    }

    /// Wakes when titles have been removed. What is kept for a title (a canvas, say) is looked over then.
    pub fn removals(&self) -> std::sync::Arc<tokio::sync::Notify> {
        self.removed.clone()
    }

    /// Which of these titles are still there.
    pub async fn items_exist(&self, ids: Vec<i64>) -> Result<std::collections::HashSet<i64>, Error> {
        self.db
            .read(move |c| {
                let mut stmt = c.prepare("SELECT 1 FROM items WHERE id = ?1")?;
                let mut alive = std::collections::HashSet::new();
                for id in ids {
                    if stmt.exists([id])? {
                        alive.insert(id);
                    }
                }
                Ok::<_, Error>(alive)
            })
            .await
    }

    /// The store for kept where-to-watch answers, in the database: give it to the metadata sources with
    /// `with_watch_store` so a restart doesn't ask the service again.
    pub fn watch_store(&self) -> std::sync::Arc<dyn wms_metadata::listings::WatchStore> {
        self.state.watch.clone()
    }
}

/// The library's area of the database: its tables, and how its search index is filled again after a restore.
pub fn area() -> wms_db::Area {
    wms_db::Area::new("library", STEPS).rebuilt_by(search::rebuild)
}

/// The library's steps from no tables to the newest. A released step never changes.
const STEPS: &[&str] = &[
    include_str!("../migrations/0001_library.sql"),
    include_str!("../migrations/0002_logos.sql"),
    include_str!("../migrations/0003_item_modules.sql"),
    include_str!("../migrations/0004_scan.sql"),
    include_str!("../migrations/0005_describe.sql"),
    include_str!("../migrations/0006_watch.sql"),
    include_str!("../migrations/0007_links.sql"),
    include_str!("../migrations/0008_collections.sql"),
    include_str!("../migrations/0009_removed.sql"),
    include_str!("../migrations/0010_queue.sql"),
    include_str!("../migrations/0011_music_links.sql"),
    include_str!("../migrations/0012_wittyinfo.sql"),
    include_str!("../migrations/0013_module_files.sql"),
    include_str!("../migrations/0014_convert_runs.sql"),
    include_str!("../migrations/0015_convert_files.sql"),
    include_str!("../migrations/0016_categories.sql"),
    include_str!("../migrations/0017_videos.sql"),
    include_str!("../migrations/0018_canvas_markers.sql"),
    include_str!("../migrations/0019_browse.sql"),
    include_str!("../migrations/0020_loudness.sql"),
    include_str!("../migrations/0021_photos.sql"),
    include_str!("../migrations/0022_disc_titles.sql"),
    include_str!("../migrations/0023_bookmarks.sql"),
    include_str!("../migrations/0024_album_lookups.sql"),
    include_str!("../migrations/0025_module_routes.sql"),
    include_str!("../migrations/0026_timed_bookmarks.sql"),
    include_str!("../migrations/0027_canvases.sql"),
    include_str!("../migrations/0028_artwork_rules.sql"),
    include_str!("../migrations/0029_file_ratings.sql"),
    include_str!("../migrations/0030_module_fields.sql"),
    include_str!("../migrations/0031_file_kinds.sql"),
    include_str!("../migrations/0032_put_off.sql"),
    include_str!("../migrations/0033_wishes.sql"),
    include_str!("../migrations/0034_coming.sql"),
    include_str!("../migrations/0035_room.sql"),
    include_str!("../migrations/0036_title_notes.sql"),
    include_str!("../migrations/0037_skipped_seasons.sql"),
    include_str!("../migrations/0038_unread.sql"),
    include_str!("../migrations/0039_house_list.sql"),
    include_str!("../migrations/0040_disc_places.sql"),
    include_str!("../migrations/0041_photo_days.sql"),
    include_str!("../migrations/0042_list_order.sql"),
    include_str!("../migrations/0043_morning_music.sql"),
    include_str!("../migrations/0044_large_libraries.sql"),
    include_str!("../migrations/0045_music_names.sql"),
    include_str!("../migrations/0046_read_aloud.sql"),
    include_str!("../migrations/0047_music_tidy.sql"),
    include_str!("../migrations/0048_brought.sql"),
    include_str!("../migrations/0049_daily_mixes.sql"),
    include_str!("../migrations/0050_karaoke_ahead.sql"),
    include_str!("../migrations/0051_photo_people.sql"),
    include_str!("../migrations/0052_names_in_order.sql"),
    include_str!("../migrations/0053_versions.sql"),
    include_str!("../migrations/0054_collection_proposals.sql"),
    include_str!("../migrations/0055_podcasts.sql"),
    include_str!("../migrations/0056_wild_lengths.sql"),
    include_str!("../migrations/0057_specials.sql"),
    include_str!("../migrations/0058_special_downloads.sql"),
    include_str!("../migrations/0059_special_auto.sql"),
];

/// Seconds since 1970.
pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
