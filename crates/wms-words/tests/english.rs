// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is in memory. One test, on its own in its program: what others load would show in it.

use std::time::Duration;

use wms_words::{Words, chosen, counted, isolate, loaded};

#[tokio::test(start_paused = true)]
async fn english_loads_nothing_and_a_language_is_let_go_when_unused() {
    let english = Words::of(chosen("", "en-GB,en;q=0.9"));
    assert!(english.is_english());
    assert_eq!(english.say("Settings"), "Settings");
    assert_eq!(english.say(&format!("Remove {}", isolate("Ana"))), "Remove Ana");
    assert_eq!(Words::of("xx").say("Settings"), "Settings");
    assert_eq!(counted("{count} album", "{count} albums", 1), "1 album");
    assert!(loaded().is_empty(), "{:?}", loaded());

    assert_eq!(Words::of("de").say("Settings"), "Einstellungen");
    assert_eq!(loaded(), ["de"]);
    tokio::time::sleep(Duration::from_secs(60)).await;
    Words::of("fr");
    tokio::time::sleep(Duration::from_secs(60)).await;
    Words::of("de");
    Words::of("pl");
    let mut now = loaded();
    now.sort_unstable();
    assert_eq!(now, ["de", "pl"], "the one used longest ago made room");

    tokio::time::sleep(Duration::from_secs(9 * 60)).await;
    Words::of("pl");
    tokio::time::sleep(Duration::from_secs(2 * 60)).await;
    assert_eq!(loaded(), ["pl"], "German wasn't used for ten minutes");
    tokio::time::sleep(Duration::from_secs(10 * 60)).await;
    assert!(loaded().is_empty());

    // Someone who asks for another language with every request has few of them unpacked.
    let all = ["de", "fr", "pl", "it", "es", "nl", "ar"];
    let unpacked = |languages: &[&str]| languages.iter().filter(|l| !Words::of(l).is_english()).count();
    assert_eq!(unpacked(&all), 4);
    assert_eq!(Words::of("ar").language(), "en", "and says that what they get is English");
    assert_eq!(Words::of("it").language(), "it", "a language in memory is there for everyone");
    assert_eq!(loaded().len(), 2);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(Words::of("ar").language(), "ar");
}
