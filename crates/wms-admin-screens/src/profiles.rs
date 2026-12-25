// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The profiles a person looks after, and each one's limits: an administrator looks after everyone, an adult the Kids
//! profiles (unless the administrator keeps that to themself), and Kids and Guest profiles nobody. A profile page is
//! never about the person asking: their own is on `you/`.
//!
//! Page ids: `profiles/all` (the list, adding a profile and, for an administrator, the parents' PIN and the ratings
//! country) and `profiles/<id>` (one profile: name and picture, password, what they see, what they can do, screen
//! time, and today).

use serde_json::json;
use witty_client_api::types::{
    Account, AccountList, ContentFilters, LibraryList, Limits, ModuleSwitches, ScreenTime, Settings, TimeRules,
};
use witty_screens::{ControlCondition, Item, Page, Section};
use wms_core::ratings::{RATING_COUNTRIES, SYSTEMS};
use wms_screens::Ask;
use wms_words::{counted, isolate};

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page, looking_after,
    parts::*,
    people::{looked_after, new_password_rows, picture_rows, role_name, shown_name},
    you::today_rows,
};

/// What the control of a module's own switch is named: this, then the switch's id.
pub const SWITCH: &str = "switch-";

/// The list of profiles.
pub(crate) const LIST: &str = "profiles/all";

/// The kinds of media an age can be set for on its own, and their names.
const KINDS: [(&str, &str); 5] = [
    ("film", "Films and videos"),
    ("tv", "TV shows"),
    ("game", "Games"),
    ("music", "Music and audio"),
    ("book", "Books"),
];

/// The ages offered for what a profile may watch, with what each means. `None` is no age limit.
const AGES: [(Option<i32>, &str); 6] = [
    (Some(0), "Little kids"),
    (Some(7), "Kids 7+"),
    (Some(10), "Older kids 10+"),
    (Some(13), "Teens 13+"),
    (Some(16), "Older teens 16+"),
    (None, "Everything"),
];

/// What a profile can be kept from doing: its name in the contract, what it is called, and what it does.
pub(crate) const FEATURES: [(&str, &str, &str); 12] = [
    ("games", "Games", "Play games here or on a game PC. Off hides game libraries too."),
    ("recordings", "Recording Live TV", "Record programmes and keep recording rules."),
    ("downloads", "Downloads", "Save a copy of a photo or video to their device."),
    ("sharing", "Share links", "Make links that open a photo, video or album without signing in."),
    ("comments", "Comments", "Read and write comments."),
    (
        "watchParties",
        "Watch parties",
        "Start a watch party, or join one with its code. They only ever see what their limits allow.",
    ),
    (
        "remoteControl",
        "Playing on other devices",
        "Play on and steer other devices. Off, their own devices can still be played on by whoever is allowed to.",
    ),
    ("away", "Use away from home", "Off keeps this profile to your home network: it is signed out everywhere else."),
    ("editProfile", "Change their own name and picture", "Their username and password stay with whoever manages them."),
    (
        "editLayout",
        "Rearrange pages for themselves",
        "Reorder, hide and pin the rows of Home and other pages, and choose card sizes. Off shows every page as you set it up.",
    ),
    ("activity", "Watch history", "See what they watched and their year in review. You see it either way."),
    (
        "seePlaces",
        "Where photos were taken",
        "See the place noted in photos and videos. Off leaves it out; a video's own file still holds it.",
    ),
];

/// How long a day may be, in minutes. 0 is no limit.
const ALLOWANCES: [i32; 9] = [0, 30, 45, 60, 90, 120, 180, 240, 360];

/// A daily allowance in words.
pub(crate) fn allowance(m: i32) -> String {
    match m {
        0 => "No limit".into(),
        m if m < 60 => counted("{count} minute", "{count} minutes", m.unsigned_abs().into()),
        m if m % 60 == 0 => counted("{count} hour", "{count} hours", (m / 60).unsigned_abs().into()),
        m => format!("{} h {} min", m / 60, m % 60),
    }
}

