// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding a setting by what people call it: "dark mode", "parental controls", "subtitles". What is searched is every
//! place the settings pages list, by the name and the line under it, in the reader's language, and by the everyday
//! words for it. An administrator also finds each setting on those pages. A place that isn't theirs is never found.

use serde_json::{Value, json};
use witty_client_api::types::Settings;
use witty_screens::{Item, Props, Section};
use wms_screens::Ask;
use wms_words::{Words, plain};

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    parts::*,
    settings, values, you,
};

/// The list of what was found, on either page.
const FOUND: &str = "found";

/// What people also call a page, by the page. Each word stands alone: a search finds the page when all its words do.
const PAGES: &[(&str, &str)] = &[
    ("admin/settings/general", "server name logo picture badge region country language age ratings discovery"),
    ("admin/settings/people", "login log in sign on profiles accounts kids children pin password parental controls"),
    ("admin/settings/playback", "graphics card gpu hardware acceleration casting group watch"),
    ("admin/settings/metadata", "posters covers details descriptions cast anime keys nfo missing pictures"),
    ("admin/settings/language", "captions audio dubbed clock timezone hour translation"),
    (
        "admin/settings/converting",
        "transcoding transcode buffering stuttering slow resolution bitrate data usage 4k hd streaming codec",
    ),
    ("admin/settings/discs", "dvd blu-ray bluray cd animation sound"),
    ("admin/settings/music", "songs words artists biography"),
    ("admin/settings/karaoke", "sing singing vocals voice"),
    ("admin/settings/sharing", "upload photos send guest link watch together delete"),
    ("admin/settings/activity", "statistics stats watched log who"),
    ("admin/settings/modules", "plugins add-ons addons extensions apps automatic"),
    ("admin/update", "upgrade version release new channel nightly beta stable"),
    ("admin/looks", "dark mode light night mode theme colors colours appearance design skin layout fonts wallpaper"),
    ("wishes/all", "requests asked wanted"),
    ("coming/missing", "gaps not here"),
    ("room/make", "free up space storage disk full delete duplicates clean"),
    ("admin/backup", "restore save copy export move recovery"),
    ("admin/tasks", "scan jobs schedule running background busy"),
    ("admin/data", "storage location drive move database"),
    ("admin/logs", "errors problems debug report bug support"),
    ("admin/health", "status cpu memory temperature disk problems speed"),
    (you::LEGAL, "privacy license licence credits open source tracking"),
    (
        "admin/connect",
        "outside away from home internet vpn port forwarding domain certificate https peer to peer p2p relay",
    ),
    ("admin/notifications", "alerts messages email push phone sounds"),
    ("admin/home-automation", "smart home lights lamps hub scenes"),
    (you::DEVICES, "tv phone pair connect code sign out log out logged in sessions lost"),
    (you::PLAYING, "autoplay next episode intro credits recap subtitles captions content filters"),
    (
        crate::looks::MINE,
        "dark mode light night mode theme colors colours appearance design skin layout fonts text size motion",
    ),
    (you::NOTIFICATIONS, "alerts messages push sounds quiet"),
    ("coming/up", "new episodes schedule calendar release"),
    ("wishes/mine", "requests ask missing"),
    ("morning/music", "alarm clock wake up"),
    ("discs/all", "dvd blu-ray bluray cd borrowed lent shelf"),
    (you::ACTIVITY, "running busy scan history"),
    (
        crate::profiles::LIST,
        "parental controls kids children child safe age limit restrict block bedtime screen time family pin",
    ),
];

