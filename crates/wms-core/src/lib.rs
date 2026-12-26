// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's rules, with no HTTP: accounts and their limits, signing in, libraries, settings, tasks and live events.

mod accounts;
mod activity;
mod address;
mod arrangements;
mod consent;
mod episodes;
mod events;
mod first_run;
mod guessing;
mod happened;
mod libraries;
mod limits;
mod link_access;
mod looks;
mod name;
mod pagestore;
mod pairing;
mod password;
mod play_settings;
mod player_settings;
mod preferences;
mod prefs;
pub mod ratings;
mod screen_time;
mod security;
mod sessions;
mod settings;
mod setup;
mod stream;
mod tasks;
mod time_asked;
mod title_asked;
mod together;
mod two_factor;
mod update_channel;
mod upgrade;
mod views;

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::SystemTime,
};

pub use accounts::{
    Account, COLOURS, Recoverable, Role, SHAPES, is_weak_password, minimum_password, recover_password,
    recoverable_accounts,
};
pub use accounts::{MAX_ACCOUNT_NAME, MAX_DISPLAY_NAME};
pub use activity::{
    ACTIVITY_DAYS, Activity, DayTime, Refused, RefusedThen, StreamLimits, Watched, Watching, activity_area,
    history_watched_over,
};
pub use arrangements::{ArrangedFor, FORM_FACTORS, allowed_to_rearrange, may_arrange, may_rearrange};
pub use consent::{Consent, MAX_ASKED_MINUTES, OwnLimitsChange};
pub use episodes::EpisodeLayout;
pub use events::{Change, Events, ServerWatch};
pub use first_run::{FirstRun, SetupStep, StepOutcome};
pub use happened::Happened;
pub use libraries::{FoldersDraft, Library, LibraryDraft, LibraryGrouping, LibraryKind};
pub use limits::{
    AgeLimit, Channels, Clause, Columns, Facts, Feature, KindAges, Limits, MAX_MODULE_SWITCHES, MediaKind,
    ModuleSwitches, Titles, UNKNOWN_AGE, is_module_switch, know_module_switches, rated,
};
pub use looks::{Choice, Chosen, MOST_THEMES, ThemeKept, theme_scale};
pub use name::{Colour, MAX_NAME, MAX_SPANS, Mark, MarkKind, Part, Span, parts as name_parts, words as name_words};
pub use pagestore::{MOST_PAGE, NEVER_SAVED, PageHead, PageToSave, PageVersion};
pub use pairing::{Answer, Asking, Challenge, Claim, Invite, InviteState, Pairing, Pin, Proof, code_keys, prove};
pub use play_settings::{EncoderPreset, PlaybackSettings, PlaybackSettingsChange, QualityMode, QualityProfile};
pub use preferences::{AutoSkip, ContentAct, ContentFilter, ContentFilters, GameTitles, Preferences, Spoilers};
pub use prefs::{Acknowledged, STREAMING, WHATS_NEW_HIDDEN};
pub use screen_time::{AwayStretch, Playing, Reason, Reported, TimeRules, Usage, Verdict, day_number};
pub use security::{Finding, TwoFactorRules, TwoFactorRulesChange, Waiting, lift_two_factor_rules};
pub use sessions::{Origin, Security, Session, SignedIn, Switch, Viewer, WeakAccount, limits_of};
pub use settings::{
    ActivityViewers, LyricsKeys, MetadataKeys, OFFLINE_CACHE_DEFAULT_GB, RemoteStreaming, Settings, SettingsChange,
    SignInScreen, SyncplayCreate, follow_time_zone,
};
pub use setup::temporary_password;
pub use stream::{STREAM_LIFETIME, media_path};
pub use tasks::{
    Again, HISTORY_PAGE, Job, Pauses, Progress, Showing, Task, TaskQuery, TaskSpec, TaskState, Unfinished,
};
pub use time_asked::TimeAsked;
pub use title_asked::{MAX_ASKED_WORDS, Standing, TitleAnswer, TitleAsked};
pub use two_factor::{TwoFactor, TwoFactorSetup, current_code, reset_two_factor_by_name};
pub use upgrade::{UPGRADE_SETTINGS, UpgradePerson, upgrade_finish, upgrade_people, upgrade_settings};
pub use views::{MOST_VIEWS, SavedView, VIEW_KEYS, ViewChange, ViewDraft};
pub use wms_db::Db;

