// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a backup can hold, what each table belongs to, which folders are taken from, and the backups kept.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Error, Folders, MANIFEST_NAME, crypt::CryptHeader, module_data, zipsafe};

/// One of the things a backup can hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    /// Its name in commands and requests.
    pub id: &'static str,
    /// Its name for people.
    pub label: &'static str,
    /// What it holds, in a sentence or two.
    pub desc: &'static str,
    /// Whether it is included unless someone says otherwise.
    pub default: bool,
    /// Parts it makes no sense without.
    pub needs: &'static [&'static str],
    /// Whether it holds database tables.
    pub has_tables: bool,
}

pub(crate) const LIBRARY: &str = "library";
pub(crate) const SETTINGS: &str = "settings";
pub(crate) const USERS: &str = "users";
pub(crate) const HISTORY: &str = "history";
pub(crate) const CHANNELS: &str = "channels";
pub(crate) const ARTWORK: &str = "artwork";
pub(crate) const MODULES: &str = "modules";
pub(crate) const META_FILES: &str = "metadatafiles";
pub(crate) const LYRICS: &str = "lyrics";
pub(crate) const RECORDINGS: &str = "recordings";

/// The parts included unless someone says otherwise. Lyrics corrections and recordings are left out unless asked for.
pub const DEFAULT_PARTS: [&str; 8] = [LIBRARY, SETTINGS, USERS, HISTORY, CHANNELS, ARTWORK, MODULES, META_FILES];

const ALL: [Part; 10] = [
    Part {
        id: LIBRARY,
        label: "Libraries and metadata",
        desc: "Your libraries, and everything known about what's in them: titles, matches, edits, locks and history, \
               and the karaoke stems you uploaded. The media files themselves are never in a backup.",
        default: true,
        needs: &[],
        has_tables: true,
    },
    Part {
        id: SETTINGS,
        label: "Settings",
        desc: "Everything under Settings, your server's name and logo, and your own themes.",
        default: true,
        needs: &[],
        has_tables: true,
    },
    Part {
        id: USERS,
        label: "Accounts and profiles",
        desc: "Everyone's name, profile and password (kept only as a hash). Sign-ins are never in a backup: after a \
               restore, everyone signs in again.",
        default: true,
        needs: &[],
        has_tables: true,
    },
    Part {
        id: HISTORY,
        label: "Watch history and personal data",
        desc: "Progress, what's been watched, favorites, ratings, playlists, collections, the house's list, notes and share links.",
        default: true,
        needs: &[LIBRARY, USERS],
        has_tables: true,
    },
    Part {
        id: CHANNELS,
        label: "Channels and TV",
        desc: "WittyTV channels, tuners, the guide, scheduled recordings, bumpers and channel logos.",
        default: true,
        needs: &[LIBRARY],
        has_tables: true,
    },
    Part {
        id: ARTWORK,
        label: "Artwork",
        desc: "Posters, backdrops and logos the server has saved. They can be fetched again, so leave this out if \
               space is tight.",
        default: true,
        needs: &[],
        has_tables: false,
    },
    Part {
        id: MODULES,
        label: "Module settings",
        desc: "Which modules you have and what each one keeps. The files a module keeps can hold keys, so they're only \
               in a backup with a password. Their programs aren't kept: they install again from their signed releases.",
        default: true,
        needs: &[],
        has_tables: true,
    },
    Part {
        id: META_FILES,
        label: "Metadata files",
        desc: "The folder of text files for fixing titles by hand, if you've made one. It stays readable inside the \
               ZIP unless you set a password.",
        default: true,
        needs: &[],
        has_tables: false,
    },
    Part {
        id: LYRICS,
        label: "Lyrics corrections",
        desc: "Lyrics an admin typed or chose on this server. Left out unless you ask, because they're the words of \
               songs.",
        default: false,
        needs: &[LIBRARY, USERS],
        has_tables: true,
    },
    Part {
        id: RECORDINGS,
        label: "TV recordings",
        desc: "Recordings kept in the data folder. These can be very large.",
        default: false,
        needs: &[CHANNELS],
        has_tables: false,
    },
];

/// Every part, in the order they're offered.
pub fn parts() -> &'static [Part] {
    &ALL
}

pub(crate) fn part_by_id(id: &str) -> Option<&'static Part> {
    ALL.iter().find(|p| p.id == id)
}

