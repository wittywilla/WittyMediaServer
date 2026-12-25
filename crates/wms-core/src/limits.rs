// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Account, Core, Error, Happened, Role, TimeRules, Viewer, accounts, events::Change};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

/// What an account may see and do. What's `None` or empty isn't limited.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// By age rating, for every kind of title that has no limit of its own in `kinds`.
    pub ages: Option<AgeLimit>,
    /// By age rating, for one kind of title in place of `ages`. Most songs have no rating, so music often has its own.
    #[serde(default, skip_serializing_if = "KindAges::is_none")]
    pub kinds: KindAges,
    /// Only these libraries. Empty means none.
    pub libraries: Option<BTreeSet<i64>>,
    /// Only titles with one of these genres.
    pub only_genres: Option<Vec<String>>,
    /// No titles with any of these genres.
    #[serde(default)]
    pub blocked_genres: Vec<String>,
    /// No videos with any of these tags.
    #[serde(default)]
    pub blocked_tags: Vec<String>,
    /// Titles always allowed, whatever the other limits say, unless they're also blocked.
    #[serde(default, skip_serializing_if = "Titles::is_empty")]
    pub allowed: Titles,
    /// Titles never allowed.
    #[serde(default, skip_serializing_if = "Titles::is_empty")]
    pub blocked: Titles,
    /// Titles a parent lent for a while, whatever the other limits say, those never allowed among them. Never kept with
    /// the limits: they come from the requests they answer and end by themselves.
    #[serde(skip)]
    pub lent: Titles,
    /// Which channels it may watch. `None` is every channel.
    pub channels: Option<Channels>,
    /// What it may not do.
    #[serde(default)]
    pub off: BTreeSet<Feature>,
    /// Which of the modules' own parental switches are off, as `<module id>.<id>`. One of a module that isn't installed
    /// any more stays, so that installing it again opens nothing. Only [`Core::set_module_switches`] changes them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub modules_off: BTreeSet<String>,
    /// When it may play things, and for how long each day.
    pub time: Option<TimeRules>,
    /// Whether leaving the account on a device takes the parents' PIN, once there is one.
    #[serde(default)]
    pub kept_on_device: bool,
    /// The last day it can be used, as `2026-12-31` on the server's calendar. `None`: it doesn't end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_day: Option<String>,
}

/// An age limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeLimit {
    /// The highest age rating allowed.
    pub age: u8,
    /// Whether titles with no rating are allowed.
    pub unrated: bool,
}

impl AgeLimit {
    /// Whether a title fit for `age` (`None` when it has no rating) is allowed.
    pub fn allows(self, age: Option<u8>) -> bool {
        age.map_or(self.unrated, |age| age <= self.age)
    }
}

/// The age kept for a title whose rating isn't known: more than any limit, so only someone with no age limit at all may
/// see it. A title with no rating has no age instead, and each limit says whether those are allowed.
pub const UNKNOWN_AGE: i64 = 1000;

/// What a rating is for: the kind of title whose age limit it is held to, and the youngest age that may see it. `system`
/// is `us-tv`, `mpaa`, `age`, or a games board such as `pegi`. No age: a rating we don't know, which is never the same
/// as having none.
pub fn rated(system: &str, value: &str) -> (MediaKind, Option<u8>) {
    let of_us = || crate::ratings::age_for(&format!("US:{value}"), None);
    match system.trim().to_ascii_lowercase().as_str() {
        "us-tv" => (MediaKind::Tv, of_us()),
        "mpaa" => (MediaKind::Film, of_us()),
        "age" => (MediaKind::Other, value.trim().trim_end_matches('+').parse().ok().filter(|a| *a <= 21)),
        board if crate::ratings::is_rating_board(board) => (MediaKind::Game, crate::ratings::board_age(board, value)),
        _ => (MediaKind::Other, None),
    }
}

/// The kinds of title an age limit can be set for apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    /// Films, and videos that aren't episodes.
    Film,
    /// Episodes of a show.
    Tv,
    /// Games.
    Game,
    /// Songs, albums, discs and radio.
    Music,
    /// Books and comics.
    Book,
    /// Anything else, such as photos. It has no limit of its own.
    Other,
}

impl MediaKind {
    /// Each kind that can have a limit of its own.
    pub const LIMITED: [MediaKind; 5] =
        [MediaKind::Film, MediaKind::Tv, MediaKind::Game, MediaKind::Music, MediaKind::Book];

    /// The word SQL and JSON use.
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Film => "film",
            MediaKind::Tv => "tv",
            MediaKind::Game => "game",
            MediaKind::Music => "music",
            MediaKind::Book => "book",
            MediaKind::Other => "other",
        }
    }

    /// The kind whose limit applies to a title of this kind, as a library or a module names it. An episode, and an
    /// extra of a show, is `tv`; anything not named here is a film, apart from photos, which follow the plain limit.
    pub fn of(word: &str) -> MediaKind {
        match word {
            "game" => MediaKind::Game,
            "book" | "comic" => MediaKind::Book,
            "artist" | "album" | "track" | "audio" | "cd-image" | "radio" | "music" | "song" => MediaKind::Music,
            "show" | "season" | "episode" | "tv" => MediaKind::Tv,
            "photo" | "other" => MediaKind::Other,
            _ => MediaKind::Film,
        }
    }
}

/// Age limits for one kind of title each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindAges {
    /// Films.
    pub film: Option<AgeLimit>,
    /// Episodes.
    pub tv: Option<AgeLimit>,
    /// Games.
    pub game: Option<AgeLimit>,
    /// Music.
    pub music: Option<AgeLimit>,
    /// Books.
    pub book: Option<AgeLimit>,
}

impl KindAges {
    /// Whether no kind has a limit of its own.
    pub fn is_none(&self) -> bool {
        *self == KindAges::default()
    }

    /// The limit of its own for a kind, if it has one.
    pub fn of(&self, kind: MediaKind) -> Option<AgeLimit> {
        match kind {
            MediaKind::Film => self.film,
            MediaKind::Tv => self.tv,
            MediaKind::Game => self.game,
            MediaKind::Music => self.music,
            MediaKind::Book => self.book,
            MediaKind::Other => None,
        }
    }
}

/// Titles named one by one, by show, or by a collection that lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Titles {
    /// Items.
    #[serde(default)]
    pub items: BTreeSet<i64>,
    /// Shows, with all their episodes.
    #[serde(default)]
    pub shows: BTreeSet<i64>,
    /// Collections. One made from a rule has no list, and names nothing.
    #[serde(default)]
    pub collections: BTreeSet<i64>,
}

impl Titles {
    /// Whether it names nothing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.shows.is_empty() && self.collections.is_empty()
    }

    fn names(&self, title: &Facts<'_>) -> bool {
        title.item.is_some_and(|i| self.items.contains(&i))
            || title.show.is_some_and(|s| self.shows.contains(&s))
            || title.collections.iter().any(|c| self.collections.contains(c))
    }
}

/// The modules that are about channels, and whether those come from tuners: WittyTuner's do, WittyTV's are made from the
/// libraries.
const CHANNEL_MODULES: [(&str, bool); 2] = [("wittytuner", true), ("wittytv", false)];

/// Which channels an account may watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channels {
    /// The server's own channels, made from its libraries.
    pub library: bool,
    /// Channels from tuners and internet TV.
    pub tuner: bool,
}

/// What an account can be kept from doing, apart from what it may see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Feature {
    /// Play games, here or on a game PC. Games aren't listed either.
    Games,
    /// Record live TV.
    Recordings,
    /// Keep a copy of a file.
    Downloads,
    /// Make share links.
    Sharing,
    /// See comments, and write them.
    Comments,
    /// Start and join watch parties.
    WatchParties,
    /// Play on and steer other devices. Others may still play on this account's devices.
    RemoteControl,
    /// Use the server away from home.
    Away,
    /// Change its own name and picture.
    EditProfile,
    /// Rearrange pages for itself.
    EditLayout,
    /// See what it watched, and its year in review, and clear them. Whoever looks after it still sees the record.
    Activity,
    /// See where photos and videos were taken. About privacy rather than age, so having it off doesn't make a profile a
    /// limited one.
    SeePlaces,
}

