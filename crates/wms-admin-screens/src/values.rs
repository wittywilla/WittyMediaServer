// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The settings that are one value each, as forms. `wms-settings` says what each may hold, and that decides its
//! control; this says where it is and what it is called.

use serde_json::{Map, Value, json};
use witty_client_api::types::Settings;
use witty_screens::Item;
use wms_settings::{Def, Kind};

use crate::parts::*;

/// One setting on a page: its key, its name, and what it does.
type Row = (&'static str, &'static str, &'static str);

/// A page of settings.
pub(crate) struct Section {
    pub id: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub icon: &'static str,
    rows: &'static [Row],
}

/// Every page of single values, in the order the index lists them.
pub(crate) const SECTIONS: &[Section] = &[
    Section {
        id: "metadata",
        title: "Titles and artwork",
        about: "Where names, descriptions and pictures come from, and what is kept beside your files",
        icon: "movie",
        rows: &[
            ("saveMetadata", "Save next to media", "Keep information and artwork beside your files"),
            ("saveWittyinfo", "Save companion files", "Write .wittyinfo and .wittyaudio files beside your files"),
            ("noPoster", "When there is no poster", "What a video without artwork shows"),
            ("tmdbKey", "The Movie Database key", "Your own key for films and shows"),
            ("tvdbKey", "TheTVDB key", "Your own key for shows"),
            ("tvdbPin", "TheTVDB PIN", "The PIN of a subscriber's key"),
            ("tvmaze", "Use TVmaze", "Look up shows there"),
            ("wikidata", "Use Wikidata and Wikipedia", "Look up titles there"),
            ("musicbrainz", "Use MusicBrainz", "Look up music there, and covers in the Cover Art Archive"),
            ("animeIn", "Where anime appears", "Anime found in a TV library"),
            ("animeTitles", "Anime titles", "The language anime titles are shown in"),
            ("libraryGrouping", "Adding a folder of a kind you have", "Whether it joins that library"),
        ],
    },
    Section {
        id: "language",
        title: "Language and time",
        about: "Which sound and subtitles play first, and the clock the server goes by",
        icon: "globe",
        rows: &[
            ("audioLanguage", "Sound", "A code such as en or pt-BR. Empty plays the original language."),
            ("subtitleLanguage", "Subtitles", "A code such as en. Empty shows none."),
            ("menuLanguage", "Disc menus", "A code such as en. Empty uses the disc's own first language."),
            ("timeZone", "Time zone", "Such as Europe/London. Empty uses the computer's own."),
        ],
    },
    Section {
        id: "converting",
        title: "Quality and converting",
        about: "What the server does to a file a device can't play as it is",
        icon: "video",
        rows: &[
            ("directPlay", "Play files as they are", "When the device can, without converting"),
            ("maxHeight", "Largest picture", "In lines, such as 1080. 0 is no limit. Viewers can't go above it."),
            ("maxBitrate", "Most video data", "Such as 8M. Empty is no limit."),
            ("maxSpeed", "Fastest playback", "The highest speed a viewer may pick"),
            ("lowPower", "Low-power mode", "Holds back work in the background, for a small computer"),
            ("qualityMode", "Quality choices", "How much of the quality menu is shown"),
            ("qualityProfile", "Speed or quality", "What converting favours"),
            ("x264Preset", "Encoder speed", "Slower looks better at the same size, and works the processor harder"),
            ("crf", "Constant quality", "0 to 51. Lower looks better and takes more room; 21 is usual."),
            ("audioCodec", "Converted sound", "The format sound is converted to"),
            ("audioBitrate", "Sound data", "Such as 192k. Empty lets the server choose."),
            ("gpuPathsOff", "Graphics paths switched off", "Names with commas between them. Empty for none."),
            ("ffmpegVideoArgs", "Expert video options", "Pairs of -option value from the approved list"),
            ("ffmpegOutputArgs", "Expert output options", "Pairs of -option value from the approved list"),
        ],
    },
    Section {
        id: "discs",
        title: "Discs",
        about: "Regions, parental levels and menus of DVDs and Blu-ray discs",
        icon: "disc",
        rows: &[
            ("insertFx", "Insert effect", "Show a disc going in when one starts"),
            ("insertSound", "Insert sound", "The sound that goes with it"),
            ("bdjEnabled", "Blu-ray menus that need Java", "Run the menus some Blu-ray discs bring as programs"),
            ("dvdRegion", "DVD region", "0 is not set"),
            ("blurayRegion", "Blu-ray region", "0 is not set"),
            ("dvdParental", "DVD parental level", "0 is not set"),
            ("blurayAge", "Blu-ray age", "0 is not set"),
            ("discCountry", "Country for discs", "What discs are told about where they play. Empty is not set."),
        ],
    },
    Section {
        id: "music",
        title: "Lyrics and music information",
        about: "What is looked up online about your music",
        icon: "music",
        rows: &[
            ("lyricsOnline", "Look for lyrics online", "Songs without lyrics of their own are looked up"),
            ("lyricsLrclib", "Use LRCLIB", "A free lyrics service"),
            (
                "lyricsMirror",
                "Another address for it",
                "Your own copy of the lyrics service. Empty uses the usual one.",
            ),
            ("lyricsMusixmatchKey", "Musixmatch key", "Your own key for that lyrics service"),
            ("musicInfoOnline", "Look up artists online", "Biographies and pictures of artists"),
        ],
    },
    Section {
        id: "karaoke",
        title: "Karaoke",
        about: "Versions of your songs to sing to, and what they are made with",
        icon: "music",
        rows: &[
            ("karaokeAuto", "Make karaoke versions", "When someone opens karaoke on a song"),
            ("karaokeCacheMB", "Space for karaoke versions", "In megabytes. The ones sung longest ago go first."),
            (
                "karaokeLibrary",
                "Do the whole library ahead of time",
                "One song at a time, while nothing else is going on",
            ),
            ("karaokeDevice", "What songs are separated on", "Automatic is what the install chose"),
        ],
    },
    Section {
        id: "sharing",
        title: "Sharing",
        about: "What people may send to the server, and links for others",
        icon: "share",
        rows: &[
            ("uploads", "Allow uploads", "Adults may add photos from their devices"),
            ("uploadMaxMb", "Largest upload", "In megabytes"),
            ("uploadAccountMb", "Room for each person", "In megabytes. 0 is no limit."),
            ("allowDeletingFiles", "Allow deleting photos", "Administrators, and adults for what they sent"),
            ("shareLinks", "Allow links", "People without an account may open a link someone made"),
            ("syncplay", "Watch parties", "People may watch together"),
        ],
    },
    Section {
        id: "activity",
        title: "Activity",
        about: "The history of what the server has done, and who may look",
        icon: "clock",
        rows: &[
            ("activityEnabled", "Keep a history", "Show the activity button and what the server has been doing"),
            ("activityViewers", "Who sees it", "Besides administrators"),
            ("activityKeepCount", "Most entries kept", ""),
            ("activityKeepDays", "Days kept", ""),
            ("statsViewers", "Who sees the statistics", "Besides administrators"),
        ],
    },
    Section {
        id: "modules",
        title: "Module updates",
        about: "Whether the server looks for new versions of its modules, and installs them",
        icon: "plug",
        rows: &[
            ("moduleUpdateCheck", "Look for new versions", "Or do as the server's own updates do"),
            ("moduleAutoInstall", "Install them without asking", "Only versions made for this server"),
        ],
    },
];

/// Settings that have a better place than a form of single values: the looks, the pages of the
/// general settings and the Legal page.
#[cfg(test)]
const ELSEWHERE: &[&str] = &["theme", "lanDiscovery", "legalOwnerNotice", "legalOwnerContact"];

/// What the words a choice is kept as are called.
fn label(key: &str, word: &str) -> String {
    let words = match (key, word) {
        ("moduleUpdateCheck", "") => "As the server's own updates",
        ("moduleUpdateCheck", "0") => "No",
        ("moduleUpdateCheck", "1") => "Yes",
        ("noPoster", "frame") => "A frame from the video",
        ("noPoster", "title") => "A poster made from its title",
        ("noPoster", "none") => "A plain card",
        ("animeIn", "both") => "In Anime and in its TV library",
        ("animeIn", "anime") => "Only in Anime",
        ("animeTitles", "native") => "Japanese",
        ("libraryGrouping", "combine") => "It joins that library",
        ("libraryGrouping", "separate") => "It becomes a library of its own",
        ("activityViewers" | "statsViewers", "admins") => "Only administrators",
        ("activityViewers" | "statsViewers", "adults") => "Adults",
        ("activityViewers" | "statsViewers", "everyone") => "Everyone",
        ("karaokeAuto", "auto") => "Automatically",
        ("karaokeAuto", "admin") => "Only when an administrator asks",
        ("karaokeLibrary", "idle") => "When the server is idle",
        ("karaokeDevice", "auto") => "Automatic",
        ("karaokeDevice", "cuda") => "NVIDIA (CUDA)",
        ("karaokeDevice", "rocm") => "AMD (ROCm)",
        ("karaokeDevice", "mps") => "Apple (Metal)",
        ("karaokeDevice", "dml") => "DirectML",
        ("karaokeDevice", "cpu") => "The processor",
        ("audioCodec", "aac") => "AAC",
        ("audioCodec", "mp3") => "MP3",
        (_, "") => "Not chosen",
        _ => "",
    };
    if !words.is_empty() {
        return words.into();
    }
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The page called `id`.
pub(crate) fn section(id: &str) -> Option<&'static Section> {
    SECTIONS.iter().find(|s| s.id == id)
}

/// The rows of a page, with what each setting is now.
pub(crate) fn items(section: &Section, s: &Settings) -> Vec<Item> {
    let row = |&(key, title, about): &Row| {
        let def = wms_settings::find(key)?;
        let now = s.values.get(key).cloned().unwrap_or_else(|| def.show(None));
        let text = now.as_str().unwrap_or_default();
        let control = match def.kind {
            Kind::Flag => switch(key, now.as_bool().unwrap_or_default()),
            Kind::Whole(lo, hi) => number(key, now.as_i64().unwrap_or_default(), lo, hi, ""),
            Kind::Number(lo, hi) => {
                let mut c = number(key, 0, lo as i64, hi as i64, "");
                c.value = Some(now.clone());
                c
            }
            Kind::Choice(words) => {
                let labels: Vec<(&str, String)> = words.iter().map(|w| (*w, label(key, w))).collect();
                let options: Vec<(&str, &str)> = labels.iter().map(|(w, l)| (*w, l.as_str())).collect();
                select(key, text, &options)
            }
            Kind::Secret => password(key, s.secrets_set.iter().any(|k| k == key), ""),
            Kind::Address => field(key, text, "url", "https://"),
            _ => field(key, text, "text", ""),
        };
        let it = with_control(item(key, title, about), control);
        if def.is_secret() && s.secrets_set.iter().any(|k| k == key) {
            let sure = format!("Take {title} away?");
            let clear = command("admin.settings.clearSecret", json!({"key": key}), &sure);
            return Some(with_actions(it, vec![("clear", "Take it away", clear)]));
        }
        Some(it)
    };
    section.rows.iter().filter_map(row).collect()
}

/// What a page's form asks to change, as the `values` of a settings change; `None` when there is no such page. A secret
/// left empty stays as it is.
pub fn settings_form(id: &str, form: &Map<String, Value>) -> Option<Map<String, Value>> {
    let read = |def: &Def, sent: &Value| match (def.kind, sent) {
        (Kind::Secret, Value::String(s)) if s.trim().is_empty() => None,
        (Kind::Flag, Value::String(s)) => Some(matches!(s.as_str(), "true" | "on" | "yes" | "1").into()),
        // An empty number is told so by the check, which knows what the setting may be.
        (Kind::Whole(..), Value::String(s)) => Some(s.trim().parse::<i64>().map_or_else(|_| sent.clone(), Value::from)),
        (Kind::Number(..), Value::String(s)) => {
            Some(s.trim().parse::<f64>().map_or_else(|_| sent.clone(), Value::from))
        }
        _ => Some(sent.clone()),
    };
    let rows = section(id)?.rows.iter();
    let changed = rows.filter_map(|(key, ..)| {
        let value = read(wms_settings::find(key)?, form.get(*key)?)?;
        Some(((*key).to_owned(), value))
    });
    Some(changed.collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_one_place() {
        let mut placed: Vec<&str> = SECTIONS.iter().flat_map(|s| s.rows.iter().map(|r| r.0)).collect();
        placed.extend(ELSEWHERE);
        placed.sort_unstable();
        let mut all: Vec<&str> = wms_settings::TABLE.iter().map(|d| d.key).collect();
        all.sort_unstable();
        assert_eq!(placed, all);
        for s in SECTIONS {
            assert!(crate::settings::SECTIONS.iter().all(|other| other.0 != s.id), "{} is a page already", s.id);
        }
    }

    #[test]
    fn a_form_is_read_as_what_each_setting_holds() {
        let form = json!({"crf": "18", "maxSpeed": "1.5", "directPlay": "false", "maxBitrate": "", "other": 1});
        let read = settings_form("converting", form.as_object().unwrap()).unwrap();
        assert_eq!(Value::Object(read), json!({"crf": 18, "maxSpeed": 1.5, "directPlay": false, "maxBitrate": ""}));
        // A key left empty stays; one typed is sent.
        let form = json!({"tmdbKey": "", "tvdbKey": "k"});
        let read = settings_form("metadata", form.as_object().unwrap()).unwrap();
        assert_eq!(Value::Object(read), json!({"tvdbKey": "k"}));
        assert!(settings_form("nowhere", &Map::new()).is_none());
    }
}
