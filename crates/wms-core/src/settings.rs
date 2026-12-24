// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{collections::BTreeMap, sync::atomic::Ordering};

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Core, EpisodeLayout, Error, Turn, clean_name,
    events::Change,
    happened::Happened,
    name::{self, MAX_NAME, Mark, Part, Span},
    play_settings::{PlaybackSettings, PlaybackSettingsChange},
    prefs::{self, AwayLimits},
};

const SERVER_NAME: &str = "server-name";
const NAME_COLOURING: &str = "name-colouring";
const NAME_SPANS: &str = "name-spans";
const NAME_MARK: &str = "name-mark";
const ADULTS_MANAGE_KIDS: &str = "adults-manage-kids";
const RATING_COUNTRY: &str = "rating-country";
/// Whether artists are looked up online. Off until the owner turns it on.
const MUSIC_INFO_ONLINE: &str = "musicInfoOnline";
const SIGN_IN_SCREEN: &str = "sign-in-screen";
const PROFILES_AWAY: &str = "profiles-away";
const PAGE_PERSONALISATION: &str = "page-personalisation";
const PAIRING_PIN: &str = "pairing-pin";
// These are kept under the names and texts the settings table has for them (`1` or `0`, and words), so that a value
// saved by name through the table and one saved through its own field are the same value, and the crates that read the
// table directly (the updater's scheduler, the remote-control and watch-party hub, the encoder code, finding the server
// on the home network) need nothing translated.
const UPDATE_CHECK: &str = "updateCheck";
const HW_ENCODERS: &str = "hwEncoders";
const REMOTE_CONTROL: &str = "remoteControl";
const REMOTE_STREAMING: &str = "remoteStreaming";
const SYNCPLAY_CREATE: &str = "syncplayCreate";
const LAN_DISCOVERY: &str = "lanDiscovery";
const UI_LANGUAGE: &str = "uiLanguage";
pub(crate) const OWNER_NOTICE: &str = "legalOwnerNotice";
pub(crate) const OWNER_CONTACT: &str = "legalOwnerContact";

/// The custom metadata agents, as JSON, their keys included.
const AGENTS: &str = "agents";

/// The most characters of the owner's own notice.
pub const MAX_OWNER_NOTICE: usize = 4000;
/// The most characters of the owner's contact details.
pub const MAX_OWNER_CONTACT: usize = 300;
const EPISODE_LAYOUT: &str = "episode-layout";
pub(crate) const ACTIVITY_VIEWERS: &str = "activityViewers";
/// Whether folders join the library of their kind.
pub(crate) const LIBRARY_GROUPING: &str = "libraryGrouping";
/// The playback settings, as JSON.
const PLAYBACK: &str = "playback";
const SHARE_LINKS: &str = "shareLinks";
const WISHES: &str = "wishes";
/// The most hardware encoders a list can name.
const MAX_ENCODERS: usize = 16;
/// The parents' PIN, hashed as a password is.
pub(crate) const PARENTS_PIN: &str = "parents-pin";
/// Whether NFO files and pictures are written beside the media.
const SAVE_METADATA: &str = "saveMetadata";
/// Whether a `.wittyinfo` file is written beside the media.
const SAVE_WITTYINFO: &str = "saveWittyinfo";
/// Whether lyrics a song has none of its own are looked up online.
const LYRICS_ONLINE: &str = "lyricsOnline";
/// Whether new episodes are listened to after a scan.
const FIND_CREDITS: &str = "findCredits";
const NO_POSTER: &str = "noPoster";
const OFFLINE_CACHE_GB: &str = "offline-cache-gb";
/// What the copies kept for devices may take on the disk, when nothing says, in gigabytes.
pub const OFFLINE_CACHE_DEFAULT_GB: u32 = 20;
// Under the names and texts the settings table has always had for them, as above.
const UPLOADS: &str = "uploads";
const UPLOAD_MAX_MB: &str = "uploadMaxMb";
const UPLOAD_ACCOUNT_MB: &str = "uploadAccountMb";
/// The largest file an upload may be set to take, in megabytes. The contract's own limit is the same.
const UPLOAD_MOST_MB: u32 = 65_536;
/// The most one account may be given for its uploads, in megabytes.
const UPLOAD_ACCOUNT_MOST_MB: u32 = 1 << 30;
/// The keys of the services titles are looked up at, and of the programme guide. Kept as they were typed: the server
/// has to send them. They are never shown again, only whether there is one.
const TMDB_KEY: &str = "tmdbKey";
const TVDB_KEY: &str = "tvdbKey";
const TVDB_PIN: &str = "tvdbPin";
const GUIDE_KEY: &str = "guide-key";
/// Where lyrics are looked up once that is on. These are changed by name, as plain stored settings. The key is kept as
/// typed and never shown.
const LYRICS_LRCLIB: &str = "lyricsLrclib";
const LYRICS_MIRROR: &str = "lyricsMirror";
const LYRICS_MUSIXMATCH_KEY: &str = "lyricsMusixmatchKey";
/// The most characters a key may have.
const MAX_KEY: usize = 512;

