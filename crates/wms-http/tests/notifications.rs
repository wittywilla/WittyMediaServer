// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The bell, the choices and an administrator's channels, through the same typed client the apps use. The only mail
//! server is a fake one on 127.0.0.1, and no credentials here are real.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use support::{IntoSecret, PASSWORD, Server, Wire};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::mpsc,
};
use witty_client_api::{Client, Error, types::*};
use wms_notify::{Kind, Note};

fn problem<T: std::fmt::Debug>(result: Result<T, Error>) -> Problem {
    match result {
        Err(Error::Problem(problem)) => *problem,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    problem(result).code
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) {
    let password = Some(PASSWORD.into_secret());
    owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap();
}

async fn id_of(client: &Client<Wire>) -> i64 {
    client.get_me().await.unwrap().id.parse().unwrap()
}

/// Keeps a notification for a profile, as the server does when something happens. Says how many were kept.
async fn say(server: &Server, uid: i64, title: &str, dedupe: &str) -> usize {
    let notes = server.notify.as_ref().unwrap().notes();
    notes.send(&[uid], Note::new(Kind::Episodes, title), dedupe).await.unwrap()
}

fn titles(list: &NotificationList) -> Vec<&str> {
    list.notifications.iter().map(|n| n.title.as_str()).collect()
}

#[tokio::test]
async fn the_bell_lists_counts_reads_and_clears() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let uid = id_of(&owner).await;
    let none = owner.count_notifications().await.unwrap();
    assert_eq!((none.unread, none.latest.as_str()), (0, "0"));
    for (title, key) in [("One", "a"), ("Two", "b"), ("Three", "c")] {
        say(&server, uid, title, key).await;
    }
    let count = owner.count_notifications().await.unwrap();
    assert_eq!(count.unread, 3);
    assert_ne!(count.latest, "0");

    let all = owner.list_notifications(&ListNotificationsQuery::default()).await.unwrap();
    assert_eq!(titles(&all), ["Three", "Two", "One"], "the newest first");
    assert_eq!((all.unread, all.latest.as_str()), (3, count.latest.as_str()));
    assert_eq!(all.notifications[0].kind, NotificationKind::Episodes);
    assert!(!all.notifications[0].read && all.notifications[0].body.is_none());

    // Pages: the ones before the oldest of a page.
    let page = ListNotificationsQuery { limit: Some(2), ..Default::default() };
    let first = owner.list_notifications(&page).await.unwrap();
    assert_eq!(titles(&first), ["Three", "Two"]);
    let before = Some(first.notifications[1].id.clone());
    let rest = owner.list_notifications(&ListNotificationsQuery { before, limit: Some(2) }).await.unwrap();
    assert_eq!(titles(&rest), ["One"]);
    assert_eq!(rest.unread, 3, "the count is for every page");
    let bad = ListNotificationsQuery { before: Some("soon".into()), limit: None };
    assert_eq!(code(owner.list_notifications(&bad).await), "invalid");

    // Reading some, then all.
    let one = NotificationsRead { ids: Some(vec![all.notifications[0].id.clone()]) };
    assert_eq!(owner.read_notifications(&one).await.unwrap().unread, 2);
    let read = owner.list_notifications(&ListNotificationsQuery::default()).await.unwrap();
    assert!(read.notifications[0].read && !read.notifications[1].read);
    assert_eq!(code(owner.read_notifications(&NotificationsRead { ids: Some(vec!["x".into()]) }).await), "invalid");
    assert_eq!(owner.read_notifications(&NotificationsRead { ids: None }).await.unwrap().unread, 0);

    // Removing one, then all.
    let gone = owner.remove_notification(&all.notifications[1].id).await.unwrap();
    assert_eq!(gone.unread, 0);
    let left = owner.list_notifications(&ListNotificationsQuery::default()).await.unwrap();
    assert_eq!(titles(&left), ["Three", "One"]);
    assert_eq!(code(owner.remove_notification("nope").await), "invalid");
    assert_eq!(owner.clear_notifications().await.unwrap().unread, 0);
    assert!(owner.list_notifications(&ListNotificationsQuery::default()).await.unwrap().notifications.is_empty());
    // A cleared one that is said again by the same cause stays cleared.
    assert_eq!(say(&server, uid, "One", "a").await, 0);
}

