// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::sync::atomic::Ordering;

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Core, Error, clean_name,
    events::Change,
    libraries::LibraryGrouping,
    metadata_settings::{
        AnimeTitles, KeptAgent, MetadataAgentChange, MetadataSettings, MetadataSettingsChange, header_to_try,
        kept_agents, shown,
    },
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
const SIGN_IN_SCREEN: &str = "sign-in-screen";
const PROFILES_AWAY: &str = "profiles-away";
// These five are kept under the names and texts the settings table has always had for them (`1` or `0`, and words),
// so that the crates that read the table directly (the updater's scheduler, the remote-control and watch-party hub, the
// encoder code) need nothing translated.
const UPDATE_CHECK: &str = "updateCheck";
const HW_ENCODERS: &str = "hwEncoders";
const REMOTE_CONTROL: &str = "remoteControl";
const REMOTE_STREAMING: &str = "remoteStreaming";
const SYNCPLAY_CREATE: &str = "syncplayCreate";
/// Whether folders join the library of their kind.
pub(crate) const LIBRARY_GROUPING: &str = "libraryGrouping";
/// The playback settings, as JSON.
const PLAYBACK: &str = "playback";
const KARAOKE_AUTO: &str = "karaokeAuto";
const KARAOKE_CACHE_MB: &str = "karaokeCacheMB";
const KARAOKE_LIBRARY: &str = "karaokeLibrary";
const KARAOKE_DEVICE: &str = "karaokeDevice";
/// The room made karaoke versions may take when nothing says, in megabytes.
pub const KARAOKE_CACHE_DEFAULT_MB: u32 = 2048;
const KARAOKE_AUTOS: [&str; 3] = ["auto", "admin", "never"];
const KARAOKE_LIBRARIES: [&str; 2] = ["off", "idle"];
const KARAOKE_DEVICES: [&str; 6] = ["auto", "cuda", "rocm", "mps", "dml", "cpu"];
/// The switches of the metadata sources, under the names and texts the settings table has always had for them.
const TVMAZE: &str = "tvmaze";
const WIKIDATA: &str = "wikidata";
const ANIME_TITLES: &str = "animeTitles";
/// The custom metadata agents, as JSON, with their keys. A backup treats a setting of this name as a secret, and as
/// addresses the server asks.
const AGENTS: &str = "agents";
/// The most hardware encoders a list can name.
const MAX_ENCODERS: usize = 16;
/// The parents' PIN, hashed as a password is.
pub(crate) const PARENTS_PIN: &str = "parents-pin";
/// Whether NFO files and pictures are written beside the media.
const SAVE_METADATA: &str = "save-metadata";
/// Whether a `.wittyinfo` file is written beside the media.
const SAVE_WITTYINFO: &str = "save-wittyinfo";
const NO_POSTER: &str = "no-poster";
const OFFLINE_CACHE_GB: &str = "offline-cache-gb";
/// What the copies kept for devices may take on the disk, when nothing says, in gigabytes.
pub const OFFLINE_CACHE_DEFAULT_GB: u32 = 20;
/// The keys of the services titles are looked up at, and of the programme guide. Kept as they were typed: the server
/// has to send them. They are never shown again, only whether there is one.
const TMDB_KEY: &str = "tmdb-key";
const TVDB_KEY: &str = "tvdb-key";
const TVDB_PIN: &str = "tvdb-pin";
const GUIDE_KEY: &str = "guide-key";
/// Online lyrics: off until the owner turns them on. The key is kept as typed and never shown.
const LYRICS_ONLINE: &str = "lyrics-online";
const LYRICS_LRCLIB: &str = "lyrics-lrclib";
const LYRICS_MIRROR: &str = "lyrics-mirror";
const LYRICS_MUSIXMATCH_KEY: &str = "lyrics-musixmatch-key";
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
    /// Whether there's a parents' PIN.
    pub parents_pin_set: bool,
    /// Whose age certificates titles use, and how letters such as M are read: one of
    /// [`crate::ratings::RATING_COUNTRIES`]' codes.
    pub rating_country: &'static str,
    /// Whether NFO files and pictures are written beside the media.
    pub save_metadata: bool,
    /// Whether a `.wittyinfo` file is written beside the media. Only counts when [`Settings::save_metadata`] is on.
    pub save_wittyinfo: bool,
    /// What a title with no poster gets: `frame` (a frame of the video), `title` (its name made into a poster) or
    /// `none` (apps draw their own).
    pub no_poster: &'static str,
    /// The most the copies made for keeping on devices may take of the disk, in gigabytes. The oldest unused go first.
    pub offline_cache_gb: u32,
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
    /// Which hardware encoders may be used: `auto` for every working one, a comma-separated list of encoder names, or
    /// empty for none. The encoder code decides which names exist.
    pub hw_encoders: String,
    /// Whether this server may play on and steer other devices.
    pub remote_control: bool,
    /// How streams are sent to viewers away from home.
    pub remote_streaming: RemoteStreaming,
    /// Who may start a watch party.
    pub syncplay_create: SyncplayCreate,
    /// What happens to a folder of a kind there is a library of already.
    pub library_grouping: LibraryGrouping,
    /// Which sources titles are looked up in.
    pub metadata: MetadataSettings,
    /// Who may have karaoke made: `auto` (anyone, on first use), `admin` or `never`.
    pub karaoke_auto: &'static str,
    /// The most the karaoke the server made may take of the disk, in megabytes.
    pub karaoke_cache_mb: u32,
    /// `idle` to make karaoke for the whole library while nothing else is going on, or `off`.
    pub karaoke_library: &'static str,
    /// What songs are separated on: `auto` or a device's name.
    pub karaoke_device: &'static str,
    /// Direct play, the limits on streams, and how video is converted.
    pub playback: PlaybackSettings,
    /// Whether song lyrics may be looked up online.
    pub lyrics_online: bool,
    /// Whether the public LRCLIB service is one of the places asked.
    pub lyrics_lrclib: bool,
    /// The address of the owner's own copy of LRCLIB; empty for none.
    pub lyrics_mirror: String,
    /// Whether there's a Musixmatch key.
    pub lyrics_musixmatch_key_set: bool,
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
    /// The custom metadata agents as JSON, each with the header its key is in.
    pub agents: Option<String>,
}