/// What the sign-in screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInScreen {
    /// Pictures to pick from: "Who's watching?".
    Profiles,
    /// A form for a name and password.
    Names,
}

/// How remote streams are sent to viewers away from home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteStreaming {
    /// The usual way.
    Standard,
    /// A way that copes better with a poor connection.
    Robust,
}

/// Who may start a watch party. Anyone signed in may join with a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncplayCreate {
    /// Every profile.
    Everyone,
    /// Adults and administrators.
    Adults,
    /// Administrators only.
    Admins,
}

/// Who may see what the server is doing, and only see it. Everyone but an administrator sees only what isn't for
/// administrators, in the libraries they may open, and of what is one person's own only their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityViewers {
    /// Administrators only.
    Admins,
    /// Adults and administrators.
    Adults,
    /// Every profile.
    Everyone,
}

impl ActivityViewers {
    /// The word it is kept as.
    fn word(self) -> &'static str {
        match self {
            ActivityViewers::Admins => "admins",
            ActivityViewers::Adults => "adults",
            ActivityViewers::Everyone => "everyone",
        }
    }

    /// Reads that word. Anything else is the usual choice.
    pub(crate) fn of(word: Option<&str>) -> ActivityViewers {
        match word {
            Some("adults") => ActivityViewers::Adults,
            Some("everyone") => ActivityViewers::Everyone,
            _ => ActivityViewers::Admins,
        }
    }
}

/// The server's settings. What it must know before it opens the database is in its config file instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The name its owner gave it.
    pub server_name: String,
    /// The quick way to colour the name: `auto`, `one`, or `pick:` and ranges. Used when there are no spans.
    pub name_colouring: String,
    /// The name's colours part by part.
    pub name_spans: Vec<Span>,
    /// The badge beside the name.
    pub name_mark: Mark,
    /// Whether adults without limits look after kids' accounts, or only administrators do.
    pub adults_manage_kids: bool,
    /// What the sign-in screen shows.
    pub sign_in_screen: SignInScreen,
    /// Whether it shows profiles away from home too. There, every profile needs its password.
    pub profiles_away: bool,
    /// Whether a device that asks to be approved shows a PIN that changes every 30 seconds, which approving it takes.
    pub pairing_pin: bool,
    /// Whether there's a parents' PIN.
    pub parents_pin_set: bool,
    /// Whose age certificates titles use, and how letters such as M are read: one of
    /// [`crate::ratings::RATING_COUNTRIES`]' codes.
    pub rating_country: &'static str,
    /// Whether NFO files and pictures are written beside the media.
    pub save_metadata: bool,
    /// Whether a `.wittyinfo` file is written beside the media. Only counts when [`Settings::save_metadata`] is on.
    pub save_wittyinfo: bool,
    /// Whether a song with no lyrics of its own is looked up on a free lyrics service (default off). Kept on this server.
    pub lyrics_online: bool,
    /// Whether new episodes are listened to after a scan, to find their intros and credits.
    pub find_credits: bool,
    /// What a title with no poster gets: `frame` (a frame of the video), `title` (its name made into a poster) or
    /// `none` (apps draw their own).
    pub no_poster: &'static str,
    /// The most the copies made for keeping on devices may take of the disk, in gigabytes. The oldest unused go first.
    pub offline_cache_gb: u32,
    /// Whether adults may send pictures and videos into photo and short libraries.
    pub uploads: bool,
    /// The largest file they may send, in megabytes.
    pub upload_max_mb: u32,
    /// What one account's uploads may take in all, in megabytes. 0 for no limit; administrators have none.
    pub upload_account_mb: u32,
    /// Whether there's a TMDB key. The key itself is never shown.
    pub tmdb_key_set: bool,
    /// Whether there's a TheTVDB key.
    pub tvdb_key_set: bool,
    /// Whether there's a TheTVDB PIN.
    pub tvdb_pin_set: bool,
    /// Whether there's a key for the programme guide.
    pub guide_key_set: bool,
    /// Whether the server looks for new releases by itself, twice a day.
    pub update_check: bool,
    /// Whether what is known online about artists is looked up. It tells that service their names.
    pub music_info_online: bool,
    /// Which hardware encoders may be used: `auto` for every working one, a comma-separated list of encoder names, or
    /// empty for none. The encoder code decides which names exist.
    pub hw_encoders: String,
    /// Whether this server may play on and steer other devices.
    pub remote_control: bool,
    /// How streams are sent to viewers away from home.
    pub remote_streaming: RemoteStreaming,
    /// Who may start a watch party.
    pub syncplay_create: SyncplayCreate,
    /// Who may see what the server is doing.
    pub activity_viewers: ActivityViewers,
    /// Whether profiles may arrange their pages and menu. Off, everyone sees them as authored, or as an administrator
    /// arranged them for everyone; what a profile arranged is kept for when it's turned back on.
    pub page_personalisation: bool,
    /// How a show's episodes are listed, unless an administrator chose otherwise for the show.
    pub episode_layout: EpisodeLayout,
    /// Whether apps on the home network can find this server.
    pub lan_discovery: bool,
    /// The language the server and its apps speak, whatever a device asks for: a code of [`wms_words::LANGUAGES`], or
    /// empty for each device's own.
    pub ui_language: &'static str,
    /// What whoever runs this server wrote for everyone using it, as plain text. Empty for none.
    pub owner_notice: String,
    /// How to reach whoever runs this server. Empty for none.
    pub owner_contact: String,
    /// Direct play, the limits on streams, and how video is converted.
    pub playback: PlaybackSettings,
    /// Whether links that share with someone without an account may be made, and open.
    pub share_links: bool,
    /// Whether people may ask for titles that aren't here.
    pub wishes: bool,
}