#[tokio::test]
async fn nobody_reads_another_profiles_bell() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    let adult = server.sign_in("adult").await;
    say(&server, id_of(&owner).await, "Only for the owner", "x").await;
    assert_eq!(adult.count_notifications().await.unwrap().unread, 0);
    assert!(adult.list_notifications(&ListNotificationsQuery::default()).await.unwrap().notifications.is_empty());
    let mine = owner.list_notifications(&ListNotificationsQuery::default()).await.unwrap();
    // Removing what is another's does nothing to it.
    adult.remove_notification(&mine.notifications[0].id).await.unwrap();
    assert_eq!(owner.count_notifications().await.unwrap().unread, 1);
    // Signed-out callers are turned away.
    assert_eq!(code(server.client().count_notifications().await), "signed_out");
}

/// A show as a scan would have left it, and its id.
async fn show(server: &Server, title: &'static str, age: i64) -> i64 {
    let write = server.db.write(move |tx| {
        tx.execute("INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (1, 'Shows', 'shows', 0)", [])?;
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, genres, min_age, added_at, updated_at)
             VALUES (1, 'show', ?1, ?1, ?1, '[]', ?2, 0, 0)",
            wms_db::rusqlite::params![title, age],
        )?;
        Ok::<_, wms_db::Error>(tx.last_insert_rowid())
    });
    write.await.unwrap()
}

#[tokio::test]
async fn a_child_is_never_shown_a_name_its_limits_hide() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "kid", Role::Kids).await;
    let child = server.sign_in("kid").await;
    let uid = id_of(&child).await;
    let ages = |age| Limits { ages: Some(AgeLimit { age, unrated: false }), ..Limits::default() };
    owner.set_limits(&uid.to_string(), &ages(16)).await.unwrap();
    let (gentle, grim) = (show(&server, "Gentle Garden", 6).await, show(&server, "Grim Garden", 16).await);
    let notes = server.notify.as_ref().unwrap().notes();
    for (id, title) in [(gentle, "Gentle Garden"), (grim, "Grim Garden")] {
        let mut note = Note::new(Kind::Episodes, format!("New episode of {title}"));
        note.link = format!("/show/{id}");
        assert_eq!(notes.send(&[uid], note, title).await.unwrap(), 1);
    }
    let all = ListNotificationsQuery::default();
    assert_eq!(child.list_notifications(&all).await.unwrap().notifications.len(), 2);

    // The limit is made stricter: what was kept before goes too, and isn't counted.
    owner.set_limits(&uid.to_string(), &ages(7)).await.unwrap();
    let one = ListNotificationsQuery { limit: Some(1), ..Default::default() };
    let left = child.list_notifications(&one).await.unwrap();
    assert_eq!((titles(&left), left.unread), (vec!["New episode of Gentle Garden"], 1), "a page stays full");
    // It asked for nothing, so its parents aren't told it was refused anything.
    let report = owner.get_activity(&uid.to_string(), &GetActivityQuery::default()).await.unwrap();
    assert!(report.refused.is_empty(), "{:?}", report.refused);

    // One that doesn't say what it is about isn't shown to a profile with limits.
    say(&server, uid, "Something new", "x").await;
    assert_eq!(titles(&child.list_notifications(&all).await.unwrap()), ["New episode of Gentle Garden"]);
}

