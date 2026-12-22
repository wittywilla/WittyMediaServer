// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's rules, with no HTTP: accounts and their limits, signing in, libraries, settings, tasks and live events.

mod accounts;
mod activity;
mod address;
mod arrangements;
mod consent;
mod events;
mod first_run;
mod guessing;
mod happened;
mod libraries;
mod limits;
mod link_access;
mod metadata_settings;
mod name;
mod pairing;
mod password;
mod play_settings;
mod prefs;
pub mod ratings;
mod screen_time;
mod sessions;
mod settings;
mod setup;
mod tasks;
mod two_factor;

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::SystemTime,
};

pub use accounts::{Account, COLOURS, Role, SHAPES};
pub use activity::{
    ACTIVITY_DAYS, Activity, DayTime, Refused, RefusedThen, StreamLimits, Watched, Watching, activity_area,
};
pub use arrangements::{ArrangedFor, may_arrange};
pub use consent::{Consent, MAX_ASKED_MINUTES, OwnLimitsChange};
pub use events::{Change, Events};
pub use first_run::{FirstRun, SetupStep, StepOutcome};
pub use happened::Happened;
pub use libraries::{FoldersDraft, Library, LibraryDraft, LibraryGrouping, LibraryKind};
pub use limits::{AgeLimit, Channels, Clause, Columns, Facts, Feature, KindAges, Limits, MediaKind, Titles};
pub use metadata_settings::{
    AnimeTitles, MAX_AGENTS, MetadataAgent, MetadataAgentChange, MetadataSettings, MetadataSettingsChange,
};
pub use name::{Colour, MAX_NAME, MAX_SPANS, Mark, MarkKind, Part, Span, parts as name_parts, words as name_words};
pub use pairing::{Asking, Pairing};
pub use play_settings::{
    EncoderPreset, PlaybackSettings, PlaybackSettingsChange, QualityMode, QualityProfile, SoundCodec,
};
pub use prefs::{Acknowledged, STREAMING, WHATS_NEW_HIDDEN};
pub use screen_time::{Playing, Reason, TimeRules, Usage, Verdict, day_number};
pub use sessions::{Origin, Session, SignedIn, Switch, Viewer};
pub use settings::{
    MetadataKeys, OFFLINE_CACHE_DEFAULT_GB, RemoteStreaming, Settings, SettingsChange, SignInScreen, SyncplayCreate,
};
pub use tasks::{Again, HISTORY_PAGE, Job, Order, Progress, Task, TaskQuery, TaskSpec, TaskState, Unfinished};
pub use two_factor::{TwoFactor, TwoFactorSetup, current_code, reset_two_factor_by_name};
pub use wms_db::Db;

use guessing::Guessing;
use password::Passwords;