/// The owner's choices about online lyrics, key and all, for the server's own work.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LyricsKeys {
    /// Whether lyrics may be looked up online.
    pub online: bool,
    /// Whether LRCLIB is asked.
    pub lrclib: bool,
    /// The owner's mirror, or empty.
    pub mirror: String,
    /// The Musixmatch key, or empty.
    pub musixmatch_key: String,
}

impl std::fmt::Debug for LyricsKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LyricsKeys")
            .field("online", &self.online)
            .field("lrclib", &self.lrclib)
            .field("musixmatch_key", &if self.musixmatch_key.is_empty() { "none" } else { "set" })
            .finish_non_exhaustive()
    }
}

/// The keys of the services the server asks, as the person typed them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MetadataKeys {
    /// TMDB: a short v3 key or a long v4 read token.
    pub tmdb: Option<String>,
    /// TheTVDB's key.
    pub tvdb: Option<String>,
    /// TheTVDB's PIN, for a key a person was given.
    pub tvdb_pin: Option<String>,
    /// The programme guide's key.
    pub guide: Option<String>,
}

impl std::fmt::Debug for MetadataKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let set = |k: &Option<String>| if k.is_some() { "set" } else { "none" };
        f.debug_struct("MetadataKeys")
            .field("tmdb", &set(&self.tmdb))
            .field("tvdb", &set(&self.tvdb))
            .field("tvdb_pin", &set(&self.tvdb_pin))
            .field("guide", &set(&self.guide))
            .finish()
    }
}