/// The ratings an age lets through, for a kind of media, by the boards of the ratings country (or the US): "PG, TV-Y7".
fn examples(kind: &str, age: i32, country: &str) -> String {
    let of = |c: &str| -> Vec<&'static str> {
        SYSTEMS
            .iter()
            .filter(|s| s.kinds.contains(&kind) && (s.country == c || s.country.is_empty()))
            .filter_map(|s| s.ratings.iter().rev().find(|r| i32::from(r.age) <= age).map(|r| r.label))
            .collect()
    };
    let mut found = of(country);
    if found.is_empty() {
        found = of("US");
    }
    found.dedup();
    found.join(", ")
}

/// An age in words, with the ratings it lets through.
fn age_label(age: i32, named: &str, kind: &str, country: &str) -> String {
    let named = if named.is_empty() {
        if age == 0 { "For everyone".to_owned() } else { format!("Up to age {age}") }
    } else {
        named.to_owned()
    };
    match examples(kind, age, country) {
        e if e.is_empty() => named,
        e => format!("{named} · {}", isolate(&e)),
    }
}

/// The age choices for what a profile may watch: value is the age, or "none".
fn age_choices(current: Option<i32>, country: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = AGES
        .iter()
        .map(|(age, named)| match age {
            Some(a) => (a.to_string(), age_label(*a, named, "film", country)),
            None => ("none".into(), (*named).into()),
        })
        .collect();
    if let Some(a) = current
        && !AGES.iter().any(|(x, _)| *x == Some(a))
    {
        out.insert(out.len() - 1, (a.to_string(), age_label(a, "", "film", country)));
    }
    out
}

/// One of the profiles pages, for someone who looks after others.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask, id: &str) -> Option<Page> {
    if !ask.viewer.account.role.is_adult() {
        return None;
    }
    let rest = id.strip_prefix("profiles/")?;
    if rest == "all" {
        return Some(all(ask));
    }
    if let Some(id) = rest.strip_suffix("/time") {
        return crate::time_asked::page(backend, ask, id).await;
    }
    if let Some((id, found)) = rest.split_once("/asked") {
        let found = found.strip_prefix('/');
        return crate::title_asked::page(backend, ask, id, found).await;
    }
    // The page itself, or what was found to choose for it.
    let (rest, find) = rest.split_once("/find/").map_or((rest, None), |(id, words)| (id, Some(words)));
    Some(match looked_after(backend, ask, rest).await {
        Ok(account) => match find {
            Some(_) if word(&account.role) == "admin" => return None,
            Some(words) => return looking_after::found_page(&account, words),
            None => one(ask, &account),
        },
        Err(Fault::Unavailable(_)) => return None,
        Err(fault) => fault_page("profile", "Profile", "user", &fault, ""),
    })
}

/// Every profile this person looks after, adding one, and the household's own settings.
fn all(ask: &Ask) -> Page {
    let admin = ask.viewer.is_admin();
    let (title, about) = if admin {
        ("Everyone on this server", "Choose a profile to change its name, password and limits.")
    } else {
        ("Kids profiles you look after", "Choose a profile to change its name, password and limits.")
    };
    let mut s = vec![
        text("about", "body", about),
        list("profiles", title, "server.profileList", json!({}), "There are no profiles to look after yet."),
        form(
            "add",
            "Add a person",
            "profiles.add",
            "",
            "Add",
            vec![list("add-rows", "", "server.profileNew", json!({}), "")],
        ),
    ];
    if admin {
        s.extend(crate::you::confirm(
            ask,
            "admin-confirm",
            "Adding or changing an administrator asks for your password again.",
        ));
        s.push(form(
            "house",
            "For the whole household",
            "profiles.house",
            "",
            "Save",
            vec![list("house-rows", "", "server.profileHouse", json!({}), "")],
        ));
        s.push(button(
            "clear-pin",
            "Remove the parents' PIN",
            "profiles.clearPin",
            json!({}),
            "Remove the parents' PIN? A parent's own sign-in gives more time instead, and kids' profiles can be left freely.",
            "secondary",
        ));
    }
    document("profiles", "Profiles and parental limits", "users", s)
}

