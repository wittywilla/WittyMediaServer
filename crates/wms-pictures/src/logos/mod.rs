// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The logo service: logos of studios, networks and streaming services, for every part of the app.
//!
//! Logos are never bundled. A logo is either downloaded after the owner agreed (the `logoConsent` answer), from a
//! source whose files say what may be done with them, or uploaded by the owner. Either way it is decoded and
//! written again as a plain PNG, kept in the logo folder, and served only by this server, so a browser or an app
//! never talks to the source. Anything without a logo is shown as its name.
//!
//! The pure picture work (reading, writing again, the white and dark versions, the drawing choice) is in
//! [`make_variants`]. The service ([`Logos`]) is built over small traits, so that the server and the tests supply
//! the parts that touch the world: a [`LogoStore`] for the rows and the answers, a [`Transport`] for HTTP to the
//! source, and a [`Clock`].

mod files;
mod naming;
mod service;
mod variants;
mod wikimedia;

#[cfg(test)]
mod tests;

use std::future::Future;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use files::LogoDir;
pub use naming::{brand_key, channel_brand_name, clean_brand_name};
pub use service::{Consent, LogoRef, Logos, WorkReport};
pub use variants::{
    Draw, Drawing, LOGO_WIDTH, LogoVariants, MAX_CUT, MAX_LOGO_BYTES, MAX_LOGO_PIXELS, MIN_CUT, make_variants,
    with_clear_margin,
};
pub use wikimedia::{
    HttpReply, HttpRequest, Transport, TransportError, WikimediaSource, free_logo_license, is_logo_preview,
};

use crate::PictureError;

/// Goes up if what the owner agreed to changes enough to ask again.
pub const CONSENT_VERSION: &str = "1";

/// Goes up whenever the white and dark pictures are drawn a different way, so the logos already kept are drawn
/// again the new way.
pub const MATTE_VERSION: &str = "2";

/// What the service asks of the owner before it contacts a source, and what it was agreed to (a setting of the
/// store).
pub const SETTING_CONSENT: &str = "logoConsent";
/// When the owner last answered, in Unix seconds.
pub const SETTING_CONSENT_AT: &str = "logoConsentAt";
/// The [`MATTE_VERSION`] the kept logos were last drawn at.
pub const SETTING_MATTE_VERSION: &str = "logoMatteVersion";

/// Why something with a logo could not be done. Each has words fit to show.
#[derive(Debug, thiserror::Error)]
pub enum LogoError {
    /// Downloading logos needs the owner's agreement first.
    #[error("downloading logos isn't turned on. Turn it on in Settings, Metadata agents, after reading what it means")]
    NotAgreed,
    /// There is no such logo, or that picture is not offered any more.
    #[error("there's nothing there")]
    NotFound,
    /// What was asked is not right. Holds the reason, in plain words.
    #[error("{0}")]
    Invalid(String),
    /// The source did not answer, or answered something wrong.
    #[error("{0}")]
    Source(String),
    /// The store failed.
    #[error("{0}")]
    Store(String),
    /// The disk.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<PictureError> for LogoError {
    fn from(e: PictureError) -> Self {
        LogoError::Invalid(e.to_string())
    }
}

/// The kinds of thing that can have a logo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoKind {
    /// A film or production studio.
    Studio,
    /// A television network.
    Network,
    /// A streaming service.
    Platform,
}

impl LogoKind {
    /// The word it is stored and sent as.
    pub fn as_str(self) -> &'static str {
        match self {
            LogoKind::Studio => "studio",
            LogoKind::Network => "network",
            LogoKind::Platform => "platform",
        }
    }

    /// Reads the stored word; `None` for a kind the service does not know.
    pub fn parse(s: &str) -> Option<LogoKind> {
        match s {
            "studio" => Some(LogoKind::Studio),
            "network" => Some(LogoKind::Network),
            "platform" => Some(LogoKind::Platform),
            _ => None,
        }
    }
}

/// What is known about a logo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoStatus {
    /// Not looked for yet.
    Pending,
    /// There is a file.
    Found,
    /// Looked, and no source has one.
    None,
    /// Someone chose the name alone.
    Text,
}

impl LogoStatus {
    /// The word it is stored and sent as.
    pub fn as_str(self) -> &'static str {
        match self {
            LogoStatus::Pending => "pending",
            LogoStatus::Found => "found",
            LogoStatus::None => "none",
            LogoStatus::Text => "text",
        }
    }

    /// Reads the stored word.
    pub fn parse(s: &str) -> Option<LogoStatus> {
        match s {
            "pending" => Some(LogoStatus::Pending),
            "found" => Some(LogoStatus::Found),
            "none" => Some(LogoStatus::None),
            "text" => Some(LogoStatus::Text),
            _ => None,
        }
    }
}

/// The source name of a logo the owner uploaded.
pub const SOURCE_OWNER: &str = "you";

