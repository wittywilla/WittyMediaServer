// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Each profile's notifications, and an administrator's channels for them.

use http::StatusCode;
use witty_client_api::Secret;
use wms_api::{Outcome, Problem, server::NotificationsApi};
use wms_notify as notify;
use wms_words::{Words, isolate};

use super::{title_requests::Asks, *};
use crate::{App, Caller};

pub(super) fn service(app: &App) -> Result<&notify::Service, Problem> {
    app.notify.as_ref().ok_or_else(|| unavailable("Notifications aren't available on this server."))
}

/// An error from the rules, as the contract says it.
pub(super) fn fail(error: notify::Error) -> Problem {
    let words = error.to_string();
    match error {
        notify::Error::BadChannel(_) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(words)
        }
        notify::Error::UnknownKind(_) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That isn't a kind of notification").detail(words)
        }
        notify::Error::TooMany => Problem::new(StatusCode::BAD_REQUEST, "too_many", "Too many at once").detail(words),
        notify::Error::Delivery(_) => {
            Problem::new(StatusCode::BAD_GATEWAY, "delivery_failed", "The notification couldn't be sent").detail(words)
        }
        notify::Error::Db(_) | notify::Error::Sqlite(_) => Problem::internal(&words),
    }
}

fn kind(k: notify::Kind) -> NotificationKind {
    match k {
        notify::Kind::Titles => NotificationKind::Titles,
        notify::Kind::Episodes => NotificationKind::Episodes,
        notify::Kind::Recordings => NotificationKind::Recordings,
        notify::Kind::Downloads => NotificationKind::Downloads,
        notify::Kind::Invites => NotificationKind::Invites,
        notify::Kind::Requests => NotificationKind::Requests,
        notify::Kind::People => NotificationKind::People,
        notify::Kind::Signins => NotificationKind::Signins,
        notify::Kind::Scans => NotificationKind::Scans,
        notify::Kind::Modules => NotificationKind::Modules,
        notify::Kind::Server => NotificationKind::Server,
        notify::Kind::Messages => NotificationKind::Messages,
        notify::Kind::Weekly => NotificationKind::Weekly,
    }
}

fn kind_of(k: NotificationKind) -> Result<notify::Kind, Problem> {
    // The contract's checks have refused any other already.
    let unknown = || Problem::new(StatusCode::BAD_REQUEST, "invalid", "That isn't a kind of notification");
    notify::Kind::ALL.into_iter().find(|n| kind(*n) == k).ok_or_else(unknown)
}

fn security(word: &str) -> MailSecurity {
    match word {
        "tls" => MailSecurity::Tls,
        "none" => MailSecurity::None,
        _ => MailSecurity::Starttls,
    }
}

fn security_word(s: MailSecurity) -> &'static str {
    match s {
        MailSecurity::Tls => "tls",
        MailSecurity::None => "none",
        MailSecurity::Starttls | MailSecurity::Unknown => "starttls",
    }
}

/// What a kind is about, where the words themselves aren't to be read by whoever passes.
fn about(k: notify::Kind) -> &'static str {
    match k {
        notify::Kind::Titles => "New titles",
        notify::Kind::Episodes => "New episodes",
        notify::Kind::Recordings => "A recording",
        notify::Kind::Downloads => "A copy for your device",
        notify::Kind::Invites => "An invitation to watch together",
        notify::Kind::Requests => "A request",
        notify::Kind::People => "Something from someone here",
        notify::Kind::Signins => "A new sign-in",
        notify::Kind::Scans => "A library scan",
        notify::Kind::Modules => "Modules",
        notify::Kind::Server => "The server",
        notify::Kind::Messages => "A message from a module",
        notify::Kind::Weekly => "Your week",
    }
}

/// The page where a device that waits to be let in is decided on. A note that leads there offers only to look.
pub(super) const WAITING: &str = "/settings/p2p?waiting";

