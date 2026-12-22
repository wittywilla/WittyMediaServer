// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The settings that are one stored word each. One list says every key, what it starts as and what it may hold, and
//! the database, the settings route and the tests all go by that list, so a key is added in one place.
//!
//! A value is kept as text in the `settings` table, as it always has been (`1` or `0` for a switch), so that the
//! crates that read the table themselves need nothing translated. The route speaks in plain JSON instead: a switch is
//! `true` or `false`, a count is a number, a choice is a word.

pub mod clock;

use std::collections::BTreeMap;

use serde_json::{Map, Number, Value};

/// What a setting may hold.
#[derive(Debug, Clone, Copy)]
pub enum Kind {
    /// On or off. Kept as `1` or `0`.
    Flag,
    /// One of these words. An empty word in the list means "not chosen" is allowed.
    Choice(&'static [&'static str]),
    /// A whole number from the first to the second, both included.
    Whole(i64, i64),
    /// Any number from the first to the second, both included.
    Number(f64, f64),
    /// Text, up to this many characters, with line breaks allowed.
    Text(usize),
    /// One line of text, up to this many characters.
    Line(usize),
    /// A language code such as `en` or `pt-BR`, or nothing.
    Language,
    /// A bitrate such as `8M` or `192k`, or nothing for no cap.
    Bitrate,
    /// A zone from the time zone database such as `Europe/London`, or nothing for the computer's own.
    TimeZone,
    /// Comma-separated names of graphics paths to switch off.
    GpuPaths,
    /// Pairs of `-option value` for FFmpeg, from the approved list.
    ExpertArgs,
    /// The default main menu, as JSON, or nothing for the built-in one.
    Menu,
    /// A web address that starts with http:// or https://, or nothing.
    Address,
    /// A key, PIN or token. Never shown again once it is saved: the route only says whether one is set.
    Secret,
}

/// One setting.
#[derive(Debug, Clone, Copy)]
pub struct Def {
    /// The name, which is also its key in the table.
    pub key: &'static str,
    /// What it may hold.
    pub kind: Kind,
    /// What it is until someone saves it, as it is kept.
    pub default: &'static str,
}

const fn def(key: &'static str, kind: Kind, default: &'static str) -> Def {
    Def { key, kind, default }
}

/// The looks a theme can have, or `auto` to follow the device, or nothing to follow the server's own look.
const THEMES: &[&str] = &[
    "",
    "auto",
    "aeroaurora",
    "aeroday",
    "aeromeadow",
    "aerosunset",
    "cable",
    "cinema",
    "contrast",
    "default",
    "evergreen",
    "light",
    "midnight",
    "oled",
    "paper",
    "satellite",
    "teletext",
];

/// The x264 speed presets.
const PRESETS: &[&str] =
    &["", "ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"];

/// The graphics paths that can be switched off.
pub const GPU_PATHS: [&str; 5] =
    ["pipeline:cuda", "pipeline:qsv", "pipeline:vaapi", "pipeline:videotoolbox", "tonemap:libplacebo"];

/// The most any count of megabytes may be: a petabyte.
const MAX_MB: i64 = 1 << 30;

/// Who may look at something besides administrators.
const VIEWERS: &[&str] = &["admins", "adults", "everyone"];