impl Feature {
    /// Its word, as the contract says it.
    pub fn word(self) -> &'static str {
        match self {
            Feature::Games => "games",
            Feature::Recordings => "recordings",
            Feature::Downloads => "downloads",
            Feature::Sharing => "sharing",
            Feature::Comments => "comments",
            Feature::WatchParties => "watchParties",
            Feature::RemoteControl => "remoteControl",
            Feature::Away => "away",
            Feature::EditProfile => "editProfile",
            Feature::EditLayout => "editLayout",
            Feature::Activity => "activity",
            Feature::SeePlaces => "seePlaces",
        }
    }

    /// Every feature, in the order settings show them.
    pub const ALL: [Feature; 12] = [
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

    /// The features that came after limits were first kept. What was kept without a word on one of these says nothing
    /// of it, so it holds as a new account of that kind starts.
    const LATER: [Feature; 1] = [Feature::SeePlaces];

    /// What someone is told when it's off for them.
    pub fn refusal(self) -> &'static str {
        match self {
            Feature::Games => "Games are turned off for this profile.",
            Feature::Recordings => "Recording is turned off for this profile.",
            Feature::Downloads => "Downloads are turned off for this profile.",
            Feature::Sharing => "Share links are turned off for this profile.",
            Feature::Comments => "Comments are turned off for this profile.",
            Feature::WatchParties => "Watch parties are turned off for this profile.",
            Feature::RemoteControl => "Playing on other devices is turned off for this profile.",
            Feature::Away => "This profile can only be used at home.",
            Feature::EditProfile => "Only whoever looks after this profile can change its name and picture.",
            Feature::EditLayout => "Rearranging pages is turned off for this profile.",
            Feature::Activity => "Watch history is turned off for this profile.",
            Feature::SeePlaces => "Where photos were taken is hidden from this profile.",
        }
    }
}

/// The most module switches that can be off for one account.
pub const MAX_MODULE_SWITCHES: usize = 500;

/// The word beside kept limits that names the later features ([`Feature::LATER`]) they were decided with.
const DECIDED: &str = "decided";

/// Whether this is the name of a module's own parental switch: `<module id>.<id>`, each as a manifest may write it.
pub fn is_module_switch(name: &str) -> bool {
    let word = |w: &str, least: usize, dashes: bool| {
        (least..=64).contains(&w.len())
            && w.starts_with(|c: char| c.is_ascii_lowercase())
            && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || (dashes && b == b'-'))
    };
    name.split_once('.').is_some_and(|(module, id)| word(module, 2, false) && word(id, 1, true))
}

/// What limits look at in a title.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    /// The item, unless this is a show.
    pub item: Option<i64>,
    /// The show it's in, or the show itself.
    pub show: Option<i64>,
    /// The library it's in.
    pub library: i64,
    /// Which kind's age limit applies. A game is what a module calls one, and everything in a games library.
    pub kind: MediaKind,
    /// The age it's fit for, when it has a rating. An episode with none takes its show's.
    pub age: Option<u8>,
    /// Its genres, and an episode's show's too.
    pub genres: &'a [&'a str],
    /// Its tags.
    pub tags: &'a [&'a str],
    /// The collections that list it, or its show.
    pub collections: &'a [i64],
}

/// Where a list's SQL finds what limits look at, as SQL expressions over its own tables.
#[derive(Debug, Clone, Copy)]
pub struct Columns<'a> {
    /// The item's id, or `NULL` in a list of shows.
    pub item: &'a str,
    /// The show's id, or `NULL`.
    pub show: &'a str,
    /// The library's id.
    pub library: &'a str,
    /// The kind, as [`MediaKind::as_str`] writes it. `game` is for what a module calls a game and for everything in a
    /// games library, whatever kind the item is kept as: the games switch and the games age limit go by this.
    pub kind: &'a str,
    /// The age it's fit for, or `NULL`.
    pub age: &'a str,
    /// The genres, an episode's show's too, joined by `|`. `NULL` or empty for none.
    pub genres: &'a str,
    /// The tags, joined by `|`. `NULL` or empty for none.
    pub tags: &'a str,
    /// A condition that holds when it, or its show, is in one of the collections `{ids}` stands for.
    pub in_collections: &'a str,
}

/// An SQL condition, and the text its `?`s stand for, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    /// The condition. `1=1` when nothing is limited.
    pub sql: String,
    /// The values for its `?`s.
    pub args: Vec<String>,
}

impl Limits {
    /// What an account starts with. A child's is safe before anyone has looked at it: films, shows, games and books
    /// for 7 and under with nothing unrated, music without explicit songs, the server's own channels only, home only,
    /// nothing that records, keeps a copy, shares, comments or plays elsewhere, two hours on a school day and three at
    /// the weekend between 7:00 and bedtime, and the parents' PIN to leave it.
    pub fn of_role(role: Role) -> Limits {
        let ages = |age, unrated| Some(AgeLimit { age, unrated });
        match role {
            Role::Admin | Role::Adult => Limits::default(),
            Role::Kids => Limits {
                ages: ages(7, false),
                kinds: KindAges { music: ages(16, true), ..KindAges::default() },
                channels: Some(Channels { library: true, tuner: false }),
                off: BTreeSet::from([
                    Feature::Recordings,
                    Feature::Downloads,
                    Feature::Sharing,
                    Feature::Comments,
                    Feature::WatchParties,
                    Feature::RemoteControl,
                    Feature::Away,
                    Feature::EditProfile,
                    Feature::SeePlaces,
                ]),
                time: Some(TimeRules::for_kids()),
                kept_on_device: true,
                ..Limits::default()
            },
            Role::Guest => Limits {
                ages: ages(13, false),
                channels: Some(Channels { library: false, tuner: false }),
                off: BTreeSet::from([Feature::EditProfile, Feature::SeePlaces]),
                ..Limits::default()
            },
        }
    }

    /// Reads what's kept for an account. What can't be read is an error, never "no limits".
    pub(crate) fn kept(role: Role, kept: Option<&str>) -> Result<Limits, serde_json::Error> {
        match kept {
            // Whatever the table says, nobody can keep an administrator out.
            _ if role == Role::Admin => Ok(Limits::default()),
            None => Ok(Limits::of_role(role)),
            Some(json) => {
                let mut value: serde_json::Value = serde_json::from_str(json)?;
                let decided = value.as_object_mut().and_then(|o| o.remove(DECIDED));
                let mut limits: Limits = serde_json::from_value(value)?;
                let knew = |f: Feature| {
                    let words = decided.as_ref().and_then(serde_json::Value::as_array);
                    words.is_some_and(|all| all.iter().any(|w| w.as_str() == Some(f.word())))
                };
                let starts = Limits::of_role(role);
                limits.off.extend(Feature::LATER.into_iter().filter(|f| !knew(*f) && !starts.can(*f)));
                Ok(limits)
            }
        }
    }

    /// As it is kept for an account: with the later features it was decided on with.
    pub(crate) fn to_keep(&self) -> Result<String, serde_json::Error> {
        let mut value = serde_json::to_value(self)?;
        if let Some(all) = value.as_object_mut() {
            all.insert(DECIDED.into(), Feature::LATER.map(Feature::word).to_vec().into());
        }
        serde_json::to_string(&value)
    }

    /// Whether there's no limit at all. Someone with limits can't set limits for others: an account they made with
    /// none would be a way around their own. Not seeing where photos were taken is no limit of this sort: whoever has
    /// it off can't turn it on for someone else ([`Core::set_limits`]).
    pub fn is_none(&self) -> bool {
        let mut rest = self.clone();
        rest.off.remove(&Feature::SeePlaces);
        rest.lent = Titles::default();
        rest == Limits::default()
    }

    /// Whether any title may be kept from it, by its age, its library, its name or what it is about.
    pub fn keeps_titles(&self) -> bool {
        let only = Limits {
            ages: self.ages,
            kinds: self.kinds,
            libraries: self.libraries.clone(),
            only_genres: self.only_genres.clone(),
            blocked_genres: self.blocked_genres.clone(),
            blocked_tags: self.blocked_tags.clone(),
            blocked: self.blocked.clone(),
            ..Limits::default()
        };
        !only.is_none()
    }