/// Why something can't be done. Each has words fit to show.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Not there, or not for this person.
    #[error("There's nothing here.")]
    NotFound,
    /// The name or password is wrong. It never says which.
    #[error("That name and password don't match.")]
    WrongPassword,
    /// Leaving this account on this device takes the parents' PIN.
    #[error("Leaving this account takes the parents' PIN.")]
    PinNeeded,
    /// The parents' PIN is wrong.
    #[error("That isn't the parents' PIN.")]
    WrongPin,
    /// The account has two-factor sign-in, and no code was given.
    #[error("Enter the 6-digit code from your authenticator app, or a recovery code.")]
    CodeNeeded,
    /// The two-factor code is wrong, or was used already.
    #[error("That code isn't right, or it has been used already.")]
    CodeWrong,
    /// This takes the password again: confirm the session first.
    #[error("Enter your password again to do this.")]
    ConfirmNeeded,
    /// The setup code is missing or wrong.
    #[error("Enter the setup code the server shows on its own computer.")]
    SetupCode,
    /// Too many tries.
    #[error("Too many tries. Wait a little and try again.")]
    TooManyTries {
        /// How long to wait.
        wait: std::time::Duration,
    },
    /// This person may not do that.
    #[error("{0}")]
    NotAllowed(&'static str),
    /// The account's screen time is over for now.
    #[error("{}", .0.message())]
    ScreenTime(Box<Verdict>),
    /// The account's limits turn this off.
    #[error("{}", .0.refusal())]
    FeatureOff(Feature),
    /// It clashes with how things are.
    #[error("{0}")]
    Conflict(&'static str),
    /// First-run setup isn't finished, so only its administrator gets in.
    #[error("This server isn't set up yet. Its owner finishes setup in a web browser first.")]
    SetupUnfinished,
    /// A value can't be used.
    #[error("{message}")]
    Invalid {
        /// The value, as a JSON Pointer into the request.
        field: String,
        /// What's wrong with it.
        message: String,
    },
    /// Something failed that isn't the caller's fault.
    #[error(transparent)]
    Database(#[from] wms_db::Error),
    /// Something in the database can't be read.
    #[error("something kept in the database can't be read: {0}")]
    Kept(String),
    /// The system gave no random numbers, or hashing failed.
    #[error("{0}")]
    Crypto(String),
}

impl From<wms_db::rusqlite::Error> for Error {
    fn from(error: wms_db::rusqlite::Error) -> Self {
        Error::Database(error.into())
    }
}

impl Error {
    pub(crate) fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        Error::Invalid { field: field.into(), message: message.into() }
    }
}

/// The server's rules, over its database. Cloning it is cheap.
#[derive(Debug, Clone)]
pub struct Core {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    db: Db,
    passwords: Passwords,
    guessing: Guessing,
    /// Wrong link secrets, apart from sign-in tries.
    links: Guessing,
    hub: events::Hub,
    pairings: pairing::Pairings,
    tasks: tasks::Tasks,
    screen: screen_time::Tracker,
    setup_code: String,
    server_id: String,
    /// What signs addresses that work for a while (`address.rs`).
    address_key: Vec<u8>,
    /// Whether automatic update checks are on; kept by the settings.
    update_check: AtomicBool,
    listeners: happened::Listeners,
}

impl Core {
    /// Starts the rules on an open database.
    pub async fn new(db: Db) -> Result<Core, Error> {
        db.area(activity_area()).await?;
        let fresh = token(16)?;
        let fresh_key = token(32)?;
        let (server_id, address_key) = db
            .write(move |tx| {
                tx.execute("INSERT OR IGNORE INTO settings (key, value) VALUES ('server-id', ?1)", [fresh])?;
                // The key that signs short-lived addresses is made with the identity, once, and stays a secret.
                tx.execute(
                    "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
                    [address::ADDRESS_KEY, fresh_key.as_str()],
                )?;
                let id = tx.query_row("SELECT value FROM settings WHERE key = 'server-id'", [], |r| r.get(0))?;
                let key =
                    tx.query_row("SELECT value FROM settings WHERE key = ?1", [address::ADDRESS_KEY], |r| r.get(0))?;
                tasks::tidy(tx)?;
                Ok::<(String, String), Error>((id, key))
            })
            .await?;
        let address_key = address::decode_key(&address_key)?;
        let update_check = db.read(settings::Settings::read).await?.update_check;
        Ok(Core {
            inner: Arc::new(Inner {
                db,
                passwords: Passwords::new().await?,
                guessing: Guessing::default(),
                links: Guessing::default(),
                hub: events::Hub::new(token(6)?),
                pairings: pairing::Pairings::default(),
                tasks: tasks::Tasks::default(),
                screen: screen_time::Tracker::default(),
                setup_code: setup::code()?,
                server_id,
                address_key,
                update_check: AtomicBool::new(update_check),
                listeners: happened::Listeners::default(),
            }),
        })
    }

    /// Stays the same for as long as the server keeps its data.
    pub fn server_id(&self) -> &str {
        &self.inner.server_id
    }
}

/// Seconds since 1970.
fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `bytes` random bytes, as text that's safe in an address.
fn token(bytes: usize) -> Result<String, Error> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut random = vec![0; bytes];
    getrandom::fill(&mut random).map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(random))
}

/// A name with no spaces around it and nothing in it that can't be seen.
fn clean_name(name: &str, field: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::invalid(field, "The name can't be empty."));
    }
    // Control characters, and the marks that turn text around, can make one name look like another.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    if name.chars().any(hidden) {
        return Err(Error::invalid(field, "The name has a character in it that can't be seen."));
    }
    Ok(name.into())
}
