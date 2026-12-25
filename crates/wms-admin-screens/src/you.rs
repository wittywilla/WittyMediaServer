// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages about the person signed in, whoever they are: their name, picture and what the corner of the screen shows,
//! their password and two-step sign-in, the devices they are signed in on, connecting a device or a TV, and their
//! notifications. Each page is only ever about the person asking: no page or command here takes another account.

use serde_json::json;
use witty_client_api::types::{
    Account, Limits, NotificationChoices, NotificationList, P2pDeviceList, P2pInfo, Preferences, ScreenTime,
    SessionList, Settings, TwoFactor,
};
use witty_screens::{Control, ControlCondition, Item, Page, Section};
use wms_screens::Ask;
use wms_words::{counted, isolate};

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    notifications::note_line,
    parts::*,
    people::{confirm_rows, new_password_rows, picture_rows, role_name, shown_name},
    profiles::{age_rows, time_rows},
};

/// The page of the person signed in.
pub(crate) const ACCOUNT: &str = "you/account";
/// The devices they are signed in on, and connecting another.
pub(crate) const DEVICES: &str = "you/devices";
/// What the player skips and shows for them.
pub(crate) const PLAYING: &str = "you/playing";
/// Their notifications.
pub(crate) const NOTIFICATIONS: &str = "you/notifications";
/// The legal notices, for everyone.
pub(crate) const LEGAL: &str = "you/legal";
/// What the server is doing, for those the settings let see it.
pub(crate) const ACTIVITY: &str = "you/activity";

/// The kinds of notification and what each is about. The server offers each person only the kinds for them.
const KINDS: [(&str, &str, &str); 13] = [
    ("titles", "New titles", "When a scan adds new movies, albums, books and the like."),
    ("episodes", "New episodes", "When a scan finds new episodes of a show you can watch."),
    ("recordings", "Recordings", "When a recording you set up finishes, or fails."),
    ("downloads", "Copies for your devices", "When a copy for one of your devices is ready, or couldn't be made."),
    ("invites", "Invitations", "When someone invites you to watch together."),
    ("requests", "Requests", "When someone asks you for something, or what you asked for was answered or has come."),
    ("people", "From people here", "When someone sends you a title, or marks one as watched together."),
    ("signins", "New sign-ins", "When a new device signs in as you."),
    ("scans", "Failed scans", "When a library scan stops on an error."),
    ("modules", "Module updates", "When modules you have get new versions."),
    ("server", "The server", "When a new version is out, a drive is nearly full or a backup failed."),
    ("messages", "Messages", "What modules have to tell you."),
    ("weekly", "A weekly letter", "On Friday evening: what is new this week, and what you are part way through."),
];

/// One of the "you" pages, for whoever asks.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask, id: &str) -> Option<Page> {
    Some(match id {
        ACCOUNT => account(backend, ask).await,
        DEVICES => devices(backend, ask).await,
        PLAYING => playing(ask),
        crate::looks::MINE => crate::looks::mine(backend, ask).await,
        NOTIFICATIONS => notifications(backend, ask).await,
        ACTIVITY => crate::tasks::activity(backend, ask).await,
        // The same words for everyone, administrator or not.
        LEGAL => document("you-legal", "Legal", "info", crate::health::legal(backend, ask).await),
        _ => return None,
    })
}

/// A form that asks for the password again before what can't be undone, shown while this session isn't confirmed.
pub(crate) fn confirm(ask: &Ask, id: &str, why: &str) -> Vec<Section> {
    if ask.viewer.confirmed().is_ok() {
        return Vec::new();
    }
    vec![
        text(&format!("{id}-why"), "body", why),
        form(
            id,
            "Confirm it's you",
            "you.confirm",
            "",
            "Confirm",
            vec![list(&format!("{id}-rows"), "", "server.youConfirm", json!({}), "")],
        ),
    ]
}