/// Settings to change. What's `None` stays.
#[derive(Debug, Clone, Default)]
pub struct SettingsChange {
    /// See [`Settings::server_name`].
    pub server_name: Option<String>,
    /// See [`Settings::name_colouring`].
    pub name_colouring: Option<String>,
    /// See [`Settings::name_spans`].
    pub name_spans: Option<Vec<Span>>,
    /// See [`Settings::name_mark`].
    pub name_mark: Option<Mark>,
    /// See [`Settings::adults_manage_kids`].
    pub adults_manage_kids: Option<bool>,
    /// See [`Settings::sign_in_screen`].
    pub sign_in_screen: Option<SignInScreen>,
    /// See [`Settings::profiles_away`].
    pub profiles_away: Option<bool>,
    /// See [`Settings::pairing_pin`].
    pub pairing_pin: Option<bool>,
    /// Four to twelve digits, or empty to take it away.
    pub parents_pin: Option<String>,
    /// See [`Settings::rating_country`].
    pub rating_country: Option<String>,
    /// See [`Settings::save_metadata`].
    pub save_metadata: Option<bool>,
    /// See [`Settings::save_wittyinfo`].
    pub save_wittyinfo: Option<bool>,
    /// See [`Settings::lyrics_online`].
    pub lyrics_online: Option<bool>,
    /// See [`Settings::find_credits`].
    pub find_credits: Option<bool>,
    /// See [`Settings::no_poster`]: `frame`, `title` or `none`.
    pub no_poster: Option<String>,
    /// See [`Settings::offline_cache_gb`]: 1 to 100000.
    pub offline_cache_gb: Option<u32>,
    /// A TMDB key, or empty to take it away.
    pub tmdb_key: Option<String>,
    /// A TheTVDB key, or empty to take it away.
    pub tvdb_key: Option<String>,
    /// A TheTVDB PIN, or empty to take it away.
    pub tvdb_pin: Option<String>,
    /// A programme guide key, or empty to take it away.
    pub guide_key: Option<String>,
    /// See [`Settings::update_check`].
    pub update_check: Option<bool>,
    /// See [`Settings::music_info_online`].
    pub music_info_online: Option<bool>,
    /// See [`Settings::hw_encoders`].
    pub hw_encoders: Option<String>,
    /// See [`Settings::remote_control`].
    pub remote_control: Option<bool>,
    /// See [`Settings::remote_streaming`].
    pub remote_streaming: Option<RemoteStreaming>,
    /// See [`Settings::syncplay_create`].
    pub syncplay_create: Option<SyncplayCreate>,
    /// See [`Settings::activity_viewers`].
    pub activity_viewers: Option<ActivityViewers>,
    /// See [`Settings::page_personalisation`].
    pub page_personalisation: Option<bool>,
    /// See [`Settings::episode_layout`].
    pub episode_layout: Option<EpisodeLayout>,
    /// See [`Settings::lan_discovery`].
    pub lan_discovery: Option<bool>,
    /// See [`Settings::ui_language`].
    pub ui_language: Option<String>,
    /// See [`Settings::owner_notice`]. Empty takes it away.
    pub owner_notice: Option<String>,
    /// See [`Settings::owner_contact`]. Empty takes it away.
    pub owner_contact: Option<String>,
    /// Plain stored settings to save with the rest, as name and text. The caller has checked them: they are kept as
    /// given, in the same step as everything else.
    pub stored: Vec<(String, String)>,
    /// See [`Settings::playback`].
    pub playback: Option<PlaybackSettingsChange>,
}

/// A key as it is kept: trimmed, and no longer than a key is.
fn clean_key(key: String, field: &str) -> Result<String, Error> {
    let key = key.trim().to_owned();
    if key.chars().count() > MAX_KEY || key.chars().any(char::is_control) {
        return Err(Error::invalid(field, "That isn't a key: it has to be one line of letters and digits."));
    }
    Ok(key)
}

pub(crate) fn get(c: &Connection, key: &str) -> Result<Option<String>, Error> {
    let mut query = c.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
    Ok(query.query_row([key], |r| r.get(0)).optional()?)
}

pub(crate) fn set(c: &Connection, key: &str, value: &str) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, value])?;
    Ok(())
}