/// One profile.
fn one(ask: &Ask, a: &Account) -> Page {
    let id = a.id.as_str();
    let role = word(&a.role);
    let limited = role != "admin";
    let list_of = |sid: &str, kind: &str| list(sid, "", kind, json!({"account": id}), "");
    let mut s = vec![
        heading("who", &shown_name(a)),
        text("who-sub", "caption", &format!("{} · {}", isolate(&format!("@{}", a.name)), role_name(&role))),
    ];
    if limited {
        s.push(list_of("unread", "server.profileUnread"));
    }
    let mut parts: Vec<(&str, &str, Vec<Section>)> = Vec::new();
    parts.push((
        "name",
        "Name and picture",
        vec![form("names", "", "profiles.names", id, "Save", vec![list_of("names-rows", "server.profileName")])],
    ));
    let mut password_part = Vec::new();
    if role == "admin" {
        password_part.extend(crate::you::confirm(
            ask,
            "pw-confirm",
            "A new password for an administrator asks for your password again.",
        ));
    }
    password_part.push(text(
        "password-about",
        "body",
        if role == "kids" || role == "guest" {
            "They'll need this to sign in. The old one stops working, and they're signed out on every device."
        } else {
            "Tell them what it is, and ask them to change it when they next sign in. The old one stops working, and they're signed out on every device."
        },
    ));
    password_part.push(form(
        "password-form",
        "",
        "profiles.password",
        id,
        "Save",
        vec![list_of("password-rows", "server.profilePassword")],
    ));
    if (role == "kids" || role == "guest") && a.has_password {
        password_part.push(button(
            "no-password",
            "Remove it",
            "profiles.removePassword",
            json!({"account": id}),
            "Remove the password? They sign in with a tap on your home network.",
            "secondary",
        ));
    }
    let password_label = if role == "kids" || role == "guest" { "Password or PIN" } else { "Password" };
    parts.push(("password", password_label, password_part));
    if limited {
        let undo = "Undo these changes";
        let mut see = vec![
            form_with_cancel("see-form", "profiles.see", id, undo, vec![list_of("see-rows", "server.profileSee")]),
            text(
                "see-ratings",
                "caption",
                "Age limits go by the ratings country an administrator chooses. A title with no rating is shown only when that is allowed.",
            ),
        ];
        if ask.viewer.is_admin() {
            see.push(list_of("see-unknown", "server.profileUnknownRatings"));
        }
        parts.push(("see", "What they see", see));
        if role == "kids" || role == "guest" {
            parts.push((
                "content",
                "Content filters",
                vec![
                    text(
                        "content-about",
                        "body",
                        "What to do about parts of a video. Titles only have these when their .wittyinfo file marks them. Only whoever looks after this profile can change them.",
                    ),
                    form("content-form", "", "profiles.content", id, "Save", vec![list_of("content-rows", "server.profileContent")]),
                ],
            ));
        }
        parts.push(("genres", "Genres", looking_after::genres(id)));
        parts.push(("titles", "Titles and collections", looking_after::titles(id)));
        parts.push((
            "do",
            "What they can do",
            vec![form_with_cancel("do-form", "profiles.do", id, undo, vec![list_of("do-rows", "server.profileDo")])],
        ));
        parts.push((
            "time",
            "Screen time",
            vec![
                text("time-about", "body", "Time is counted by the server while this profile is playing something, on any device. When it runs out, what is playing stops and the profile is told why. A parent can give more."),
                form_with_cancel("time-form", "profiles.time", id, undo, vec![list_of("time-rows", "server.profileTime")]),
                text("time-holidays", "caption", "School holidays aren't known to the server: change these when they start."),
            ],
        ));
        parts.push((
            "today",
            "Today",
            vec![
                list_of("today-list", "server.profileToday"),
                text("extra-about", "body", "Give more time today:"),
                row(
                    "extra",
                    [15, 30, 60]
                        .iter()
                        .map(|m| {
                            let label = allowance(*m);
                            button(
                                &format!("extra-{m}"),
                                &label,
                                "profiles.extra",
                                json!({"account": id, "minutes": m}),
                                "",
                                "secondary",
                            )
                        })
                        .collect(),
                ),
            ],
        ));
    }
    if limited {
        parts.push(("report", "Last two weeks", looking_after::report(a)));
    }
    s.push(tabs("parts", parts));
    let mut leaving = Vec::new();
    if role == "admin" {
        leaving.extend(crate::you::confirm(
            ask,
            "remove-confirm",
            "Removing an administrator asks for your password again.",
        ));
    }
    leaving.push(button(
        "remove",
        &format!("Remove {}", shown_name(a)),
        "profiles.remove",
        json!({"account": id}),
        &format!("Remove \"{}\"? Their watch history is deleted too. This can't be undone.", shown_name(a)),
        "secondary",
    ));
    s.extend(leaving);
    document("profile", &format!("Profile: {}", shown_name(a)), "user", s)
}