impl std::fmt::Debug for MetadataKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let set = |k: &Option<String>| if k.is_some() { "set" } else { "none" };
        f.debug_struct("MetadataKeys")
            .field("tmdb", &set(&self.tmdb))
            .field("tvdb", &set(&self.tvdb))
            .field("tvdb_pin", &set(&self.tvdb_pin))
            .field("guide", &set(&self.guide))
            .field("agents", &set(&self.agents))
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
    /// Four to twelve digits, or empty to take it away.
    pub parents_pin: Option<String>,
    /// See [`Settings::rating_country`].
    pub rating_country: Option<String>,
    /// See [`Settings::save_metadata`].
    pub save_metadata: Option<bool>,
    /// See [`Settings::save_wittyinfo`].
    pub save_wittyinfo: Option<bool>,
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
    /// See [`Settings::hw_encoders`].
    pub hw_encoders: Option<String>,
    /// See [`Settings::remote_control`].
    pub remote_control: Option<bool>,
    /// See [`Settings::remote_streaming`].
    pub remote_streaming: Option<RemoteStreaming>,
    /// See [`Settings::syncplay_create`].
    pub syncplay_create: Option<SyncplayCreate>,
    /// See [`Settings::library_grouping`].
    pub library_grouping: Option<LibraryGrouping>,
    /// See [`Settings::playback`].
    pub playback: Option<PlaybackSettingsChange>,
    /// See [`Settings::metadata`].
    pub metadata: Option<MetadataSettingsChange>,
    /// See [`Settings::lyrics_online`].
    pub lyrics_online: Option<bool>,
    /// See [`Settings::lyrics_lrclib`].
    pub lyrics_lrclib: Option<bool>,
    /// See [`Settings::lyrics_mirror`]. The caller has checked the address.
    pub lyrics_mirror: Option<String>,
    /// A Musixmatch key, or empty to take it away.
    pub lyrics_musixmatch_key: Option<String>,
    /// See [`Settings::karaoke_auto`].
    pub karaoke_auto: Option<String>,
    /// See [`Settings::karaoke_cache_mb`]: 100 to 1000000.
    pub karaoke_cache_mb: Option<u32>,
    /// See [`Settings::karaoke_library`].
    pub karaoke_library: Option<String>,
    /// See [`Settings::karaoke_device`].
    pub karaoke_device: Option<String>,
}