impl Settings {
    pub(crate) fn read(c: &Connection) -> Result<Settings, Error> {
        Ok(Settings {
            server_name: get(c, SERVER_NAME)?.unwrap_or_else(|| "WittyMediaServer".into()),
            name_colouring: get(c, NAME_COLOURING)?.unwrap_or_else(|| "auto".into()),
            // Kept as JSON. What can't be read is drawn as if there were none, never stops the server.
            name_spans: get(c, NAME_SPANS)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default(),
            name_mark: get(c, NAME_MARK)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default(),
            adults_manage_kids: get(c, ADULTS_MANAGE_KIDS)?.is_none_or(|v| v == "true"),
            sign_in_screen: match get(c, SIGN_IN_SCREEN)?.as_deref() {
                Some("names") => SignInScreen::Names,
                _ => SignInScreen::Profiles,
            },
            profiles_away: get(c, PROFILES_AWAY)?.is_some_and(|v| v == "true"),
            pairing_pin: get(c, PAIRING_PIN)?.is_none_or(|v| v == "true"),
            parents_pin_set: get(c, PARENTS_PIN)?.is_some_and(|v| !v.is_empty()),
            rating_country: crate::ratings::rating_country(get(c, RATING_COUNTRY)?.as_deref()),
            save_metadata: get(c, SAVE_METADATA)?.is_none_or(|v| v == "1"),
            save_wittyinfo: get(c, SAVE_WITTYINFO)?.is_none_or(|v| v == "1"),
            lyrics_online: get(c, LYRICS_ONLINE)?.is_some_and(|v| v == "1"),
            find_credits: get(c, FIND_CREDITS)?.is_none_or(|v| v == "1"),
            no_poster: match get(c, NO_POSTER)?.as_deref() {
                Some("title") => "title",
                Some("none") => "none",
                _ => "frame",
            },
            offline_cache_gb: get(c, OFFLINE_CACHE_GB)?
                .and_then(|v| v.parse().ok())
                .filter(|gb| (1..=100_000).contains(gb))
                .unwrap_or(OFFLINE_CACHE_DEFAULT_GB),
            uploads: get(c, UPLOADS)?.is_none_or(|v| v != "0"),
            upload_max_mb: get(c, UPLOAD_MAX_MB)?
                .and_then(|v| v.parse().ok())
                .filter(|mb| (1..=UPLOAD_MOST_MB).contains(mb))
                .unwrap_or(4096),
            upload_account_mb: get(c, UPLOAD_ACCOUNT_MB)?
                .and_then(|v| v.parse().ok())
                .filter(|mb| *mb <= UPLOAD_ACCOUNT_MOST_MB)
                .unwrap_or(102_400),
            tmdb_key_set: has(c, TMDB_KEY)?,
            tvdb_key_set: has(c, TVDB_KEY)?,
            tvdb_pin_set: has(c, TVDB_PIN)?,
            guide_key_set: has(c, GUIDE_KEY)?,
            update_check: get(c, UPDATE_CHECK)?.is_none_or(|v| v != "0"),
            music_info_online: get(c, MUSIC_INFO_ONLINE)?.is_some_and(|v| v == "1"),
            hw_encoders: get(c, HW_ENCODERS)?.unwrap_or_else(|| "auto".into()),
            remote_control: get(c, REMOTE_CONTROL)?.is_none_or(|v| v != "0"),
            remote_streaming: match get(c, REMOTE_STREAMING)?.as_deref() {
                Some("robust") => RemoteStreaming::Robust,
                _ => RemoteStreaming::Standard,
            },
            share_links: get(c, SHARE_LINKS)?.is_none_or(|v| v != "0"),
            wishes: get(c, WISHES)?.is_none_or(|v| v != "0"),
            syncplay_create: match get(c, SYNCPLAY_CREATE)?.as_deref() {
                Some("adults") => SyncplayCreate::Adults,
                Some("admins") => SyncplayCreate::Admins,
                _ => SyncplayCreate::Everyone,
            },
            activity_viewers: ActivityViewers::of(get(c, ACTIVITY_VIEWERS)?.as_deref()),
            // On unless it says 0, as finding the server reads it.
            lan_discovery: get(c, LAN_DISCOVERY)?.is_none_or(|v| v.trim() != "0"),
            ui_language: get(c, UI_LANGUAGE)?.and_then(|v| wms_words::language_for(&v)).unwrap_or_default(),
            owner_notice: get(c, OWNER_NOTICE)?.unwrap_or_default(),
            owner_contact: get(c, OWNER_CONTACT)?.unwrap_or_default(),
            page_personalisation: get(c, PAGE_PERSONALISATION)?.is_none_or(|v| v == "true"),
            episode_layout: get(c, EPISODE_LAYOUT)?.as_deref().and_then(EpisodeLayout::from_word).unwrap_or_default(),
            playback: {
                let away = prefs::away_limits(c)?;
                let kept = get(c, PLAYBACK)?.and_then(|v| serde_json::from_str::<PlaybackSettings>(&v).ok());
                PlaybackSettings {
                    remote_max_height: away.max_height,
                    remote_max_kbps: away.max_kbps,
                    ..kept.unwrap_or_default()
                }
            },
        })
    }

    /// Whether a `.wittyinfo` file is written: it needs both settings on.
    pub fn writes_wittyinfo(&self) -> bool {
        self.save_metadata && self.save_wittyinfo
    }

    /// The name as it's drawn.
    pub fn name_parts(&self) -> Vec<Part> {
        name::parts(&self.server_name, &self.name_colouring, &self.name_spans)
    }

    /// Whether the sign-in screen shows profiles to someone there.
    pub fn shows_profiles(&self, home: bool) -> bool {
        self.sign_in_screen == SignInScreen::Profiles && (home || self.profiles_away)
    }
}

/// The parents' PIN, as it's kept, when there is one.
pub(crate) fn parents_pin(c: &Connection) -> Result<Option<String>, Error> {
    Ok(get(c, PARENTS_PIN)?.filter(|v| !v.is_empty()))
}

fn has(c: &Connection, key: &str) -> Result<bool, Error> {
    Ok(get(c, key)?.is_some_and(|v| !v.is_empty()))
}