use guessing::Guessing;
pub use guessing::Lockout;
use password::{Passwords, Turn};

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
    /// That isn't the PIN the device to approve shows.
    #[error("That isn't the PIN the device is showing now.")]
    WrongPairingPin {
        /// How many more wrong ones it takes before approving that device has to wait.
        left: u8,
    },
    /// The account has two-factor sign-in, and no code was given.
    #[error("Enter the 6-digit code from your authenticator app, or a recovery code.")]
    CodeNeeded,
    /// The two-factor code is wrong, or was used already.
    #[error("That code isn't right, or it has been used already.")]
    CodeWrong,
    /// The server asks this account for two-factor sign-in, and it isn't set up: until it is, nothing else can be done.
    #[error("This server asks you to use two-step sign-in. Set it up to go on.")]
    TwoFactorSetup,
    /// The server asks everyone away from home for two-factor sign-in, and this account can't have it.
    #[error("This account can only be used at home.")]
    TwoFactorAway,
    /// The account's last day is over.
    #[error("This account has ended. Whoever runs this server can open it again.")]
    AccountEnded,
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
    /// Too many passwords are waiting to be checked.
    #[error("Too many are signing in at once. Try again in a moment.")]
    Busy,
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
    #[error("the server couldn't read some of its saved data. Check the server under Settings, Repair: {0}")]
    Kept(String),
    /// The limits kept for an account can't be read. Until someone starts them anew everything is refused for it.
    #[error("this profile's limits can't be read. Ask a parent or whoever runs the server to set them again: {0}")]
    LimitsUnread(String),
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
    /// Wrong passwords given to confirm what a module does, by account and apart from sign-in tries.
    // In memory for now, so a restart ends a wait: the stored counter comes with a later SDK commit.
    confirming: Guessing,
    /// Wrong link secrets, apart from sign-in tries.
    links: Guessing,
    hub: events::Hub,
    pairings: pairing::Pairings,
    tasks: tasks::Tasks,
    screen: screen_time::Tracker,
    setup_code: String,
    /// Tells whoever waits that the first account was made.
    set_up: tokio::sync::Notify,
    /// What is known of each sign-in's use, in memory: writing it on every request would keep a disk awake.
    activity: sessions::Activity,
    /// Signs stream tokens. Made fresh at every start: they don't outlive the run, and neither do the streams.
    stream_key: [u8; 32],
    /// The server's one identity: its ID and its key, kept in the settings so that a backup carries them.
    identity: wms_instance::identity::Identity,
    /// What signs addresses that work for a while (`address.rs`).
    address_key: Vec<u8>,
    /// Whether automatic update checks are on; kept by the settings.
    update_check: AtomicBool,
    /// Whether a device that asks to be approved shows a PIN too; kept by the settings.
    pairing_pin: AtomicBool,
    /// The language the server is set to speak, or empty; kept by the settings.
    ui_language: std::sync::RwLock<&'static str>,
    listeners: happened::Listeners,
}