/// What can be done from a notification, the main thing first.
fn actions(n: &notify::Note, words: &Words) -> Vec<NotificationAction> {
    let action = |kind, title: &str| NotificationAction {
        kind,
        title: words.say(title).into_owned(),
        link: None,
        item: None,
        answer: None,
    };
    let play = || {
        let title = "Play";
        NotificationAction { item: Some(n.item.to_string()), ..action(NotificationActionKind::Play, title) }
    };
    let go = |kind, title: &str| NotificationAction { link: Some(n.link.clone()), ..action(kind, title) };
    let has_link = !n.link.is_empty();
    let mut all = Vec::new();
    let answer = |word: &str, title: &str| NotificationAction {
        answer: Some(word.to_owned()),
        ..action(NotificationActionKind::Answer, title)
    };
    match Asks::parse(&n.asks) {
        Some(Asks::Time { .. }) => return vec![answer("yes", "Yes"), answer("no", "Not now")],
        // A whole show is given for a day, never for one viewing.
        Some(Asks::Title { item: Some((_, true)), .. }) => {
            return vec![answer("today", "Yes, for today"), answer("no", "Not now")];
        }
        Some(Asks::Title { item: Some(_), .. }) => {
            return vec![answer("once", "Yes, this once"), answer("today", "Yes, for today"), answer("no", "Not now")];
        }
        Some(Asks::Title { item: None, .. }) if has_link => {
            return vec![go(NotificationActionKind::Open, "Choose the title"), answer("no", "Not now")];
        }
        _ => {}
    }
    match n.kind {
        notify::Kind::Invites => {
            if has_link {
                all.push(go(NotificationActionKind::Accept, "Join"));
            }
            all.push(action(NotificationActionKind::Dismiss, "Not now"));
            return all;
        }
        notify::Kind::Titles | notify::Kind::Episodes | notify::Kind::Downloads | notify::Kind::Recordings
            if n.item > 0 =>
        {
            all.push(play());
        }
        notify::Kind::Signins if n.link == WAITING => all.push(go(NotificationActionKind::Open, "Look")),
        notify::Kind::Signins if has_link => {
            all.push(go(NotificationActionKind::Open, "Look at your sign-ins"));
            all.push(action(NotificationActionKind::Dismiss, "It was me"));
            return all;
        }
        _ if has_link => all.push(go(NotificationActionKind::Open, "Open")),
        _ => {}
    }
    all.push(action(NotificationActionKind::Later, "Later"));
    all
}

/// The show a notification leads to, if it leads to one.
fn show_of(n: &notify::Note) -> Option<i64> {
    n.link.strip_prefix("/show/").and_then(|id| id.parse().ok())
}

/// Whom a notification is said to, and on what.
struct Ears<'a> {
    person: &'a notify::Person,
    device: &'a notify::Device,
    session: i64,
    now: i64,
}

/// One as this device is to show it. Without words it is said as it is kept, for a page that says it itself.
fn note(n: notify::Note, ears: &Ears<'_>, words: Option<&Words>) -> Notification {
    let english = Words::of("en");
    let said = words.unwrap_or(&english);
    let actions = actions(&n, said);
    let show = match notify::show(&n, ears.person, ears.device, ears.session, ears.now) {
        notify::Show::Alert => NotificationShow::Alert,
        notify::Show::Quiet => NotificationShow::Quiet,
        notify::Show::List => NotificationShow::List,
    };
    let lock_title = match ears.person.lock_screen {
        notify::LockScreen::All => None,
        notify::LockScreen::Kind => Some(said.say(about(n.kind)).into_owned()),
        notify::LockScreen::Nothing => Some(String::new()),
    };
    // An episode is known by its show's picture.
    let pictured = show_of(&n).unwrap_or(n.item);
    let n = if let Some(words) = words { n.said(words) } else { n };
    Notification {
        id: n.id.to_string(),
        kind: kind(n.kind),
        title: n.title,
        body: Some(n.body).filter(|b| !b.is_empty()),
        lock_title,
        link: Some(n.link).filter(|l| !l.is_empty()),
        item: (n.item > 0).then(|| n.item.to_string()),
        picture: (pictured > 0).then(|| format!("{pictured}-poster")),
        count: i32::try_from(n.count).unwrap_or(i32::MAX),
        show,
        urgent: n.urgent,
        actions,
        expires_at: (n.expires > 0).then(|| when(n.expires)),
        created_at: when(n.at),
        read: n.read,
    }
}