fn one(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

/// `auto`, nothing, or encoder names (letters, digits and underscores) with commas between them.
fn valid_encoders(list: &str) -> bool {
    let list = list.trim();
    if list.is_empty() || list == "auto" {
        return true;
    }
    let names: Vec<&str> = list.split(',').map(str::trim).collect();
    names.len() <= MAX_ENCODERS
        && names.iter().all(|n| {
            (1..=40).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

const TIME_ZONE: &str = "timeZone";

/// Makes the server go by the time zone that was chosen for it.
pub async fn follow_time_zone(db: &wms_db::Db) -> Result<(), Error> {
    let zone = db.read(|c| get(c, TIME_ZONE)).await?;
    wms_settings::clock::follow(&zone.unwrap_or_default());
    Ok(())
}

fn yes(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

impl Core {
    /// Whether the server looks for new releases by itself. A flag the settings change keeps up to date, so asking
    /// costs nothing and nothing reads the database.
    pub fn update_check_enabled(&self) -> bool {
        self.inner.update_check.load(Ordering::Relaxed)
    }

    /// The language the server is set to speak, or empty: kept like [`Core::update_check_enabled`], since every refused
    /// request asks.
    pub fn ui_language(&self) -> &'static str {
        self.inner.ui_language.read().map_or("", |l| *l)
    }

    /// What is kept for these keys, by key. Nothing for a key that was never saved.
    pub async fn stored(&self, keys: Vec<String>) -> Result<BTreeMap<String, String>, Error> {
        self.inner
            .db
            .read(move |c| {
                let mut found = BTreeMap::new();
                for key in keys {
                    if let Some(value) = get(c, &key)? {
                        found.insert(key, value);
                    }
                }
                Ok::<_, Error>(found)
            })
            .await
    }

    /// Every setting.
    pub async fn settings(&self) -> Result<Settings, Error> {
        self.inner.db.read(Settings::read).await
    }

    /// The custom metadata agents, as the metadata sources write them. They hold keys: for the server's own work, never
    /// to answer a person with.
    pub async fn metadata_agents(&self) -> Result<String, Error> {
        self.inner.db.read(|c| Ok(get(c, AGENTS)?.unwrap_or_default())).await
    }

    /// Keeps the custom metadata agents, which the caller has checked.
    pub async fn set_metadata_agents(&self, agents: String) -> Result<(), Error> {
        if let Ok(value) = serde_json::from_str(&agents) {
            wms_log::redact::hold_secrets_in(&value);
        }
        self.inner.db.write(move |tx| set(tx, AGENTS, &agents)).await?;
        tracing::info!(target: "settings", audit = true, "the custom metadata agents were changed");
        Ok(())
    }

    /// The keys of the services the server asks. For the server's own work; never answer a person with them.
    pub async fn metadata_keys(&self) -> Result<MetadataKeys, Error> {
        self.inner
            .db
            .read(|c| {
                let key = |k: &str| get(c, k).map(|v| v.filter(|v| !v.is_empty()));
                Ok(MetadataKeys {
                    tmdb: key(TMDB_KEY)?,
                    tvdb: key(TVDB_KEY)?,
                    tvdb_pin: key(TVDB_PIN)?,
                    guide: key(GUIDE_KEY)?,
                })
            })
            .await
    }

    /// The choices about online lyrics, with the key. Never answer a person with it.
    pub async fn lyrics_keys(&self) -> Result<LyricsKeys, Error> {
        self.inner
            .db
            .read(|c| {
                Ok(LyricsKeys {
                    online: get(c, LYRICS_ONLINE)?.is_some_and(|v| v == "1"),
                    lrclib: get(c, LYRICS_LRCLIB)?.is_none_or(|v| v != "0"),
                    mirror: get(c, LYRICS_MIRROR)?.unwrap_or_default(),
                    musixmatch_key: get(c, LYRICS_MUSIXMATCH_KEY)?.unwrap_or_default(),
                })
            })
            .await
    }

    /// Changes all of these settings, or none when one can't be used.
    pub async fn change_settings(&self, change: SettingsChange) -> Result<Settings, Error> {
        let keys = [
            (TMDB_KEY, change.tmdb_key.map(|k| clean_key(k, "/tmdbKey")).transpose()?),
            (TVDB_KEY, change.tvdb_key.map(|k| clean_key(k, "/tvdbKey")).transpose()?),
            (TVDB_PIN, change.tvdb_pin.map(|k| clean_key(k, "/tvdbPin")).transpose()?),
            (GUIDE_KEY, change.guide_key.map(|k| clean_key(k, "/guideKey")).transpose()?),
        ];
        keys.iter().filter_map(|(_, k)| k.as_deref()).for_each(wms_log::redact::hold_secret);
        let pin = match change.parents_pin {
            Some(pin) if pin.is_empty() => Some(String::new()),
            Some(pin) if (4..=12).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()) => {
                Some(self.inner.passwords.hash(Turn::SignedIn, pin).await?)
            }
            Some(_) => return Err(Error::invalid("/parentsPin", "The PIN is four to twelve digits.")),
            None => None,
        };
        let owner = |text: Option<String>, field: &'static str, most: usize| match text.map(|t| t.trim().to_owned()) {
            Some(t) if t.chars().count() > most => Err(Error::invalid(field, format!("At most {most} characters."))),
            t => Ok(t),
        };
        let owner_notice = owner(change.owner_notice.clone(), "/ownerNotice", MAX_OWNER_NOTICE)?;
        let owner_contact = owner(change.owner_contact.clone(), "/ownerContact", MAX_OWNER_CONTACT)?;
        let zone = change.stored.iter().find(|(key, _)| *key == TIME_ZONE).map(|(_, zone)| zone.clone());
        let write = self.inner.db.write(move |tx| {
            let was = Settings::read(tx)?;
            let name = match change.server_name {
                Some(name) => {
                    let name = clean_name(&name, "/serverName")?;
                    if name.chars().count() > MAX_NAME {
                        return Err(Error::invalid("/serverName", format!("A name is at most {MAX_NAME} characters.")));
                    }
                    // Colours picked letter by letter were for the old letters.
                    let by_hand = !was.name_spans.is_empty() || was.name_colouring.starts_with("pick:");
                    let recoloured = change.name_spans.is_some() || change.name_colouring.is_some();
                    if name != was.server_name && by_hand && !recoloured {
                        return Err(Error::invalid("/nameSpans", "A new name needs its colours chosen again."));
                    }
                    set(tx, SERVER_NAME, &name)?;
                    name
                }
                None => was.server_name,
            };
            if let Some(colouring) = change.name_colouring {
                if !name::valid_colouring(&colouring) {
                    return Err(Error::invalid(
                        "/nameColouring",
                        "The colouring is auto, one, or pick: and ranges such as pick:5-10.",
                    ));
                }
                set(tx, NAME_COLOURING, &colouring)?;
            }
            if let Some(spans) = change.name_spans {
                name::check_spans(&spans, &name, "/nameSpans")?;
                set(tx, NAME_SPANS, &serde_json::to_string(&spans).map_err(|e| Error::Kept(e.to_string()))?)?;
            } else if !was.name_spans.is_empty() && name::check_spans(&was.name_spans, &name, "").is_err() {
                // A shorter name would leave them reaching past its end.
                set(tx, NAME_SPANS, "[]")?;
            }
            if let Some(mark) = change.name_mark {
                let mark = name::check_mark(mark, "/nameMark")?;
                set(tx, NAME_MARK, &serde_json::to_string(&mark).map_err(|e| Error::Kept(e.to_string()))?)?;
            }
            if let Some(country) = change.rating_country {
                if !crate::ratings::valid_rating_country(&country) {
                    return Err(Error::invalid("/ratingCountry", "Choose one of the countries offered."));
                }
                set(tx, RATING_COUNTRY, &country)?;
            }
            if let Some(on) = change.adults_manage_kids {
                set(tx, ADULTS_MANAGE_KIDS, yes(on))?;
            }
            if let Some(screen) = change.sign_in_screen {
                set(tx, SIGN_IN_SCREEN, if screen == SignInScreen::Names { "names" } else { "profiles" })?;
            }
            if let Some(on) = change.save_metadata {
                set(tx, SAVE_METADATA, one(on))?;
            }
            if let Some(on) = change.save_wittyinfo {
                set(tx, SAVE_WITTYINFO, one(on))?;
            }
            if let Some(on) = change.lyrics_online {
                set(tx, LYRICS_ONLINE, one(on))?;
            }
            if let Some(on) = change.find_credits {
                set(tx, FIND_CREDITS, one(on))?;
            }
            if let Some(what) = change.no_poster {
                if !matches!(what.as_str(), "frame" | "title" | "none") {
                    return Err(Error::invalid(
                        "/noPoster",
                        "A title with no poster gets a frame, its title, or none.",
                    ));
                }
                set(tx, NO_POSTER, &what)?;
            }
            if let Some(gb) = change.offline_cache_gb {
                if !(1..=100_000).contains(&gb) {
                    return Err(Error::invalid(
                        "/offlineCacheGb",
                        "Copies for devices may take 1 to 100000 gigabytes.",
                    ));
                }
                set(tx, OFFLINE_CACHE_GB, &gb.to_string())?;
            }
            if let Some(on) = change.profiles_away {
                set(tx, PROFILES_AWAY, yes(on))?;
            }
            if let Some(on) = change.pairing_pin {
                set(tx, PAIRING_PIN, yes(on))?;
            }
            for (name, key) in &keys {
                if let Some(key) = key {
                    set(tx, name, key)?;
                }
            }
            if let Some(on) = change.update_check {
                set(tx, UPDATE_CHECK, one(on))?;
            }
            if let Some(on) = change.music_info_online {
                set(tx, MUSIC_INFO_ONLINE, one(on))?;
            }
            if let Some(list) = change.hw_encoders {
                if !valid_encoders(&list) {
                    return Err(Error::invalid(
                        "/hwEncoders",
                        "Use auto, nothing at all, or encoder names with commas between them, such as h264_nvenc,h264_qsv.",
                    ));
                }
                let list = list.split(',').map(str::trim).collect::<Vec<_>>().join(",");
                set(tx, HW_ENCODERS, &list)?;
            }
            if let Some(on) = change.remote_control {
                set(tx, REMOTE_CONTROL, one(on))?;
            }
            if let Some(mode) = change.remote_streaming {
                set(tx, REMOTE_STREAMING, if mode == RemoteStreaming::Robust { "robust" } else { "standard" })?;
            }
            if let Some(who) = change.syncplay_create {
                let who = match who {
                    SyncplayCreate::Everyone => "everyone",
                    SyncplayCreate::Adults => "adults",
                    SyncplayCreate::Admins => "admins",
                };
                set(tx, SYNCPLAY_CREATE, who)?;
            }
            if let Some(who) = change.activity_viewers {
                set(tx, ACTIVITY_VIEWERS, who.word())?;
            }
            if let Some(on) = change.page_personalisation {
                set(tx, PAGE_PERSONALISATION, yes(on))?;
            }
            if let Some(layout) = change.episode_layout {
                set(tx, EPISODE_LAYOUT, layout.word())?;
            }
            if let Some(on) = change.lan_discovery {
                set(tx, LAN_DISCOVERY, one(on))?;
            }
            if let Some(language) = change.ui_language {
                if !language.is_empty() && !wms_words::LANGUAGES.iter().any(|(code, _)| *code == language) {
                    return Err(Error::invalid("/uiLanguage", "Choose one of the languages offered."));
                }
                set(tx, UI_LANGUAGE, &language)?;
            }
            // Changed through `playback` or by name in the table: kept in both, a name winning when both say.
            let named = PlaybackSettingsChange::named(&change.stored);
            if change.playback.is_some() || !named.words().is_empty() {
                let mut now = was.playback;
                let away_changes = change
                    .playback
                    .as_ref()
                    .is_some_and(|p| p.remote_max_height.is_some() || p.remote_max_kbps.is_some());
                if let Some(typed) = change.playback {
                    for (key, text) in typed.words() {
                        set(tx, key, &text)?;
                    }
                    now = now.changed(typed)?;
                }
                now = now.changed(named)?;
                let away = AwayLimits { max_height: now.remote_max_height, max_kbps: now.remote_max_kbps };
                if away_changes {
                    prefs::set_away_limits(tx, away)?;
                }
                set(tx, PLAYBACK, &now.to_keep()?)?;
            }
            if let Some(pin) = pin {
                set(tx, PARENTS_PIN, &pin)?;
            }
            if let Some(notice) = &owner_notice {
                set(tx, OWNER_NOTICE, notice)?;
            }
            if let Some(contact) = &owner_contact {
                set(tx, OWNER_CONTACT, contact)?;
            }
            for (key, text) in &change.stored {
                set(tx, key, text)?;
            }
            Settings::read(tx)
        });
        let settings = write.await?;
        self.inner.update_check.store(settings.update_check, Ordering::Relaxed);
        if let Ok(mut language) = self.inner.ui_language.write() {
            *language = settings.ui_language;
        }
        if let Some(zone) = zone {
            wms_settings::clock::follow(&zone);
        }
        self.inner.pairing_pin.store(settings.pairing_pin, Ordering::Relaxed);
        self.tell(Change::Server);
        self.happened(Happened::LowPower(settings.playback.low_power));
        Ok(settings)
    }
}

/// Keeps the keys among the stored settings out of the log, as the server starts.
pub(crate) fn hide_kept(c: &Connection) -> Result<(), Error> {
    let mut q = c.prepare("SELECT key, value FROM settings")?;
    for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (key, value) = row?;
        if wms_log::redact::secret_key(&key) || key == crate::address::ADDRESS_KEY {
            wms_log::redact::hold_secret(&value);
        } else if value.starts_with(['{', '['])
            && let Ok(kept) = serde_json::from_str(&value)
        {
            // Such as the mail server's password, or the custom agents' keys.
            wms_log::redact::hold_secrets_in(&kept);
        }
    }
    Ok(())
}
