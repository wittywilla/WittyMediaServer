// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Remote Protocol's messages: one client controlling another through the server. Within a version, messages only
//! gain fields.

use serde::{Deserialize, Serialize};

/// The protocol version this server speaks.
pub const VERSION: u32 = 1;
/// The oldest version it still accepts from a client.
pub const MIN_VERSION: u32 = 1;

/// Kinds of device. A client that is none of these says "other".
pub const KINDS: [&str; 6] = ["web", "tv", "phone", "tablet", "desktop", "other"];

/// Features a device can say it has. One it doesn't name is never asked of it.
pub const FEATURES: [&str; 8] = ["seek", "volume", "queue", "audio", "subtitles", "navigate", "rate", "type"];

/// The kinds of item a device can say it plays. Films, episodes and extras are all videos, and music is audio.
pub const MEDIA_KINDS: [&str; 11] = [
    "video",
    "audio",
    "dvd-iso",
    "dvd-folder",
    "bluray-iso",
    "bluray-folder",
    "cd-image",
    "book",
    "radio",
    "game",
    "photo",
];

/// The keys a TV interface is driven with.
pub const NAVIGATE_KEYS: [&str; 9] = ["up", "down", "left", "right", "select", "back", "home", "menu", "playpause"];

/// The longest text a type command puts into a field, in characters.
pub const MAX_TEXT_CHARS: usize = 500;

/// The playback states a device reports.
pub const STATUSES: [&str; 4] = ["idle", "playing", "paused", "buffering"];

/// The longest device or controller name, in bytes.
pub const MAX_NAME_LEN: usize = 60;
/// The most items in a queue.
pub const MAX_QUEUE_ITEMS: usize = 200;
/// The most sound or subtitle tracks a device lists.
pub const MAX_TRACKS: usize = 64;
/// The most controls a device lists for what it has open.
pub const MAX_ACTIONS: usize = 32;
const MAX_LABEL_LEN: usize = 80;
const MAX_ID_LEN: usize = 64;

/// What a device says it can do, and after [`Capabilities::negotiate`] what the server will ask of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// The kinds of item it plays.
    #[serde(default)]
    pub media_kinds: Vec<String>,
    /// The features it has.
    #[serde(default)]
    pub features: Vec<String>,
}

impl Capabilities {
    /// Keeps what both sides know. A newer client's features this server has never heard of are dropped, so nothing is
    /// ever sent that neither side can describe.
    pub fn negotiate(&self) -> Capabilities {
        let keep = |known: &[&str], said: &[String]| {
            known.iter().filter(|k| said.iter().any(|s| s == *k)).map(|k| (*k).to_owned()).collect()
        };
        Capabilities { media_kinds: keep(&MEDIA_KINDS, &self.media_kinds), features: keep(&FEATURES, &self.features) }
    }

    /// Whether a feature was agreed.
    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    /// Whether a kind of item was agreed.
    pub fn plays(&self, kind: &str) -> bool {
        self.media_kinds.iter().any(|k| k == kind)
    }
}

/// Who asked, for the device to show ("Sam is playing this on the TV").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sender {
    /// The account's name.
    pub user_name: String,
    /// The device it was sent from, when it was sent from one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device_id: String,
}

fn zero_i64(v: &i64) -> bool {
    *v == 0
}
fn zero_u32(v: &u32) -> bool {
    *v == 0
}
fn zero_usize(v: &usize) -> bool {
    *v == 0
}