/// A form whose changes can be undone before they are saved.
fn form_with_cancel(id: &str, op: &str, item: &str, cancel: &str, children: Vec<Section>) -> Section {
    let mut f = form(id, "", op, item, "Save limits", children);
    f.props.insert("cancelLabel".into(), cancel.into());
    f
}

/// A short line about what a profile is limited to.
fn summary(l: &Limits) -> String {
    let mut out = Vec::new();
    match &l.ages {
        Some(a) => out.push(
            AGES.iter()
                .find(|(x, _)| *x == Some(a.age))
                .map_or_else(|| format!("Up to age {}", a.age), |(_, n)| (*n).to_owned()),
        ),
        None => out.push("Any age".into()),
    }
    if let Some(ids) = &l.library_ids {
        out.push(counted("{count} library", "{count} libraries", ids.len() as u64));
    }
    if l.kinds.is_some() {
        out.push("ages by kind".into());
    }
    if l.channels.as_ref().is_some_and(|c| !c.library && !c.tuner) {
        out.push("no Live TV".into());
    }
    if l.time.is_some() {
        out.push("screen time".into());
    }
    let off = l.off.as_ref().map_or(0, |o| o.iter().filter(|f| word(*f) != "editProfile").count());
    if off > 0 {
        out.push(counted("{count} thing turned off", "{count} things turned off", off as u64));
    }
    out.join(" · ")
}

/// An age for one kind of media: the same as the rest, an age, or none.
fn kind_choices(kind: &str, current: Option<i32>, country: &str) -> Vec<(String, String)> {
    let mut ages: Vec<i32> = SYSTEMS
        .iter()
        .filter(|s| s.kinds.contains(&kind) && (s.country == country || s.country == "US" || s.country.is_empty()))
        .flat_map(|s| s.ratings.iter().map(|r| i32::from(r.age)))
        .collect();
    if let Some(a) = current.filter(|a| *a < 21) {
        ages.push(a);
    }
    ages.sort_unstable();
    ages.dedup();
    let mut out = vec![("same".to_owned(), "The same as everything else".to_owned())];
    out.extend(ages.into_iter().map(|a| (a.to_string(), age_label(a, "", kind, country))));
    out.push(("none".into(), "No age limit".into()));
    out
}

/// The rows that choose a profile's age limits: for everything, and for each kind of title.
pub(crate) fn age_rows(l: &Limits, country: &str) -> Vec<Item> {
    let current = l.ages.as_ref().map(|x| x.age);
    let age_value = current.map_or_else(|| "none".to_owned(), |a| a.to_string());
    let mut rows = vec![with_control(
        item("age", "What may they watch?", "The highest age rating they see"),
        select("age", &age_value, &pairs(&age_choices(current, country))),
    )];
    let mut unrated = switch("unrated", l.ages.as_ref().is_some_and(|x| x.unrated));
    unrated.show_if = Some(ControlCondition { name: "age".into(), equals: Some("none".into()), not: true });
    rows.push(with_control(
        item("unrated", "Also show titles without a rating", "Home videos and files that weren't matched"),
        unrated,
    ));
    for (k, label) in KINDS {
        let mine = l.kinds.as_ref().and_then(|ka| match k {
            "film" => ka.film.as_ref(),
            "tv" => ka.tv.as_ref(),
            "game" => ka.game.as_ref(),
            "music" => ka.music.as_ref(),
            _ => ka.book.as_ref(),
        });
        let value = match mine {
            None => "same".to_owned(),
            Some(m) if m.age >= 21 => "none".to_owned(),
            Some(m) => m.age.to_string(),
        };
        rows.push(with_control(
            item(&format!("kind-{k}"), label, "A different age for this kind"),
            select(&format!("kind-{k}"), &value, &pairs(&kind_choices(k, mine.map(|m| m.age), country))),
        ));
        let mut also = switch(&format!("unrated-{k}"), mine.is_some_and(|m| m.unrated));
        also.show_if = Some(ControlCondition { name: format!("kind-{k}"), equals: Some("same".into()), not: true });
        rows.push(with_control(
            item(&format!("unrated-{k}"), &format!("{label}: also those with no rating"), ""),
            also,
        ));
    }
    rows
}