/// Checks a list of part IDs against what exists, and returns it in order.
pub fn clean_parts<S: AsRef<str>>(ids: &[S]) -> Result<Vec<&'static str>, Error> {
    for id in ids {
        if part_by_id(id.as_ref()).is_none() {
            return Err(Error::Failed(format!("There's no such part of a backup: \"{}\".", id.as_ref())));
        }
    }
    let out: Vec<&'static str> =
        ALL.iter().filter(|p| ids.iter().any(|id| id.as_ref() == p.id)).map(|p| p.id).collect();
    if out.is_empty() {
        return Err(Error::Failed("Choose at least one thing to include.".into()));
    }
    Ok(out)
}

/// The parts that are on unless someone says otherwise.
pub fn default_parts() -> Vec<&'static str> {
    DEFAULT_PARTS.to_vec()
}

/// Which part each database table belongs to. A table nobody has chosen for isn't in any backup, which is the safe
/// direction, and the test `every_table_is_classified` fails until someone chooses.
pub const TABLE_PARTS: &[(&str, &str)] = &[
    ("libraries", LIBRARY),
    ("library_folders", LIBRARY),
    ("settings", SETTINGS),
    // Remote access's choices and its last reachability check. A restore always leaves remote access off.
    ("remote_state", SETTINGS),
    // Peer to peer: the owner's choices (off after a restore), and the server's peer key, so devices that know this
    // server still know it after a restore, as its one identity does. The key is only in a backup with a password.
    ("p2p_settings", SETTINGS),
    ("p2p_identity", SETTINGS),
    // The codes that let friends' servers in through this one's relay, and the servers that came in with them. They name
    // this server by its key, so they come back with it or not at all.
    ("p2p_relay_codes", SETTINGS),
    ("p2p_relay_servers", SETTINGS),
    // The devices allowed to connect privately: each belongs to an account, as sign-in devices do.
    ("p2p_devices", USERS),
    // The devices an administrator shut out: a restore must not let them back in.
    ("p2p_removed", USERS),
    // Which notifications each person turned off.
    ("notify_muted", USERS),
    // Their quiet hours, and what a locked screen shows.
    ("notify_people", USERS),
    ("accounts", USERS),
    // An administrator's own email and webhook. Without a password, the webhook's address and secret are left out.
    ("notify_channels", USERS),
    // What each child played each day, and the extra time a parent gave: personal, like watch history.
    ("screen_time", HISTORY),
    // The titles a child asked a parent for, and when it asked.
    ("title_asked", HISTORY),
    ("asked_lately", HISTORY),
    // Which stretches watched away were counted, so that a restore doesn't count one twice.
    ("screen_time_reports", HISTORY),
    // What each child watched and was refused, for whoever looks after them.
    ("profile_watched", HISTORY),
    ("profile_refused", HISTORY),
    ("profile_episodes", HISTORY),
    ("stream_limits", USERS),
    ("module_switches_seen", USERS),
    // The libraries' titles and what is known about them.
    ("library_options", LIBRARY),
    ("items", LIBRARY),
    ("media_files", LIBRARY),
    ("side_files", LIBRARY),
    ("item_pictures", LIBRARY),
    ("item_history", LIBRARY),
    ("item_meta", LIBRARY),
    ("music_names", LIBRARY),
    ("music_tidy_left", LIBRARY),
    ("item_links", LIBRARY),
    ("item_listings", LIBRARY),
    // The seasons of a show nobody here collects.
    ("skipped_seasons", LIBRARY),
    ("match_suggestions", LIBRARY),
    ("library_rules", LIBRARY),
    ("people", LIBRARY),
    ("credits", LIBRARY),
    ("markers", LIBRARY),
    // What was found online about artists.
    ("artist_facts", LIBRARY),
    ("album_lookups", LIBRARY),
    ("canvas_loops", LIBRARY),
    ("canvases", LIBRARY),
    ("logos", LIBRARY),
    ("logo_state", LIBRARY),
    ("playlist_files", LIBRARY),
    ("playlist_songs", LIBRARY),
    ("music_links", LIBRARY),
    ("written_files", LIBRARY),
    ("health_aside", LIBRARY),
    ("describe_kv", LIBRARY),
    ("wittyinfo", LIBRARY),
    ("beside_files", LIBRARY),
    ("title_removals", LIBRARY),
    // What is held on its drive for thirty days, and where, so that it can still be put back.
    ("held_titles", LIBRARY),
    ("library_moves", LIBRARY),
    // The files modules wrote into libraries (only those may they delete), and the content ratings they gave them:
    // no scan finds either again.
    ("module_files", LIBRARY),
    ("file_ratings", LIBRARY),
    // How conversions run, each library's rule, what was already tried, and the transcode manager each library goes to.
    // Without a password the manager's key is left out, and the restore takes neither the connection nor automatic runs.
    ("convert_config", LIBRARY),
    ("convert_memo", LIBRARY),
    ("convert_manager", LIBRARY),
    ("creators", LIBRARY),
    ("library_categories", LIBRARY),
    ("creator_items", LIBRARY),
    ("photo_facts", LIBRARY),
    ("photo_people", LIBRARY),
    // What each account watched and looked for.
    ("progress", HISTORY),
    ("play_log", HISTORY),
    ("stream_bytes", HISTORY),
    ("stream_peak", HISTORY),
    ("item_stats", HISTORY),
    ("recent_searches", HISTORY),
    // Links each account made to share with someone without an account.
    ("share_links", HISTORY),
    ("share_link_items", HISTORY),
    // The places each account marked in books, and where it got to in each title of a disc and in what a module
    // plays by a key of its own.
    ("bookmarks", HISTORY),
    ("disc_titles", HISTORY),
    // Where the discs in the house are, and who borrowed them.
    ("disc_places", LIBRARY),
    ("module_play_places", HISTORY),
    // What each account made: its lists, likes, comments, the creators it follows and what it asked for. Each points at
    // titles as well as at accounts, so it only means something with both.
    ("collections", HISTORY),
    ("collection_items", HISTORY),
    ("collection_proposals", HISTORY),
    ("item_reactions", HISTORY),
    ("wishes", HISTORY),
    ("house_list", HISTORY),
    ("house_votes", HISTORY),
    ("title_notes", HISTORY),
    // What was brought over from another server, so that it can still be taken back.
    ("brought", HISTORY),
    ("brought_changes", HISTORY),
    // The music each account is woken by.
    ("morning_music", HISTORY),
    // The books each account read aloud. Their sound is in the read-aloud folder.
    ("read_alouds", HISTORY),
    // Mixes made from what each person played.
    ("daily_mixes", HISTORY),
    // The songs people chose to have ready to sing to.
    ("karaoke_ahead", HISTORY),
    // The podcasts followed, and where their episodes come from. Files of episodes are fetched again.
    ("podcasts", LIBRARY),
    ("podcast_episodes", LIBRARY),
    ("item_comments", HISTORY),
    ("creator_subs", HISTORY),
    // Which modules there are. A restore turns on none that isn't installed already: see `restore.rs`.
    ("modules", MODULES),
    ("module_stores", MODULES),
    ("module_audit", MODULES),
    ("module_failed", MODULES),
    ("module_kind_labels", MODULES),
    ("module_default_channel", MODULES),
    // What each module keeps through the Host API: its own keys and values go with the modules; its settings (secrets
    // among them) with the settings, and what each person set for themselves with the accounts.
    ("module_store", MODULES),
    // The libraries each module made and holds: with the libraries.
    ("module_libraries", LIBRARY),
    // When each module asked to be woken, and what it noted down about who did what.
    ("module_wakes", MODULES),
    // What each module was told of its own life: with the version it's about.
    ("module_told", MODULES),
    ("module_notes", MODULES),
    // The shape of what each module keeps in its folder: it goes with those files. See `restore.rs`.
    ("module_data_format", MODULES),
    ("module_settings", SETTINGS),
    ("module_person_settings", USERS),
    ("module_person_store", USERS),
    ("log_settings", SETTINGS),
    // The hub in the house. Without a password it is left out, as a webhook is.
    ("notify_home", SETTINGS),
    // Lyrics an admin typed or chose, the timing set for everyone, and each person's own.
    ("lyrics_overrides", LYRICS),
    ("lyrics_shared_offsets", LIBRARY),
    ("lyrics_offsets", HISTORY),
    // What each account turned off being told.
    ("notify_muted", USERS),
    // Their quiet hours, and what a locked screen shows.
    ("notify_people", USERS),
    // How each profile (and everyone) arranged pages and the menu: goes with the accounts.
    ("arrangements", USERS),
    // Each profile's saved views and player settings: with the accounts.
    ("saved_views", USERS),
    ("player_settings", USERS),
    // An administrator's choice for one show: goes with the libraries its number comes from.
    ("show_layouts", LIBRARY),
    // The looks, colours and frame placements each profile (and the server) chose: with the accounts, like arrangements.
    ("screen_choices", USERS),
    // Themes the owner imported, the server's logo, and the pages and menu an administrator saved, with their history.
    ("themes", SETTINGS),
    ("server_logo", SETTINGS),
    ("page_versions", SETTINGS),
    ("page_heads", SETTINGS),
];