/// One thing a device is asked to do. Which fields matter depends on `type`. Options tell "not said" from zero.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    /// The protocol version.
    #[serde(default, skip_serializing_if = "zero_u32")]
    pub v: u32,
    /// Its id, which the device answers with. Made by the server.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// `play`, `pause`, `resume`, `stop`, `seek`, `next`, `previous`, `volume`, `mute`, `audio`, `subtitle`, `rate`,
    /// `navigate`, `type`, or `cast` (only ever sent by a controller: the server turns it into a play for the device it is sent
    /// to, and a stop for the one named in `from`).
    #[serde(rename = "type")]
    pub kind: String,
    /// play: the item.
    #[serde(default, skip_serializing_if = "zero_i64")]
    pub item_id: i64,
    /// play: the queue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<i64>,
    /// play: where in the queue to start.
    #[serde(default, skip_serializing_if = "zero_usize")]
    pub queue_index: usize,
    /// play and seek: where, in seconds from the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_sec: Option<f64>,
    /// seek: or this far from where it is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_sec: Option<f64>,
    /// play and audio: a track's id as the device's own state lists it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    /// play and subtitle: a track's id, or `off` for no subtitles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// volume: 0 to 1. play: how loud it begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f64>,
    /// mute: on or off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    /// rate: 1 is normal speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /// navigate: one of [`NAVIGATE_KEYS`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// type: all the field that has the focus holds from now on. Empty clears it. Never logged: it may be a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// cast: the device to take over from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    /// Filled in by the server on the way to the device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Sender>,
    /// Server time in milliseconds, filled in by the server.
    #[serde(default, skip_serializing_if = "zero_i64")]
    pub sent_at: i64,
}

fn bad(s: &str) -> Result<(), String> {
    Err(s.to_owned())
}

impl Command {
    /// A command of one type with nothing else said.
    pub fn of(kind: &str) -> Command {
        Command { kind: kind.to_owned(), ..Command::default() }
    }

    /// Says what is wrong with a command a controller sent, in words a person can act on.
    pub fn check(&self) -> Result<(), String> {
        if self.v != 0 && self.v < MIN_VERSION {
            return bad("that protocol version is too old for this server");
        }
        if [self.position_sec, self.by_sec, self.level, self.rate].iter().flatten().any(|f| !f.is_finite()) {
            return bad("numbers must be finite");
        }
        if [&self.audio, &self.subtitle].iter().copied().flatten().any(|s| s.len() > MAX_ID_LEN) {
            return bad("a track id is too long");
        }
        if self.position_sec.is_some_and(|p| p < 0.0) {
            return bad("positionSec can't be negative");
        }
        match self.kind.as_str() {
            "play" => {
                if self.item_id <= 0 && self.queue.is_empty() {
                    return bad("play needs itemId or queue");
                }
                if self.level.is_some_and(|l| !(0.0..=1.0).contains(&l)) {
                    return bad("level goes from 0 to 1");
                }
                if self.queue.len() > MAX_QUEUE_ITEMS {
                    return bad("the queue is too long");
                }
                if self.queue.iter().any(|id| *id <= 0) {
                    return bad("the queue holds something that isn't an item");
                }
                if self.queue.is_empty() {
                    if self.queue_index != 0 {
                        return bad("queueIndex needs a queue");
                    }
                } else {
                    let Some(at) = self.queue.get(self.queue_index) else {
                        return bad("queueIndex is outside the queue");
                    };
                    if self.item_id != 0 && self.item_id != *at {
                        return bad("itemId isn't the queue's item at queueIndex");
                    }
                }
            }
            "seek" => {
                if self.position_sec.is_some() == self.by_sec.is_some() {
                    return bad("seek needs positionSec or bySec, not both");
                }
            }
            "volume" => {
                if !self.level.is_some_and(|l| (0.0..=1.0).contains(&l)) {
                    return bad("volume needs level, from 0 to 1");
                }
            }
            "mute" => {
                if self.muted.is_none() {
                    return bad("mute needs muted");
                }
            }
            "audio" => {
                if self.audio.as_deref().is_none_or(str::is_empty) {
                    return bad("audio needs a track id");
                }
            }
            "subtitle" => {
                if self.subtitle.as_deref().is_none_or(str::is_empty) {
                    return bad("subtitle needs a track id, or \"off\"");
                }
            }
            "rate" => {
                if !self.rate.is_some_and(|r| (0.25..=4.0).contains(&r)) {
                    return bad("rate needs rate, from 0.25 to 4");
                }
            }
            "navigate" => {
                if !NAVIGATE_KEYS.contains(&self.key.as_str()) {
                    return Err(format!("navigate needs a key: {}", NAVIGATE_KEYS.join(", ")));
                }
            }
            "type" => {
                let Some(text) = &self.text else { return bad("type needs text") };
                if text.chars().count() > MAX_TEXT_CHARS {
                    return Err(format!("text can be at most {MAX_TEXT_CHARS} characters"));
                }
                if text.chars().any(char::is_control) {
                    return bad("text must be one line, with no control characters");
                }
            }
            "cast" => {
                if self.from.is_empty() || self.from.len() > MAX_ID_LEN {
                    return bad("cast needs from: the device to take over from");
                }
            }
            "pause" | "resume" | "stop" | "next" | "previous" => {}
            _ => return bad("unknown command type"),
        }
        Ok(())
    }