/// Every setting that is one stored word, in the order the settings page shows them.
pub const TABLE: &[Def] = &[
    // Keys for the services that fill in titles, and which services are used. The consumers are the metadata area's.
    def("tmdbKey", Kind::Secret, ""),
    def("tvdbKey", Kind::Secret, ""),
    def("tvdbPin", Kind::Secret, ""),
    def("tvmaze", Kind::Flag, "1"),
    def("wikidata", Kind::Flag, "1"),
    def("musicbrainz", Kind::Flag, "1"),
    def("animeIn", Kind::Choice(&["both", "anime"]), "both"),
    def("animeTitles", Kind::Choice(&["english", "romaji", "native"]), "english"),
    def("saveMetadata", Kind::Flag, "1"),
    def("saveWittyinfo", Kind::Flag, "1"),
    def("noPoster", Kind::Choice(&["frame", "title", "none"]), "frame"),
    def("libraryGrouping", Kind::Choice(&["combine", "separate"]), "combine"),
    // Languages and how the server looks.
    def("menuLanguage", Kind::Language, "en"),
    def("audioLanguage", Kind::Language, ""),
    def("subtitleLanguage", Kind::Language, ""),
    def("theme", Kind::Choice(THEMES), ""),
    def("timeZone", Kind::TimeZone, ""),
    def("navDefault", Kind::Menu, ""),
    // Playback and converting.
    def("maxHeight", Kind::Whole(0, 4320), "0"),
    def("maxSpeed", Kind::Number(1.0, 16.0), "4"),
    def("directPlay", Kind::Flag, "1"),
    def("lowPower", Kind::Flag, "0"),
    def("audioCodec", Kind::Choice(&["", "aac", "mp3"]), "aac"),
    def("qualityMode", Kind::Choice(&["easy", "advanced", "expert"]), "easy"),
    def("qualityProfile", Kind::Choice(&["speed", "balanced", "quality"]), "balanced"),
    def("x264Preset", Kind::Choice(PRESETS), "veryfast"),
    def("crf", Kind::Whole(0, 51), "21"),
    def("maxBitrate", Kind::Bitrate, ""),
    def("audioBitrate", Kind::Bitrate, ""),
    def("ffmpegVideoArgs", Kind::ExpertArgs, ""),
    def("ffmpegOutputArgs", Kind::ExpertArgs, ""),
    def("gpuPathsOff", Kind::GpuPaths, ""),
    // Discs.
    def("bdjEnabled", Kind::Flag, "0"),
    def("dvdRegion", Kind::Whole(0, 65535), "0"),
    def("blurayRegion", Kind::Whole(0, 65535), "0"),
    def("dvdParental", Kind::Whole(0, 65535), "0"),
    def("blurayAge", Kind::Whole(0, 65535), "0"),
    def("discCountry", Kind::Line(64), ""),
    def("insertFx", Kind::Flag, "1"),
    def("insertSound", Kind::Flag, "1"),
    // Updates.
    def("moduleUpdateCheck", Kind::Choice(&["", "0", "1"]), ""),
    def("moduleAutoInstall", Kind::Flag, "0"),
    // Sharing and the home network.
    def("uploads", Kind::Flag, "1"),
    def("uploadMaxMb", Kind::Whole(1, MAX_MB), "4096"),
    def("uploadAccountMb", Kind::Whole(0, MAX_MB), "102400"),
    def("shareLinks", Kind::Flag, "1"),
    def("lanDiscovery", Kind::Flag, "1"),
    def("pairRequirePin", Kind::Flag, "0"),
    def("syncplay", Kind::Flag, "1"),
    def("legalOwnerNotice", Kind::Text(4000), ""),
    def("legalOwnerContact", Kind::Line(300), ""),
    // Who sees what the server is doing, and how long it keeps it.
    def("statsViewers", Kind::Choice(VIEWERS), "admins"),
    def("activityEnabled", Kind::Flag, "1"),
    def("activityViewers", Kind::Choice(VIEWERS), "admins"),
    def("activityKeepCount", Kind::Whole(10, 5000), "500"),
    def("activityKeepDays", Kind::Whole(1, 365), "30"),
    // Lyrics and music information.
    def("lyricsOnline", Kind::Flag, "0"),
    def("lyricsLrclib", Kind::Flag, "1"),
    def("lyricsMirror", Kind::Address, ""),
    def("lyricsMusixmatchKey", Kind::Secret, ""),
    def("musicInfoOnline", Kind::Flag, "0"),
];

/// The setting called `key`, when there is one in the list.
pub fn find(key: &str) -> Option<&'static Def> {
    TABLE.iter().find(|d| d.key == key)
}

/// What a saved or default text looks like to the route.
impl Def {
    /// Whether this is a secret, which the route never shows.
    pub fn is_secret(&self) -> bool {
        matches!(self.kind, Kind::Secret)
    }