/// The pages about the person asking, and those they look after others with.
pub(crate) async fn places(backend: &dyn Backend, ask: &Ask) -> Vec<Link> {
    let adult = ask.viewer.account.role.is_adult();
    let mut places = vec![
        go("devices", "Your devices", "Where you are signed in, and connecting another", DEVICES, "devices"),
        go("playing", "Watching and playing", "What the player skips, and what is shown", PLAYING, "play"),
        go("looks", "Looks and themes", "Colors, themes and how pages are laid out", crate::looks::MINE, "settings"),
        go("notifications", "Notifications", "What you're told about", NOTIFICATIONS, "info"),
        go("coming", "Coming up", "New episodes of the shows you watch, and when they come", "coming/up", "calendar"),
        go("legal", "Legal", "Terms of use, and what leaves this server", LEGAL, "list"),
    ];
    if ask.viewer.account.role != wms_core::Role::Guest {
        let last = places.len() - 1;
        places.insert(last, go("wishes", "Wishes", "Ask for something that isn't here", "wishes/mine", "star"));
        if ask.viewer.limits.can(wms_core::Feature::RemoteControl) {
            places.insert(last, go("morning", "Morning music", "Music that wakes you", "morning/music", "music"));
        }
    }
    if adult {
        let last = places.len() - 1;
        places.insert(
            last,
            go("discs", "Your discs", "Which shelf a disc is on, and who borrowed it", "discs/all", "disc"),
        );
    }
    // Administrators have the page of tasks. Nobody else is told of it unless the settings let them see it.
    if !ask.viewer.is_admin() && backend.read(&ask.viewer, Read::Tasks).await.is_ok() {
        places.push(go("activity", "Activity", "What the server is doing, and what it did", ACTIVITY, "history"));
    }
    if adult {
        places.push(go(
            "profiles",
            "Profiles and parental limits",
            "The profiles you look after",
            crate::profiles::LIST,
            "users",
        ));
    }
    places
}

/// Every page [`places`] may list.
#[cfg(test)]
pub(crate) const ALL: &[&str] = &[
    DEVICES,
    PLAYING,
    crate::looks::MINE,
    NOTIFICATIONS,
    "coming/up",
    LEGAL,
    "wishes/mine",
    "morning/music",
    "discs/all",
    ACTIVITY,
    crate::profiles::LIST,
];

/// Name, picture, password, two-step sign-in and screen time.
async fn account(backend: &dyn Backend, ask: &Ask) -> Page {
    let me: Account = match get(backend, &ask.viewer, Read::Me).await {
        Ok(a) => a,
        Err(fault) => return fault_page("you-account", "You", "user", &fault, "Your account can't be read."),
    };
    let adult = ask.viewer.account.role.is_adult();
    let mut s = vec![
        heading("who", &shown_name(&me)),
        text("who-sub", "caption", &format!("{} · {}", isolate(&format!("@{}", me.name)), role_name(&word(&me.role)))),
    ];
    if !adult {
        s.push(notice(
            "looked-after",
            "info",
            "Looked after by the adults here",
            "This profile's password and limits are managed by the adults of this server.",
        ));
    }
    let mut about = vec![form(
        "names",
        "Name and picture",
        "you.names",
        "",
        "Save",
        vec![list("names-rows", "", "server.youNames", json!({}), "")],
    )];
    about.push(list("corner", "", "server.youCorner", json!({}), ""));
    if ask.viewer.limits.time.is_some() {
        about.push(list("today", "Screen time today", "server.youToday", json!({}), ""));
    }
    about.extend(crate::find::searching(ask, "server.youFound"));
    about.push(links("places", "", places(backend, ask).await));
    let asks = may_ask(ask);
    if ask.viewer.limits.can(wms_core::Feature::Activity) {
        about.push(heading("moving-heading", "Coming from another media server?"));
        about.push(text(
            "moving-about",
            "body",
            "It may have written what was watched into the NFO files beside your movies and episodes. A file doesn't say who watched, so take this only if it was you.",
        ));
        about.push(button("moving", "Mark them as watched for me", "you.watched.nfo", json!({}), "", "secondary"));
    }
    about.push(button("sign-out", "Sign out", "session.end", json!({}), "Sign out on this device?", "secondary"));
    if crate::find::is_searching(ask) {
        // What was found stands alone, under the box it was typed in.
        about = crate::find::searching(ask, "server.youFound");
    }
    let mut parts = vec![("about", "You", about)];
    if adult {
        parts.push((
            "password",
            "Password",
            vec![
                text("password-about", "body", "Your other devices are signed out when it changes."),
                form(
                    "password-form",
                    "",
                    "you.password",
                    "",
                    "Change password",
                    vec![list("password-rows", "", "server.youPassword", json!({}), "")],
                ),
            ],
        ));
        parts.push(("two-step", "Two-step sign-in", two_step(backend, ask).await));
    }
    if asks {
        parts.push(("parent", "Ask a parent", ask_a_parent(ask)));
    }
    s.push(tabs("parts", parts));
    s.push(version());
    document("you-account", "You", "user", s)
}

/// Whether a parent can change something here, on this person's own device.
fn may_ask(ask: &Ask) -> bool {
    !ask.viewer.is_admin() && (!ask.viewer.account.role.is_adult() || ask.viewer.limits.time.is_some())
}