fn is_zero(n: &u8) -> bool {
    *n == 0
}
fn is_auto(d: &Draw) -> bool {
    *d == Draw::Auto
}
fn is_empty<T>(v: &[T]) -> bool {
    v.is_empty()
}
fn is_blank(s: &str) -> bool {
    s.is_empty()
}

/// One row of the service. `has` says there is a picture to show; anything else is shown as `name`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Logo {
    /// Its number (0 for a name nobody has asked about).
    pub id: i64,
    /// What kind of thing it is for.
    pub kind: LogoKind,
    /// The name, as written.
    pub name: String,
    /// How far the service has got.
    pub status: LogoStatus,
    /// There is a picture to show.
    pub has: bool,
    /// Goes up whenever its pictures change, so screens fetch them again.
    pub version: i64,
    /// The picture has a background of its own that could not be taken off, so all three variants are the same
    /// picture, to be shown on its own plate.
    pub opaque: bool,
    /// How its white and dark versions are drawn, when an administrator chose. Stays through a new download and
    /// every redraw.
    #[serde(skip_serializing_if = "is_auto")]
    pub draw: Draw,
    /// How different a colour must be to count as another layer, when an administrator chose.
    #[serde(skip_serializing_if = "is_zero")]
    pub cut: u8,
    /// The versions (`white`, `dark`) an administrator uploaded in place of the drawn ones.
    #[serde(skip_serializing_if = "is_empty")]
    pub own: Vec<String>,
    /// Where it came from (`wikimedia`, or `you`).
    #[serde(skip_serializing_if = "is_blank")]
    pub source: String,
    /// The page of the source it came from.
    #[serde(skip_serializing_if = "is_blank")]
    pub source_url: String,
    /// Its licence, in the source's words.
    #[serde(skip_serializing_if = "is_blank")]
    pub license: String,
    /// The licence's page.
    #[serde(skip_serializing_if = "is_blank")]
    pub license_url: String,
    /// Who made it.
    #[serde(skip_serializing_if = "is_blank")]
    pub credit: String,
    /// The name its pictures are kept under (never sent).
    #[serde(skip)]
    pub file: String,
}

impl Logo {
    /// A name nobody has asked about: no id, no picture.
    pub fn blank(kind: LogoKind, name: &str) -> Logo {
        Logo {
            id: 0,
            kind,
            name: name.to_string(),
            status: LogoStatus::Pending,
            has: false,
            version: 0,
            opaque: false,
            draw: Draw::Auto,
            cut: 0,
            own: Vec::new(),
            source: String::new(),
            source_url: String::new(),
            license: String::new(),
            license_url: String::new(),
            credit: String::new(),
            file: String::new(),
        }
    }

    /// Fills in what follows from the rest: whether there is a picture to show.
    pub fn finish(mut self) -> Logo {
        self.has = self.status == LogoStatus::Found && !self.file.is_empty();
        self
    }

    /// How its white and dark versions are drawn.
    pub fn drawing(&self) -> Drawing {
        Drawing { draw: self.draw, cut: self.cut }
    }
}

/// A picture a source offers for something.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogoCandidate {
    /// Which source.
    pub source: String,
    /// Its name for the picture, which is what a choice is made by.
    pub source_id: String,
    /// What the source calls the thing.
    pub name: String,
    /// What the source says it is.
    #[serde(default, skip_serializing_if = "is_blank")]
    pub note: String,
    /// Where the picture is (only ever sent to the source, never to a browser).
    pub image_url: String,
    /// The picture's page.
    pub page_url: String,
    /// Its licence.
    pub license: String,
    /// The licence's page.
    #[serde(default, skip_serializing_if = "is_blank")]
    pub license_url: String,
    /// Who made it.
    #[serde(default, skip_serializing_if = "is_blank")]
    pub credit: String,
    /// The name is the name asked about. Only these are used without someone choosing.
    pub exact: bool,
}

/// What is kept about a logo that has just been found, to be saved as one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The source, licence and credit.
    pub candidate: LogoCandidate,
    /// The name its pictures are kept under.
    pub file: String,
    /// The pictures are one and the same.
    pub opaque: bool,
    /// Its new version.
    pub version: i64,
    /// When, in Unix seconds.
    pub at: i64,
}