/// Tables that stay out of every backup, for a reason:
/// - sign-ins: a backup must not let anyone in, and nobody expects a sign-in to come back.
/// - tasks and conversion runs: what ran on this machine, at that time.
/// - migrations and sqlite's own: the new database has its own.
/// - queues: each belongs to a sign-in, and sign-ins never come back.
/// - scans in progress and answers kept from other services: they belong to this machine's run, and are asked again.
/// - the last update of every module: taking it back needs files a backup leaves out.
/// - hashes of files: read again from the files when asked.
/// - how loud files are and which picture rules a library was read with: found again by a scan.
/// - what modules said failed here lately: about this machine's run.
/// - notifications: what this machine had to say about itself, then.
/// - peer-to-peer invites and codes: short-lived ways in, like sign-ins.
pub const NEVER_TABLES: &[&str] = &[
    "sessions",
    "tasks",
    "task_began",
    "convert_runs",
    "convert_files",
    "migrations",
    "sqlite_sequence",
    "queues",
    "queue_entries",
    "library_scans",
    "room_picks",
    // Asked of the services again.
    "listed_shows",
    "listed_episodes",
    // What this machine's FFmpeg reads, and what was found in files whose names don't say: asked and looked at again.
    "ffmpeg_endings",
    "odd_files",
    // The address of a person's calendar: a way in, which a backup must not bring back after its owner ended it.
    "calendar_links",
    "watch_answers",
    "file_hashes",
    // How loud each file is: read from its tags or measured again.
    "file_loudness",
    // Which picture rules a library was last scanned with: a scan looks again where it is behind.
    "library_artwork_rules",
    // What a module said failed on this machine in the last day.
    "module_reports",
    "listing_checks",
    "notifications",
    // Which devices are told, and where: they go with the sign-ins, which no backup brings back.
    "notify_devices",
    // Invites and codes waiting for a device: short-lived ways in, which a backup must never bring back.
    "p2p_invites",
    "p2p_joins",
    // Who came with each invitation: they go with the invitations.
    "p2p_arrivals",
    // The signed list of relays for everybody: asked for again.
    "p2p_public_relays",
    "module_last_run",
    // Said again by every module that starts. Restoring an older list would forget switches a child's profile has off.
    "module_switches_known",
    // Answers from online lyrics sources and what listening to a song found: both are asked or worked out again.
    "lyrics_cache",
    "lyrics_timing",
];