    /// The feature a device must have agreed for this command; `None` for one every device obeys.
    pub fn needs(&self) -> Option<&'static str> {
        match self.kind.as_str() {
            "seek" => Some("seek"),
            "next" | "previous" => Some("queue"),
            "volume" | "mute" => Some("volume"),
            "audio" => Some("audio"),
            "subtitle" => Some("subtitles"),
            "rate" => Some("rate"),
            "navigate" => Some("navigate"),
            "type" => Some("type"),
            "play" if self.queue.len() > 1 => Some("queue"),
            _ => None,
        }
    }

    /// Every item a play command names.
    pub fn items(&self) -> Vec<i64> {
        if !self.queue.is_empty() {
            self.queue.clone()
        } else if self.item_id > 0 {
            vec![self.item_id]
        } else {
            Vec::new()
        }
    }
}

/// One sound or subtitle track a device offers for what it is playing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// Its id.
    pub id: String,
    /// What to call it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Its language.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
}

/// What a device is doing, as it last said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceState {
    /// The protocol version.
    #[serde(default)]
    pub v: u32,
    /// One of [`STATUSES`].
    #[serde(default)]
    pub status: String,
    /// What it is playing.
    #[serde(default, skip_serializing_if = "zero_i64")]
    pub item_id: i64,
    /// Where it is, in seconds.
    #[serde(default)]
    pub position_sec: f64,
    /// How long the item is, in seconds.
    #[serde(default)]
    pub duration_sec: f64,
    /// Playback speed.
    #[serde(default)]
    pub rate: f64,
    /// Volume, 0 to 1, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    /// Whether it is muted.
    #[serde(default)]
    pub muted: bool,
    /// The sound track in use.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audio: String,
    /// The subtitle track in use.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
    /// The sound tracks on offer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_tracks: Vec<Track>,
    /// The subtitle tracks on offer.
    #[serde(default, rename = "subtitleTracks", skip_serializing_if = "Vec::is_empty")]
    pub sub_tracks: Vec<Track>,
    /// Its queue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<i64>,
    /// Where it is in the queue.
    #[serde(default, skip_serializing_if = "zero_usize")]
    pub queue_index: usize,
    /// Where in its interface the device is, when it isn't playing (`home`, `player`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub screen: String,
    /// The controls of what it has open (a module's view), by id: what a controller shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
}

fn clamp_num(f: f64, lo: f64, hi: f64) -> f64 {
    if !f.is_finite() || f < lo { lo } else { f.min(hi) }
}