/// What the service keeps in the database: the rows, and a few answers. The server's store implements it over its
/// database (`wms-library` does); the tests over memory. Every `key` is a [`brand_key`].
///
/// Each method is one change, made whole or not at all.
pub trait LogoStore: Send + Sync + 'static {
    /// A setting of the service (consent, the matte version), or `None` if never set.
    fn setting(&self, key: &str) -> impl Future<Output = Result<Option<String>, LogoError>> + Send;
    /// Keeps a setting.
    fn set_setting(&self, key: &str, value: &str) -> impl Future<Output = Result<(), LogoError>> + Send;
    /// Makes sure a name has a row (pending, if new), and reads it.
    fn ensure(&self, kind: LogoKind, key: &str, name: &str) -> impl Future<Output = Result<Logo, LogoError>> + Send;
    /// One row, or `None`.
    fn by_id(&self, id: i64) -> impl Future<Output = Result<Option<Logo>, LogoError>> + Send;
    /// The row of a name, or `None` if nobody has asked about it.
    fn by_key(&self, kind: LogoKind, key: &str) -> impl Future<Output = Result<Option<Logo>, LogoError>> + Send;
    /// A page of the rows, by name without regard to case; `key_part` is a [`brand_key`] to find inside names'
    /// keys (empty: all). Also how many rows match in all.
    fn list(
        &self,
        kind: Option<LogoKind>,
        key_part: &str,
        limit: usize,
        offset: usize,
    ) -> impl Future<Output = Result<(Vec<Logo>, usize), LogoError>> + Send;
    /// Every row with a logo, by name: where each came from.
    fn credits(&self) -> impl Future<Output = Result<Vec<Logo>, LogoError>> + Send;
    /// How many rows are in each status; every status is there, even with none.
    fn counts(&self) -> impl Future<Output = Result<Vec<(LogoStatus, usize)>, LogoError>> + Send;
    /// The oldest row nobody has looked for.
    fn next_pending(&self) -> impl Future<Output = Result<Option<Logo>, LogoError>> + Send;
    /// What was given up on becomes pending again, to be looked for.
    fn reopen_given_up(&self) -> impl Future<Output = Result<(), LogoError>> + Send;
    /// Up to 200 logos of one kind that were downloaded (not uploaded), by name, except one.
    fn downloaded(&self, kind: LogoKind, except: i64) -> impl Future<Output = Result<Vec<Logo>, LogoError>> + Send;
    /// Every row that has a file.
    fn with_files(&self) -> impl Future<Output = Result<Vec<Logo>, LogoError>> + Send;
    /// Makes every downloaded logo (of one kind, or all) pending again, with its source gone and its version up.
    /// An uploaded logo is not touched. Says which files are left to remove.
    fn forget_downloaded(&self, kind: Option<LogoKind>) -> impl Future<Output = Result<Vec<String>, LogoError>> + Send;
    /// Saves a logo that was found or uploaded.
    fn save_found(&self, id: i64, found: &Found) -> impl Future<Output = Result<(), LogoError>> + Send;
    /// Looked for, and when; with a status when that changed (nobody has one).
    fn mark_tried(
        &self,
        id: i64,
        status: Option<LogoStatus>,
        at: i64,
    ) -> impl Future<Output = Result<(), LogoError>> + Send;
    /// Back to no logo, with this status: its source gone, its version up.
    fn reset(&self, id: i64, status: LogoStatus) -> impl Future<Output = Result<(), LogoError>> + Send;
    /// Keeps how an administrator chose to draw it.
    fn set_drawing(&self, id: i64, drawing: Drawing) -> impl Future<Output = Result<(), LogoError>> + Send;
    /// Moves a logo to a redrawn file, only if it still has `old_file`. Says whether it did.
    fn replace_file(
        &self,
        id: i64,
        old_file: &str,
        new_file: &str,
        opaque: bool,
        version: i64,
    ) -> impl Future<Output = Result<bool, LogoError>> + Send;
    /// Moves the version on, so screens fetch the pictures again.
    fn bump(&self, id: i64) -> impl Future<Output = Result<(), LogoError>> + Send;
}

/// Time, for the pause between lookups and for when things happened.
pub trait Clock: Clone + Send + Sync + 'static {
    /// Now, in milliseconds since 1970.
    fn now_ms(&self) -> i64;
    /// Waits. A test's clock does not.
    fn sleep(&self, d: Duration) -> impl Future<Output = ()> + Send;
}

/// The real clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    async fn sleep(&self, d: Duration) {
        tokio::time::sleep(d).await;
    }
}

/// Where logos are looked for online.
pub trait LogoSource: Send + Sync + 'static {
    /// Whether there is a source at all. Without one nothing is looked for.
    fn available(&self) -> bool {
        true
    }
    /// Lists candidates, best first. `exact` marks those whose name is the name asked about.
    fn find(&self, kind: LogoKind, name: &str) -> impl Future<Output = Result<Vec<LogoCandidate>, LogoError>> + Send;
    /// Downloads a candidate's picture, at most [`MAX_LOGO_BYTES`] of it (one byte more says it is too big).
    fn fetch(&self, candidate: &LogoCandidate) -> impl Future<Output = Result<Vec<u8>, LogoError>> + Send;
}

/// No source: nothing is downloaded, but logos can be uploaded.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoSource;

impl LogoSource for NoSource {
    fn available(&self) -> bool {
        false
    }

    async fn find(&self, _kind: LogoKind, _name: &str) -> Result<Vec<LogoCandidate>, LogoError> {
        Ok(Vec::new())
    }

    async fn fetch(&self, _candidate: &LogoCandidate) -> Result<Vec<u8>, LogoError> {
        Err(LogoError::NotFound)
    }
}