#[tokio::test]
async fn kinds_for_administrators_are_theirs_alone() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    let adult = server.sign_in("adult").await;

    let kinds = |list: &NotificationChoices| list.choices.iter().map(|c| c.kind).collect::<Vec<_>>();
    let mine = adult.get_notification_choices().await.unwrap();
    let hidden = [NotificationKind::Scans, NotificationKind::Modules, NotificationKind::Server];
    assert!(kinds(&mine).len() == 10 && kinds(&mine).iter().all(|k| !hidden.contains(k)));
    let weekly = NotificationKind::Weekly;
    assert!(mine.choices.iter().all(|c| c.on == (c.kind != weekly)), "all are on at first, but for the weekly letter");
    assert_eq!(owner.get_notification_choices().await.unwrap().choices.len(), 13);

    let one = |kind| NotificationChoices {
        choices: vec![NotificationChoice { kind, on: false }],
        quiet_hours: None,
        lock_screen: None,
    };
    let scans = one(NotificationKind::Scans);
    let refused = problem(adult.set_notification_choices(&scans).await);
    assert_eq!((refused.code.as_str(), i64::from(refused.status)), ("not_allowed", 403));
    owner.set_notification_choices(&scans).await.unwrap();
    let theirs = owner.get_notification_choices().await.unwrap();
    assert!(!theirs.choices.iter().find(|c| c.kind == NotificationKind::Scans).unwrap().on);

    // Turned off, a kind is no longer kept for the profile.
    let off = one(NotificationKind::Episodes);
    let after = adult.set_notification_choices(&off).await.unwrap();
    let on = |kind| after.choices.iter().find(|c| c.kind == kind).unwrap().on;
    assert!(
        !on(NotificationKind::Episodes) && on(NotificationKind::Recordings),
        "the kinds that aren't named stay as they were"
    );
    let uid = id_of(&adult).await;
    assert_eq!(say(&server, uid, "Ignored", "i").await, 0);
    assert_eq!(adult.count_notifications().await.unwrap().unread, 0);
}