pub(crate) fn table_part(table: &str) -> Option<&'static str> {
    TABLE_PARTS.iter().find(|(t, _)| *t == table).map(|(_, p)| *p)
}

pub(crate) fn never(table: &str) -> bool {
    NEVER_TABLES.contains(&table)
}

/// Says whether a file is a picture this server serves, from its first bytes.
pub(crate) fn picture_ext(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(".jpg")
    } else if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(".png")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some(".webp")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some(".gif")
    } else {
        None
    }
}

/// Where one kind of file comes from, and where it goes in an archive.
pub(crate) struct Source {
    pub part: &'static str,
    /// In the archive, with the slash.
    pub prefix: &'static str,
    root: fn(&Folders) -> PathBuf,
    check: fn(&str, &[u8]) -> Result<(), &'static str>,
    skip: Option<fn(&str) -> bool>,
}

impl Source {
    pub(crate) fn root(&self, f: &Folders) -> PathBuf {
        (self.root)(f)
    }

    pub(crate) fn check(&self, rel: &str, head: &[u8]) -> Result<(), &'static str> {
        (self.check)(rel, head)
    }

    pub(crate) fn skips(&self, rel: &str) -> bool {
        self.skip.is_some_and(|f| f(rel))
    }

    /// The folder's name in the archive, without the slash.
    pub(crate) fn name(&self) -> &'static str {
        self.prefix.trim_end_matches('/')
    }
}