    /// The value as the route shows it, from the text that is kept. Text that can't be read as its kind (a hand-edited
    /// database) shows as the default, so a bad row never stops the settings page.
    pub fn show(&self, kept: Option<&str>) -> Value {
        let text = kept.unwrap_or(self.default);
        match self.kind {
            Kind::Flag => Value::Bool(text == "1"),
            Kind::Whole(..) => Value::from(text.parse::<i64>().or_else(|_| self.default.parse()).unwrap_or(0)),
            Kind::Number(..) => {
                let n = text.parse::<f64>().or_else(|_| self.default.parse::<f64>()).unwrap_or(0.0);
                Number::from_f64(n).map_or(Value::Null, Value::Number)
            }
            _ => Value::String(text.to_owned()),
        }
    }

    /// Checks a value from the route and says what to keep. The message is fit to show.
    pub fn check(&self, value: &Value) -> Result<String, String> {
        match self.kind {
            Kind::Flag => match value {
                Value::Bool(on) => Ok(if *on { "1" } else { "0" }.to_owned()),
                _ => Err("Use true or false.".into()),
            },
            Kind::Whole(lo, hi) => match value.as_i64() {
                Some(n) if (lo..=hi).contains(&n) => Ok(n.to_string()),
                _ => Err(format!("Use a whole number from {lo} to {hi}.")),
            },
            Kind::Number(lo, hi) => match value.as_f64() {
                Some(n) if (lo..=hi).contains(&n) => Ok(n.to_string()),
                _ => Err(format!("Use a number from {lo} to {hi}.")),
            },
            _ => {
                let Some(text) = value.as_str() else { return Err("Use text.".into()) };
                self.check_text(text.trim())
            }
        }
    }

    fn check_text(&self, text: &str) -> Result<String, String> {
        match self.kind {
            Kind::Choice(words) => {
                if words.contains(&text) {
                    return kept(text);
                }
                let list = words.iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(", ");
                Err(format!("Use one of: {list}."))
            }
            Kind::Text(max) => {
                if text.chars().count() > max {
                    return Err(format!("That is too long: {max} characters at most."));
                }
                if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
                    return Err("That has characters that can't be shown.".into());
                }
                kept(text)
            }
            Kind::Line(max) => {
                if text.chars().count() > max || text.chars().any(char::is_control) {
                    return Err(format!("Use one line of {max} characters at most."));
                }
                kept(text)
            }
            Kind::Language => {
                let fine = text.len() <= 12 && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
                if fine { kept(text) } else { Err("Use a language code such as en, de or pt-BR.".into()) }
            }
            Kind::Bitrate => {
                if text.is_empty() || valid_bitrate(text) {
                    kept(text)
                } else {
                    Err(r#"A bitrate looks like "8M" or "192k"."#.into())
                }
            }
            Kind::TimeZone => {
                if text.is_empty() || valid_zone(text) {
                    kept(text)
                } else {
                    Err("Use a zone name such as Europe/London or America/New_York, or nothing for the computer's own."
                        .into())
                }
            }
            Kind::GpuPaths => {
                let names: Vec<&str> = text.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
                match names.iter().find(|n| !GPU_PATHS.contains(*n)) {
                    Some(bad) => Err(format!("{bad:?} isn't a graphics path. Use {}.", GPU_PATHS.join(", "))),
                    None => Ok(names.join(",")),
                }
            }
            Kind::ExpertArgs => {
                if text.chars().count() > 1000 || text.chars().any(char::is_control) {
                    return Err("Use one line of 1000 characters at most.".into());
                }
                let args = wms_media::hw::encoders::split_args(text);
                wms_media::hw::encoders::check_expert_args(&args).map_err(|e| e.to_string())?;
                kept(text)
            }
            Kind::Menu => {
                if text.is_empty() || valid_menu(text) {
                    kept(text)
                } else {
                    Err("That isn't a menu arrangement the server can use.".into())
                }
            }
            Kind::Address => {
                if text.is_empty() || valid_address(text) {
                    kept(text)
                } else {
                    Err("Use an address that starts with http:// or https://, without a name or password in it.".into())
                }
            }
            Kind::Secret => {
                if text.chars().count() > 500 || text.chars().any(char::is_control) {
                    Err("Use one line of 500 characters at most.".into())
                } else {
                    kept(text)
                }
            }
            Kind::Flag | Kind::Whole(..) | Kind::Number(..) => Err("Use the kind of value this setting holds.".into()),
        }
    }
}