    /// The same limits without what is lent for a while: for what outlasts it, such as a copy kept on a device.
    #[must_use]
    pub fn without_lent(&self) -> Limits {
        Limits { lent: Titles::default(), ..self.clone() }
    }

    /// Whether the account's last day is over. One that can't be read is over: nobody is let in by a mistake in it.
    pub fn ended(&self) -> bool {
        self.ended_on(jiff::ZonedDateTime::now().date())
    }

    fn ended_on(&self, today: jiff::civil::Date) -> bool {
        self.last_day.as_deref().is_some_and(|d| d.parse::<jiff::civil::Date>().map_or(true, |last| last < today))
    }

    /// Whether it may do something.
    pub fn can(&self, feature: Feature) -> bool {
        !self.off.contains(&feature)
    }

    /// Whether it may watch the server's own channels (`tuner` false) or those from tuners.
    pub fn allows_channels(&self, tuner: bool) -> bool {
        self.channels.is_none_or(|c| if tuner { c.tuner } else { c.library })
    }

    /// The one rule for whether this person is kept from a module: something the module is about (its categories, and
    /// `games` when it scans games) is a feature that is off for them, or it lists or plays channels that are.
    /// Everything else asks this: the pages and menus, the addresses of its views, its routes, and what is told of its
    /// items.
    pub fn keeps_from(&self, module: &str, about: &[String]) -> bool {
        Feature::ALL.into_iter().any(|f| !self.can(f) && about.iter().any(|a| a == f.word()))
            || CHANNEL_MODULES.iter().any(|(m, tuner)| *m == module && !self.allows_channels(*tuner))
    }

    /// Whether [`Limits::keeps_from`] could keep them from any module at all.
    pub fn keeps_from_some(&self) -> bool {
        !Feature::ALL.into_iter().all(|f| self.can(f)) || !self.allows_channels(true) || !self.allows_channels(false)
    }

    /// Whether a library may be opened.
    pub fn allows_library(&self, library: i64) -> bool {
        self.libraries.as_ref().is_none_or(|only| only.contains(&library))
    }

    /// The age limit for a kind of title.
    pub fn ages_for(&self, kind: MediaKind) -> Option<AgeLimit> {
        self.kinds.of(kind).or(self.ages)
    }

    /// Whether this is a limited profile, as modules are told it: it has an age limit, for everything or for a kind, or
    /// something turned off: a feature, a module's own switch, or a kind of channel.
    pub fn is_limited(&self) -> bool {
        self.ages.is_some()
            || self.kinds != KindAges::default()
            || self.off.iter().any(|f| *f != Feature::SeePlaces)
            || !self.modules_off.is_empty()
            || !self.allows_channels(false)
            || !self.allows_channels(true)
    }

    /// Whether something with this rating is allowed, by age alone. `system` is `us-tv`, `mpaa`, `age`, or a games
    /// board such as `pegi`. A rating we don't know, or none, is allowed only to a profile that isn't limited at all,
    /// whatever its limits say of unrated titles: nobody can tell which of its limits it falls under. Here every limit
    /// counts, also one on libraries, genres, tags, titles or time, which [`Limits::is_limited`] doesn't.
    pub fn allows_rating(&self, system: &str, value: &str) -> bool {
        let (kind, age) = rated(system, value);
        match age {
            Some(age) => self.ages_for(kind).is_none_or(|limit| limit.allows(Some(age))),
            None => self.is_none(),
        }
    }

    /// Whether a title may be seen. Lists do the same with [`Limits::clause`], and a test holds them to it.
    pub fn allows(&self, title: &Facts<'_>) -> bool {
        if title.kind == MediaKind::Game && !self.can(Feature::Games) {
            return false;
        }
        if self.lent.names(title) {
            return true;
        }
        if self.blocked.names(title) {
            return false;
        }
        if self.allowed.names(title) {
            return true;
        }
        let named =
            |list: &[String], of: &[&str]| list.iter().any(|w| of.iter().any(|t| t.to_lowercase() == w.to_lowercase()));
        self.ages_for(title.kind).is_none_or(|limit| limit.allows(title.age))
            && self.allows_library(title.library)
            && self.only_genres.as_deref().is_none_or(|only| named(only, title.genres))
            && !named(&self.blocked_genres, title.genres)
            && !named(&self.blocked_tags, title.tags)
    }

    /// Whether something that isn't in a library may be seen: a card a module's data source gives. It has no id to
    /// name and no library, so it's held to what it says of itself: its kind (games need the games switch), its genres,
    /// and the age its rating is for. A module that says nothing of a rating is unrated.
    pub fn allows_outside(&self, kind: MediaKind, age: Option<u8>, genres: &[&str]) -> bool {
        if kind == MediaKind::Game && !self.can(Feature::Games) {
            return false;
        }
        let named = |list: &[String]| list.iter().any(|w| genres.iter().any(|g| g.to_lowercase() == w.to_lowercase()));
        self.ages_for(kind).is_none_or(|limit| limit.allows(age))
            && self.only_genres.as_deref().is_none_or(named)
            && !named(&self.blocked_genres)
    }

    /// The same as [`Limits::allows`], as an SQL condition for a list.
    pub fn clause(&self, at: &Columns<'_>) -> Clause {
        let mut args = Vec::new();
        let ids = |set: &BTreeSet<i64>| set.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let names = |titles: &Titles| {
            let mut any = Vec::new();
            if !titles.items.is_empty() {
                any.push(format!("IFNULL({}, 0) IN ({})", at.item, ids(&titles.items)));
            }
            if !titles.shows.is_empty() {
                any.push(format!("IFNULL({}, 0) IN ({})", at.show, ids(&titles.shows)));
            }
            if !titles.collections.is_empty() {
                any.push(format!("({})", at.in_collections.replace("{ids}", &ids(&titles.collections))));
            }
            any
        };
        let mut never = names(&self.blocked);
        if !self.can(Feature::Games) {
            never.push(format!("{} = 'game'", at.kind));
        }
        let always = names(&self.allowed);

        let mut cond = Vec::new();
        if let Some(age) = self.age_sql(at) {
            cond.push(age);
        }
        if let Some(only) = &self.libraries {
            cond.push(if only.is_empty() { "0".to_owned() } else { format!("{} IN ({})", at.library, ids(only)) });
        }
        // `|a|b|` LIKE `%|b|%`. A `%`, `_` or `\` in a word is matched as itself.
        let mut like = |of: &str, word: &str, not: bool| {
            let word = word.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            args.push(format!("%|{word}|%"));
            let not = if not { "NOT " } else { "" };
            format!("('|' || IFNULL({of}, '') || '|') {not}LIKE ? ESCAPE '\\'")
        };
        for genre in &self.blocked_genres {
            cond.push(like(at.genres, genre, true));
        }
        if let Some(only) = &self.only_genres {
            let any: Vec<_> = only.iter().map(|g| like(at.genres, g, false)).collect();
            cond.push(if any.is_empty() { "0".to_owned() } else { format!("({})", any.join(" OR ")) });
        }
        for tag in &self.blocked_tags {
            cond.push(like(at.tags, tag, true));
        }

        let mut sql = if cond.is_empty() { "1=1".to_owned() } else { cond.join(" AND ") };
        if !always.is_empty() {
            sql = format!("({} OR ({sql}))", always.join(" OR "));
        }
        if !never.is_empty() {
            sql = format!("(NOT ({}) AND {sql})", never.join(" OR "));
        }
        let lent = names(&self.lent);
        if !lent.is_empty() {
            let games = if self.can(Feature::Games) { String::new() } else { format!(" AND {} <> 'game'", at.kind) };
            sql = format!("((({}){games}) OR {sql})", lent.join(" OR "));
        }
        Clause { sql, args }
    }

