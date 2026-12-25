// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the screens read from the server's areas.
//!
//! The server answers each question the way its own JSON route would, from the same service, so a page and the API can
//! never disagree. The answer comes back as the contract's JSON, which the screens read into the contract's own types.

use serde_json::Value;
use wms_core::Viewer;
use wms_screens::BoxFuture;

/// One thing the screens ask the server for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    /// The server's settings.
    Settings,
    /// Backups: the files, the schedule, the job that is running and a restore that is waiting.
    Backup,
    /// How the log is kept, and its files.
    LogSettings,
    /// Lines of the log at this level or worse, newest last.
    LogLines {
        /// `debug`, `info`, `warn` or `error`.
        level: String,
        /// Only one session's: a game, a watch party, a private connection and so on. The files are looked in too.
        session: Option<String>,
        /// Only the sessions of one kind of work, from the log settings' kinds.
        kind: Option<String>,
        /// The most lines.
        limit: i32,
    },
    /// Crash reports.
    Crashes,
    /// What the bundle for a bug report would hold.
    LogBundle {
        /// How many days back.
        days: i32,
        /// Whether names, paths and addresses are hidden.
        sanitize: bool,
    },
    /// The server's facts and the room on its drives.
    LogSummary,
    /// What the server runs on.
    System,
    /// What the server is doing now: processor, memory and its own use.
    MetricsNow,
    /// One title's details, as the metadata editor has them.
    Title(i64),
    /// Updates.
    Update,
    /// The modules made for an older version of the server.
    AfterUpdate,
    /// Where the server keeps its data.
    DataLocation,
    /// What the server is doing by itself, and did lately.
    Tasks,
    /// Finished tasks, the newest first, before this one when there is one.
    TaskHistory(Option<String>),
    /// The regular jobs of the modules that are on.
    ModuleJobs,
    /// The box modules run in: which parts of it there are, and which were let go.
    ModuleBox,
    /// Remote access.
    Remote,
    /// How safe signing in is: weak passwords, who is locked out and the like.
    Security,
    /// Private connections: the settings.
    P2pSettings,
    /// Private connections: the devices.
    P2pDevices,
    /// Private connections: how they stand now.
    P2pStatus,
    /// Private connections: who tried to connect lately.
    P2pAttempts,
    /// The mail server and the channels notifications go out on.
    NotificationChannels,
    /// The hub in the house that is called when playing starts and stops.
    HomeAutomation,
    /// Which kinds of notification this administrator gets.
    NotificationChoices,
    /// This administrator's own notifications.
    Notifications,
    /// The accounts this person looks after, and their own. An administrator's are everyone's.
    Accounts,
    /// The person asking.
    Me,
    /// What this person chose about watching and playing.
    Preferences,
    /// The devices this person is signed in on. An administrator's are everyone's.
    Sessions,
    /// Whether this person signs in with a code as well, and how many recovery codes are left.
    TwoFactor,
    /// What an account is limited to, by its id.
    Limits(String),
    /// The content filters of a Kids or Guest profile, by its id.
    ContentFilters(String),
    /// The modules' own parental switches of an account, by its id.
    ModuleSwitches(String),
    /// The same as a new Kids profile starts with them, for whoever may add one.
    NewModuleSwitches,
    /// An account's screen time today, by its id.
    ScreenTime(String),
    /// The extra time an account asked for today, by its id.
    TimeAsked(String),
    /// The titles an account asked for lately, by its id, with what each may mean.
    TitlesAsked(String),
    /// The titles this person asked for lately, and what came of it.
    MyTitlesAsked,
    /// How many titles an account's age limit hides because their rating isn't known. Administrators only.
    HiddenByRating(String),
    /// What a profile watched and was refused in the last two weeks, by its id.
    Activity(String),
    /// The genres of every library this person may see.
    Genres,
    /// The collections this person may see.
    Collections,
    /// The titles with these ids that this person may see.
    Titles(Vec<String>),
    /// The titles with these words in their names.
    Find(String),
    /// The libraries this person may see.
    Libraries,
    /// Whether private connections are on.
    P2pInfo,
    /// The custom metadata agents.
    Agents,
    /// The Legal page: its sections and the privacy list.
    Legal,
    /// The words of this server's owner, at the top of the Legal page.
    OwnerNotice,
    /// The short legal notices shown beside content.
    Notices,
    /// The looks there are, and what was chosen and is required.
    Looks,
    /// What an administrator requires of looks and themes.
    LookPolicy,
    /// The themes this person can choose.
    Themes,
    /// This person's own colours over the theme.
    MyColours,
}

/// Why a question wasn't answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// This server runs without that area. The words say so, for the person.
    Unavailable(String),
    /// The limits kept for the profile it is about can't be read, and have to be started anew.
    LimitsUnread(String),
    /// The area failed. The words say what, for the person.
    Failed(String),
}

impl Fault {
    /// The words to show.
    pub fn words(&self) -> &str {
        match self {
            Fault::Unavailable(words) | Fault::LimitsUnread(words) | Fault::Failed(words) => words,
        }
    }
}

/// Answers the screens' questions for an administrator.
pub trait Backend: Send + Sync {
    /// The answer, as the contract's JSON for it.
    fn read<'a>(&'a self, viewer: &'a Viewer, what: Read) -> BoxFuture<'a, Result<Value, Fault>>;
}

/// An answer read into the contract's type.
pub(crate) async fn get<T: serde::de::DeserializeOwned>(
    backend: &dyn Backend,
    viewer: &Viewer,
    what: Read,
) -> Result<T, Fault> {
    let value = backend.read(viewer, what).await?;
    serde_json::from_value(value).map_err(|e| Fault::Failed(format!("The server's answer couldn't be read: {e}.")))
}