/// Every folder a backup takes from. Nothing else in the data folder is read: not logs, reports, caches, modules'
/// programs, keys or certificates.
pub(crate) fn sources() -> [Source; 10] {
    let data = |sub: &'static str| -> fn(&Folders) -> PathBuf {
        match sub {
            "branding" => |f| f.data.join("branding"),
            "media-extras" => |f| f.data.join("media-extras"),
            "channel-logos" => |f| f.data.join("channel-logos"),
            "bumpers" => |f| f.data.join("bumpers"),
            "read-aloud" => |f| f.data.join("read-aloud"),
            "metadata" => |f| f.data.join("metadata"),
            "recordings" => |f| f.data.join("recordings"),
            _ => |f| f.data.join("themes"),
        }
    };
    [
        Source {
            part: ARTWORK,
            prefix: "artwork/",
            root: |f| f.images.clone(),
            check: must_be_picture,
            // Small copies, thumbnails and copies made for devices are made again when they are asked for.
            skip: Some(|rel| rel.starts_with("small-") || rel.starts_with("cache/") || rel.starts_with("offline/")),
        },
        Source { part: SETTINGS, prefix: "branding/", root: data("branding"), check: must_be_picture, skip: None },
        Source {
            part: CHANNELS,
            prefix: "channel-logos/",
            root: data("channel-logos"),
            check: must_be_picture,
            skip: None,
        },
        // Uploaded stems are the owner's only copy. What the server made beside them can be made again.
        Source {
            part: LIBRARY,
            prefix: "media-extras/",
            root: data("media-extras"),
            check: uploaded_stem,
            skip: Some(|rel| !is_uploaded_stem(rel)),
        },
        // Nobody can read it to a child the same way twice.
        Source {
            part: HISTORY,
            prefix: "read-aloud/",
            root: data("read-aloud"),
            check: read_aloud,
            skip: Some(|rel| !rel.ends_with(".m4a")),
        },
        Source { part: CHANNELS, prefix: "bumpers/", root: data("bumpers"), check: not_a_program, skip: None },
        Source { part: META_FILES, prefix: "metadata/", root: data("metadata"), check: metadata_file, skip: None },
        Source { part: RECORDINGS, prefix: "recordings/", root: data("recordings"), check: not_a_program, skip: None },
        Source {
            part: SETTINGS,
            prefix: "themes/",
            root: data("themes"),
            check: must_be_zip_name,
            skip: Some(|rel| rel.contains('/')),
        },
        // Which files of a module's folder are taken is told by `module_data::files`.
        Source {
            part: MODULES,
            prefix: "module-data/",
            root: module_data::root,
            check: module_data::check,
            skip: None,
        },
    ]
}

/// Whether a file under `media-extras` is one an administrator uploaded for a song, or the note of which file it was
/// for: `<song>/stems/<file>`.
fn is_uploaded_stem(rel: &str) -> bool {
    let mut parts = rel.split('/');
    matches!((parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(_), Some("stems"), Some(file), None) if !file.starts_with('.'))
}

fn uploaded_stem(rel: &str, head: &[u8]) -> Result<(), &'static str> {
    let sound = matches!(ext(rel).as_str(), "flac" | "wav" | "m4a" | "mp3" | "ogg" | "opus" | "aac" | "webm" | "mp4");
    if !sound && !rel.ends_with("/for.txt") {
        return Err("only sound files belong with a song's stems");
    }
    not_a_program(rel, head)
}

fn read_aloud(rel: &str, head: &[u8]) -> Result<(), &'static str> {
    if rel.contains('/') || ext(rel) != "m4a" {
        return Err("only sound files belong with the books read aloud");
    }
    not_a_program(rel, head)
}

/// Finds which rules a name in an archive falls under, and the rest of the name.
pub(crate) fn source_for(name: &str) -> Option<(Source, &str)> {
    sources().into_iter().find_map(|s| {
        let rest = name.strip_prefix(s.prefix).filter(|r| !r.is_empty())?;
        Some((s, rest))
    })
}

/// Can never come out of an archive, whichever folder they say they're for: nothing in a backup is a program or a web
/// page.
const PROGRAM_EXTENSIONS: &[&str] = &[
    "exe", "dll", "so", "dylib", "bat", "cmd", "com", "ps1", "psm1", "sh", "bash", "py", "pyc", "rb", "pl", "php",
    "js", "mjs", "cjs", "html", "htm", "xhtml", "svg", "jar", "class", "app", "msi", "msix", "scr", "lnk", "url",
    "desktop", "hta", "vbs", "wsf", "wasm", "pif", "cpl", "sys", "drv", "service", "plist", "deb", "rpm", "pkg", "dmg",
];