impl Core {
    /// Starts the rules on an open database.
    pub async fn new(db: Db) -> Result<Core, Error> {
        db.area(activity_area()).await?;
        let fresh_key = token(32)?;
        let (identity, address_key) = db
            .write(move |tx| {
                let identity =
                    wms_instance::identity::Identity::load(&Rows(tx)).map_err(|e| Error::Crypto(e.to_string()))?;
                // The key that signs short-lived addresses is made with the identity, once, and stays a secret.
                tx.execute(
                    "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, ?2)",
                    [address::ADDRESS_KEY, fresh_key.as_str()],
                )?;
                let key =
                    tx.query_row("SELECT value FROM settings WHERE key = ?1", [address::ADDRESS_KEY], |r| r.get(0))?;
                tasks::tidy(tx)?;
                Ok::<(_, String), Error>((identity, key))
            })
            .await?;
        let address_key = address::decode_key(&address_key)?;
        db.read(settings::hide_kept).await?;
        let settings = db.read(settings::Settings::read).await?;
        follow_time_zone(&db).await?;
        Ok(Core {
            inner: Arc::new(Inner {
                db,
                passwords: Passwords::new(),
                guessing: Guessing::default(),
                confirming: Guessing::default(),
                links: Guessing::default(),
                hub: events::Hub::new(token(6)?),
                pairings: pairing::Pairings::default(),
                tasks: tasks::Tasks::default(),
                screen: screen_time::Tracker::default(),
                setup_code: setup::code()?,
                set_up: tokio::sync::Notify::new(),
                activity: sessions::Activity::default(),
                stream_key: stream::new_key()?,
                identity,
                address_key,
                update_check: AtomicBool::new(settings.update_check),
                pairing_pin: AtomicBool::new(settings.pairing_pin),
                ui_language: std::sync::RwLock::new(settings.ui_language),
                listeners: happened::Listeners::default(),
            }),
        })
    }

    /// Lets everyone try signing in again at once, after wrong passwords made them wait.
    pub fn forget_guessing(&self) {
        self.inner.guessing.clear();
    }

    /// Stays the same for as long as the server keeps its data: 32 hex characters.
    pub fn server_id(&self) -> &str {
        self.inner.identity.id()
    }

    /// The short form of the server's key, `ABCD-EF01-2345`, which people compare by eye in the apps' server details.
    pub fn fingerprint(&self) -> String {
        self.inner.identity.fingerprint()
    }

    /// The server's public key, in base64: what an app pins.
    pub fn public_key(&self) -> String {
        self.inner.identity.public_key()
    }

    /// Signs an app's challenge with the server's key, so the app can check it's the server it pinned. The nonce must
    /// be base64 of 16 to 64 bytes.
    pub fn prove(&self, nonce: &str) -> Option<String> {
        wms_instance::identity::check_nonce(nonce).ok()?;
        Some(self.inner.identity.sign(nonce))
    }
}

/// The settings rows the identity is kept in, read and written inside the transaction that starts the server.
struct Rows<'a>(&'a rusqlite::Transaction<'a>);

impl wms_instance::identity::Store for Rows<'_> {
    fn get(&self, key: &str) -> Option<String> {
        self.0.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).ok()
    }

    fn set(&self, key: &str, value: &str) -> std::io::Result<()> {
        self.0
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                [key, value],
            )
            .map(drop)
            .map_err(std::io::Error::other)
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
    clean_name_within(name, field, usize::MAX)
}

/// Like [`clean_name`], and no longer than `most` characters.
fn clean_name_within(name: &str, field: &str, most: usize) -> Result<String, Error> {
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
    if name.chars().count() > most {
        return Err(Error::invalid(field, format!("The name can have at most {most} characters.")));
    }
    Ok(name.into())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// One identity, made the first time: its ID is 32 hex characters, its key's short form is `ABCD-EF01-2345`, and
    /// both are the same on every start after, from the settings (so a backup carries them).
    #[tokio::test]
    async fn the_server_has_one_identity_kept_across_starts() {
        let folder = tempfile::tempdir().unwrap();
        let first = Core::new(Db::open(folder.path()).unwrap()).await.unwrap();
        let id = first.server_id().to_owned();
        assert!(id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{id}");
        let fingerprint = first.fingerprint();
        let parts: Vec<&str> = fingerprint.split('-').collect();
        assert!(
            parts.len() == 3 && parts.iter().all(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_hexdigit())),
            "{fingerprint}"
        );
        drop(first);
        let again = Core::new(Db::open(folder.path()).unwrap()).await.unwrap();
        assert_eq!((again.server_id(), again.fingerprint()), (id.as_str(), fingerprint));
    }
}