/// What a parent who is there does on a child's own device, without signing it in to another account.
fn ask_a_parent(ask: &Ask) -> Vec<Section> {
    let mut s = Vec::new();
    if ask.viewer.limits.time.is_some() {
        s.push(heading("ask-heading", "Ask for more time today"));
        s.push(text("ask-about", "body", "Whoever looks after this profile is told, and answers on their own device."));
        s.push(crate::time_asked::choices("ask", "you.time.ask", None));
    }
    if ask.viewer.limits.keeps_titles() {
        s.extend(crate::title_asked::ask_for_one());
    }
    s.push(text(
        "parent-about",
        "body",
        "For a parent who is here: type the parents' PIN, or your own name and password. This device stays signed in to this profile.",
    ));
    if ask.viewer.limits.time.is_some() {
        s.push(form(
            "more-time",
            "More time today",
            "you.parent.time",
            "",
            "Give more time",
            vec![list("more-time-rows", "", "server.youMoreTime", json!({}), "")],
        ));
    }
    if !ask.viewer.account.role.is_adult() {
        s.push(form(
            "parent-limits",
            "Ages and screen time",
            "you.parent.limits",
            "",
            "Save limits",
            vec![list("parent-limits-rows", "", "server.youLimits", json!({}), "")],
        ));
    }
    s
}

/// The rows a parent shows with that they're there. Only the first is needed when there is a PIN.
fn consent_rows(pin_set: bool) -> Vec<Item> {
    let mut rows = Vec::new();
    if pin_set {
        rows.push(with_control(item("parentsPin", "Parents' PIN", ""), pin("parentsPin", false, "off")));
    }
    let instead = if pin_set { "Without the PIN: the name you sign in with" } else { "The name you sign in with" };
    let mut name = field("name", "", "text", "");
    name.max_length = 64;
    rows.push(with_control(item("name", "A parent's name", instead), name));
    rows.push(with_control(item("password", "A parent's password", ""), password("password", false, "off")));
    let about = "Only with the password, and only if you use two-step sign-in";
    rows.push(with_control(item("code", "A parent's code from their app", about), sign_in_code("code")));
    rows
}

/// Two-step sign-in: a code from an app on the phone as well as the password.
async fn two_step(backend: &dyn Backend, ask: &Ask) -> Vec<Section> {
    let t: TwoFactor = match get(backend, &ask.viewer, Read::TwoFactor).await {
        Ok(t) => t,
        Err(fault) => return vec![notice("tf-failed", "warning", "That can't be shown", fault.words())],
    };
    let mut s = vec![text(
        "tf-about",
        "body",
        "Signing in also asks for a 6-digit code from an app on your phone, so a stolen password isn't enough. It is optional, and worth having if you use the server away from home. Any authenticator app works.",
    )];
    if !t.available {
        s.push(notice("tf-none", "info", "Not for this profile", "Two-step sign-in is for adults' accounts."));
        return s;
    }
    if t.on {
        s.push(notice(
            "tf-on",
            "success",
            "On for your account",
            &counted(
                "{count} recovery code left.",
                "{count} recovery codes left.",
                t.recovery_left.unsigned_abs().into(),
            ),
        ));
        let asking = confirm(ask, "tf-confirm", "Turning it off asks for your password again.");
        if asking.is_empty() {
            s.push(button(
                "tf-off",
                "Turn off",
                "you.twoFactor.off",
                json!({}),
                "Turn off two-step sign-in? Signing in then takes only your password.",
                "secondary",
            ));
        }
        s.extend(asking);
        return s;
    }
    let asking = confirm(ask, "tf-confirm", "Setting it up asks for your password again.");
    if !asking.is_empty() {
        s.extend(asking);
        return s;
    }
    s.push(button("tf-start", "Set up", "you.twoFactor.start", json!({}), "", "primary"));
    // Where the code for the app appears once Set up is chosen: never in the page itself.
    s.push(text("tf-setup", "caption", "Choose Set up to get a QR code for your authenticator app."));
    s.push(form(
        "tf-turn-on",
        "",
        "you.twoFactor.on",
        "",
        "Turn on",
        vec![list("tf-code-rows", "", "server.youCode", json!({}), "")],
    ));
    s.push(text("tf-note", "caption", "Other devices signed in to your account are signed out when this turns on."));
    s
}