/// What a fake mail server on this machine heard of one message.
async fn fake_mail() -> (u16, mpsc::UnboundedReceiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut io = BufReader::new(stream);
                let mut data = String::new();
                if io.get_mut().write_all(b"220 fake\r\n").await.is_err() {
                    return;
                }
                loop {
                    let mut line = String::new();
                    if io.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let upper = line.trim().to_ascii_uppercase();
                    let reply: &[u8] = if upper == "DATA" {
                        let _ = io.get_mut().write_all(b"354 go on\r\n").await;
                        loop {
                            let mut l = String::new();
                            if io.read_line(&mut l).await.unwrap_or(0) == 0 || l == ".\r\n" {
                                break;
                            }
                            data.push_str(&l);
                        }
                        b"250 ok\r\n"
                    } else if upper == "QUIT" {
                        let _ = io.get_mut().write_all(b"221 bye\r\n").await;
                        let _ = tx.send(data);
                        return;
                    } else {
                        b"250 ok\r\n"
                    };
                    if io.get_mut().write_all(reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (port, rx)
}

fn mail_server(port: u16, password: Option<&str>) -> MailServerSave {
    MailServerSave {
        host: "127.0.0.1".into(),
        port: Some(i32::from(port)),
        security: Some(MailSecurity::None),
        user: None,
        from: Some("wms@example.com".into()),
        password: password.map(IntoSecret::into_secret),
        clear_password: None,
    }
}

fn email_to_me() -> NotificationChannelSave {
    NotificationChannelSave {
        email_on: Some(true),
        email_to: Some("me@example.com".into()),
        ..NotificationChannelSave::default()
    }
}

#[tokio::test]
async fn only_administrators_have_channels() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    let adult = server.sign_in("adult").await;
    let save = NotificationChannelsSave { smtp: None, channel: NotificationChannelSave::default() };
    assert_eq!(code(adult.get_notification_channels().await), "forbidden");
    assert_eq!(code(adult.save_notification_channels(&save).await), "forbidden");
    assert_eq!(code(adult.test_notification_channels().await), "forbidden");
    assert_eq!(code(server.client().get_notification_channels().await), "signed_out");
    assert_eq!(code(server.client().save_notification_channels(&save).await), "signed_out");
    assert_eq!(code(server.client().test_notification_channels().await), "signed_out");
    // Each administrator has channels of their own.
    let none = owner.get_notification_channels().await.unwrap();
    assert_eq!((none.smtp.host.as_str(), none.smtp.port, none.smtp.security), ("", 587, MailSecurity::Starttls));
    assert!(!none.smtp.password_set && !none.channel.email_on && !none.channel.secret_set);
}

#[tokio::test]
async fn channels_are_checked_and_secrets_never_come_back() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let (port, _mail) = fake_mail().await;

    // What can't be used is said, and nothing is kept.
    let bad_address = NotificationChannelSave { email_to: Some("nope".into()), ..email_to_me() };
    let save = NotificationChannelsSave { smtp: None, channel: bad_address };
    let refused = problem(owner.save_notification_channels(&save).await);
    assert_eq!((refused.code.as_str(), i64::from(refused.status)), ("invalid", 400));
    assert_eq!(refused.field.as_deref(), Some("/channel"));
    let outside = MailServerSave { host: "mail.example.com".into(), ..mail_server(25, None) };
    let save = NotificationChannelsSave { smtp: Some(outside), channel: email_to_me() };
    let refused = problem(owner.save_notification_channels(&save).await);
    assert_eq!(refused.field.as_deref(), Some("/smtp"), "no encryption is only for this machine: {refused:?}");
    let hook = NotificationChannelSave { webhook_url: Some("ftp://hook.example.com/x".into()), ..Default::default() };
    let save = NotificationChannelsSave { smtp: None, channel: hook };
    assert_eq!(code(owner.save_notification_channels(&save).await), "invalid");
    assert!(!owner.get_notification_channels().await.unwrap().channel.email_on);

    // Saved, with a password and a secret that are never sent back.
    let channel = NotificationChannelSave {
        webhook_on: Some(true),
        webhook_url: Some("http://127.0.0.1:1/hook".into()),
        webhook_secret: Some("s3cret-signing-words".into_secret()),
        ..email_to_me()
    };
    let save = NotificationChannelsSave { smtp: Some(mail_server(port, Some("hunter2-for-tests"))), channel };
    let saved = owner.save_notification_channels(&save).await.unwrap();
    assert_eq!((saved.smtp.host.as_str(), i64::from(saved.smtp.port)), ("127.0.0.1", i64::from(port)));
    assert!(saved.smtp.password_set && saved.channel.secret_set && saved.channel.email_on && saved.channel.webhook_on);
    let token = server.token("owner").await;
    let (_, _, raw) = server.raw("GET", "/api/v2/notifications/channels", Some(token.expose()), None).await;
    assert!(!raw.contains("hunter2") && !raw.contains("s3cret"), "{raw}");

    // Left empty they stay; asked, they go.
    let again = NotificationChannelsSave { smtp: Some(mail_server(port, None)), channel: email_to_me() };
    let kept = owner.save_notification_channels(&again).await.unwrap();
    assert!(kept.smtp.password_set, "an empty password keeps the one there");
    assert!(kept.channel.secret_set && !kept.channel.webhook_on, "an empty secret keeps the one there");
    let clear = MailServerSave { clear_password: Some(true), ..mail_server(port, None) };
    let channel = NotificationChannelSave { clear_secret: Some(true), ..email_to_me() };
    let cleared =
        owner.save_notification_channels(&NotificationChannelsSave { smtp: Some(clear), channel }).await.unwrap();
    assert!(!cleared.smtp.password_set && !cleared.channel.secret_set);

    // An empty host says there is no mail server.
    let none = MailServerSave { host: String::new(), ..mail_server(port, None) };
    let save = NotificationChannelsSave { smtp: Some(none), channel: NotificationChannelSave::default() };
    let off = owner.save_notification_channels(&save).await.unwrap();
    assert_eq!(off.smtp.host, "");
    assert!(!off.channel.email_on);
}