/// Whether someone may still be told of this: limits may have come to hide what it names since.
async fn may_hear(
    library: &wms_library::Library,
    viewer: &wms_core::Viewer,
    n: &notify::Note,
) -> Result<bool, Problem> {
    if viewer.limits.is_none() {
        return Ok(true);
    }
    if n.item > 0 && !library.may_open(viewer, n.item).await.map_err(library_problem)? {
        return Ok(false);
    }
    match n.kind {
        // One that doesn't say what it is about can't be checked, so it isn't shown either.
        notify::Kind::Episodes => match show_of(n) {
            Some(show) => library.may_open(viewer, show).await.map_err(library_problem),
            None => Ok(false),
        },
        notify::Kind::Titles if n.item == 0 => {
            let library = n.link.strip_prefix("/library/").and_then(|id| id.parse().ok());
            Ok(library.is_some_and(|id| viewer.limits.allows_library(id)))
        }
        notify::Kind::Downloads => Ok(n.item > 0),
        _ => Ok(true),
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn quiet_hours(q: &notify::Quiet) -> QuietHours {
    QuietHours {
        on: q.on,
        from: q.from.clone(),
        to: q.to.clone(),
        time_zone: q.zone.clone(),
        days: Some(q.days.iter().map(|d| i32::from(*d)).collect::<Vec<_>>()).filter(|d| !d.is_empty()),
        let_urgent: Some(q.let_urgent),
    }
}

fn permission(p: notify::Permission) -> NotificationPermission {
    match p {
        notify::Permission::NotAsked => NotificationPermission::NotAsked,
        notify::Permission::Allowed => NotificationPermission::Allowed,
        notify::Permission::Denied => NotificationPermission::Denied,
    }
}

/// Starts telling the devices of an app: those that are awake by the live event, those that sleep by a push message.
/// Each message is made for one device, from what its person may see at that moment.
pub(crate) fn connect(service: &notify::Service, core: &wms_core::Core, library: &wms_library::Library) {
    let hub = core.clone();
    service.on_change(move |account, version| hub.tell(wms_core::Change::Notifications { account, version }));
    let (core, library, notes) = (core.clone(), library.clone(), service.notes().clone());
    service.push().set_maker(std::sync::Arc::new(move |session, device, told| {
        let (core, library, notes) = (core.clone(), library.clone(), notes.clone());
        Box::pin(async move { message(&core, &library, &notes, session, &device, told).await })
    }));
}

/// The push message for one device, or nothing when there is nothing to say to it.
async fn message(
    core: &wms_core::Core,
    library: &wms_library::Library,
    notes: &notify::Notifications,
    session: i64,
    device: &notify::Device,
    told: notify::Told,
) -> Option<notify::Message> {
    // A sign-in that has ended, or may not be here, is told nothing.
    let viewer = core.viewer_of(session).await.ok()??;
    if viewer.account.id != told.uid {
        return None;
    }
    let person = notes.person(told.uid).await.ok()?;
    let ears = Ears { person: &person, device, session, now: now() };
    let words = Words::of(wms_words::chosen(core.ui_language(), &device.languages));
    let unread = notes.count(told.uid).await.ok()?.0;
    let web = device.push.as_ref().is_some_and(|p| p.kind == notify::PushKind::Web);
    let (mut topic, mut expires, mut loud) = (None, 0, false);
    let shown = match told.note {
        Some(n) => {
            if !may_hear(library, &viewer, &n).await.ok()? {
                return None;
            }
            (topic, expires) = (Some(n.id), n.expires);
            let mut shown = note(n, &ears, Some(&words));
            if shown.show == NotificationShow::List {
                return None;
            }
            loud = shown.show == NotificationShow::Alert;
            // A browser can't tell a locked screen from an open one.
            if let Some(lock) = shown.lock_title.clone().filter(|_| web) {
                if lock.is_empty() {
                    return None;
                }
                (shown.title, shown.body, shown.picture) = (lock, None, None);
            }
            Some(shown)
        }
        None => None,
    };
    let mut push = NotificationPush {
        server: core.server_id().to_owned(),
        account: told.uid.to_string(),
        version: told.version.to_string(),
        unread: i32::try_from(unread).unwrap_or(i32::MAX),
        notification: shown,
        gone: told.gone.iter().map(ToString::to_string).collect(),
    };
    let mut text = serde_json::to_vec(&push).ok()?;
    if text.len() > notify::MAX_TEXT {
        // The device asks for the rest when it opens.
        push.gone.truncate(100);
        if let Some(n) = &mut push.notification {
            n.body = None;
        }
        text = serde_json::to_vec(&push).ok()?;
    }
    Some(notify::Message { text, topic, expires, loud })
}

fn count(unread: i64, latest: i64) -> NotificationCount {
    NotificationCount { unread: i32::try_from(unread).unwrap_or(i32::MAX), latest: latest.to_string() }
}

/// An id that's a number, or a 400 that names the field.
fn id_of(text: &str, field: &str) -> Result<i64, Problem> {
    text.parse::<i64>().ok().filter(|id| *id > 0).ok_or_else(|| {
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That isn't a notification's id").field(field.to_owned())
    })
}

fn choice(c: notify::Choice) -> NotificationChoice {
    NotificationChoice { kind: kind(c.kind), on: c.on }
}

impl App {
    /// Tells an account's other devices that a new one signed in. The sign-in itself never waits on it or fails by it.
    pub(super) async fn tell_of_sign_in(&self, made: &wms_core::SignedIn) {
        let Some(service) = &self.notify else { return };
        let told = async {
            let found = self.core.newcomer(&made.token).await.map_err(|e| e.to_string())?;
            let Some((account, session, device)) = found else { return Ok(()) };
            let device = isolate(&device);
            let mut note = notify::Note::new(notify::Kind::Signins, format!("New sign-in on {device}"));
            note.body = "If it wasn't you, sign it out and change your password.".into();
            note.link = "/settings/security".into();
            note.urgent = true;
            note.from_session = session;
            service.notes().send(&[account], note, &format!("signin:{session}")).await.map_err(|e| e.to_string())?;
            Ok::<_, String>(())
        };
        if let Err(error) = told.await {
            tracing::warn!(cat = "notify", %error, "an account couldn't be told of a new sign-in");
        }
    }

    /// Tells whoever looks after a profile that it asks for more time today, in the place of what it asked before.
    pub(super) async fn tell_of_time_asked(&self, by: &wms_core::Viewer, asked: &wms_core::TimeAsked, to: &[i64]) {
        let Some(service) = self.notify.as_ref().filter(|_| !to.is_empty()) else { return };
        let (id, name) = (by.account.id, isolate(by.account.shown_name()));
        let n = u64::from(asked.minutes);
        let title = wms_words::counted(
            &format!("{name} asks for {{count}} more minute"),
            &format!("{name} asks for {{count}} more minutes"),
            n,
        );
        let mut note = notify::Note::new(notify::Kind::Requests, title);
        note.body = "More screen time for today. Open this to answer.".into();
        note.link = format!("/page/profiles%2F{id}%2Ftime");
        note.urgent = true;
        note.expires = asked.at + 2 * 3600;
        note.asks = Asks::Time { account: id, minutes: asked.minutes }.word();
        let series = format!("time-asked:{id}:");
        let sent = async {
            service.notes().restate(&series, "", None).await?;
            service.notes().send(to, note, &format!("{series}{}", asked.at)).await
        };
        if let Err(error) = sent.await {
            tracing::warn!(cat = "notify", %error, "nobody was told that a profile asks for more time");
        }
    }

    /// Tells a profile what came of asking for more time, and takes the question back from whoever hasn't read it.
    pub(super) async fn tell_of_time_answer(&self, account: i64, minutes: u16) {
        let Some(service) = &self.notify else { return };
        let title = if minutes == 0 {
            "No more screen time for now".to_owned()
        } else {
            wms_words::counted("You have {count} more minute", "You have {count} more minutes", minutes.into())
        };
        let mut note = notify::Note::new(notify::Kind::Requests, title);
        note.body = "The answer to what you asked for.".into();
        let at = jiff::Timestamp::now().as_second();
        note.expires = at + 6 * 3600;
        let told = async {
            service.notes().restate(&format!("time-asked:{account}:"), "", None).await?;
            service.notes().send(&[account], note, &format!("time-answer:{account}:{at}")).await
        };
        if let Err(error) = told.await {
            tracing::warn!(cat = "notify", %error, "a profile wasn't told the answer about its screen time");
        }
    }

    /// Tells people that they are invited to watch together: those whose profile may, until the invitation runs out.
    pub(super) async fn tell_of_invitation(&self, host: &wms_core::Viewer, room: &str, to: &[i64], until: i64) {
        let Some(service) = &self.notify else { return };
        let mut may = Vec::new();
        for id in to.iter().filter(|id| **id != host.account.id) {
            if let Ok(Some(viewer)) = self.core.viewer_for(*id).await
                && viewer.limits.can(wms_core::Feature::WatchParties)
            {
                may.push(*id);
            }
        }
        let name = isolate(host.account.display_name.as_deref().unwrap_or(&host.account.name));
        let mut note = notify::Note::new(notify::Kind::Invites, format!("{name} invites you to watch together"));
        note.link = format!("/party?room={room}");
        note.expires = until;
        // Asked again, it is said again: the one before is gone or in its place.
        let join = notify::Join::again(format!("party:{room}"));
        if let Err(error) = service.notes().send_joined(&may, note, "", Some(join)).await {
            tracing::warn!(cat = "notify", %error, "people couldn't be told of an invitation");
        }
    }

    /// Someone's notifications in these words. Without any they are as they are kept, for a page that says them itself.
    pub(super) async fn notifications(
        &self,
        ctx: &Caller,
        query: ListNotificationsQuery,
        words: Option<Words>,
    ) -> Result<NotificationList, Problem> {
        let uid = ctx.viewer()?.account.id;
        let before = match query.before.as_deref() {
            None | Some("") => 0,
            Some(text) => id_of(text, "/before")?,
        };
        let notes = self.fit_to_see(ctx.viewer()?, before, query.limit.map_or(0, i64::from)).await?;
        let counted = self.counted(uid).await?;
        let (person, device, session) = self.ears(ctx).await?;
        let ears = Ears { person: &person, device: &device, session, now: now() };
        Ok(NotificationList {
            notifications: notes.into_iter().map(|n| note(n, &ears, words.as_ref())).collect(),
            unread: counted.unread,
            latest: counted.latest,
        })
    }

    /// A page of someone's notifications. One about a title their limits have come to hide since is forgotten, not
    /// shown: its words name the title.
    async fn fit_to_see(
        &self,
        viewer: &wms_core::Viewer,
        before: i64,
        limit: i64,
    ) -> Result<Vec<notify::Note>, Problem> {
        let (store, uid) = (service(self)?.notes(), viewer.account.id);
        loop {
            let notes = store.list(uid, before, limit).await.map_err(fail)?;
            if viewer.limits.is_none() {
                return Ok(notes);
            }
            let mut hidden = Vec::new();
            for note in &notes {
                if !may_hear(&self.library, viewer, note).await? {
                    hidden.push(note.id);
                }
            }
            if hidden.is_empty() {
                return Ok(notes);
            }
            // The page is read again without them, so that it is as long as was asked.
            for id in hidden {
                store.clear(uid, id).await.map_err(fail)?;
            }
        }
    }

    async fn counted(&self, uid: i64) -> Result<NotificationCount, Problem> {
        let (unread, latest) = service(self)?.notes().count(uid).await.map_err(fail)?;
        Ok(count(unread, latest))
    }

    /// Who hears, and on what device.
    async fn ears(&self, ctx: &Caller) -> Result<(notify::Person, notify::Device, i64), Problem> {
        let (viewer, notes) = (ctx.viewer()?, service(self)?.notes());
        let person = notes.person(viewer.account.id).await.map_err(fail)?;
        Ok((person, notes.device(viewer.session).await.map_err(fail)?, viewer.session))
    }

    async fn choices_of(&self, viewer: &wms_core::Viewer) -> Result<NotificationChoices, Problem> {
        let (notes, uid) = (service(self)?.notes(), viewer.account.id);
        let person = notes.person(uid).await.map_err(fail)?;
        let choices = notes.choices(uid, viewer.is_admin()).await.map_err(fail)?;
        Ok(NotificationChoices {
            choices: choices.into_iter().map(choice).collect(),
            quiet_hours: person.quiet.as_ref().map(quiet_hours),
            lock_screen: Some(match person.lock_screen {
                notify::LockScreen::All => NotificationLockScreen::All,
                notify::LockScreen::Kind => NotificationLockScreen::Kind,
                notify::LockScreen::Nothing => NotificationLockScreen::Nothing,
            }),
        })
    }

    async fn device_said(&self, device: notify::Device) -> Result<NotificationDevice, Problem> {
        Ok(NotificationDevice {
            on: device.on,
            permission: permission(device.permission),
            muted: device.muted.iter().map(|k| kind(*k)).collect(),
            push: device.push.is_some(),
            push_key: service(self)?.push().public_key().await.map_err(fail)?,
        })
    }

    async fn channels_of(&self, uid: i64) -> Result<NotificationChannels, Problem> {
        let sender = service(self)?.sender();
        let smtp = sender.smtp().await.map_err(fail)?;
        let channel = sender.channel(uid).await.map_err(fail)?;
        Ok(NotificationChannels {
            smtp: MailServer {
                password_set: smtp.password_set(),
                security: security(&smtp.security),
                port: i32::try_from(smtp.port).unwrap_or(0),
                host: smtp.host,
                user: smtp.user,
                from: smtp.from,
            },
            channel: NotificationChannel {
                secret_set: channel.secret_set(),
                email_on: channel.email_on,
                email_to: channel.email_to,
                webhook_on: channel.webhook_on,
                webhook_url: channel.webhook_url,
            },
        })
    }
}

impl NotificationsApi for App {
    async fn list_notifications(&self, ctx: Caller, query: ListNotificationsQuery) -> Outcome<NotificationList> {
        Ok(self.notifications(&ctx, query, Some(ctx.words(&self.core))).await?.into())
    }

    async fn clear_notifications(&self, ctx: Caller) -> Outcome<NotificationCount> {
        let uid = ctx.viewer()?.account.id;
        service(self)?.notes().clear(uid, 0).await.map_err(fail)?;
        Ok(self.counted(uid).await?.into())
    }

    async fn count_notifications(&self, ctx: Caller) -> Outcome<NotificationCount> {
        Ok(self.counted(ctx.viewer()?.account.id).await?.into())
    }

    async fn read_notifications(&self, ctx: Caller, body: NotificationsRead) -> Outcome<NotificationCount> {
        let uid = ctx.viewer()?.account.id;
        let ids =
            body.ids.unwrap_or_default().iter().map(|id| id_of(id, "/ids")).collect::<Result<Vec<i64>, Problem>>()?;
        service(self)?.notes().mark_read(uid, &ids).await.map_err(fail)?;
        Ok(self.counted(uid).await?.into())
    }

    async fn list_notification_changes(
        &self,
        ctx: Caller,
        query: ListNotificationChangesQuery,
    ) -> Outcome<NotificationChanges> {
        let (viewer, notes) = (ctx.viewer()?, service(self)?.notes());
        let uid = viewer.account.id;
        // One that can't be read is as good as none: everything is told again.
        let since = query.since.and_then(|s| s.parse().ok());
        let mut changes = notes.changes(uid, since).await.map_err(fail)?;
        let mut hidden = Vec::new();
        for n in &changes.notes {
            if !may_hear(&self.library, viewer, n).await? {
                hidden.push(n.id);
            }
        }
        if !hidden.is_empty() {
            for id in &hidden {
                notes.clear(uid, *id).await.map_err(fail)?;
            }
            changes = notes.changes(uid, since).await.map_err(fail)?;
            // Any that came in between waits for its own event.
            changes.notes.retain(|n| !hidden.contains(&n.id));
        }
        let (person, device, session) = self.ears(&ctx).await?;
        let ears = Ears { person: &person, device: &device, session, now: now() };
        let words = ctx.words(&self.core);
        Ok(NotificationChanges {
            version: changes.version.to_string(),
            whole: changes.whole,
            notifications: changes.notes.into_iter().map(|n| note(n, &ears, Some(&words))).collect(),
            gone: changes.gone.iter().map(ToString::to_string).collect(),
            unread: self.counted(uid).await?.unread,
            sounds_again_at: person.quiet.as_ref().and_then(|q| q.ends(now())).map(when),
        }
        .into())
    }

    async fn get_notification_device(&self, ctx: Caller) -> Outcome<NotificationDevice> {
        let device = service(self)?.notes().device(ctx.viewer()?.session).await.map_err(fail)?;
        Ok(self.device_said(device).await?.into())
    }

    async fn set_notification_device(
        &self,
        ctx: Caller,
        body: NotificationDeviceChange,
    ) -> Outcome<NotificationDevice> {
        if let Ok(sent) = serde_json::to_value(&body) {
            wms_log::redact::hold_secrets_in(&sent);
        }
        let session = ctx.viewer()?.session;
        let muted = match body.muted {
            Some(kinds) => Some(kinds.into_iter().map(kind_of).collect::<Result<Vec<_>, _>>()?),
            None => None,
        };
        let push = body.push.map(|p| notify::PushAddress {
            kind: if p.kind == NotificationPushKind::Unified {
                notify::PushKind::Unified
            } else {
                notify::PushKind::Web
            },
            endpoint: p.endpoint,
            p256dh: p.p256dh,
            auth: p.auth,
        });
        if let Some(push) = &push {
            notify::check_push(push).map_err(|e| fail(e).field("/push"))?;
        }
        let asked = body.permission.map(|p| match p {
            NotificationPermission::Allowed => notify::Permission::Allowed,
            NotificationPermission::Denied => notify::Permission::Denied,
            NotificationPermission::NotAsked | NotificationPermission::Unknown => notify::Permission::NotAsked,
        });
        let languages: String = ctx.languages.clone().unwrap_or_default().chars().take(200).collect();
        let (on, forget) = (body.on, body.forget_push.unwrap_or(false));
        let change = move |d: &mut notify::Device| {
            d.on = on.unwrap_or(d.on);
            d.permission = asked.unwrap_or(d.permission);
            d.languages = languages;
            if let Some(muted) = muted {
                d.muted = muted;
            }
            if forget {
                d.push = None;
            }
            if push.is_some() {
                d.push = push;
            }
        };
        let device = service(self)?.notes().change_device(session, change).await.map_err(fail)?;
        Ok(self.device_said(device).await?.into())
    }

    async fn test_notification_device(&self, ctx: Caller) -> Outcome<()> {
        let (viewer, service) = (ctx.viewer()?, service(self)?);
        let (uid, session) = (viewer.account.id, viewer.session);
        let device = service.notes().device(session).await.map_err(fail)?;
        let Some(address) = device.push.clone() else {
            return Err(Problem::new(
                StatusCode::BAD_REQUEST,
                "nothing_saved",
                "This device can't be sent anything yet",
            )
            .detail("Turn on notifications for it first."));
        };
        let name = self.core.settings().await.map_err(problem)?.server_name;
        let mut test = notify::Note::new(notify::Kind::Server, format!("A test from {}", isolate(&name)));
        test.body = "Notifications reach you here.".into();
        test.at = now();
        // Heard whatever the choices: it was asked for just now.
        let heard = notify::Device { on: true, muted: Vec::new(), ..device };
        let version = service.notes().changes(uid, Some(0)).await.map_err(fail)?.version;
        let told = notify::Told { uid, version, note: Some(test), gone: Vec::new() };
        let made = message(&self.core, &self.library, service.notes(), session, &heard, told).await;
        if let Some(made) = made {
            service.push().deliver(session, &address, &made).await.map_err(fail)?;
        }
        Ok(().into())
    }

    async fn remind_notification_later(
        &self,
        ctx: Caller,
        notification_id: String,
        body: NotificationLater,
    ) -> Outcome<NotificationCount> {
        let uid = ctx.viewer()?.account.id;
        let id = id_of(&notification_id, "/notificationId")?;
        if !service(self)?.notes().later(uid, id, body.minutes.into()).await.map_err(fail)? {
            return Err(Problem::not_found());
        }
        Ok(self.counted(uid).await?.into())
    }

    async fn answer_notification(
        &self,
        ctx: Caller,
        notification_id: String,
        body: NotificationAnswer,
    ) -> Outcome<NotificationCount> {
        let uid = ctx.viewer()?.account.id;
        let id = id_of(&notification_id, "/notificationId")?;
        let note = service(self)?.notes().one(uid, id).await.map_err(fail)?.ok_or_else(Problem::not_found)?;
        self.answer_note(&ctx, &note, &body.answer).await?;
        // It is answered, also for whoever had read it before.
        service(self)?.notes().clear(uid, id).await.map_err(fail)?;
        Ok(self.counted(uid).await?.into())
    }

    async fn get_notification_choices(&self, ctx: Caller) -> Outcome<NotificationChoices> {
        Ok(self.choices_of(ctx.viewer()?).await?.into())
    }

    async fn set_notification_choices(&self, ctx: Caller, body: NotificationChoices) -> Outcome<NotificationChoices> {
        let viewer = ctx.viewer()?;
        let service = service(self)?;
        let mut list = Vec::new();
        for c in body.choices {
            let kind = kind_of(c.kind)?;
            if kind.admin_only() && !viewer.is_admin() {
                return Err(Problem::new(StatusCode::FORBIDDEN, "not_allowed", "That isn't allowed")
                    .detail(format!("Only administrators get notifications about {}.", kind.as_str()))
                    .field("/choices"));
            }
            list.push(notify::Choice { kind, on: c.on });
        }
        let uid = viewer.account.id;
        let quiet = body.quiet_hours.map(|q| notify::Quiet {
            on: q.on,
            from: q.from,
            to: q.to,
            zone: q.time_zone,
            days: q.days.unwrap_or_default().into_iter().filter_map(|d| i8::try_from(d).ok()).collect(),
            let_urgent: q.let_urgent.unwrap_or(false),
        });
        let lock = body.lock_screen.map(|l| match l {
            NotificationLockScreen::All => notify::LockScreen::All,
            NotificationLockScreen::Kind => notify::LockScreen::Kind,
            NotificationLockScreen::Nothing | NotificationLockScreen::Unknown => notify::LockScreen::Nothing,
        });
        if quiet.is_some() || lock.is_some() {
            service.notes().set_person(uid, quiet, lock).await.map_err(|e| fail(e).field("/quietHours"))?;
        }
        service.notes().set_choices(uid, &list).await.map_err(fail)?;
        Ok(self.choices_of(viewer).await?.into())
    }

    async fn remove_notification(&self, ctx: Caller, notification_id: String) -> Outcome<NotificationCount> {
        let uid = ctx.viewer()?.account.id;
        let id = id_of(&notification_id, "/notificationId")?;
        service(self)?.notes().clear(uid, id).await.map_err(fail)?;
        Ok(self.counted(uid).await?.into())
    }

    async fn get_notification_channels(&self, ctx: Caller) -> Outcome<NotificationChannels> {
        Ok(self.channels_of(ctx.viewer()?.account.id).await?.into())
    }

    async fn save_notification_channels(
        &self,
        ctx: Caller,
        body: NotificationChannelsSave,
    ) -> Outcome<NotificationChannels> {
        let viewer = ctx.viewer()?;
        let sender = service(self)?.sender();
        let uid = viewer.account.id;
        if let Ok(sent) = serde_json::to_value(&body) {
            wms_log::redact::hold_secrets_in(&sent);
        }
        if let Some(m) = body.smtp {
            let host = m.host.trim().to_owned();
            let smtp = notify::Smtp {
                host: host.clone(),
                port: m.port.and_then(|p| u32::try_from(p).ok()).unwrap_or(0),
                security: m.security.map(security_word).unwrap_or_default().to_owned(),
                user: m.user.unwrap_or_default(),
                from: m.from.unwrap_or_default(),
                password: m.password.unwrap_or_else(|| Secret::new("")),
            };
            sender.set_smtp(smtp, m.clear_password.unwrap_or(false)).await.map_err(|e| fail(e).field("/smtp"))?;
            tracing::info!(cat = "notify", by = %viewer.account.name, %host, "the mail server for notifications was changed");
        }
        let c = body.channel;
        let channel = notify::Channel {
            email_on: c.email_on.unwrap_or(false),
            email_to: c.email_to.unwrap_or_default(),
            webhook_on: c.webhook_on.unwrap_or(false),
            webhook_url: c.webhook_url.unwrap_or_default(),
            webhook_secret: c.webhook_secret.unwrap_or_else(|| Secret::new("")),
        };
        let (email, webhook) = (channel.email_on, channel.webhook_on);
        sender
            .set_channel(uid, channel, !c.clear_secret.unwrap_or(false))
            .await
            .map_err(|e| fail(e).field("/channel"))?;
        tracing::info!(cat = "notify", by = %viewer.account.name, email, webhook, "notification channels changed");
        Ok(self.channels_of(uid).await?.into())
    }

    async fn test_notification_channels(&self, ctx: Caller) -> Outcome<()> {
        let uid = ctx.viewer()?.account.id;
        let sender = service(self)?.sender();
        let channel = sender.channel(uid).await.map_err(fail)?;
        if channel.email_to.is_empty() && channel.webhook_url.is_empty() {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "nothing_saved", "There's nowhere to send a test")
                .detail("Save an email address or a webhook first."));
        }
        let name = self.core.settings().await.map_err(problem)?.server_name;
        let mut test = notify::Note::new(notify::Kind::Server, format!("A test from {}", isolate(&name)));
        test.body = "Notifications reach you here.".into();
        test.at = jiff::Timestamp::now().as_second();
        sender.deliver(&channel, &test, true).await.map_err(fail)?;
        Ok(().into())
    }
}