/// What people also call one setting, by its key.
const ROWS: &[(&str, &str)] = &[
    ("nameColouring", "colours logo"),
    ("uiLanguage", "translation menus"),
    ("ratingCountry", "certificates parental controls"),
    ("signInScreen", "login log in users"),
    ("profilesAway", "login outside privacy"),
    ("adultsManageKids", "parental controls children"),
    ("pairingPin", "code tv login"),
    ("parentsPin", "parental controls lock password code"),
    ("hwEncoders", "graphics card gpu acceleration transcoding"),
    ("remoteStreaming", "outside buffering internet"),
    ("remoteControl", "cast casting phone"),
    ("syncplayCreate", "watch together group"),
    ("saveMetadata", "nfo posters folder"),
    ("noPoster", "cover missing picture"),
    ("tmdbKey", "tmdb api posters covers"),
    ("tvdbKey", "tvdb api"),
    ("audioLanguage", "audio dubbed track"),
    ("subtitleLanguage", "captions cc"),
    ("timeZone", "clock hour"),
    ("directPlay", "original transcoding"),
    ("maxHeight", "resolution 4k 1080p hd"),
    ("maxBitrate", "bitrate data usage bandwidth limit mbps"),
    ("maxSpeed", "speed faster"),
    ("lowPower", "slow old computer raspberry"),
    ("qualityProfile", "transcoding"),
    ("x264Preset", "transcoding"),
    ("syncplay", "watch together group"),
    ("uploads", "send photos camera"),
    ("shareLinks", "guest share"),
    ("moduleAutoInstall", "automatic updates plugins"),
    ("updateCheck", "automatic updates upgrade version"),
];

/// Words that say nothing of what is looked for. A search of only these looks for them after all.
const SMALL: &[&str] = &[
    "a", "an", "the", "my", "to", "of", "on", "off", "in", "for", "and", "how", "do", "i", "is", "turn", "change",
    "set", "setting", "settings", "make",
];

/// The box to search in, and where what it finds goes. `kind` is the source that finds it.
pub(crate) fn searching(ask: &Ask, kind: &str) -> Vec<Section> {
    let asked = is_searching(ask);
    let mut found =
        list(FOUND, "", kind, json!({"filterable": true}), if asked { "No setting is called that" } else { "" });
    if asked {
        found.props.insert("emptyHint".into(), "Try another word for it, or fewer words.".into());
    }
    vec![section("find", "SearchBox", json!({"placeholder": "Search settings", "target": FOUND})), found]
}

/// Whether the page is asked for with a search. Then it shows what was found, in place of everything.
pub(crate) fn is_searching(ask: &Ask) -> bool {
    ask.params.get("search").is_some_and(|s| !s.trim().is_empty())
}

/// A place to go, as it is searched for.
struct Place {
    row: Item,
    /// The other words for it.
    also: &'static str,
}

fn also(words: &'static [(&str, &str)], what: &str) -> &'static str {
    words.iter().find(|(id, _)| *id == what).map_or("", |(_, w)| w)
}

fn page(link: Link) -> Place {
    let also = PAGES.iter().find(|(id, _)| to_page(id) == link.to).map_or("", |(_, w)| w);
    // Two pages may have one name, such as everyone's looks and one's own, so a row is known by its address.
    let id: String = link.to.chars().filter(char::is_ascii_alphanumeric).collect();
    let row = Item { route: link.to, icon: link.icon, ..item(&id, &link.title, &link.subtitle) };
    Place { row, also }
}

/// One setting of a page, as a way to the page.
fn row(section: &str, title: &str, icon: &str, it: Item) -> Place {
    let about = if it.subtitle.is_empty() { title.to_owned() } else { it.subtitle };
    let route = to_page(&format!("admin/settings/{section}"));
    let row = Item { route, icon: icon.into(), ..item(&it.id, &it.title, &about) };
    Place { also: also(ROWS, &it.id), row }
}

/// The rows of either list: what the search finds of the places this person has.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, admin: bool, words: &str) -> Result<Listing, Fault> {
    let words = words.trim();
    if words.is_empty() {
        return Ok(Listing::default());
    }
    let mut places: Vec<Place> = Vec::new();
    if admin {
        places.extend(settings::groups().into_iter().flat_map(|(.., links)| links).map(page));
    }
    places.extend(you::places(backend, ask).await.into_iter().map(page));
    if admin {
        let s: Settings = get(backend, &ask.viewer, Read::Settings).await?;
        for (id, title, _) in settings::SECTIONS {
            let source: Props = [("section".to_owned(), Value::from(id))].into_iter().collect();
            let rows = settings::items(backend, ask, &source).await?.items;
            places.extend(rows.into_iter().map(|it| row(id, title, "settings", it)));
        }
        for section in values::SECTIONS {
            let rows = values::items(section, &s);
            places.extend(rows.into_iter().map(|it| row(section.id, section.title, section.icon, it)));
        }
    }
    // Some pages are in both lists, such as the Legal page.
    let mut there = std::collections::HashSet::new();
    places.retain(|p| there.insert(p.row.id.clone()));
    Ok(found(places, words, &Words::of(&ask.locale)).into())
}