/// Where the person is signed in, the devices that may connect away from home, and signing in a TV.
async fn devices(backend: &dyn Backend, ask: &Ask) -> Page {
    let adult = ask.viewer.account.role.is_adult();
    let signed_in = vec![
        text("signed-in-about", "body", "Anything you don't recognize? Sign it out, then change your password."),
        list("sessions", "", "server.youDevices", json!({}), "You aren't signed in anywhere else."),
        row(
            "sessions-tools",
            vec![
                button(
                    "others",
                    "Sign out the others",
                    "sessions.endOthers",
                    json!({}),
                    "Sign out everywhere except on this device?",
                    "secondary",
                ),
                button("here", "Sign out here", "session.end", json!({}), "Sign out on this device?", "secondary"),
            ],
        ),
    ];
    let mut parts = vec![("signed-in", "Signed in", signed_in)];
    parts.push(("away", "Away from home", away(backend, ask).await));
    if adult {
        let mut tv = vec![
            text(
                "tv-about",
                "body",
                "Enter the code on your TV. You'll see which device is asking before anything happens.",
            ),
            form(
                "tv-check",
                "Which device is it?",
                "you.pair.check",
                "",
                "Check the code",
                vec![list("tv-check-rows", "", "server.youPairCode", json!({}), "")],
            ),
        ];
        let asking =
            confirm(ask, "tv-confirm", "Signing a device in as an administrator asks for your password again.");
        tv.extend(asking);
        tv.push(form(
            "tv-answer",
            "Sign it in",
            "you.pair.answer",
            "",
            "Done",
            vec![list("tv-answer-rows", "", "server.youPair", json!({}), "")],
        ));
        tv.push(text(
            "tv-note",
            "caption",
            "Only sign it in if you are looking at that code on your own TV right now.",
        ));
        parts.push(("tv", "Sign in a TV", tv));
    }
    document("you-devices", "Your devices", "devices", vec![tabs("parts", parts)])
}

/// The devices that connect away from home with a private connection, and inviting another.
async fn away(backend: &dyn Backend, ask: &Ask) -> Vec<Section> {
    let info: P2pInfo = match get(backend, &ask.viewer, Read::P2pInfo).await {
        Ok(i) => i,
        Err(Fault::Unavailable(_)) => {
            return vec![notice(
                "away-none",
                "info",
                "Not on this server",
                "This server doesn't connect devices away from home.",
            )];
        }
        Err(fault) => return vec![notice("away-failed", "warning", "That can't be shown", fault.words())],
    };
    let mut s = vec![
        text(
            "away-about",
            "body",
            "These devices can reach the server away from home over a private connection, signed in as you or a profile you look after.",
        ),
        list("away-devices", "", "server.youAway", json!({}), "No devices yet."),
    ];
    if !info.enabled {
        s.push(notice(
            "away-off",
            "info",
            "Off on this server",
            "An administrator turns on connecting away from home, under Remote access.",
        ));
        return s;
    }
    if ask.viewer.account.role.is_adult() && ask.viewer.limits.can(wms_core::Feature::Away) {
        s.push(form(
            "invite",
            "Connect a device",
            "you.away.invite",
            "",
            "Show a code",
            vec![list("invite-rows", "", "server.youInvite", json!({}), "")],
        ));
        // Where the QR code appears: the invitation is a way in, so it is never in the page itself.
        s.push(text(
            "invite-out",
            "caption",
            "Scan the code with the other device, or open the link on it. It works once, for a few minutes.",
        ));
    }
    s
}

/// Notifications: the bell's list, and the kinds this person is told about.
fn playing(ask: &Ask) -> Page {
    let part = |id: &str, about: &str, kind: &str| {
        vec![
            text(&format!("{id}-about"), "body", about),
            form(
                &format!("{id}-form"),
                "",
                "you.playing",
                "",
                "Save",
                vec![list(&format!("{id}-rows"), "", kind, json!({}), "")],
            ),
        ]
    };
    let mut parts = vec![
        (
            "skips",
            "Skipping",
            part(
                "skips",
                "What the player skips by itself, for you, on every device. Each time, a note offers Undo, and a part you went back to is left to play. For what is off here, the player shows a button to press instead.",
                "server.youSkips",
            ),
        ),
        ("shown", "What's shown", part("shown", "How things look for you, on every device.", "server.youShown")),
    ];
    // A Kids or Guest profile's content filters are chosen on its profile, by whoever looks after it.
    if ask.viewer.account.role.is_adult() {
        let about = "What to do about parts of a video. Titles only have these when their .wittyinfo file marks them.";
        parts.insert(1, ("content", "Content filters", part("content", about, "server.youContent")));
    }
    document("you-playing", "Watching and playing", "play", vec![tabs("parts", parts)])
}