#[tokio::test]
async fn a_test_goes_through_the_saved_channels() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let refused = problem(owner.test_notification_channels().await);
    assert_eq!((refused.code.as_str(), i64::from(refused.status)), ("nothing_saved", 400));

    // An address with no mail server to send through is a failure to send, not a fault of the request.
    let save = NotificationChannelsSave { smtp: None, channel: email_to_me() };
    owner.save_notification_channels(&save).await.unwrap();
    let failed = problem(owner.test_notification_channels().await);
    assert_eq!((failed.code.as_str(), i64::from(failed.status)), ("delivery_failed", 502));
    assert!(failed.detail.unwrap().contains("set up the mail server first"));

    let (port, mut mail) = fake_mail().await;
    let save = NotificationChannelsSave { smtp: Some(mail_server(port, None)), channel: email_to_me() };
    owner.save_notification_channels(&save).await.unwrap();
    owner.test_notification_channels().await.unwrap();
    let message = tokio::time::timeout(Duration::from_secs(5), mail.recv()).await.unwrap().unwrap();
    assert!(message.contains("To: <me@example.com>"), "{message}");
    assert!(message.contains("A test from") && message.contains("Notifications reach you here."), "{message}");

    // A webhook that can't be reached fails the test by name, without its address.
    let hook = NotificationChannelSave {
        webhook_on: Some(true),
        webhook_url: Some("http://127.0.0.1:1/token-in-path".into()),
        ..email_to_me()
    };
    owner.save_notification_channels(&NotificationChannelsSave { smtp: None, channel: hook }).await.unwrap();
    let failed = problem(owner.test_notification_channels().await);
    let words = failed.detail.unwrap();
    assert_eq!(failed.code, "delivery_failed");
    assert!(words.contains("webhook") && !words.contains("token-in-path"), "{words}");
}

#[tokio::test]
async fn what_the_server_notes_goes_on_to_an_administrators_email() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let service = server.notify.clone().unwrap();
    tokio::spawn({
        let service = service.clone();
        async move { service.run(std::future::pending()).await }
    });
    let (port, mut mail) = fake_mail().await;
    let save = NotificationChannelsSave { smtp: Some(mail_server(port, None)), channel: email_to_me() };
    owner.save_notification_channels(&save).await.unwrap();
    let uid = id_of(&owner).await;
    service.notes().send(&[uid], Note::new(Kind::Scans, "The scan of Films failed"), "scan:1").await.unwrap();
    let message = tokio::time::timeout(Duration::from_secs(5), mail.recv()).await.unwrap().unwrap();
    assert!(message.contains("The scan of Films failed"), "{message}");
    assert_eq!(owner.count_notifications().await.unwrap().unread, 1, "it is in the bell as well");
}

#[tokio::test]
async fn without_the_service_every_operation_says_so() {
    let server = Server::start_bare().await;
    let owner = server.owner().await;
    let gone = |p: Problem| (p.code, i64::from(p.status));
    let want = ("unavailable".to_owned(), 503);
    let query = ListNotificationsQuery::default();
    assert_eq!(gone(problem(owner.list_notifications(&query).await)), want);
    assert_eq!(gone(problem(owner.clear_notifications().await)), want);
    assert_eq!(gone(problem(owner.count_notifications().await)), want);
    assert_eq!(gone(problem(owner.read_notifications(&NotificationsRead { ids: None }).await)), want);
    assert_eq!(gone(problem(owner.get_notification_choices().await)), want);
    let none = NotificationChoices { choices: vec![], quiet_hours: None, lock_screen: None };
    assert_eq!(gone(problem(owner.set_notification_choices(&none).await)), want);
    assert_eq!(gone(problem(owner.remove_notification("1").await)), want);
    assert_eq!(gone(problem(owner.get_notification_channels().await)), want);
    let save = NotificationChannelsSave { smtp: None, channel: NotificationChannelSave::default() };
    assert_eq!(gone(problem(owner.save_notification_channels(&save).await)), want);
    assert_eq!(gone(problem(owner.test_notification_channels().await)), want);
}

/// A push address on a real service's kind of name, with the example keys of RFC 8291.
fn push_address(endpoint: &str) -> NotificationPushAddress {
    NotificationPushAddress {
        kind: NotificationPushKind::Unified,
        endpoint: endpoint.into_secret(),
        p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
        auth: "BTBZMqHH6r4Tts7J_aSIgg".into_secret(),
    }
}