/// Cuts `s` to at most `n` bytes without splitting a character, and drops what isn't text.
pub fn clip(s: &str, n: usize) -> String {
    let mut out: String = s.trim().chars().filter(|c| *c >= ' ' && *c != '\u{7f}').collect();
    if out.len() > n {
        let mut end = n;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}

fn clean_tracks(tracks: &[Track]) -> Vec<Track> {
    tracks
        .iter()
        .take(MAX_TRACKS)
        .filter_map(|t| {
            let id = clip(&t.id, MAX_ID_LEN);
            (!id.is_empty()).then(|| Track { id, label: clip(&t.label, MAX_LABEL_LEN), lang: clip(&t.lang, 16) })
        })
        .collect()
}

impl DeviceState {
    /// What a device that is doing nothing says.
    pub fn idle() -> DeviceState {
        DeviceState { v: VERSION, status: "idle".into(), rate: 1.0, ..DeviceState::default() }
    }

    /// Makes a state a device sent safe to keep and pass on: known status, finite numbers in range, short strings,
    /// bounded lists. A device is never refused for a slightly wrong report; it is tidied.
    pub fn clean(&self) -> DeviceState {
        let mut out =
            DeviceState { v: VERSION, status: self.status.clone(), muted: self.muted, ..DeviceState::default() };
        if !STATUSES.contains(&out.status.as_str()) {
            out.status = "idle".into();
        }
        out.volume = self.volume.map(|v| clamp_num(v, 0.0, 1.0));
        out.screen = clip(&self.screen, 40);
        // A view can be open with nothing playing, so these are kept for an idle device too.
        let ids = self.actions.iter().map(|a| clip(a, MAX_ID_LEN)).filter(|a| !a.is_empty());
        out.actions = ids.take(MAX_ACTIONS).collect();
        if out.status == "idle" || self.item_id <= 0 {
            out.status = "idle".into();
            out.rate = 1.0;
            return out;
        }
        const MONTH: f64 = 24.0 * 3600.0 * 30.0;
        out.item_id = self.item_id;
        out.position_sec = clamp_num(self.position_sec, 0.0, MONTH);
        out.duration_sec = clamp_num(self.duration_sec, 0.0, MONTH);
        out.rate = clamp_num(self.rate, 0.0, 16.0);
        if out.rate == 0.0 {
            out.rate = 1.0;
        }
        out.audio = clip(&self.audio, MAX_ID_LEN);
        out.subtitle = clip(&self.subtitle, MAX_ID_LEN);
        out.audio_tracks = clean_tracks(&self.audio_tracks);
        out.sub_tracks = clean_tracks(&self.sub_tracks);
        let n = self.queue.len();
        if n > 0 && n <= MAX_QUEUE_ITEMS && self.queue_index < n && self.queue.iter().all(|id| *id > 0) {
            out.queue = self.queue.clone();
            out.queue_index = self.queue_index;
        }
        out
    }
}

#[cfg(test)]
mod typing {
    use super::{Command, MAX_TEXT_CHARS};

    #[test]
    fn text_is_one_line_within_bounds_and_only_for_a_device_that_takes_it() {
        let typed = |text: Option<String>| Command { text, ..Command::of("type") };
        assert_eq!(typed(Some(String::new())).needs(), Some("type"));
        assert!(typed(Some(String::new())).check().is_ok(), "an empty text clears the field");
        assert!(typed(Some("\u{e9}".repeat(MAX_TEXT_CHARS))).check().is_ok());
        for wrong in [None, Some("x".repeat(MAX_TEXT_CHARS + 1)), Some("a\nb".into()), Some("a\u{1b}".into())] {
            assert!(typed(wrong.clone()).check().is_err(), "{wrong:?}");
        }
    }
}

#[cfg(test)]
mod actions {
    use super::{DeviceState, MAX_ACTIONS, MAX_ID_LEN};

    #[test]
    fn a_devices_controls_are_kept_within_bounds_even_when_it_is_idle() {
        let mut actions = vec![String::new(), " next\u{7} ".to_owned(), "x".repeat(MAX_ID_LEN + 9)];
        actions.extend((0..MAX_ACTIONS).map(|n| format!("a{n}")));
        let kept = DeviceState { actions, ..DeviceState::default() }.clean().actions;
        assert_eq!(kept.len(), MAX_ACTIONS);
        assert_eq!(kept[0], "next");
        assert_eq!(kept[1].len(), MAX_ID_LEN);
    }
}