fn ext(rel: &str) -> String {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    base.rfind('.').map(|i| base[i + 1..].to_lowercase()).unwrap_or_default()
}

fn check_program_name(rel: &str) -> Result<(), &'static str> {
    if PROGRAM_EXTENSIONS.contains(&ext(rel).as_str()) {
        return Err("programs and web pages can't be in a backup");
    }
    Ok(())
}

fn must_be_picture(rel: &str, head: &[u8]) -> Result<(), &'static str> {
    check_program_name(rel)?;
    picture_ext(head).map(drop).ok_or("it should be a picture, and isn't a JPEG, PNG, WebP or GIF")
}

pub(crate) fn not_a_program(rel: &str, head: &[u8]) -> Result<(), &'static str> {
    check_program_name(rel)?;
    // Windows, Linux, macOS and script programs, whatever they're called.
    let program = head.starts_with(b"MZ\x90\x00")
        || head.starts_with(b"\x7fELF")
        || head.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
        || head.starts_with(&[0xce, 0xfa, 0xed, 0xfe])
        || head.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
        || head.starts_with(b"#!");
    if program { Err("it's a program") } else { Ok(()) }
}

fn metadata_file(rel: &str, head: &[u8]) -> Result<(), &'static str> {
    check_program_name(rel)?;
    match ext(rel).as_str() {
        "json" | "txt" => Ok(()),
        "jpg" | "jpeg" | "png" | "webp" | "gif" => {
            picture_ext(head).map(drop).ok_or("it's named as a picture, and isn't one")
        }
        _ => Err("only text files and pictures belong in the metadata folder"),
    }
}

fn must_be_zip_name(rel: &str, head: &[u8]) -> Result<(), &'static str> {
    if rel.contains('/') || ext(rel) != "zip" {
        return Err("a theme is one ZIP file");
    }
    if head.starts_with(b"PK") { Ok(()) } else { Err("it isn't a ZIP file") }
}

/// Reads the first bytes of a file.
pub(crate) fn read_head(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut head = vec![0; 16];
    let n = fs::File::open(path).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    head.truncate(n);
    head
}

/// Calls `f` for each ordinary file under `root`, in name order. Links and other special files are skipped: they would
/// lead somewhere else, and a restore wouldn't take them. A folder that isn't there has nothing in it.
pub(crate) fn walk_regular(root: &Path, mut f: impl FnMut(&str, u64) -> Result<(), Error>) -> Result<(), Error> {
    fn go(dir: &Path, rel: &str, f: &mut dyn FnMut(&str, u64) -> Result<(), Error>) -> Result<(), Error> {
        let Ok(read) = fs::read_dir(dir) else { return Ok(()) };
        let mut entries: Vec<_> = read.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
            let Some(name) = e.file_name().to_str().map(str::to_owned) else { continue };
            let rel = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if meta.is_dir() {
                go(&e.path(), &rel, f)?;
            } else if meta.is_file() {
                f(&rel, meta.len())?;
            }
        }
        Ok(())
    }
    go(root, "", &mut f)
}

/// What the manifest says about one part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartSummary {
    /// The part.
    pub id: String,
    /// Files taken for it.
    #[serde(default)]
    pub files: u64,
    /// Their size.
    #[serde(default)]
    pub bytes: u64,
}

/// One file in an archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Its name in the archive.
    pub path: String,
    /// The part it belongs to; empty for the database.
    pub part: String,
    /// Its size.
    pub size: u64,
    /// Its SHA-256, in hex.
    pub sha256: String,
}

/// Describes an archive: what made it, what's in it, and a hash of each file. The hashes catch damage. They can't prove
/// nobody changed the archive on purpose, as anyone can write new ones: only a password can do that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The layout of the archive.
    pub format: u32,
    /// Always "WittyMediaServer".
    pub app: String,
    /// The version that made it.
    #[serde(rename = "serverVersion")]
    pub server_version: String,
    /// When, in seconds since 1970.
    pub created: i64,
    /// The step each area of the database (see wms-db's migrations) was at when it was made: the core's, the library's
    /// and every other area's, each counting its own.
    pub areas: std::collections::BTreeMap<String, i64>,
    /// Made with a password, and holds secrets.
    #[serde(default)]
    pub protected: bool,
    /// Made by the schedule.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// What was asked for and found.
    #[serde(default)]
    pub parts: Vec<PartSummary>,
    /// Each file. Left out of the outer manifest of a protected archive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileEntry>,
    /// Where the data folder was, to point recordings at the new one.
    #[serde(default, rename = "dataDir", skip_serializing_if = "String::is_empty")]
    pub data_dir: String,
    /// How the payload is protected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crypt: Option<CryptHeader>,
}