/// Up to six digits, up to three after a point, and `k` or `M`, in either case, or nothing.
/// The text as it is kept.
fn kept(text: &str) -> Result<String, String> {
    Ok(text.to_owned())
}

fn valid_bitrate(v: &str) -> bool {
    let body = v.strip_suffix(['k', 'K', 'm', 'M']).unwrap_or(v);
    let (whole, frac) = body.split_once('.').map_or((body, None), |(a, b)| (a, Some(b)));
    (1..=6).contains(&whole.len())
        && whole.bytes().all(|c| c.is_ascii_digit())
        && frac.is_none_or(|f| (1..=3).contains(&f.len()) && f.bytes().all(|c| c.is_ascii_digit()))
}

/// A zone in the time zone database. The computer's own zone is the empty setting, so `local` isn't a name.
fn valid_zone(name: &str) -> bool {
    let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'+' | b'-'));
    plain && name.len() <= 64 && !name.eq_ignore_ascii_case("local") && jiff::tz::TimeZone::get(name).is_ok()
}

/// What the server's default menu may say: the app writes it, and this only keeps out what it couldn't use.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MenuShape {
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    hidden: Vec<String>,
    #[serde(default, rename = "grouped")]
    _grouped: bool,
    #[serde(default)]
    groups: BTreeMap<String, String>,
    #[serde(default)]
    overflow: String,
    #[serde(default)]
    collapse: String,
    #[serde(default)]
    style: String,
}

fn valid_menu(text: &str) -> bool {
    const MAX_BYTES: usize = 8192;
    const MAX_ITEMS: usize = 500;
    const MAX_ID: usize = 64;
    if text.len() > MAX_BYTES {
        return false;
    }
    let Ok(menu) = serde_json::from_str::<MenuShape>(text) else { return false };
    let short = |ids: &[String]| ids.len() <= MAX_ITEMS && ids.iter().all(|id| id.len() <= MAX_ID);
    short(&menu.order)
        && short(&menu.hidden)
        && menu.groups.len() <= MAX_ITEMS
        && menu.groups.iter().all(|(id, group)| id.len() <= MAX_ID && group.len() <= MAX_ID)
        && matches!(menu.overflow.as_str(), "" | "more" | "scroll")
        && matches!(menu.collapse.as_str(), "" | "rail" | "hide")
        && matches!(menu.style.as_str(), "" | "side" | "top" | "both")
}

/// An http or https address with a host, and no name or password in front of it.
fn valid_address(text: &str) -> bool {
    if text.len() > 300 || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some(rest) = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")) else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.contains('@') && !host.starts_with(':')
}