/// Two rows for each kind of content: what to do, and from how strong a mark.
pub(crate) fn content_rows(chosen: &serde_json::Value) -> Vec<Item> {
    let acts = [("off", "Off"), ("warn", "Warn"), ("mute", "Mute"), ("skip", "Skip")];
    let strengths = [("1", "Mild and stronger"), ("2", "Moderate and stronger"), ("3", "Strong only")];
    let mut rows = Vec::new();
    for (id, title) in CONTENT {
        let kind = chosen.get(id);
        let act = kind.and_then(|k| k.get("action")).and_then(serde_json::Value::as_str).unwrap_or("off");
        let from = kind.and_then(|k| k.get("from")).and_then(serde_json::Value::as_i64).unwrap_or(1);
        rows.push(with_control(item(id, title, ""), select(id, act, &acts)));
        let strength = format!("from-{id}");
        rows.push(with_control(
            item(&strength, &format!("{title}: how strong"), ""),
            select(&strength, &from.to_string(), &strengths),
        ));
    }
    rows
}

/// What can be marked in a video, and its words.
const CONTENT: [(&str, &str); 9] = [
    ("violence", "Violence"),
    ("language", "Strong language"),
    ("nudity", "Nudity"),
    ("sex", "Sex"),
    ("drugs", "Drugs"),
    ("frightening", "Frightening scenes"),
    ("flashing", "Flashing lights"),
    ("discrimination", "Discrimination"),
    ("other", "Anything else marked"),
];

async fn notifications(backend: &dyn Backend, ask: &Ask) -> Page {
    let list_now: NotificationList = match get(backend, &ask.viewer, Read::Notifications).await {
        Ok(l) => l,
        Err(fault) => {
            return fault_page(
                "you-notifications",
                "Notifications",
                "info",
                &fault,
                "Notifications aren't available on this server.",
            );
        }
    };
    let mut recent = vec![
        text("recent-about", "body", "New episodes, finished recordings and updates show up here."),
        list("recent-list", "", "server.youNotes", json!({}), "Nothing new."),
    ];
    if !list_now.notifications.is_empty() {
        recent.push(row(
            "recent-tools",
            vec![
                button("read", "Mark all read", "you.notifications.read", json!({}), "", "secondary"),
                button(
                    "clear",
                    "Clear all",
                    "you.notifications.clear",
                    json!({}),
                    "Clear every notification? They stop being listed here, on every device you use.",
                    "secondary",
                ),
            ],
        ));
    }
    let mut choices = vec![
        text(
            "choices-about",
            "body",
            "Only changes your own profile. Turned off, nothing of that kind is kept for you.",
        ),
        form(
            "choices-form",
            "",
            "you.notifications.choices",
            "",
            "Save",
            vec![list("choices-rows", "", "server.youChoices", json!({}), "")],
        ),
    ];
    if ask.viewer.is_admin() {
        choices.push(links(
            "admin-link",
            "",
            vec![go(
                "channels",
                "Send them on by email or to a web address",
                "For an administrator",
                "admin/notifications",
                "settings",
            )],
        ));
    }
    let title = format!("Yours ({} unread)", list_now.unread);
    let parts = vec![("recent", title.as_str(), recent), ("choices", "What you're told about", choices)];
    document("you-notifications", "Notifications", "info", vec![tabs("parts", parts)])
}

/// A place a session was last used from, in words.
fn place(p: &str) -> &'static str {
    match p {
        "machine" => "This computer",
        "home" => "At home",
        "vpn" => "Away, through your VPN",
        "internet" => "Away, over the internet",
        _ => "Not used since signing in",
    }
}