    /// The age limits as SQL, by kind. `None` when there are none. A kind without a limit still leaves out what has a
    /// rating nobody knows: what it is for isn't known either.
    fn age_sql(&self, at: &Columns<'_>) -> Option<String> {
        let one = |limit: Option<AgeLimit>| match limit {
            None => format!("IFNULL({} < {UNKNOWN_AGE}, 1)", at.age),
            Some(l) if l.unrated => format!("IFNULL({} <= {}, 1)", at.age, l.age),
            Some(l) => format!("IFNULL({} <= {}, 0)", at.age, l.age),
        };
        if self.kinds.is_none() {
            return self.ages.map(|l| one(Some(l)));
        }
        let mut sql = format!("CASE {}", at.kind);
        for kind in MediaKind::LIMITED {
            sql += &format!(" WHEN '{}' THEN {}", kind.as_str(), one(self.ages_for(kind)));
        }
        sql += &format!(" ELSE {} END", one(self.ages));
        Some(sql)
    }
}

/// The limits kept for an account, as they hold now. In a child's profile every switch of a module's that nobody has
/// decided on yet is off, whenever it came.
pub(crate) fn now(c: &Connection, account: i64, role: Role, kept: Option<&str>) -> Result<Limits, Error> {
    let mut limits = Limits::kept(role, kept).map_err(|e| Error::Kept(e.to_string()))?;
    if role == Role::Kids {
        let sql = "SELECT switch FROM module_switches_known
                   WHERE switch NOT IN (SELECT switch FROM module_switches_seen WHERE account_id = ?1)";
        let mut undecided = c.prepare_cached(sql)?;
        for switch in undecided.query_map([account], |r| r.get(0))? {
            limits.modules_off.insert(switch?);
        }
    }
    if role != Role::Admin {
        limits.lent = crate::title_asked::lent(c, account, crate::now())?;
    }
    Ok(limits)
}

/// Notes the parental switches a module declares, `<module id>.<id>`: before the module starts, so that none of them is
/// on in a child's profile for a moment.
pub async fn know_module_switches(db: &wms_db::Db, switches: Vec<String>) -> Result<(), Error> {
    if switches.is_empty() {
        return Ok(());
    }
    db.area(crate::activity_area()).await?;
    db.write(move |tx| {
        let mut note =
            tx.prepare_cached("INSERT INTO module_switches_known (switch) VALUES (?1) ON CONFLICT DO NOTHING")?;
        for name in switches.iter().filter(|s| is_module_switch(s)) {
            note.execute([name])?;
        }
        Ok(())
    })
    .await
}

/// An account's limits, without libraries that are gone.
pub(crate) fn read(c: &Connection, account: &Account) -> Result<Limits, Error> {
    let sql = "SELECT limits FROM accounts WHERE id = ?1";
    let kept: Option<String> = c.query_row(sql, [account.id], |r| r.get(0)).optional()?.ok_or(Error::NotFound)?;
    let mut limits = now(c, account.id, account.role, kept.as_deref()).map_err(|e| match e {
        Error::Kept(why) => Error::LimitsUnread(why),
        other => other,
    })?;
    if let Some(libraries) = &mut limits.libraries {
        let there: BTreeSet<i64> =
            c.prepare_cached("SELECT id FROM libraries")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        libraries.retain(|id| there.contains(id));
    }
    Ok(limits)
}

impl Core {
    /// The limits of an account this person looks after, or their own.
    pub async fn limits(&self, viewer: &Viewer, account: i64) -> Result<Limits, Error> {
        let viewer = viewer.clone();
        let find = self.inner.db.read(move |c| {
            let account = if account == viewer.account.id {
                viewer.account
            } else {
                accounts::looked_after(c, &viewer, account)?
            };
            read(c, &account)
        });
        find.await
    }

    /// Sets the limits of an account this person looks after. It applies to the account's next request. The modules' own
    /// switches stay as they are, whatever `limits` says of them: leaving them out must never turn one on.
    pub async fn set_limits(&self, viewer: &Viewer, account: i64, mut limits: Limits) -> Result<Limits, Error> {
        let viewer = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            let account = limitable(tx, &viewer, account)?;
            limits.modules_off = read(tx, &account)?.modules_off;
            if !viewer.limits.can(Feature::SeePlaces) {
                limits.off.insert(Feature::SeePlaces);
            }
            if let Some(time) = &limits.time {
                time.check("/time")?;
            }
            if let Some(day) = &limits.last_day
                && !(day.len() == 10 && day.parse::<jiff::civil::Date>().is_ok())
            {
                return Err(Error::invalid("/lastDay", "Write the day as 2026-12-31."));
            }
            for (i, library) in limits.libraries.iter().flatten().enumerate() {
                let sql = "SELECT EXISTS (SELECT 1 FROM libraries WHERE id = ?1)";
                if !tx.query_row(sql, [library], |r| r.get::<_, bool>(0))? {
                    return Err(Error::invalid(format!("/libraryIds/{i}"), "There's no such library."));
                }
            }
            keep(tx, &account, &limits)?;
            read(tx, &account)
        });
        let limits = write.await?;
        tracing::info!(account, "an account's limits were changed");
        self.limits_changed(account);
        Ok(limits)
    }

    /// Gives an account whose kept limits can't be read a new, strict set, for whoever looks after it to change from
    /// there: what a new one of its kind starts with, or a Guest for an adult, which starts with none. The modules'
    /// switches in `switches`, and every one that was decided on before, are off. Limits that can be read are left alone.
    pub async fn start_limits_anew(
        &self,
        viewer: &Viewer,
        account: i64,
        switches: Vec<String>,
    ) -> Result<Limits, Error> {
        let viewer = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            let account = limitable(tx, &viewer, account)?;
            match read(tx, &account) {
                Err(Error::LimitsUnread(_)) => {}
                Err(e) => return Err(e),
                Ok(_) => return Err(Error::Conflict("These limits can be read, so they can be changed as they are.")),
            }
            let mut limits = Limits::of_role(account.role);
            if limits.is_none() {
                limits = Limits::of_role(Role::Guest);
            }
            limits.modules_off = seen(tx, &account)?;
            limits.modules_off.extend(switches.into_iter().filter(|s| is_module_switch(s)));
            see(tx, &account, &limits.modules_off)?;
            keep(tx, &account, &limits)?;
            read(tx, &account)
        });
        let limits = write.await?;
        tracing::warn!(account, "an account's limits couldn't be read, and were started anew");
        self.limits_changed(account);
        Ok(limits)
    }

    /// The modules' own parental switches of an account this person looks after. Nobody sees their own here.
    pub async fn module_switches(&self, viewer: &Viewer, account: i64) -> Result<ModuleSwitches, Error> {
        let viewer = viewer.clone();
        let find = self.inner.db.read(move |c| {
            let account = limitable(c, &viewer, account)?;
            switches(c, &account)
        });
        find.await
    }

    /// Turns modules' own parental switches off (`true`) or on for an account this person looks after. The ones not named
    /// stay as they are; one named twice is off when either says so. Each one named counts as seen from now on.
    pub async fn set_module_switches(
        &self,
        viewer: &Viewer,
        account: i64,
        change: Vec<(String, bool)>,
    ) -> Result<ModuleSwitches, Error> {
        if let Some(i) = change.iter().position(|(name, _)| !is_module_switch(name)) {
            return Err(Error::invalid(format!("/switches/{i}/id"), "That isn't a module's switch."));
        }
        let viewer = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            let account = limitable(tx, &viewer, account)?;
            let mut limits = read(tx, &account)?;
            for (name, _) in change.iter().filter(|(_, off)| !off) {
                limits.modules_off.remove(name);
            }
            limits.modules_off.extend(change.iter().filter(|(_, off)| *off).map(|(name, _)| name.clone()));
            if limits.modules_off.len() > MAX_MODULE_SWITCHES {
                return Err(Error::invalid("/switches", "That is too many switches for one profile."));
            }
            keep(tx, &account, &limits)?;
            see(tx, &account, change.iter().map(|(name, _)| name))?;
            switches(tx, &account)
        });
        let now = write.await?;
        tracing::info!(account, "an account's module switches were changed");
        self.limits_changed(account);
        Ok(now)
    }

    /// An account's limits changed: its devices, whoever looks after it, and everyone who listens hear it.
    pub(crate) fn limits_changed(&self, account: i64) {
        self.account_changed(account);
        self.tell(Change::Accounts);
        self.happened(Happened::LimitsChanged(account));
    }
}

/// The modules' own parental switches of one account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleSwitches {
    /// The ones that are off, also of modules that aren't installed.
    pub off: BTreeSet<String>,
    /// The ones someone who looks after the account has decided on. Any other is new to them: on, or off for a child.
    pub seen: BTreeSet<String>,
}