/// What is kept for the table's settings, as the route shows them: every non-secret one with its default filled in,
/// and the names of the secrets that are set.
pub fn show_all(kept: &BTreeMap<String, String>) -> (Map<String, Value>, Vec<String>) {
    let mut values = Map::new();
    let mut secrets = Vec::new();
    for d in TABLE {
        let have = kept.get(d.key).map(String::as_str);
        if d.is_secret() {
            if have.is_some_and(|v| !v.is_empty()) {
                secrets.push(d.key.to_owned());
            }
        } else {
            values.insert(d.key.to_owned(), d.show(have));
        }
    }
    (values, secrets)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_key_is_there_once_and_every_default_is_allowed() {
        let mut seen = std::collections::BTreeSet::new();
        for d in TABLE {
            assert!(seen.insert(d.key), "{} is listed twice", d.key);
            let shown = match d.kind {
                Kind::Flag | Kind::Whole(..) | Kind::Number(..) => d.show(None),
                _ => Value::String(d.default.to_owned()),
            };
            let kept = d.check(&shown).unwrap_or_else(|e| panic!("the default of {} is refused: {e}", d.key));
            // What is kept is what the default was: nothing is lost in the round trip.
            assert_eq!(d.show(Some(&kept)), shown, "{}", d.key);
            assert_eq!(kept, d.default, "{}", d.key);
        }
    }

    #[test]
    fn a_flag_is_a_true_or_a_false_and_nothing_else() {
        let d = find("saveMetadata").unwrap();
        assert_eq!(d.check(&json!(false)).unwrap(), "0");
        assert_eq!(d.check(&json!(true)).unwrap(), "1");
        for bad in [json!("1"), json!(1), json!(null)] {
            assert!(d.check(&bad).is_err(), "{bad}");
        }
        assert_eq!(d.show(Some("0")), json!(false));
        assert_eq!(d.show(None), json!(true));
    }

    #[test]
    fn numbers_keep_to_their_range() {
        let crf = find("crf").unwrap();
        assert_eq!(crf.check(&json!(51)).unwrap(), "51");
        assert!(crf.check(&json!(52)).is_err() && crf.check(&json!(-1)).is_err() && crf.check(&json!(1.5)).is_err());
        let speed = find("maxSpeed").unwrap();
        assert_eq!(speed.check(&json!(1.5)).unwrap(), "1.5");
        assert!(speed.check(&json!(0.5)).is_err() && speed.check(&json!(17)).is_err());
        assert_eq!(find("activityKeepCount").unwrap().show(Some("junk")), json!(500), "a bad row shows its default");
    }

    #[test]
    fn bitrates_zones_and_graphics_paths_are_checked() {
        let rate = find("maxBitrate").unwrap();
        for good in ["", "8M", "192k", "1.5M", "999999"] {
            assert!(rate.check(&json!(good)).is_ok(), "{good}");
        }
        for bad in ["8G", "M", "1234567", "1.2345M", "-5", "8 M", "1e6"] {
            assert!(rate.check(&json!(bad)).is_err(), "{bad}");
        }
        let zone = find("timeZone").unwrap();
        assert!(zone.check(&json!("")).is_ok() && zone.check(&json!("UTC")).is_ok());
        assert!(zone.check(&json!("Europe/London")).is_ok());
        for bad in ["Local", "Mars/Olympus", "../etc/passwd"] {
            assert!(zone.check(&json!(bad)).is_err(), "{bad}");
        }
        let paths = find("gpuPathsOff").unwrap();
        assert_eq!(
            paths.check(&json!(" pipeline:cuda , tonemap:libplacebo ")).unwrap(),
            "pipeline:cuda,tonemap:libplacebo"
        );
        assert!(paths.check(&json!("pipeline:cuda,nonsense")).is_err());
    }

    #[test]
    fn expert_options_come_from_the_approved_list() {
        let args = find("ffmpegVideoArgs").unwrap();
        assert!(args.check(&json!("-tune film -g 48")).is_ok());
        assert!(args.check(&json!("")).is_ok());
        for bad in ["-i /etc/passwd", "-tune", "-tune ../x", "-nothing 1"] {
            assert!(args.check(&json!(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_menu_and_addresses_refuse_what_cant_be_used() {
        let menu = find("navDefault").unwrap();
        assert!(menu.check(&json!(r#"{"order":["home"],"overflow":"more","style":"side"}"#)).is_ok());
        for bad in [r#"{"mystery":1}"#, r#"{"style":"left"}"#, "not json", r#"{"order":[1]}"#] {
            assert!(menu.check(&json!(bad)).is_err(), "{bad}");
        }
        let long = format!(r#"{{"order":["{}"]}}"#, "x".repeat(70));
        assert!(menu.check(&json!(long)).is_err());
        let mirror = find("lyricsMirror").unwrap();
        assert!(mirror.check(&json!("https://lyrics.example/api")).is_ok());
        for bad in
            ["ftp://x.example", "https://", "https://user:pw@host.example", "https://a b.example", "host.example"]
        {
            assert!(mirror.check(&json!(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn secrets_are_never_shown() {
        let kept: BTreeMap<String, String> =
            [("tvdbPin".to_owned(), "4321".to_owned()), ("tmdbKey".to_owned(), String::new())].into();
        let (values, secrets) = show_all(&kept);
        assert_eq!(secrets, ["tvdbPin"], "a pin that is set is named, an empty key is not");
        assert!(!values.contains_key("tvdbPin") && !values.contains_key("tmdbKey"));
        assert!(!serde_json::to_string(&values).unwrap().contains("4321"));
    }
}