/// The rows of one of the "you" pages' lists. Each is about the person asking, and nobody else.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str) -> Result<Listing, Fault> {
    let v = &ask.viewer;
    let adult = v.account.role.is_adult();
    Ok(match kind {
        "server.youConfirm" => confirm_rows(ask).into(),
        "server.youLookChoose"
        | "server.youColours"
        | "server.youThemes"
        | "server.youThemeMaker"
        | "server.youThemeImport" => crate::looks::items(backend, ask, kind).await?,
        "server.youTasksNow" | "server.youTasksPast" => crate::tasks::seen(backend, ask, kind).await?,
        "server.youNames" => {
            let me: Account = get(backend, v, Read::Me).await?;
            let mut rows = Vec::new();
            if adult {
                let mut display =
                    field("displayName", me.display_name.as_deref().unwrap_or(""), "text", &isolate(&me.name));
                display.max_length = 60;
                rows.push(with_control(
                    item(
                        "displayName",
                        "Profile name",
                        "What you're called around the app. Anyone can have the same one.",
                    ),
                    display,
                ));
                let mut name = field("name", &me.name, "text", "");
                (name.max_length, name.required) = (40, true);
                rows.push(with_control(
                    item("name", "Username", "What you sign in with. It has to be yours alone."),
                    name,
                ));
            } else if v.limits.can(wms_core::Feature::EditProfile) {
                // Kids and guests may choose what they're called when their limits allow; the username stays.
                let mut display =
                    field("displayName", me.display_name.as_deref().unwrap_or(""), "text", &isolate(&me.name));
                display.max_length = 60;
                rows.push(with_control(
                    item("displayName", "Profile name", "What you're called around the app."),
                    display,
                ));
                rows.push(fact("name", "Username", &isolate(&me.name)));
            } else {
                rows.push(fact("displayName", "Profile name", &shown_name(&me)));
                rows.push(fact("name", "Username", &isolate(&me.name)));
            }
            rows.extend(picture_rows(&me, "Your initial"));
            rows.into()
        }
        "server.youCorner" => {
            let me: Account = get(backend, v, Read::Me).await?;
            let mut on = switch("showUsername", me.show_username);
            on.save = Some(command("you.corner", json!({}), ""));
            vec![with_control(item("showUsername", "Show my username in the corner, not my profile name", ""), on)]
                .into()
        }
        "server.youToday" => {
            let t: ScreenTime = get(backend, v, Read::ScreenTime(v.account.id.to_string())).await?;
            today_rows(&t).into()
        }
        "server.youAskTitle" | "server.youAsked" if ask.viewer.limits.keeps_titles() => {
            crate::title_asked::own_items(backend, ask, kind).await?.into()
        }
        "server.youMoreTime" if may_ask(ask) => {
            let s: Settings = get(backend, v, Read::Settings).await?;
            let choices: Vec<(String, String)> =
                [15, 30, 45, 60, 90, 120, 240].iter().map(|m| (m.to_string(), span(m * 60))).collect();
            let choices: Vec<(&str, &str)> = choices.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
            let mut rows = vec![with_control(item("minutes", "How much more", ""), select("minutes", "30", &choices))];
            rows.extend(consent_rows(s.parents_pin_set));
            rows.into()
        }
        "server.youLimits" if !adult => {
            let l: Limits = get(backend, v, Read::Limits(v.account.id.to_string())).await?;
            let s: Settings = get(backend, v, Read::Settings).await?;
            let mut rows = age_rows(&l, &s.rating_country);
            // Whether titles without a rating are shown is for the profile's page, and so is taking away the age of
            // one kind of title: here it can only be another.
            rows.retain(|row| !row.id.starts_with("unrated"));
            for control in rows.iter_mut().filter_map(|row| row.control.as_mut()) {
                if control.name.starts_with("kind-")
                    && control.value.as_ref().and_then(serde_json::Value::as_str) != Some("same")
                {
                    control.options.retain(|choice| choice.value != "same");
                }
            }
            rows.extend(time_rows(l.time.unwrap_or_default()));
            rows.extend(consent_rows(s.parents_pin_set));
            rows.into()
        }
        "server.youPassword" if adult => {
            let mut rows = vec![with_control(
                item("current", "Current password", ""),
                Control { required: true, ..password("current", false, "current-password") },
            )];
            rows.extend(new_password_rows(true, true));
            rows.into()
        }
        "server.youCode" if adult => {
            vec![with_control(item("code", "Code from your app", "The 6 digits it shows now"), sign_in_code("code"))]
                .into()
        }
        "server.youDevices" => {
            let list: SessionList = get(backend, v, Read::Sessions).await?;
            let mine = v.account.id.to_string();
            list.sessions
                .iter()
                .filter(|s| s.account_id == mine)
                .map(|s| {
                    let device = if s.device.is_empty() { "Unknown device".to_owned() } else { isolate(&s.device) };
                    let mut about = vec![place(&s.place).to_owned()];
                    if !s.address.is_empty() {
                        about.push(isolate(&s.address));
                    }
                    about.push(format!("last used {}", when(&s.last_seen_at)));
                    if s.plain_away {
                        about.push("sent unencrypted, so it ends within a day".into());
                    }
                    let mut it = item(&format!("s{}", s.id), &device, &about.join(" · "));
                    it.icon = "devices".into();
                    it.trailing = if s.current {
                        "This device".into()
                    } else if s.streaming {
                        "Streaming".into()
                    } else {
                        String::new()
                    };
                    if s.current {
                        it
                    } else {
                        with_actions(
                            it,
                            vec![(
                                "sign-out",
                                "Sign out",
                                command("session.end", json!({"session": s.id}), &format!("Sign out {device}?")),
                            )],
                        )
                    }
                })
                .collect::<Vec<Item>>()
                .into()
        }
        "server.youAway" => {
            let list: P2pDeviceList = get(backend, v, Read::P2pDevices).await?;
            list.devices
                .iter()
                .map(|d| {
                    let name = if d.name.is_empty() { "A device".to_owned() } else { isolate(&d.name) };
                    let who = d.account.as_deref().map_or_else(|| "you".into(), isolate);
                    let mut it = item(
                        &d.id,
                        &name,
                        &format!("{} · signs in as {who} · added {}", isolate(&d.platform), when(&d.created_at)),
                    );
                    it.icon = "devices".into();
                    with_actions(
                        it,
                        vec![(
                            "remove",
                            "Remove",
                            command(
                                "you.away.remove",
                                json!({"id": d.id}),
                                &format!("Remove {name}? It can't connect away from home until it is invited again."),
                            ),
                        )],
                    )
                })
                .collect::<Vec<Item>>()
                .into()
        }
        "server.youInvite" if adult => {
            let mut rows = vec![with_control(
                item("user", "Sign it in as", "You, or a profile you look after"),
                select(
                    "user",
                    "",
                    &looked_after_choices(backend, ask)
                        .await?
                        .iter()
                        .map(|(a, b)| (a.as_str(), b.as_str()))
                        .collect::<Vec<_>>(),
                ),
            )];
            if v.is_admin() {
                let mut pw = password("password", false, "current-password");
                // Only for the administrator's own profile.
                pw.show_if = Some(ControlCondition { name: "user".into(), equals: Some("".into()), not: false });
                rows.push(with_control(
                    item("password", "Your password", "A device signed in as an administrator asks for it again"),
                    pw,
                ));
                if v.account.two_factor {
                    rows.push(with_control(item("code", "Code from your authenticator app", ""), sign_in_code("code")));
                }
            }
            rows.into()
        }
        "server.youPairCode" if adult => vec![tv_code()].into(),
        "server.youPair" if adult => {
            let options = looked_after_choices(backend, ask).await?;
            vec![
                tv_code(),
                with_control(
                    item("account", "Sign it in as", "You, or a Kids or Guest profile you look after"),
                    select("account", "", &options.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>()),
                ),
                with_control(
                    item("answer", "What to do", ""),
                    select("answer", "approve", &[("approve", "Sign it in"), ("refuse", "Refuse it")]),
                ),
            ]
            .into()
        }
        "server.youNotes" => {
            let l: NotificationList = get(backend, v, Read::Notifications).await?;
            l.notifications
                .iter()
                .map(|n| {
                    let mut it = item(&n.id, &n.title, &note_line(n));
                    it.trailing = if n.read { String::new() } else { "New".into() };
                    it.icon = match word(&n.kind).as_str() {
                        "episodes" | "recordings" => "tv",
                        "scans" => "library",
                        "modules" => "plug",
                        _ => "download",
                    }
                    .into();
                    // Choosing one marks it read, and opens what it is about.
                    it.action = Some(command("you.notifications.open", json!({"id": n.id}), ""));
                    with_actions(
                        it,
                        vec![("remove", "Clear", command("you.notifications.remove", json!({"id": n.id}), ""))],
                    )
                })
                .collect::<Vec<Item>>()
                .into()
        }
        "server.youSkips" => {
            let p: Preferences = get(backend, v, Read::Preferences).await?;
            let s = p.auto_skip;
            [
                ("intros", "Skip intros", "Jumps to where the intro ends.", s.intros),
                ("recaps", "Skip recaps", "The look back before an episode.", s.recaps),
                (
                    "credits",
                    "Skip credits",
                    "Goes on to the next episode when the credits start, after a short countdown you can stop.",
                    s.credits,
                ),
                ("adverts", "Skip adverts", "Advert breaks left in a recording.", s.adverts),
                ("previews", "Skip previews", "A look at the next episode, where someone marked one.", s.previews),
                ("others", "Skip other marked parts", "Anything else someone marked to skip.", s.others),
                (
                    "asFileSays",
                    "Do as the video's file says",
                    "A video's own file can say to skip a part by itself. Off, you are offered a button for those.",
                    s.as_file_says,
                ),
            ]
            .into_iter()
            .map(|(id, title, about, on)| with_control(item(id, title, about), switch(id, on)))
            .chain([with_control(
                item(
                    "stillWatching",
                    "Ask if anyone is still watching",
                    "After this many episodes in a row that started by themselves, with nothing pressed.",
                ),
                select(
                    "stillWatching",
                    &p.still_watching.to_string(),
                    &[("0", "Off"), ("2", "After 2 episodes"), ("3", "After 3 episodes"), ("5", "After 5 episodes")],
                ),
            )])
            .collect::<Vec<_>>()
            .into()
        }
        "server.youContent" => {
            if !v.account.role.is_adult() {
                return Ok(Vec::new().into());
            }
            let p: Preferences = get(backend, v, Read::Preferences).await?;
            content_rows(&serde_json::to_value(&p.content_filters).unwrap_or_default()).into()
        }
        "server.youShown" => {
            let p: Preferences = get(backend, v, Read::Preferences).await?;
            let names = [
                ("romanized", "As listed, in Latin letters"),
                ("native", "In the game's own script"),
                ("english", "In English"),
                ("both", "Its own script, with English under it"),
            ];
            let mut rows = vec![with_control(
                item("gameTitles", "Names of games", "Where a game has no such name, the listed one is shown"),
                select("gameTitles", &word(&p.game_titles), &names),
            )];
            let secret =
                [("shown", "Shown"), ("hidden", "Without picture and summary"), ("namesToo", "Without its name too")];
            rows.push(with_control(
                item("spoilers", "Episodes you haven't seen", "So nothing gives the story away."),
                select("spoilers", &word(&p.spoilers), &secret),
            ));
            rows.extend(
                [
                    (
                        "together",
                        "Watching with others",
                        "Others here may count you in when they look for something to watch, and mark what you watched together",
                        p.together,
                    ),
                    ("canvases", "Moving pictures behind music", "", p.canvases),
                    ("posterTilt", "Posters tilt under the pointer", "", p.poster_tilt),
                    ("keyLegend", "Show which keys do what", "", p.key_legend),
                    ("legalNotes", "Legal notices spelled out", "Off, they are a small sign to open.", p.legal_notes),
                    ("activityButton", "The activity button", "For those this server lets see it.", p.activity_button),
                ]
                .into_iter()
                .map(|(id, title, about, on)| with_control(item(id, title, about), switch(id, on))),
            );
            rows.into()
        }
        "server.youChoices" => {
            let c: NotificationChoices = get(backend, v, Read::NotificationChoices).await?;
            KINDS
                .iter()
                .filter_map(|(id, title, about)| {
                    let choice = c.choices.iter().find(|c| word(&c.kind) == *id)?;
                    Some(with_control(item(id, title, about), switch(id, choice.on)))
                })
                .collect::<Vec<_>>()
                .into()
        }
        _ => Vec::<Item>::new().into(),
    })
}