/// The rows that choose a profile's screen time: how long each day, and the hours.
pub(crate) fn time_rows(t: TimeRules) -> Vec<Item> {
    let minutes = |name: &str, label: &str, about: &str, now: i32| {
        let mut list: Vec<i32> = ALLOWANCES.to_vec();
        if !list.contains(&now) {
            list.push(now);
            list.sort_unstable();
        }
        let opts: Vec<(String, String)> = list.iter().map(|m| (m.to_string(), allowance(*m))).collect();
        with_control(item(name, label, about), select(name, &now.to_string(), &pairs(&opts)))
    };
    let episodes = {
        let now = t.episodes_a_day.unwrap_or(0);
        let mut list: Vec<i32> = vec![0, 1, 2, 3, 4, 5, 6, 8, 10];
        if !list.contains(&now) {
            list.push(now);
            list.sort_unstable();
        }
        let opts: Vec<(String, String)> = list
            .iter()
            .map(|n| {
                let label = if *n == 0 { "No limit".to_owned() } else { n.to_string() };
                (n.to_string(), label)
            })
            .collect();
        let about = "After that the player says good night.";
        with_control(
            item("episodesADay", "Episodes a day", about),
            select("episodesADay", &now.to_string(), &pairs(&opts)),
        )
    };
    vec![
        episodes,
        minutes("schoolDayMinutes", "School days", "Monday to Friday.", t.school_day_minutes.unwrap_or(0)),
        minutes("weekendMinutes", "Weekends", "Saturday and Sunday.", t.weekend_minutes.unwrap_or(0)),
        with_control(
            item(
                "from",
                "Not before",
                "Leave empty for no earliest time. With a bedtime and nothing here, the day starts at 6:00.",
            ),
            time_field("from", t.from.as_deref()),
        ),
        with_control(
            item("schoolNightUntil", "Bedtime on school nights", "Sunday to Thursday evenings."),
            time_field("schoolNightUntil", t.school_night_until.as_deref()),
        ),
        with_control(
            item("weekendUntil", "Bedtime on Fridays and Saturdays", "Leave empty for none."),
            time_field("weekendUntil", t.weekend_until.as_deref()),
        ),
    ]
}

/// Pairs as the select control takes them.
fn pairs(v: &[(String, String)]) -> Vec<(&str, &str)> {
    v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
}

/// A list of words, as typed with commas between.
fn commas(v: Option<&Vec<String>>) -> String {
    v.map(|v| v.join(", ")).unwrap_or_default()
}

/// The rows of the modules' own switches.
fn module_rows(all: &ModuleSwitches) -> Vec<Item> {
    let mut rows = Vec::new();
    for m in &all.modules {
        for s in &m.switches {
            let mut about = vec![isolate(&m.name)];
            if !m.enabled {
                about.push("This module is turned off now. What you choose holds once it is on.".into());
            }
            if s.new {
                let how =
                    if s.off { "New. It is off until you turn it on." } else { "New. It is on until you turn it off." };
                about.push(how.into());
            }
            // An id is short, so it is the row's number: two switches never share one.
            let row = item(&format!("switch-{}", rows.len()), &isolate(&s.label), &about.join(" · "));
            rows.push(with_control(row, switch(&format!("{SWITCH}{}", s.id), !s.off)));
        }
    }
    if !all.gone.is_empty() {
        let kept = counted(
            "{count} switch stays off for when its module is installed again.",
            "{count} switches stay off for when their modules are installed again.",
            all.gone.len() as u64,
        );
        rows.push(item("gone", "Modules that aren't installed", &kept));
    }
    rows
}

/// A field for a time of day, empty for none.
fn time_field(name: &str, value: Option<&str>) -> witty_screens::Control {
    field(name, value.unwrap_or(""), "time", "")
}