/// A backup kept on this server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Info {
    /// Its file's name.
    pub name: String,
    /// Its size.
    pub size: u64,
    /// When it was made, in seconds since 1970.
    pub created: i64,
    /// Made by the schedule.
    pub auto: bool,
    /// Protected with a password.
    pub protected: bool,
    /// The version that made it, when known.
    pub version: Option<String>,
    /// Kept in the folder an administrator chose, not the data folder.
    pub elsewhere: bool,
}

/// Names of backups this crate makes. Anything else in the folder isn't listed, can't be opened or deleted through
/// here, and so a path can't be passed in as a name.
pub(crate) const NAME_PREFIX: &str = "wms-backup-";
pub(crate) const AUTO_PREFIX: &str = "wms-backup-auto-";
pub(crate) const NAME_SUFFIX: &str = ".zip";

/// Says whether a name is one of this folder's backups, and nothing cleverer.
pub fn valid_name(name: &str) -> bool {
    name.starts_with(NAME_PREFIX)
        && name.ends_with(NAME_SUFFIX)
        && name.len() <= 120
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        && !name.contains("..")
}

pub(crate) fn path_of(f: &Folders, name: &str) -> Result<PathBuf, Error> {
    let none = || Error::Failed("There's no such backup.".into());
    if !valid_name(name) {
        return Err(none());
    }
    f.archive_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_file()))
        .ok_or_else(none)
}

/// Reads the outer manifest of an archive, with limits, for a listing.
pub(crate) fn peek_manifest(path: &Path) -> Option<Manifest> {
    const LISTED: u64 = 16 << 20;
    let mut archive = zip::ZipArchive::new(fs::File::open(path).ok()?).ok()?;
    if archive.len() > 8 {
        return None;
    }
    let file = archive.by_name(MANIFEST_NAME).ok()?;
    if file.size() > LISTED {
        return None;
    }
    serde_json::from_reader(std::io::Read::take(file, LISTED)).ok()
}

/// The backups in the folder, newest first.
pub fn list(f: &Folders) -> Vec<Info> {
    let mut out: Vec<Info> = Vec::new();
    let dirs = f.archive_dirs();
    for (i, dir) in dirs.iter().enumerate() {
        let Ok(read) = fs::read_dir(dir) else { continue };
        for e in read.filter_map(Result::ok) {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else { continue };
            // The same name in both: the chosen folder's is the one path_of finds.
            if !valid_name(&name) || out.iter().any(|b| b.name == name) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            let mut info = Info {
                auto: name.starts_with(AUTO_PREFIX),
                name,
                size: meta.len(),
                created: modified,
                protected: false,
                version: None,
                elsewhere: i == 0 && dirs.len() > 1,
            };
            if let Some(m) = peek_manifest(&e.path()) {
                (info.created, info.protected, info.version) = (m.created, m.crypt.is_some(), Some(m.server_version));
            }
            out.push(info);
        }
    }
    out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| copy_number(&b.name).cmp(&copy_number(&a.name))));
    out
}

/// Which of the archives made in one second a name is: 1 for the first, `n` for the one named `…-n.zip`. Newer
/// archives of one second have higher numbers, which their names alone don't sort right (`-2.zip` is before `.zip`).
fn copy_number(name: &str) -> (String, u32) {
    let stem = name.strip_suffix(NAME_SUFFIX).unwrap_or(name);
    if let Some((head, tail)) = stem.rsplit_once('-')
        && tail.len() < 6
        && let Ok(n) = tail.parse::<u32>()
    {
        return (head.to_owned(), n);
    }
    (stem.to_owned(), 1)
}

/// Removes a backup from the folder.
pub fn delete(f: &Folders, name: &str) -> Result<(), Error> {
    Ok(fs::remove_file(path_of(f, name)?)?)
}