/// The code a TV shows.
fn tv_code() -> Item {
    let mut code = field("code", "", "text", "ABCD-EFGH");
    (code.max_length, code.required) = (20, true);
    code.autocomplete = "one-time-code".into();
    with_control(item("code", "Code from the TV", "Type the code from its screen"), code)
}

/// The person's own profile (value empty), then the Kids and Guest profiles they look after.
async fn looked_after_choices(backend: &dyn Backend, ask: &Ask) -> Result<Vec<(String, String)>, Fault> {
    let accounts: witty_client_api::types::AccountList = get(backend, &ask.viewer, Read::Accounts).await?;
    let mut options = vec![(String::new(), "Your own profile".to_owned())];
    options.extend(
        accounts
            .accounts
            .iter()
            .filter(|a| matches!(word(&a.role).as_str(), "kids" | "guest"))
            .map(|a| (a.id.clone(), format!("{} · {}", shown_name(a), role_name(&word(&a.role))))),
    );
    Ok(options)
}

/// Screen time today, in rows.
pub(crate) fn today_rows(t: &ScreenTime) -> Vec<Item> {
    let mins = |s: i64| span(s.max(0));
    let mut rows = vec![fact("used", "Used today", &mins(t.used_seconds))];
    if let Some(a) = t.allowance_seconds {
        rows.push(fact("allowance", "Allowed today", &mins(a)));
    }
    if t.extra_seconds > 0 {
        rows.push(fact("extra", "Extra time given today", &mins(t.extra_seconds)));
    }
    if let Some(r) = t.remaining_seconds {
        rows.push(fact("left", "Left now", &mins(r)));
    }
    if !t.allowed {
        let why = t.message.as_deref().unwrap_or("No more watching right now.");
        let mut it = fact("stopped", "Can't watch now", why);
        it.icon = "clock".into();
        rows.push(it);
        if let Some(next) = &t.next_at {
            rows.push(fact("next", "Can watch again", &when(next)));
        }
    } else if let Some(until) = &t.until {
        rows.push(fact("until", "Until", &when(until)));
    }
    rows
}