fn switches(c: &Connection, account: &Account) -> Result<ModuleSwitches, Error> {
    let off = read(c, account)?.modules_off;
    Ok(ModuleSwitches { off, seen: seen(c, account)? })
}

/// The switches someone has decided on for an account.
fn seen(c: &Connection, account: &Account) -> Result<BTreeSet<String>, Error> {
    let mut find = c.prepare_cached("SELECT switch FROM module_switches_seen WHERE account_id = ?1")?;
    let all = find.query_map([account.id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(all)
}

/// Notes that someone decided on these.
fn see<'a>(c: &Connection, account: &Account, switches: impl IntoIterator<Item = &'a String>) -> Result<(), Error> {
    let mut note = c.prepare_cached(
        "INSERT INTO module_switches_seen (account_id, switch) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
    )?;
    for name in switches {
        note.execute(params![account.id, name])?;
    }
    Ok(())
}

/// An account this person looks after that can have limits.
fn limitable(c: &Connection, viewer: &Viewer, account: i64) -> Result<Account, Error> {
    let account = accounts::looked_after(c, viewer, account)?;
    if account.role == Role::Admin {
        return Err(Error::Conflict("An administrator can't have limits."));
    }
    Ok(account)
}

pub(crate) fn keep(c: &Connection, account: &Account, limits: &Limits) -> Result<(), Error> {
    let json = limits.to_keep().map_err(|e| Error::Kept(e.to_string()))?;
    c.execute("UPDATE accounts SET limits = ?1 WHERE id = ?2", params![json, account.id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rating_alone_is_allowed_by_age() {
        let limited = |age| Limits { ages: Some(AgeLimit { age, unrated: true }), ..Limits::default() };
        let twelve = limited(12);
        for (system, value, want) in [
            ("us-tv", "TV-PG", true),
            ("us-tv", "TV-14", false),
            ("mpaa", "PG", true),
            ("MPAA", "PG-13", false),
            ("age", "12", true),
            ("age", "12+", true),
            ("age", "16", false),
            ("pegi", "7", true),
            ("pegi", "18", false),
            ("mpaa", "Whatever", false),
            ("moon", "PG", false),
        ] {
            assert_eq!(twelve.allows_rating(system, value), want, "{system} {value}");
            assert!(Limits::default().allows_rating(system, value), "no limit: {system} {value}");
        }
        let kinds = KindAges { tv: Some(AgeLimit { age: 17, unrated: false }), ..KindAges::default() };
        let more_tv = Limits { kinds, ..twelve };
        assert!(more_tv.allows_rating("us-tv", "TV-14") && !more_tv.allows_rating("mpaa", "R"), "each kind its own");
    }

    /// A rating nobody knows, or none, is refused for every limited profile, whichever limit it has.
    #[test]
    fn an_unknown_rating_is_refused_for_every_limited_profile() {
        let some = |age| Some(AgeLimit { age, unrated: true });
        let limited = [
            Limits { ages: some(21), ..Limits::default() },
            Limits { kinds: KindAges { film: some(12), ..KindAges::default() }, ..Limits::default() },
            Limits { kinds: KindAges { tv: some(12), ..KindAges::default() }, ..Limits::default() },
            Limits { kinds: KindAges { game: some(12), ..KindAges::default() }, ..Limits::default() },
            Limits { off: [Feature::Games].into(), ..Limits::default() },
            Limits::of_role(Role::Kids),
            Limits::of_role(Role::Guest),
        ];
        let unknown = [
            ("us-tv", ""),
            ("us-tv", "none"),
            ("mpaa", "NR"),
            ("mpaa", "Unrated"),
            ("age", ""),
            ("age", "99"),
            ("age", "-1"),
            ("pegi", "x"),
            ("esrb", "RP"),
            ("moon", "PG"),
            ("", ""),
        ];
        for (system, value) in unknown {
            for l in &limited {
                assert!(l.is_limited() && !l.allows_rating(system, value), "{system:?} {value:?} {l:?}");
            }
            assert!(Limits::default().allows_rating(system, value), "no limits: {system:?} {value:?}");
        }
        assert!(limited[2].allows_rating("mpaa", "R"), "a known rating of a kind without a limit");
    }

    /// Any limit at all refuses a rating nobody knows, also one modules aren't told of; a known one still goes by age.
    #[test]
    fn an_unknown_rating_is_refused_whatever_the_limit_is() {
        for l in [
            Limits { libraries: Some([1].into()), ..Limits::default() },
            Limits { only_genres: Some(vec!["Family".into()]), ..Limits::default() },
            Limits { blocked_genres: vec!["Horror".into()], ..Limits::default() },
            Limits { blocked_tags: vec!["scary".into()], ..Limits::default() },
            Limits { blocked: Titles { items: [4].into(), ..Titles::default() }, ..Limits::default() },
            Limits { time: Some(TimeRules::for_kids()), ..Limits::default() },
            Limits { modules_off: ["wittytv.live-tv".into()].into(), ..Limits::default() },
            Limits { channels: Some(Channels { library: true, tuner: false }), ..Limits::default() },
        ] {
            assert!(!l.allows_rating("moon", "PG") && !l.allows_rating("mpaa", ""), "{l:?}");
            assert!(l.allows_rating("mpaa", "R"), "{l:?}");
        }
    }

    #[test]
    fn a_switch_or_a_channel_that_is_off_makes_a_profile_limited() {
        let channels = |library, tuner| Limits { channels: Some(Channels { library, tuner }), ..Limits::default() };
        assert!(channels(false, true).is_limited() && channels(true, false).is_limited());
        assert!(!channels(true, true).is_limited() && !Limits::default().is_limited());
        let off = Limits { modules_off: ["wittytv.live-tv".into()].into(), ..Limits::default() };
        assert!(off.is_limited() && !off.is_none(), "nor may an adult with it look after a child");
    }

    #[test]
    fn a_profile_is_kept_from_modules_about_what_is_off_for_it() {
        let kept = |l: &Limits| -> Vec<&str> {
            [("fetch", "downloads"), ("play", "games"), ("wittytuner", "tv"), ("wittytv", "tv"), ("shelf", "books")]
                .into_iter()
                .filter(|(id, about)| l.keeps_from(id, &["tools".to_owned(), (*about).to_owned()]))
                .map(|(id, _)| id)
                .collect()
        };
        assert!(kept(&Limits::default()).is_empty() && !Limits::default().keeps_from_some());
        let off = |f: Feature| Limits { off: [f].into(), ..Limits::default() };
        assert_eq!(kept(&off(Feature::Downloads)), ["fetch"]);
        assert_eq!(kept(&off(Feature::Games)), ["play"]);
        let channels = |library, tuner| Limits { channels: Some(Channels { library, tuner }), ..Limits::default() };
        assert_eq!(kept(&channels(true, false)), ["wittytuner"]);
        assert_eq!(kept(&channels(false, true)), ["wittytv"]);
        assert!(channels(false, true).keeps_from_some() && off(Feature::Comments).keeps_from_some());
        assert!(!channels(true, true).keeps_from_some());
    }

    #[test]
    fn a_modules_switch_has_the_form_of_a_manifest() {
        let long = "a".repeat(64);
        for good in ["wittytv.live-tv", "tv.a", "w2.x9-", &format!("{long}.{long}")] {
            assert!(is_module_switch(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "wittytv",
            "wittytv.",
            ".live-tv",
            "w.live",
            "witty-tv.live",
            "Wittytv.live",
            "wittytv.Live",
            "wittytv.-live",
            "wittytv.live.tv",
            "wittytv.live tv",
            " wittytv.live",
            "wittytv.liv\u{e9}",
            &format!("{long}a.b"),
            &format!("tv.{long}a"),
        ] {
            assert!(!is_module_switch(bad), "{bad:?}");
        }
    }

    #[test]
    fn limits_kept_before_there_were_switches_can_be_read() {
        let kept = r#"{"ages":null,"libraries":null,"only_genres":null,"channels":null,"off":["games"],"time":null}"#;
        let limits = Limits::kept(Role::Kids, Some(kept)).expect("limits");
        assert!(limits.modules_off.is_empty() && !limits.can(Feature::Games));
        assert!(Limits::kept(Role::Kids, Some(r#"{"modules_off":"all"}"#)).is_err(), "never nothing off");
    }

    /// An administrator, an adult and a child.
    async fn family() -> (tempfile::TempDir, Core, Viewer, i64, i64) {
        let folder = tempfile::tempdir().expect("folder");
        let core = Core::new(wms_db::Db::open(folder.path()).expect("database")).await.expect("core");
        let address = std::net::IpAddr::from([127, 0, 0, 1]);
        let origin = crate::Origin { address, here: true, home: true, secure: false, proxied: false };
        let (password, code) = ("a long password", Some(core.setup_code()));
        let ada = core.create_first_account("Ada", password.into(), "PC".into(), code, origin).await.expect("set up");
        let ada = core.viewer(&ada.token).await.expect("read").expect("signed in");
        core.finish_first_run("0.10.0").await.expect("set up");
        let sam = core.create_account(&ada, "Sam", Role::Adult, Some(password.into()), None).await.expect("added").id;
        let kim = core.create_account(&ada, "Kim", Role::Kids, None, None).await.expect("added").id;
        (folder, core, ada, sam, kim)
    }

    #[tokio::test]
    async fn switches_stay_off_until_a_parent_turns_them_on() {
        let (_folder, core, ada, _, kim) = family().await;
        let heard = std::sync::Arc::new(std::sync::Mutex::new(0));
        let ears = heard.clone();
        core.listen(move |h| *ears.lock().expect("heard") += usize::from(*h == Happened::LimitsChanged(kim)));
        let (live, dvr) = ("wittytv.live-tv".to_owned(), "wittytv.recordings".to_owned());
        assert_eq!(core.module_switches(&ada, kim).await.expect("read"), ModuleSwitches::default());
        let now = core.set_module_switches(&ada, kim, vec![(live.clone(), true), (dvr.clone(), false)]).await;
        let now = now.expect("set");
        assert_eq!((now.off, now.seen), ([live.clone()].into(), [live.clone(), dvr.clone()].into()));
        // Saving the other limits, with or without a word of the switches, turns none on.
        core.set_limits(&ada, kim, Limits::default()).await.expect("set");
        assert_eq!(core.limits(&ada, kim).await.expect("read").modules_off, [live.clone()].into());
        // One that isn't named stays; one named both ways is off.
        core.set_module_switches(&ada, kim, vec![(dvr.clone(), true), (dvr.clone(), false)]).await.expect("set");
        assert_eq!(core.limits(&ada, kim).await.expect("read").modules_off, [live.clone(), dvr].into());
        assert_eq!(*heard.lock().expect("heard"), 3, "each change is told");

        let wrong = core.set_module_switches(&ada, kim, vec![(live, false), ("no".into(), true)]).await;
        assert!(wrong.is_err());
        let many = (0..=MAX_MODULE_SWITCHES).map(|n| (format!("tv.s{n}"), true)).collect();
        assert!(core.set_module_switches(&ada, kim, many).await.is_err());
        assert_eq!(core.limits(&ada, kim).await.expect("read").modules_off.len(), 2, "all or nothing");
    }

    #[tokio::test]
    async fn only_who_looks_after_a_profile_may_change_its_switches() {
        let (_folder, core, ada, sam, kim) = family().await;
        let off = || vec![("wittytv.live-tv".to_owned(), true)];
        assert!(matches!(core.set_module_switches(&ada, ada.account.id, off()).await, Err(Error::Conflict(_))));
        let viewer = async |id| {
            let (account, limits) = core.account_for_server(id).await.expect("read");
            Viewer { account, limits, ..ada.clone() }
        };
        let child = viewer(kim).await;
        assert!(matches!(core.set_module_switches(&child, kim, off()).await, Err(Error::NotFound)), "its own");
        assert!(matches!(core.module_switches(&child, kim).await, Err(Error::NotFound)));
        let parent = viewer(sam).await;
        core.set_module_switches(&parent, kim, off()).await.expect("a parent may");
        assert!(core.set_module_switches(&parent, sam, off()).await.is_err(), "nor an adult their own");
        // An adult who is kept from something could get around it in a child's account.
        core.set_module_switches(&ada, sam, off()).await.expect("set");
        assert!(matches!(core.module_switches(&viewer(sam).await, kim).await, Err(Error::NotFound)));
    }

    #[tokio::test]
    async fn limits_that_cannot_be_read_are_not_written_over() {
        let (_folder, core, ada, _, kim) = family().await;
        let spoil = core
            .inner
            .db
            .write(move |tx| tx.execute("UPDATE accounts SET limits = '{' WHERE id = ?1", [kim]).map_err(Error::from));
        spoil.await.expect("spoiled");
        assert!(core.module_switches(&ada, kim).await.is_err());
        assert!(core.set_limits(&ada, kim, Limits::default()).await.is_err());
        let on = vec![("wittytv.live-tv".to_owned(), false)];
        assert!(core.set_module_switches(&ada, kim, on).await.is_err());
        assert!(core.account_for_server(kim).await.is_err(), "and nothing is said of them");
    }

    #[tokio::test]
    async fn limits_that_cannot_be_read_can_be_started_anew_and_are_strict() {
        let (_folder, core, ada, sam, kim) = family().await;
        let (live, dvr) = ("wittytv.live-tv".to_owned(), "wittytv.recordings".to_owned());
        let anew = async |who: &Viewer, id| core.start_limits_anew(who, id, vec![dvr.clone()]).await;
        core.set_limits(&ada, kim, Limits::default()).await.expect("set");
        core.set_module_switches(&ada, kim, vec![(live.clone(), false)]).await.expect("set");
        assert!(matches!(anew(&ada, kim).await, Err(Error::Conflict(_))), "limits that can be read stay");
        assert!(core.limits(&ada, kim).await.expect("read").is_none());

        let spoil = core.inner.db.write(move |tx| {
            tx.execute("UPDATE accounts SET limits = '{' WHERE id IN (?1, ?2)", [kim, sam]).map_err(Error::from)
        });
        spoil.await.expect("spoiled");
        assert!(matches!(core.limits(&ada, kim).await, Err(Error::LimitsUnread(_))));
        let (account, limits) = core.account_for_server(ada.account.id).await.expect("read");
        let child = Viewer { account: Account { id: kim, role: Role::Kids, ..account }, limits, ..ada.clone() };
        assert!(anew(&child, kim).await.is_err(), "nobody starts their own");

        let now = anew(&ada, kim).await.expect("anew");
        let off: BTreeSet<String> = [live, dvr.clone()].into();
        assert_eq!(now, Limits { modules_off: off.clone(), ..Limits::of_role(Role::Kids) });
        assert_eq!(
            core.module_switches(&ada, kim).await.expect("read"),
            ModuleSwitches { off: off.clone(), seen: off }
        );
        let adult = anew(&ada, sam).await.expect("anew");
        assert_eq!(adult, Limits { modules_off: [dvr].into(), ..Limits::of_role(Role::Guest) }, "never without limits");
        core.set_limits(&ada, kim, Limits::default()).await.expect("and they can be changed again");
    }

    #[tokio::test]
    async fn a_childs_switches_are_off_until_someone_decides() {
        let (_folder, core, ada, sam, kim) = family().await;
        let (live, dvr, shop) = ("tv.live".to_owned(), "tv.dvr".to_owned(), "tv.shop".to_owned());
        let know = async |names: &[&String]| {
            let names = names.iter().map(|n| (*n).clone()).collect();
            know_module_switches(&core.inner.db, names).await.expect("noted");
        };
        know(&[&live, &dvr]).await;
        // The child was there before the module was, and one that is made after it is the same.
        let lea = core.create_account(&ada, "Lea", Role::Kids, None, None).await.expect("added").id;
        let guest = core.create_account(&ada, "Gus", Role::Guest, None, None).await.expect("added").id;
        for child in [kim, lea] {
            let now = core.module_switches(&ada, child).await.expect("read");
            assert_eq!(now, ModuleSwitches { off: [live.clone(), dvr.clone()].into(), seen: BTreeSet::new() });
            let (_, limits) = core.account_for_server(child).await.expect("read");
            assert_eq!(limits.modules_off, now.off, "what is asked for them goes by it");
            let find = core.inner.db.read(move |c| crate::limits_of(c, child));
            assert_eq!(find.await.expect("read").expect("there").modules_off, now.off);
        }
        for grown in [sam, guest] {
            assert!(core.limits(&ada, grown).await.expect("read").modules_off.is_empty());
        }
        // Decided on, it holds. The one nobody decided on stays off and new, whatever else is saved.
        core.set_module_switches(&ada, kim, vec![(live.clone(), false)]).await.expect("set");
        core.set_limits(&ada, kim, Limits::default()).await.expect("set");
        let now = core.module_switches(&ada, kim).await.expect("read");
        assert_eq!(now, ModuleSwitches { off: [dvr.clone()].into(), seen: [live.clone()].into() });
        // One that comes later is off too.
        know(&[&live, &shop]).await;
        assert_eq!(core.limits(&ada, kim).await.expect("read").modules_off, [dvr.clone(), shop.clone()].into());

        // What was decided on for a grown-up doesn't count once the profile is a child's.
        core.set_module_switches(&ada, sam, vec![(live.clone(), false)]).await.expect("set");
        let turn = core
            .inner
            .db
            .write(move |tx| tx.execute("UPDATE accounts SET role = 'kids' WHERE id = ?1", [sam]).map_err(Error::from));
        turn.await.expect("turned");
        let now = core.module_switches(&ada, sam).await.expect("read");
        assert_eq!(now, ModuleSwitches { off: [live, dvr, shop].into(), seen: BTreeSet::new() });
    }

    const FILM: Facts<'_> = Facts {
        item: Some(10),
        show: None,
        library: 1,
        kind: MediaKind::Film,
        age: Some(7),
        genres: &["Comedy", "Family"],
        tags: &[],
        collections: &[],
    };

    #[test]
    fn a_child_starts_safe() {
        let kids = Limits::of_role(Role::Kids);
        assert!(kids.allows(&FILM));
        assert!(!kids.allows(&Facts { age: Some(8), ..FILM }));
        assert!(!kids.allows(&Facts { age: None, ..FILM }), "a film with no rating");
        assert!(kids.allows(&Facts { age: None, kind: MediaKind::Music, ..FILM }), "a song with no rating");
        assert!(!kids.allows(&Facts { age: Some(17), kind: MediaKind::Music, ..FILM }), "an explicit song");
        assert!(!kids.can(Feature::Away) && kids.can(Feature::Games) && kids.kept_on_device);
        assert!(kids.allows_channels(false) && !kids.allows_channels(true));
        assert!(kids.time.as_ref().is_some_and(|t| t.check("/time").is_ok()));
        let guest = Limits::of_role(Role::Guest);
        assert!(!guest.allows(&Facts { age: Some(16), ..FILM }));
        assert!(!guest.allows_channels(false) && !guest.can(Feature::EditProfile));
        assert!(Limits::of_role(Role::Adult).is_none());
    }

    #[test]
    fn every_limit_has_to_agree() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let only = |l: Limits| l.allows(&FILM);
        assert!(!only(Limits { libraries: Some(BTreeSet::from([2])), ..Limits::default() }));
        assert!(!only(Limits { libraries: Some(BTreeSet::new()), ..Limits::default() }), "no libraries is none");
        assert!(only(Limits { only_genres: Some(words(&["comedy"])), ..Limits::default() }));
        assert!(!only(Limits { only_genres: Some(words(&["Drama"])), ..Limits::default() }));
        let both =
            Limits { only_genres: Some(words(&["Comedy"])), blocked_genres: words(&["FAMILY"]), ..Limits::default() };
        assert!(!only(both), "blocked wins");
    }

    #[test]
    fn titles_named_win_over_the_rest() {
        let strict = Limits { ages: Some(AgeLimit { age: 0, unrated: false }), ..Limits::default() };
        assert!(!strict.allows(&FILM));
        let allowed = Limits { allowed: Titles { items: BTreeSet::from([10]), ..Titles::default() }, ..strict.clone() };
        assert!(allowed.allows(&FILM), "allowed by name, whatever its age");
        let in_both = Limits { blocked: Titles { collections: BTreeSet::from([3]), ..Titles::default() }, ..allowed };
        assert!(!in_both.allows(&Facts { collections: &[3], ..FILM }), "blocked wins over allowed");
        let no_games = Limits { off: BTreeSet::from([Feature::Games]), ..Limits::default() };
        assert!(!no_games.allows(&Facts { kind: MediaKind::Game, ..FILM }));
        let tagged = Limits { blocked_tags: vec!["scary".into()], ..Limits::default() };
        assert!(!tagged.allows(&Facts { tags: &["Scary"], ..FILM }));
    }

    #[test]
    fn a_card_from_a_module_is_held_to_what_it_says_of_itself() {
        let kids = Limits::of_role(Role::Kids);
        assert!(Limits::default().allows_outside(MediaKind::Game, None, &[]), "the owner sees everything");
        assert!(kids.allows_outside(MediaKind::Film, Some(7), &["Family"]));
        assert!(!kids.allows_outside(MediaKind::Film, Some(12), &[]), "too old");
        assert!(!kids.allows_outside(MediaKind::Film, None, &[]), "says nothing of a rating: unrated");
        assert!(kids.allows_outside(MediaKind::Music, None, &[]), "music has its own limit, unrated allowed");
        let no_games = Limits { off: BTreeSet::from([Feature::Games]), ..Limits::default() };
        assert!(!no_games.allows_outside(MediaKind::Game, Some(0), &[]));
        assert!(no_games.allows_outside(MediaKind::Film, Some(0), &[]));
        let genres = Limits {
            only_genres: Some(vec!["comedy".into()]),
            blocked_genres: vec!["Horror".into()],
            ..Limits::default()
        };
        assert!(genres.allows_outside(MediaKind::Tv, None, &["Comedy"]));
        assert!(!genres.allows_outside(MediaKind::Tv, None, &["Drama"]));
        assert!(!genres.allows_outside(MediaKind::Tv, None, &["comedy", "HORROR"]), "blocked wins");
        // A library's and a module's words for kinds.
        for (word, kind) in [
            ("movie", MediaKind::Film),
            ("video", MediaKind::Film),
            ("episode", MediaKind::Tv),
            ("comic", MediaKind::Book),
            ("track", MediaKind::Music),
            ("radio", MediaKind::Music),
            ("game", MediaKind::Game),
            ("photo", MediaKind::Other),
        ] {
            assert_eq!(MediaKind::of(word), kind, "{word}");
        }
    }

    #[test]
    fn an_account_can_be_used_through_its_last_day() {
        let day = |d: &str| d.parse::<jiff::civil::Date>().expect("a day");
        let of = |last: Option<&str>| Limits { last_day: last.map(str::to_owned), ..Limits::default() };
        assert!(!of(None).ended_on(day("2026-12-31")), "one without a last day doesn't end");
        assert!(!of(Some("2026-12-31")).ended_on(day("2026-12-31")));
        assert!(of(Some("2026-12-31")).ended_on(day("2027-01-01")));
        assert!(of(Some("soon")).ended_on(day("2026-12-31")), "what can't be read lets nobody in");
        assert!(!of(Some("2026-12-31")).is_none(), "someone whose account ends can't make one that doesn't");
    }

    #[test]
    fn places_are_off_for_kids_and_guests_until_someone_turns_them_on() {
        for role in [Role::Admin, Role::Adult, Role::Kids, Role::Guest] {
            let grown = matches!(role, Role::Admin | Role::Adult);
            assert_eq!(Limits::of_role(role).can(Feature::SeePlaces), grown, "{role:?}");
            assert_eq!(Limits::kept(role, None).expect("limits").can(Feature::SeePlaces), grown, "{role:?}");
        }
        // Kept before there was a word for it: it says nothing of places, so each holds as a new one of its kind.
        let old = r#"{"ages":null,"libraries":null,"only_genres":null,"channels":null,"off":[],"time":null}"#;
        for (role, sees) in [(Role::Adult, true), (Role::Kids, false), (Role::Guest, false)] {
            assert_eq!(Limits::kept(role, Some(old)).expect("limits").can(Feature::SeePlaces), sees, "{role:?}");
        }
        // A mark that can't be made out is no decision.
        for mark in [r#""seePlaces""#, "true", "null", "[1]", r#"["places"]"#] {
            let kept = old.replace(r#""time":null"#, &format!(r#""time":null,"decided":{mark}"#));
            assert!(!Limits::kept(Role::Kids, Some(&kept)).expect("limits").can(Feature::SeePlaces), "{mark}");
        }
        // Decided on, it is as it says.
        for (limits, role) in [(Limits::default(), Role::Kids), (Limits::default(), Role::Guest)] {
            let kept = limits.to_keep().expect("json");
            assert!(Limits::kept(role, Some(&kept)).expect("limits").can(Feature::SeePlaces), "{role:?}");
        }
        let off = Limits { off: [Feature::SeePlaces].into(), ..Limits::default() };
        let kept = off.to_keep().expect("json");
        assert_eq!(Limits::kept(Role::Adult, Some(&kept)).expect("limits"), off);
        // It is about privacy, not age: nobody is a limited profile by it.
        assert!(!off.is_limited() && off.is_none() && off.allows_rating("moon", "PG"));
    }

    #[tokio::test]
    async fn an_adult_without_places_cannot_give_them_to_a_child() {
        let (_folder, core, ada, sam, kim) = family().await;
        let sees = async |id| core.account_for_server(id).await.expect("read").1.can(Feature::SeePlaces);
        assert!(sees(sam).await && !sees(kim).await, "as they start");
        core.set_limits(&ada, sam, Limits { off: [Feature::SeePlaces].into(), ..Limits::default() })
            .await
            .expect("set");
        assert!(!sees(sam).await);
        let (account, limits) = core.account_for_server(sam).await.expect("read");
        let parent = Viewer { account, limits, ..ada.clone() };
        core.set_limits(&parent, kim, Limits::default()).await.expect("still looks after them");
        assert!(!sees(kim).await);
        core.set_limits(&ada, kim, Limits::default()).await.expect("set");
        assert!(sees(kim).await, "an administrator may");
    }

    #[test]
    fn what_cannot_be_read_is_never_no_limits() {
        assert!(Limits::kept(Role::Kids, Some("{")).is_err());
        assert!(Limits::kept(Role::Kids, Some(r#"{"a_newer_limit":1}"#)).is_err());
        assert_eq!(Limits::kept(Role::Kids, None).expect("limits"), Limits::of_role(Role::Kids));
        let kids = Limits::of_role(Role::Kids);
        let kept = serde_json::to_string(&kids).expect("json");
        assert_eq!(Limits::kept(Role::Kids, Some(&kept)).expect("limits"), kids);
    }

    /// Lists in SQL and the check of one title give the same answer, for every title and every set of limits here.
    #[test]
    fn the_clause_agrees_with_the_check() {
        let c = Connection::open_in_memory().expect("a database");
        c.execute_batch(
            "CREATE TABLE t (item INTEGER, show INTEGER, library INTEGER, kind TEXT, age INTEGER, genres TEXT, tags TEXT);
             CREATE TABLE listed (collection INTEGER, item INTEGER, show INTEGER);
             INSERT INTO listed VALUES (1, 2, NULL), (2, NULL, 50), (3, 6, NULL);",
        )
        .expect("tables");
        let at = Columns {
            item: "t.item",
            show: "t.show",
            library: "t.library",
            kind: "t.kind",
            age: "t.age",
            genres: "t.genres",
            tags: "t.tags",
            in_collections: "EXISTS (SELECT 1 FROM listed l WHERE l.collection IN ({ids}) \
                             AND (l.item = t.item OR l.show = t.show))",
        };
        type Row =
            (Option<i64>, Option<i64>, i64, MediaKind, Option<u8>, &'static [&'static str], &'static [&'static str]);
        let kinds =
            [MediaKind::Film, MediaKind::Tv, MediaKind::Game, MediaKind::Music, MediaKind::Book, MediaKind::Other];
        let mut rows: Vec<Row> = Vec::new();
        let mut id = 0;
        for kind in kinds {
            for age in [None, Some(0), Some(7), Some(12), Some(17)] {
                for genres in [&[][..], &["Comedy"][..], &["horror", "Comedy"][..], &["100%_off"][..]] {
                    id += 1;
                    let show = (kind == MediaKind::Tv).then_some(50 + id % 2);
                    rows.push((
                        Some(id),
                        show,
                        1 + id % 3,
                        kind,
                        age,
                        genres,
                        if id % 4 == 0 { &["scary"] } else { &[] },
                    ));
                }
            }
        }
        rows.push((None, Some(50), 1, MediaKind::Tv, Some(12), &[], &[])); // a show
        for (item, show, library, kind, age, genres, tags) in &rows {
            c.execute(
                "INSERT INTO t VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![item, show, library, kind.as_str(), age, genres.join("|"), tags.join("|")],
            )
            .expect("a row");
        }
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let age = |age, unrated| Some(AgeLimit { age, unrated });
        let all = [
            Limits::default(),
            Limits::of_role(Role::Kids),
            Limits::of_role(Role::Guest),
            Limits { ages: age(12, true), ..Limits::default() },
            Limits {
                kinds: KindAges { tv: age(7, false), book: age(0, true), ..KindAges::default() },
                ..Limits::default()
            },
            Limits { libraries: Some(BTreeSet::from([1, 3])), ..Limits::default() },
            Limits { libraries: Some(BTreeSet::new()), ..Limits::default() },
            Limits {
                libraries: Some(BTreeSet::new()),
                blocked: Titles { items: BTreeSet::from([5, 41]), shows: BTreeSet::from([51]), ..Titles::default() },
                off: BTreeSet::from([Feature::Games]),
                lent: Titles { items: BTreeSet::from([5, 41, 50]), shows: BTreeSet::from([51]), ..Titles::default() },
                ..Limits::default()
            },
            Limits { only_genres: Some(words(&["comedy", "100%_OFF"])), ..Limits::default() },
            Limits { only_genres: Some(vec![]), ..Limits::default() },
            Limits { blocked_genres: words(&["Horror", "100%"]), blocked_tags: words(&["Scary"]), ..Limits::default() },
            Limits {
                ages: age(0, false),
                allowed: Titles {
                    items: BTreeSet::from([5]),
                    shows: BTreeSet::from([51]),
                    collections: BTreeSet::from([1]),
                },
                blocked: Titles {
                    items: BTreeSet::from([5]),
                    shows: BTreeSet::new(),
                    collections: BTreeSet::from([2, 3]),
                },
                off: BTreeSet::from([Feature::Games]),
                ..Limits::default()
            },
        ];
        let listed: Vec<(i64, Option<i64>, Option<i64>)> = c
            .prepare("SELECT collection, item, show FROM listed")
            .expect("a query")
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("rows");
        for limits in &all {
            let clause = limits.clause(&at);
            let sql = format!("SELECT item, show FROM t WHERE {} ORDER BY rowid", clause.sql);
            let mut query = c.prepare(&sql).unwrap_or_else(|e| panic!("{e}: {sql}"));
            let found: Vec<(Option<i64>, Option<i64>)> = query
                .query_map(wms_db::rusqlite::params_from_iter(&clause.args), |r| Ok((r.get(0)?, r.get(1)?)))
                .expect("rows")
                .collect::<Result<_, _>>()
                .expect("rows");
            let expected: Vec<_> = rows
                .iter()
                .filter(|(item, show, library, kind, age, genres, tags)| {
                    let collections: Vec<i64> = listed
                        .iter()
                        .filter(|(_, i, s)| (i.is_some() && i == item) || (s.is_some() && s == show))
                        .map(|(c, _, _)| *c)
                        .collect();
                    let facts = Facts {
                        item: *item,
                        show: *show,
                        library: *library,
                        kind: *kind,
                        age: *age,
                        genres,
                        tags,
                        collections: &collections,
                    };
                    limits.allows(&facts)
                })
                .map(|(item, show, ..)| (*item, *show))
                .collect();
            assert_eq!(found, expected, "{limits:?}\n{}", clause.sql);
        }
    }
}