/// Reads the mark in a scheduled backup's name: `None` for one made before names carried a mark, or by a server that
/// has none.
fn auto_owner(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(AUTO_PREFIX)?;
    let tag = rest.get(..9)?;
    let valid = tag.starts_with('s')
        && rest.as_bytes().get(9) == Some(&b'-')
        && tag[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    valid.then_some(tag)
}

/// Keeps the newest few scheduled backups. Ones someone made by hand are theirs.
///
/// Only this server's own are counted and removed: the ones whose names carry its mark. A folder can be shared
/// ([`crate::check_folder`] accepts one another server has marked), and two servers that each took every scheduled
/// backup for their own would remove each other's. One with no mark in its name was made before names carried one: it
/// is this server's while nobody else's are in the folder, and nobody's to remove once someone else's are, since it
/// can't be told whose it was.
pub fn prune(f: &Folders, keep: usize) -> Vec<String> {
    let keep = keep.max(1);
    let all = list(f);
    let mine = f.owner.as_deref();
    let shared = all.iter().any(|b| b.auto && auto_owner(&b.name).is_some_and(|o| Some(o) != mine));
    let mut removed = Vec::new();
    let mut n = 0;
    for b in all.iter().filter(|b| b.auto) {
        let owner = auto_owner(&b.name);
        if owner != mine && (owner.is_some() || shared) {
            continue;
        }
        n += 1;
        if n > keep && delete(f, &b.name).is_ok() {
            removed.push(b.name.clone());
        }
    }
    removed
}

/// Says why a name inside an archive can't be used, as an error.
pub(crate) fn check_name(name: &str) -> Result<(), Error> {
    match zipsafe::unsafe_name(name.strip_suffix('/').unwrap_or(name)) {
        Some(why) => Err(crate::refused(name, why)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_are_in_order_and_the_defaults_are_the_documented_ones() {
        let ids: Vec<_> = parts().iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            [
                "library",
                "settings",
                "users",
                "history",
                "channels",
                "artwork",
                "modules",
                "metadatafiles",
                "lyrics",
                "recordings"
            ]
        );
        let defaults: Vec<_> = parts().iter().filter(|p| p.default).map(|p| p.id).collect();
        assert_eq!(defaults, DEFAULT_PARTS);
        assert!(
            !parts().iter().any(|p| p.id == "lyrics" && p.default)
                && !parts().iter().any(|p| p.id == "recordings" && p.default)
        );
        assert_eq!(clean_parts(&["users", "library", "users"]).expect("clean"), ["library", "users"]);
        assert!(clean_parts(&["nonsense"]).is_err());
        assert!(clean_parts::<&str>(&[]).is_err());
    }

    #[test]
    fn archives_of_one_second_list_newest_first() {
        let mut names =
            ["wms-backup-20260101-000000.zip", "wms-backup-20260101-000000-3.zip", "wms-backup-20260101-000000-2.zip"];
        names.sort_by_key(|n| std::cmp::Reverse(copy_number(n)));
        assert_eq!(
            names,
            ["wms-backup-20260101-000000-3.zip", "wms-backup-20260101-000000-2.zip", "wms-backup-20260101-000000.zip"]
        );
        assert_eq!(copy_number("wms-backup-20260101-000000.zip").1, 1);
    }

    #[test]
    fn names_that_are_not_backups_are_not_found() {
        assert!(valid_name("wms-backup-20260101-000000.zip"));
        for bad in [
            "../wms-backup-1.zip",
            "wms-backup-A.zip",
            "other.zip",
            "wms-backup-1.zip/x",
            "wms-backup-..zip",
            "wms-backup-a b.zip",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn what_is_in_a_folder_must_be_what_it_says() {
        assert!(must_be_picture("a.png", b"\x89PNG\r\n\x1a\n").is_ok());
        assert!(must_be_picture("a.png", b"not a picture").is_err());
        assert!(must_be_picture("a.svg", b"\x89PNG\r\n\x1a\n").is_err());
        assert!(not_a_program("a.mp4", b"\x7fELF").is_err());
        assert!(not_a_program("a.mp4", b"#!/bin/sh").is_err());
        assert!(not_a_program("a.mp4", b"\0\0\0\x18ftyp").is_ok());
        assert!(metadata_file("a/b.json", b"{}").is_ok());
        assert!(metadata_file("a.exe", b"").is_err());
        assert!(must_be_zip_name("t.zip", b"PK\x03\x04").is_ok());
        assert!(must_be_zip_name("a/t.zip", b"PK").is_err());
    }
}