/// Letters and digits in lower case, without accents' help: what both sides of a search are made of.
fn split(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(Into::into).collect()
}

/// The places all of whose words begin as those looked for do, the best first: those whose name says it, then those
/// that go by it, then those that only mention it.
fn found(places: Vec<Place>, asked: &str, language: &Words) -> Vec<Item> {
    let all = split(asked);
    let telling: Vec<&String> = all.iter().filter(|w| !SMALL.contains(&w.as_str())).collect();
    let telling = if telling.is_empty() { all.iter().collect() } else { telling };
    if telling.is_empty() {
        return Vec::new();
    }
    let said = |text: &str| -> Vec<String> {
        // Someone who reads another language may still know the English word.
        let mut words = split(&plain(&language.say(text)));
        words.extend(split(text));
        words
    };
    let mut hits: Vec<(u8, Item)> = Vec::new();
    for p in places {
        let holds = |words: &[String]| telling.iter().all(|t| words.iter().any(|w| w.starts_with(t.as_str())));
        let mut words = said(&p.row.title);
        let rank = if holds(&words) {
            0
        } else {
            words.extend(split(p.also));
            if holds(&words) {
                1
            } else {
                words.extend(said(&p.row.subtitle));
                if !holds(&words) {
                    continue;
                }
                2
            }
        };
        hits.push((rank, p.row));
    }
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn titles(asked: &str, language: &str) -> Vec<String> {
        let mut places: Vec<Place> = settings::groups().into_iter().flat_map(|(.., links)| links).map(page).collect();
        places.push(page(go("mine", "Looks and themes", "Colors, themes", crate::looks::MINE, "settings")));
        places.push(page(go(
            "p",
            "Profiles and parental limits",
            "Those you look after",
            crate::profiles::LIST,
            "users",
        )));
        found(places, asked, &Words::of(language)).into_iter().map(|i| i.title).collect()
    }

    #[test]
    fn a_setting_is_found_by_what_people_call_it() {
        for (asked, first) in [
            ("dark mode", "Looks and themes"),
            ("Turn on dark mode", "Looks and themes"),
            ("parental controls", "People and sign-in"),
            ("captions", "Language and time"),
            ("buffering", "Quality and converting"),
            ("plugins", "Module updates"),
            ("backup", "Backup"),
            ("disk full", "Make room"),
        ] {
            assert_eq!(titles(asked, "en").first().map(String::as_str), Some(first), "{asked}");
        }
        assert!(titles("parental controls", "en").contains(&"Profiles and parental limits".to_owned()));
        assert!(titles("zebra", "en").is_empty() && titles(" - ", "en").is_empty());
    }

    #[test]
    fn a_name_that_says_it_comes_before_one_that_mentions_it() {
        assert_eq!(titles("remote", "en")[0], "Playback and remote control");
        assert!(titles("updates", "en").starts_with(&["Updates".to_owned(), "Module updates".to_owned()][..1]));
    }

    #[test]
    fn it_is_found_in_the_readers_own_words() {
        let words = Words::of("fr");
        let own = words.say("Backup").into_owned();
        assert_ne!(own, "Backup", "French has a word for it");
        assert_eq!(titles(&own, "fr").first().map(String::as_str), Some("Backup"));
    }

    /// Everyday words for a page or a setting that is gone would find nothing, and nobody would notice.
    #[test]
    fn every_everyday_word_is_of_something_there() {
        let mut there: Vec<String> =
            settings::groups().into_iter().flat_map(|(.., links)| links).map(|l| l.to).collect();
        there.extend(you::ALL.iter().map(|id| to_page(id)));
        for (id, _) in PAGES {
            assert!(there.contains(&to_page(id)), "{id}");
        }
        for to in there {
            assert!(PAGES.iter().any(|(id, _)| to_page(id) == to), "{to} has no everyday words");
        }
    }
}
