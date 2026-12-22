// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules ask about the server itself: its libraries, its people, and what and where it is. The server gives the
//! answers with [`crate::Modules::set_server`]; this crate checks who may have them.

use crate::{Inner, host::Call, plays::Play, transcode::ChannelKind};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use witty_api::{
    Problem,
    host::{
        ActivityPut, Allowed, AllowedRequest, Library, PlayStartKind, RatingValue, RatingsAllowed,
        RatingsAllowedRequest, ServerInfo, StatsAccess, StatsCatalog, StatsDrives, StatsHistory, StatsNow, StatsReport,
        TaskPatchState, User,
    },
    module::Person,
};

/// An answer of the server, once it has it.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, Problem>> + Send + 'a>>;

/// What the Tasks page's cancel button does for a module's task.
pub type Cancel = Arc<dyn Fn() + Send + Sync>;

/// Where a library is on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryFolders {
    /// Its number.
    pub id: i64,
    /// What it holds, in the word modules know: `movies`, `discs` and so on.
    pub kind: String,
    /// Its folders.
    pub folders: Vec<String>,
}

/// The server, as the Host API asks it for modules. Whether the module may ask is settled before.
pub trait Server: Send + Sync + 'static {
    /// The libraries the person with this account may open; every library when the call acts for nobody.
    fn libraries(&self, person: Option<i64>) -> Answer<'_, Vec<Library>>;

    /// Everyone with an account, without contact details.
    fn users(&self) -> Answer<'_, Vec<User>>;

    /// The server's address, name and version.
    fn info(&self) -> Answer<'_, ServerInfo>;

    /// Someone with an account, as a module is told of them; not there (404) when nobody has it.
    fn person(&self, id: i64) -> Answer<'_, Person>;

    /// Whether a person's limits allow each of some items. One that isn't there isn't allowed.
    fn items_allowed(&self, person: i64, items: Vec<String>) -> Answer<'_, Vec<bool>>;

    /// Whether a person's limits allow each of some ratings.
    fn ratings_allowed(&self, person: i64, ratings: Vec<RatingValue>) -> Answer<'_, Vec<bool>>;

    /// Whether a person's limits allow something of this kind (video or music) that isn't in the library and has no
    /// rating.
    fn unrated_allowed(&self, person: i64, kind: PlayStartKind) -> Answer<'_, bool>;

    /// Whether a person's limits allow this kind of channel.
    fn channel_allowed(&self, person: i64, channel: ChannelKind) -> Answer<'_, bool>;

    /// Refused (WM4012) when a person's screen time is up, or that can't be told. Nothing is counted.
    fn time_left(&self, person: i64) -> Answer<'_, ()>;

    /// The folders of every library.
    fn library_folders(&self) -> Answer<'_, Vec<LibraryFolders>>;

    /// Starts playing something of a kind for a person, counted against their screen time until it's dropped. Refused
    /// when their time is up (WM4012), that kind is off for them (WM4013) or they aren't signed in anywhere (WM4014).
    fn play(&self, person: i64, kind: PlayStartKind) -> Answer<'_, Arc<dyn Play>>;

    /// What a person may see of the statistics.
    fn stats_access(&self, person: i64) -> Answer<'_, StatsAccess>;

    /// What there is to show, of the whole machine when `full`; whose it is gets filled in here.
    fn stats_catalog(&self, full: bool) -> Answer<'_, StatsCatalog>;

    /// One reading of these sections, or of all when none is named; of the whole machine when `full`.
    fn stats_now(&self, full: bool, sections: Vec<String>) -> Answer<'_, StatsNow>;

    /// Past readings of these series, or of all when none is named.
    fn stats_history(&self, range: String, series: Vec<String>) -> Answer<'_, StatsHistory>;

    /// What each disk says about itself.
    fn stats_drives(&self) -> Answer<'_, StatsDrives>;

    /// The libraries this person may open, and the server's upkeep when `full`.
    fn stats_report(&self, person: i64, full: bool) -> Answer<'_, StatsReport>;

    /// How many play something now.
    fn playing(&self) -> usize;

    /// Shows what a module is doing on the Tasks page, by a key of the module's own, or takes it away. It must not
    /// wait.
    fn activity(&self, module: &str, key: &str, now: Option<ActivityPut>);

    /// What a module was doing broke off, as its process crashed: it goes from what is being done, and is kept as
    /// failed, with why. It must not wait.
    fn activity_failed(&self, module: &str, key: &str, why: &str);

    /// Shows a task of a module's on the Tasks page, or what changed of it; with `cancel`, someone may stop it. It
    /// must not wait.
    fn task(&self, module: &str, id: &str, now: ActivityPut, cancel: Option<Cancel>) {
        let _ = cancel;
        self.activity(module, &format!("task/{id}"), Some(now));
    }

    /// A module's task ended: done, failed or cancelled, with the line that says how. It must not wait.
    fn task_ended(&self, module: &str, id: &str, how: TaskPatchState, result: Option<String>) {
        let _ = (how, result);
        self.activity(module, &format!("task/{id}"), None);
    }
}

/// The account of a person, by the id modules know them by. An id that isn't an account's number is nobody's.
pub fn account(person: &str) -> Result<i64, Problem> {
    let number = person.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == person);
    number.ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", "there is no such person"))
}

/// How long a call waits for a server that is still starting: modules start before the server is all there.
const STARTING: Duration = Duration::from_secs(10);

impl Inner {
    /// `itemsAllowed`.
    pub(crate) async fn items_allowed(&self, c: &Call, b: AllowedRequest) -> Result<Allowed, Problem> {
        if b.items.len() > 500 {
            return Err(Problem::mismatch("items has more than 500 ids"));
        }
        let person = self.acting_for(c, &b.person).await?;
        Ok(Allowed { allowed: self.server().await?.items_allowed(account(&person.id)?, b.items).await? })
    }

    /// `ratingsAllowed`.
    pub(crate) async fn ratings_allowed(&self, c: &Call, b: RatingsAllowedRequest) -> Result<RatingsAllowed, Problem> {
        if !(1..=200).contains(&b.ratings.len()) {
            return Err(Problem::mismatch("ratings has 1 to 200 ratings"));
        }
        if b.ratings.iter().any(|r| r.system.chars().count() > 32 || r.value.chars().count() > 32) {
            return Err(Problem::mismatch("a rating's system and value are at most 32 characters"));
        }
        let person = self.acting_for(c, &b.person).await?;
        let allowed = self.server().await?.ratings_allowed(account(&person.id)?, b.ratings).await?;
        Ok(RatingsAllowed { allowed })
    }

    /// The server, once it's given.
    pub(crate) async fn server(&self) -> Result<Arc<dyn Server>, Problem> {
        match tokio::time::timeout(STARTING, self.server.wait()).await {
            Ok(s) => Ok(s.clone()),
            Err(_) => Err(Problem::new(503, "WM5004", "The server is starting", "it can't answer this yet")
                .fix("Ask again in a little while.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::account;

    #[test]
    fn a_person_is_known_by_one_id_only() {
        assert_eq!(account("12").ok(), Some(12));
        for nobody in ["", "0", "-1", "+1", "01", " 1", "1.0", "ada", "99999999999999999999"] {
            assert!(account(nobody).is_err_and(|p| p.status == 404), "{nobody:?}");
        }
    }
}