#[tokio::test]
async fn what_is_read_on_one_device_goes_from_the_others() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let other = server.sign_in("owner").await;
    let uid = id_of(&owner).await;
    owner.clear_notifications().await.unwrap();
    let ask =
        |since: &str| ListNotificationChangesQuery { since: Some(since.into()).filter(|s: &String| !s.is_empty()) };
    let start = other.list_notification_changes(&ask("")).await.unwrap();
    assert!(start.whole && start.notifications.is_empty());

    // Two scans that found episodes of one show are one notification, as new again.
    let notes = server.notify.as_ref().unwrap().notes();
    for (count, key) in [(2, "a"), (3, "b")] {
        let mut note = Note::new(Kind::Episodes, format!("{count} new episodes"));
        note.count = count;
        let join = wms_notify::Join::several("show", |n| (format!("{n} new episodes"), String::new()));
        assert_eq!(notes.send_joined(&[uid], note, key, Some(join)).await.unwrap(), 1);
    }
    let news = other.list_notification_changes(&ask(&start.version)).await.unwrap();
    assert!(!news.whole && news.gone.is_empty());
    let one = &news.notifications[0];
    assert_eq!((news.notifications.len(), one.title.as_str(), one.count, news.unread), (1, "5 new episodes", 5, 1));
    assert_eq!(one.show, NotificationShow::Alert);

    // Put off, it goes from every device; so does one that is read.
    owner.remind_notification_later(&one.id, &NotificationLater { minutes: 60 }).await.unwrap();
    let later = other.list_notification_changes(&ask(&news.version)).await.unwrap();
    assert_eq!((later.gone.as_slice(), later.unread), ([one.id.clone()].as_slice(), 0));
    say(&server, uid, "Another", "c").await;
    let another = other.list_notification_changes(&ask(&later.version)).await.unwrap();
    owner.read_notifications(&NotificationsRead { ids: None }).await.unwrap();
    let read = other.list_notification_changes(&ask(&another.version)).await.unwrap();
    assert_eq!(read.gone, [another.notifications[0].id.clone()]);
    // A version that isn't one of this server's is told everything.
    assert!(other.list_notification_changes(&ask("999999")).await.unwrap().whole);
}

#[tokio::test]
async fn a_device_is_reached_only_on_the_internet_and_only_while_signed_in() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let set = |push| NotificationDeviceChange { push: Some(push), ..Default::default() };
    for home in ["https://127.0.0.1/x", "https://10.0.0.4/x", "http://push.example.net/x"] {
        assert_eq!(code(owner.set_notification_device(&set(push_address(home))).await), "invalid", "{home}");
    }
    let device = owner.set_notification_device(&set(push_address("https://push.example.net/x"))).await.unwrap();
    assert!(device.push && device.push_key.len() == 87);
    let muted = NotificationDeviceChange { muted: Some(vec![NotificationKind::Episodes]), ..Default::default() };
    let device = owner.set_notification_device(&muted).await.unwrap();
    assert!(device.push, "what isn't named stays");
    say(&server, id_of(&owner).await, "Quietly", "q").await;
    let query = ListNotificationChangesQuery { since: None };
    let shown = owner.list_notification_changes(&query).await.unwrap().notifications;
    assert!(shown.iter().any(|n| n.title == "Quietly" && n.show == NotificationShow::List));
    // Signing out takes the address with it.
    let left = async || {
        let count = "SELECT count(*) FROM notify_devices";
        let read = server.db.read(move |c| Ok::<_, wms_db::Error>(c.query_row(count, [], |r| r.get::<_, i64>(0))?));
        read.await.unwrap()
    };
    assert_eq!(left().await, 1);
    server.db.write(|tx| Ok::<_, wms_db::Error>(tx.execute("DELETE FROM sessions", [])?)).await.unwrap();
    assert_eq!(left().await, 0);
}