/// The rows of one of the profiles pages' lists. `account` is the profile a page is about; it has to be one this person
/// looks after.
pub(crate) async fn items(
    backend: &dyn Backend,
    ask: &Ask,
    kind: &str,
    account: &str,
    words: &str,
) -> Result<Listing, Fault> {
    let v = &ask.viewer;
    let admin = v.is_admin();
    match kind {
        "server.profileAsked" | "server.profileAskedFind" | "server.profileAskedFound" => {
            looked_after(backend, ask, account).await?;
            crate::title_asked::items(backend, ask, kind, account, words).await?.into()
        }
        "server.profileList" => {
            let list: AccountList = get(backend, v, Read::Accounts).await?;
            let me = v.account.id.to_string();
            let mut rows = Vec::new();
            for a in list.accounts.iter().filter(|a| a.id != me) {
                let role = word(&a.role);
                let mut about = Vec::new();
                if a.display_name.as_deref().is_some_and(|d| !d.is_empty() && d != a.name) {
                    about.push(format!("Signs in as {}", isolate(&a.name)));
                }
                if role == "admin" {
                    about.push("No limits".into());
                } else {
                    match get::<Limits>(backend, v, Read::Limits(a.id.clone())).await {
                        Ok(l) => about.push(summary(&l)),
                        Err(Fault::LimitsUnread(_)) => about.push("limits can't be read".into()),
                        Err(_) => {}
                    }
                }
                if let Some(day) = &a.last_day {
                    about.push(format!("last day {day}"));
                }
                if !a.has_password {
                    about.push("no password".into());
                }
                let mut it = item(&a.id, &shown_name(a), &about.join(" · "));
                it.trailing = role_name(&role).into();
                it.icon = if role == "kids" { "kids" } else { "user" }.into();
                it.action = Some(witty_screens::Action::navigate(to_page(&format!("profiles/{}", a.id))));
                rows.push(it);
            }
            return Ok(rows.into());
        }
        "server.profileNew" => {
            let mut kinds = vec![("kids", "Kids: only shows titles up to the age you choose")];
            if admin {
                kinds.insert(0, ("adult", "Adult: a full account with its own password and watch history"));
                kinds.push(("guest", "Guest: for visitors, with limited titles and no settings"));
                kinds.push(("admin", "Administrator: can change everything"));
            }
            let mut name = field("name", "", "text", "");
            (name.max_length, name.required) = (40, true);
            let mut display = field("displayName", "", "text", "");
            display.max_length = 60;
            let mut pw = password("password", false, "new-password");
            pw.min_length = 4;
            let settings: Settings = get(backend, v, Read::Settings).await?;
            let mut age = select("age", "7", &pairs(&age_choices(None, &settings.rating_country)));
            age.show_if = Some(ControlCondition { name: "role".into(), equals: Some("kids".into()), not: false });
            let mut rows = vec![with_control(item("role", "Kind of profile", ""), select("role", kinds[0].0, &kinds))];
            rows.push(with_control(
                item("name", "Username", "What they sign in with. It has to be theirs alone."),
                name,
            ));
            rows.push(with_control(
                item("displayName", "Profile name (optional)", "What they're called around the app"),
                display,
            ));
            rows.push(with_control(
                item(
                    "password",
                    "Password",
                    "At least 8 characters for an adult. Kids and Guest may have a PIN of 4 or more; without one, they sign in with a tap at home.",
                ),
                pw,
            ));
            rows.push(with_control(
                item(
                    "age",
                    "What may they watch?",
                    "Kids profiles start kid-safe: change any of it under their limits.",
                ),
                age,
            ));
            // What modules add is off until it is turned on, here or later under the profile's limits.
            match get(backend, v, Read::NewModuleSwitches).await {
                Ok(switches) => rows.extend(module_rows(&switches).into_iter().map(|mut row| {
                    if let Some(c) = &mut row.control {
                        c.show_if =
                            Some(ControlCondition { name: "role".into(), equals: Some("kids".into()), not: false });
                    }
                    row
                })),
                Err(Fault::Unavailable(_)) => {}
                Err(e) => rows.push(item("switches", "The modules' switches can't be shown", e.words())),
            }
            return Ok(rows.into());
        }
        "server.profileHouse" if admin => {
            let s: Settings = get(backend, v, Read::Settings).await?;
            let countries: Vec<(&str, &str)> = RATING_COUNTRIES.iter().map(|c| (c.code, c.name)).collect();
            return Ok(vec![
                with_control(
                    item(
                        "parentsPin",
                        "Parents' PIN",
                        if s.parents_pin_set {
                            "A parent types it on a child's device to give more time or leave a kids' profile. A PIN is set: type a new one to change it."
                        } else {
                            "A parent types it on a child's device to give more time or leave a kids' profile. None is set: a parent's own sign-in does it instead."
                        },
                    ),
                    pin("parentsPin", s.parents_pin_set, "new-password"),
                ),
                with_control(
                    item("ratingCountry", "Ratings country", "Titles keep this country's age rating when it has one, and the US rating when it doesn't. Age limits go by it."),
                    select("ratingCountry", &s.rating_country, &countries),
                ),
                with_control(
                    item("adultsManageKids", "Who may manage Kids profiles", ""),
                    select(
                        "adultsManageKids",
                        if s.adults_manage_kids { "adults" } else { "admin" },
                        &[("adults", "Every adult"), ("admin", "Only the administrator")],
                    ),
                ),
            ]
            .into());
        }
        _ => {}
    }
    // Everything else is about one profile, which has to be one this person looks after.
    let a = looked_after(backend, ask, account).await?;
    let role = word(&a.role);
    let young = role == "kids" || role == "guest";
    Ok(match kind {
        "server.profileName" => {
            let mut display = field("displayName", a.display_name.as_deref().unwrap_or(""), "text", &isolate(&a.name));
            display.max_length = 60;
            let mut name = field("name", &a.name, "text", "");
            (name.max_length, name.required) = (40, true);
            let mut rows = vec![
                with_control(item("displayName", "Profile name", "What they're called around the app."), display),
                with_control(item("name", "Username", "What they sign in with."), name),
            ];
            rows.extend(picture_rows(&a, "Their initial"));
            rows.into()
        }
        "server.profilePassword" => new_password_rows(!young, false).into(),
        "server.profileContent" if young => {
            let filters: ContentFilters = get(backend, v, Read::ContentFilters(a.id.clone())).await?;
            crate::you::content_rows(&serde_json::to_value(&filters).unwrap_or_default()).into()
        }
        "server.profileToday" if role != "admin" => {
            let t: ScreenTime = get(backend, v, Read::ScreenTime(a.id.clone())).await?;
            today_rows(&t).into()
        }
        "server.profileSee" if role != "admin" => {
            let l: Limits = get(backend, v, Read::Limits(a.id.clone())).await?;
            let s: Settings = get(backend, v, Read::Settings).await?;
            let country = s.rating_country.as_str();
            let mut rows = age_rows(&l, country);
            if let Ok(libraries) = get::<LibraryList>(backend, v, Read::Libraries).await {
                for lib in &libraries.libraries {
                    let on = l.library_ids.as_ref().is_none_or(|ids| ids.contains(&lib.id));
                    rows.push(with_control(
                        item(
                            &format!("library-{}", lib.id),
                            &isolate(&lib.name),
                            "Turn a library off to hide it from them",
                        ),
                        switch(&format!("library-{}", lib.id), on),
                    ));
                }
            }
            let mut only = field("onlyGenres", &commas(l.only_genres.as_ref()), "text", "Animation, Family");
            only.max_length = 2000;
            rows.push(with_control(
                item("onlyGenres", "Show only these genres", "Commas between them. Empty shows every genre."),
                only,
            ));
            let mut hide = field("blockedGenres", &commas(l.blocked_genres.as_ref()), "text", "Horror");
            hide.max_length = 2000;
            rows.push(with_control(item("blockedGenres", "Hide these genres", "Commas between them."), hide));
            let mut tags = field("blockedTags", &commas(l.blocked_tags.as_ref()), "text", "");
            tags.max_length = 2000;
            rows.push(with_control(
                item(
                    "blockedTags",
                    "Hide videos with these tags",
                    "For video libraries with tags. Commas between them.",
                ),
                tags,
            ));
            rows.into()
        }
        "server.profileUnknownRatings" if admin && role != "admin" => {
            let hidden: i64 = get(backend, v, Read::HiddenByRating(a.id.clone())).await?;
            let says = match hidden {
                0 => return Ok(Vec::new().into()),
                1 => "1 title is hidden from this profile because its age rating isn't known.".to_owned(),
                n => format!("{n} titles are hidden from this profile because their age rating isn't known."),
            };
            let mut it = item("unknown-ratings", &says, "");
            // The list is a page of the web app's own.
            if ask.platform == "web" {
                it.action = Some(witty_screens::Action::navigate("/settings/library-health#health-ratings"));
            }
            vec![it].into()
        }
        "server.profileUnread" if role != "admin" => {
            match get::<Limits>(backend, v, Read::Limits(a.id.clone())).await {
                Err(Fault::LimitsUnread(_)) => {
                    let it = item(
                        "unread",
                        "This profile's limits can't be read",
                        "Everything is refused for it until you start them anew. The new ones are strict, and you can change them.",
                    );
                    let sure = "Start the limits anew? What this profile was limited to before is gone, and every switch of the modules is turned off.";
                    let anew = command("profiles.anew", json!({"account": a.id}), sure);
                    vec![with_actions(it, vec![("anew", "Start anew", anew)])].into()
                }
                _ => Vec::new().into(),
            }
        }
        "server.profileDo" if role != "admin" => {
            let l: Limits = get(backend, v, Read::Limits(a.id.clone())).await?;
            let off: Vec<String> = l.off.as_ref().map(|o| o.iter().map(word).collect()).unwrap_or_default();
            let mut rows: Vec<Item> = FEATURES
                .iter()
                .map(|(f, label, about)| {
                    let never = *f == "sharing" && young;
                    let about = if never {
                        "Only for adult accounts."
                    } else if *f == "comments" && young {
                        "Read comments. Kids and Guest profiles never write them."
                    } else {
                        *about
                    };
                    let mut c = switch(&format!("feature-{f}"), !never && !off.iter().any(|o| o.as_str() == *f));
                    if never {
                        c.disabled = true;
                    }
                    with_control(item(&format!("feature-{f}"), label, about), c)
                })
                .collect();
            let channels = l.channels.as_ref();
            rows.push(with_control(
                item("libraryChannels", "Live TV: channels made from this server's libraries", ""),
                switch("libraryChannels", channels.is_none_or(|c| c.library)),
            ));
            rows.push(with_control(
                item("tunerChannels", "Live TV: antenna, cable and internet TV channels", ""),
                switch("tunerChannels", channels.is_none_or(|c| c.tuner)),
            ));
            if young {
                rows.push(with_control(
                    item(
                        "keptOnDevice",
                        "Ask for the parents' PIN to switch away or sign out on this profile's devices",
                        "Only once a parents' PIN is set. A parent can also switch with their own password.",
                    ),
                    switch("keptOnDevice", l.kept_on_device.unwrap_or(false)),
                ));
            }
            rows.push(with_control(
                item(
                    "lastDay",
                    "Ends by itself",
                    "After its last day it is signed out everywhere, until you move the day",
                ),
                last_day(l.last_day.as_deref()),
            ));
            match get(backend, v, Read::ModuleSwitches(a.id.clone())).await {
                Ok(switches) => rows.extend(module_rows(&switches)),
                Err(Fault::Unavailable(_)) => {}
                // They are saved only when they are shown, so the rest can be changed without them.
                Err(e) => rows.push(item("switches", "The modules' switches can't be shown", e.words())),
            }
            rows.into()
        }
        "server.profileTime" if role != "admin" => {
            let l: Limits = get(backend, v, Read::Limits(a.id.clone())).await?;
            time_rows(l.time.unwrap_or_default()).into()
        }
        _ => looking_after::items(backend, v, kind, &a, words).await?,
    })
}

/// When an account ends: never, some days from now, or the day it has.
fn last_day(kept: Option<&str>) -> witty_screens::Control {
    let today = jiff::ZonedDateTime::now().date();
    let mut options = vec![(String::new(), "Never".to_owned())];
    if let Some(day) = kept {
        let over = day.parse::<jiff::civil::Date>().map_or(true, |d| d < today);
        options.push((day.to_owned(), format!("{} {day}", if over { "Ended after" } else { "After" })));
    }
    for (days, label) in [
        (0, "After today"),
        (2, "In 3 days"),
        (6, "In a week"),
        (13, "In two weeks"),
        (29, "In a month"),
        (89, "In three months"),
    ] {
        let day = today.saturating_add(jiff::Span::new().days(days)).to_string();
        if kept != Some(day.as_str()) {
            options.push((day, label.to_owned()));
        }
    }
    let options: Vec<(&str, &str)> = options.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
    select("lastDay", kept.unwrap_or(""), &options)
}