/// The one of `allowed` that `value` is, else the first.
fn one_of(value: Option<String>, allowed: &[&'static str]) -> &'static str {
    let found = value.and_then(|v| allowed.iter().find(|a| **a == v).copied());
    found.unwrap_or_else(|| allowed.first().copied().unwrap_or_default())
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

fn set(c: &Connection, key: &str, value: &str) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, value])?;
    Ok(())
}

/// The custom agents that are kept.
fn agents(c: &Connection) -> Result<Vec<KeptAgent>, Error> {
    Ok(get(c, AGENTS)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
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
            parents_pin_set: get(c, PARENTS_PIN)?.is_some_and(|v| !v.is_empty()),
            rating_country: crate::ratings::rating_country(get(c, RATING_COUNTRY)?.as_deref()),
            save_metadata: get(c, SAVE_METADATA)?.is_none_or(|v| v == "true"),
            save_wittyinfo: get(c, SAVE_WITTYINFO)?.is_none_or(|v| v == "true"),
            no_poster: match get(c, NO_POSTER)?.as_deref() {
                Some("title") => "title",
                Some("none") => "none",
                _ => "frame",
            },
            offline_cache_gb: get(c, OFFLINE_CACHE_GB)?
                .and_then(|v| v.parse().ok())
                .filter(|gb| (1..=100_000).contains(gb))
                .unwrap_or(OFFLINE_CACHE_DEFAULT_GB),
            tmdb_key_set: has(c, TMDB_KEY)?,
            tvdb_key_set: has(c, TVDB_KEY)?,
            tvdb_pin_set: has(c, TVDB_PIN)?,
            guide_key_set: has(c, GUIDE_KEY)?,
            update_check: get(c, UPDATE_CHECK)?.is_none_or(|v| v != "0"),
            hw_encoders: get(c, HW_ENCODERS)?.unwrap_or_else(|| "auto".into()),
            remote_control: get(c, REMOTE_CONTROL)?.is_none_or(|v| v != "0"),
            remote_streaming: match get(c, REMOTE_STREAMING)?.as_deref() {
                Some("robust") => RemoteStreaming::Robust,
                _ => RemoteStreaming::Standard,
            },
            library_grouping: LibraryGrouping::of(get(c, LIBRARY_GROUPING)?.as_deref()),
            syncplay_create: match get(c, SYNCPLAY_CREATE)?.as_deref() {
                Some("adults") => SyncplayCreate::Adults,
                Some("admins") => SyncplayCreate::Admins,
                _ => SyncplayCreate::Everyone,
            },
            playback: {
                let away = prefs::away_limits(c)?;
                let kept = get(c, PLAYBACK)?.and_then(|v| serde_json::from_str::<PlaybackSettings>(&v).ok());
                PlaybackSettings {
                    remote_max_height: away.max_height,
                    remote_max_kbps: away.max_kbps,
                    ..kept.unwrap_or_default()
                }
            },
            metadata: MetadataSettings {
                tvmaze: get(c, TVMAZE)?.is_none_or(|v| v != "0"),
                wikidata: get(c, WIKIDATA)?.is_none_or(|v| v != "0"),
                anime_titles: AnimeTitles::of(get(c, ANIME_TITLES)?.as_deref()),
                agents: shown(agents(c)?),
            },
            lyrics_online: get(c, LYRICS_ONLINE)?.is_some_and(|v| v == "1"),
            lyrics_lrclib: get(c, LYRICS_LRCLIB)?.is_none_or(|v| v != "0"),
            lyrics_mirror: get(c, LYRICS_MIRROR)?.unwrap_or_default(),
            lyrics_musixmatch_key_set: has(c, LYRICS_MUSIXMATCH_KEY)?,
            karaoke_auto: one_of(get(c, KARAOKE_AUTO)?, &KARAOKE_AUTOS),
            karaoke_cache_mb: get(c, KARAOKE_CACHE_MB)?
                .and_then(|v| v.parse().ok())
                .filter(|mb| (100..=1_000_000).contains(mb))
                .unwrap_or(KARAOKE_CACHE_DEFAULT_MB),
            karaoke_library: one_of(get(c, KARAOKE_LIBRARY)?, &KARAOKE_LIBRARIES),
            karaoke_device: one_of(get(c, KARAOKE_DEVICE)?, &KARAOKE_DEVICES),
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

fn yes(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

impl Core {
    /// Whether the server looks for new releases by itself. A flag the settings change keeps up to date, so asking
    /// costs nothing and nothing reads the database.
    pub fn update_check_enabled(&self) -> bool {
        self.inner.update_check.load(Ordering::Relaxed)
    }

    /// Every setting.
    pub async fn settings(&self) -> Result<Settings, Error> {
        self.inner.db.read(Settings::read).await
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
                    agents: key(AGENTS)?,
                })
            })
            .await
    }

    /// The choices about online lyrics, with the key. Never answer a person with it.
    pub async fn lyrics_keys(&self) -> Result<LyricsKeys, Error> {
        self.inner
            .db
            .read(|c| {
                let s = Settings::read(c)?;
                Ok(LyricsKeys {
                    online: s.lyrics_online,
                    lrclib: s.lyrics_lrclib,
                    mirror: s.lyrics_mirror,
                    musixmatch_key: get(c, LYRICS_MUSIXMATCH_KEY)?.unwrap_or_default(),
                })
            })
            .await
    }

    /// The header a custom agent would be kept with, for trying it: the one given, or the one kept for its id.
    pub async fn agent_header(&self, agent: MetadataAgentChange) -> Result<String, Error> {
        self.inner.db.read(move |c| header_to_try(&agent, &agents(c)?)).await
    }

    /// Changes all of these settings, or none when one can't be used.
    pub async fn change_settings(&self, change: SettingsChange) -> Result<Settings, Error> {
        let keys = [
            (TMDB_KEY, change.tmdb_key.map(|k| clean_key(k, "/tmdbKey")).transpose()?),
            (TVDB_KEY, change.tvdb_key.map(|k| clean_key(k, "/tvdbKey")).transpose()?),
            (TVDB_PIN, change.tvdb_pin.map(|k| clean_key(k, "/tvdbPin")).transpose()?),
            (GUIDE_KEY, change.guide_key.map(|k| clean_key(k, "/guideKey")).transpose()?),
            (
                LYRICS_MUSIXMATCH_KEY,
                change.lyrics_musixmatch_key.map(|k| clean_key(k, "/lyricsMusixmatchKey")).transpose()?,
            ),
        ];
        let pin = match change.parents_pin {
            Some(pin) if pin.is_empty() => Some(String::new()),
            Some(pin) if (4..=12).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()) => {
                Some(self.inner.passwords.hash(pin).await?)
            }
            Some(_) => return Err(Error::invalid("/parentsPin", "The PIN is four to twelve digits.")),
            None => None,
        };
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
                set(tx, SAVE_METADATA, yes(on))?;
            }
            if let Some(on) = change.save_wittyinfo {
                set(tx, SAVE_WITTYINFO, yes(on))?;
            }
            for (key, field, value, allowed) in [
                (KARAOKE_AUTO, "/karaokeAuto", change.karaoke_auto, &KARAOKE_AUTOS[..]),
                (KARAOKE_LIBRARY, "/karaokeLibrary", change.karaoke_library, &KARAOKE_LIBRARIES[..]),
                (KARAOKE_DEVICE, "/karaokeDevice", change.karaoke_device, &KARAOKE_DEVICES[..]),
            ] {
                if let Some(value) = value {
                    if !allowed.contains(&value.as_str()) {
                        return Err(Error::invalid(field, format!("It is one of: {}.", allowed.join(", "))));
                    }
                    set(tx, key, &value)?;
                }
            }
            if let Some(mb) = change.karaoke_cache_mb {
                if !(100..=1_000_000).contains(&mb) {
                    return Err(Error::invalid("/karaokeCacheMb", "It is from 100 to 1000000 megabytes."));
                }
                set(tx, KARAOKE_CACHE_MB, &mb.to_string())?;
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
            for (name, key) in &keys {
                if let Some(key) = key {
                    set(tx, name, key)?;
                }
            }
            if let Some(on) = change.update_check {
                set(tx, UPDATE_CHECK, one(on))?;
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
            if let Some(on) = change.lyrics_online {
                set(tx, LYRICS_ONLINE, one(on))?;
            }
            if let Some(on) = change.lyrics_lrclib {
                set(tx, LYRICS_LRCLIB, one(on))?;
            }
            if let Some(address) = change.lyrics_mirror {
                set(tx, LYRICS_MIRROR, address.trim())?;
            }
            if let Some(mode) = change.remote_streaming {
                set(tx, REMOTE_STREAMING, if mode == RemoteStreaming::Robust { "robust" } else { "standard" })?;
            }
            if let Some(grouping) = change.library_grouping {
                set(tx, LIBRARY_GROUPING, grouping.word())?;
            }
            if let Some(who) = change.syncplay_create {
                let who = match who {
                    SyncplayCreate::Everyone => "everyone",
                    SyncplayCreate::Adults => "adults",
                    SyncplayCreate::Admins => "admins",
                };
                set(tx, SYNCPLAY_CREATE, who)?;
            }
            if let Some(change) = change.playback {
                let away_changes = change.remote_max_height.is_some() || change.remote_max_kbps.is_some();
                let now = was.playback.changed(change)?;
                if away_changes {
                    let away = AwayLimits { max_height: now.remote_max_height, max_kbps: now.remote_max_kbps };
                    prefs::set_away_limits(tx, away)?;
                }
                set(tx, PLAYBACK, &now.to_keep()?)?;
            }
            if let Some(change) = change.metadata {
                if let Some(on) = change.tvmaze {
                    set(tx, TVMAZE, one(on))?;
                }
                if let Some(on) = change.wikidata {
                    set(tx, WIKIDATA, one(on))?;
                }
                if let Some(titles) = change.anime_titles {
                    set(tx, ANIME_TITLES, titles.word())?;
                }
                if let Some(list) = change.agents {
                    let list = kept_agents(&list, &agents(tx)?)?;
                    set(tx, AGENTS, &serde_json::to_string(&list).map_err(|e| Error::Kept(e.to_string()))?)?;
                }
            }
            if let Some(pin) = pin {
                set(tx, PARENTS_PIN, &pin)?;
            }
            Settings::read(tx)
        });
        let settings = write.await?;
        self.inner.update_check.store(settings.update_check, Ordering::Relaxed);
        self.tell(Change::Server);
        Ok(settings)
    }
}
