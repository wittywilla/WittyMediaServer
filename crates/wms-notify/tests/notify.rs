// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The notification rules, against a real database and fake servers on 127.0.0.1. Nothing here leaves this machine.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::mpsc,
};
use tokio_rustls::TlsAcceptor;
use witty_client_api::Secret;
use wms_db::{Db, rusqlite::params};
use wms_notify::{
    Channel, Choice, Error, Kind, Note, Notifications, QUEUE_SIZE, STEPS, Sender, Smtp, check_channel, check_smtp,
};

async fn open() -> (tempfile::TempDir, Db) {
    let dir = tempfile::tempdir().expect("a folder");
    let db = Db::open(dir.path()).expect("a database");
    db.steps(wms_notify::AREA, STEPS).await.expect("steps");
    for name in ["ann", "bob"] {
        db.write(move |tx| -> Result<(), Error> {
            tx.execute(
                "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?1, 'adult', '', 0)",
                params![name],
            )?;
            Ok(())
        })
        .await
        .expect("an account");
    }
    (dir, db)
}

async fn count_rows(db: &Db, uid: i64) -> i64 {
    db.read(move |c| -> Result<i64, Error> {
        Ok(c.query_row("SELECT COUNT(*) FROM notifications WHERE account_id = ?1", [uid], |r| r.get(0))?)
    })
    .await
    .expect("a count")
}

fn episode(title: &str) -> Note {
    Note::new(Kind::Episodes, title)
}

#[tokio::test]
async fn send_list_read_clear() {
    let (_dir, db) = open().await;
    let hub = Notifications::new(db);
    let told = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&told);
    hub.set_out(move |told| {
        if let Some(n) = told.note {
            sink.lock().expect("lock").push((told.uid, n.id));
        }
    });

    let mut note = episode("New episode of A");
    note.link = "/show/1".into();
    assert_eq!(hub.send(&[1, 2, 2], note, "ep:1:9").await.expect("sent"), 2, "a profile named twice gets it once");
    assert_eq!(hub.send(&[1, 2], episode("New episode of A"), "ep:1:9").await.expect("sent"), 0, "said again");
    let mut away = Note::new(Kind::Recordings, "Recorded: B");
    away.link = "https://elsewhere.example/x".into();
    hub.send(&[1], away, "").await.expect("sent");
    assert_eq!(told.lock().expect("lock").len(), 3, "channels heard of each one kept, and no other");

    let list = hub.list(1, 0, 0).await.expect("list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].title, "Recorded: B");
    assert_eq!(list[0].link, "", "a link out of the app is dropped");
    assert_eq!(list[1].link, "/show/1");
    assert_eq!(hub.count(1).await.expect("count"), (2, list[0].id));
    hub.mark_read(1, &[list[1].id]).await.expect("read");
    assert_eq!(hub.count(1).await.expect("count").0, 1);
    // Someone else's id changes nothing.
    hub.mark_read(2, &[list[0].id]).await.expect("read");
    assert_eq!(hub.count(1).await.expect("count").0, 1, "another profile marked it read");
    hub.clear(2, list[0].id).await.expect("clear");
    assert_eq!(hub.count(1).await.expect("count").0, 1, "another profile cleared it");
    hub.mark_read(1, &[]).await.expect("read all");
    assert_eq!(hub.count(1).await.expect("count").0, 0);
    assert!(hub.list(1, 0, 0).await.expect("list")[0].read);
    assert!(matches!(hub.mark_read(1, &[1; 201]).await, Err(Error::TooMany)));
    hub.clear(1, 0).await.expect("clear all");
    assert!(hub.list(1, 0, 0).await.expect("list").is_empty());
    assert_eq!(hub.list(2, 0, 0).await.expect("list").len(), 1, "clearing one profile touched another's");
}

#[tokio::test]
async fn field_limits() {
    let (_dir, db) = open().await;
    let hub = Notifications::new(db);
    let mut note = episode(&"é".repeat(250));
    note.body = "b".repeat(700);
    note.link = format!("/{}", "x".repeat(300));
    hub.send(&[1], note, "").await.expect("sent");
    let mut slashes = episode("two slashes");
    slashes.link = "//elsewhere.example".into();
    hub.send(&[1], slashes, "").await.expect("sent");
    assert_eq!(hub.send(&[1], episode("   "), "").await.expect("sent"), 0, "a notice with no title is not kept");
    let list = hub.list(1, 0, 0).await.expect("list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].title.chars().count(), 201, "200 characters and an ellipsis");
    assert_eq!(list[1].body.chars().count(), 601);
    assert_eq!(list[1].link, "", "a link over 300 characters is dropped");
    assert_eq!(list[0].link, "");
}

#[tokio::test]
async fn choices() {
    let (_dir, db) = open().await;
    let hub = Notifications::new(db);
    hub.set_choices(1, &[Choice { kind: Kind::Episodes, on: false }]).await.expect("choices");
    assert_eq!(hub.send(&[1, 2], episode("x"), "").await.expect("sent"), 1, "a kind turned off was still sent");
    let own = hub.choices(1, false).await.expect("choices");
    assert_eq!(own.len(), Kind::ALL.iter().filter(|k| !k.admin_only()).count());
    assert!(own.iter().all(|c| c.on == !matches!(c.kind, Kind::Episodes | Kind::Weekly)), "{own:?}");
    assert_eq!(hub.choices(1, true).await.expect("choices").len(), Kind::ALL.len());
    assert!(Kind::Scans.admin_only() && Kind::Modules.admin_only() && Kind::Server.admin_only());
    assert!(!Kind::Episodes.admin_only() && !Kind::Recordings.admin_only() && !Kind::Messages.admin_only());
    assert!(Kind::parse("spam").is_none());
    // The weekly letter is off until someone chooses it.
    assert!(!hub.wants(2, Kind::Weekly).await);
    hub.set_choices(2, &[Choice { kind: Kind::Weekly, on: true }]).await.expect("choices");
    assert!(hub.wants(2, Kind::Weekly).await && !hub.wants(1, Kind::Weekly).await);
    hub.set_choices(2, &[Choice { kind: Kind::Weekly, on: false }]).await.expect("choices");
    assert!(!hub.wants(2, Kind::Weekly).await);
    // Kinds not named are left as they were.
    hub.set_choices(1, &[Choice { kind: Kind::Recordings, on: false }]).await.expect("choices");
    assert!(!hub.wants(1, Kind::Episodes).await);
    hub.set_choices(1, &[Choice { kind: Kind::Episodes, on: true }]).await.expect("choices");
    assert!(hub.wants(1, Kind::Episodes).await, "turning a kind back on didn't");
    assert!(!hub.wants(1, Kind::Recordings).await);
}

static NOW: AtomicI64 = AtomicI64::new(1_000_000_000);
fn fake_clock() -> i64 {
    NOW.load(Ordering::SeqCst)
}

#[tokio::test]
async fn keeps_200_and_90_days() {
    let (_dir, db) = open().await;
    let hub = Notifications::new(db.clone()).with_clock(fake_clock);
    for _ in 0..205 {
        hub.send(&[1], episode("x"), "").await.expect("sent");
    }
    assert_eq!(count_rows(&db, 1).await, 200);
    assert_eq!(hub.list(1, 0, 1000).await.expect("list").len(), 50, "an odd limit is 50");
    assert_eq!(hub.list(1, 0, 100).await.expect("list").len(), 100);
    NOW.store(1_000_000_000 + 91 * 86_400, Ordering::SeqCst);
    hub.send(&[1], episode("new"), "").await.expect("sent");
    assert_eq!(count_rows(&db, 1).await, 1, "old ones kept");
}

#[tokio::test]
async fn cleared_is_not_said_again() {
    let (_dir, db) = open().await;
    let hub = Notifications::new(db);
    let sent = Arc::new(Mutex::new(0));
    let sink = Arc::clone(&sent);
    hub.set_out(move |told| *sink.lock().expect("lock") += i32::from(told.note.is_some()));
    let update = Note::new(Kind::Server, "A new version is out");
    assert_eq!(hub.send(&[1, 2], update.clone(), "server:1.2.3").await.expect("sent"), 2);
    hub.send(&[1], Note::new(Kind::Recordings, "Recorded: B"), "").await.expect("sent");
    let list = hub.list(1, 0, 0).await.expect("list");
    assert_eq!(list.len(), 2);
    let id = list.iter().find(|n| n.kind == Kind::Server).expect("the update").id;
    hub.clear(1, id).await.expect("clear");
    assert_eq!(hub.send(&[1], update.clone(), "server:1.2.3").await.expect("sent"), 0, "cleared, then said again");
    hub.clear(2, 0).await.expect("clear all");
    assert_eq!(hub.send(&[2], update, "server:1.2.3").await.expect("sent"), 0, "everything cleared, then said again");
    assert_eq!(*sent.lock().expect("lock"), 3);
    for uid in [1, 2] {
        assert!(hub.list(uid, 0, 0).await.expect("list").iter().all(|n| n.kind != Kind::Server));
    }
    assert_eq!(hub.count(2).await.expect("count"), (0, 0));
    let next = Note::new(Kind::Server, "The next version is out");
    assert_eq!(hub.send(&[1], next, "server:1.2.4").await.expect("sent"), 1, "the next update is news");
    hub.mark_read(1, &[]).await.expect("read");
    assert_eq!(hub.list(1, 0, 0).await.expect("list").len(), 2, "reading brought a cleared one back");
}

#[tokio::test]
async fn the_dedupe_key_is_unique_for_each_profile_only() {
    let (_dir, db) = open().await;
    let hub = Notifications::new(db.clone());
    assert_eq!(hub.send(&[1, 2], episode("x"), "same").await.expect("sent"), 2, "one key, two profiles");
    assert_eq!(hub.send(&[1], episode("x"), "same").await.expect("sent"), 0);
    assert_eq!(hub.send(&[1], episode("x"), "other").await.expect("sent"), 1);
    let again = db
        .write(|tx| -> Result<usize, Error> {
            Ok(tx.execute(
                "INSERT INTO notifications (account_id, kind, title, dedupe, created_at) VALUES (1, 'episodes', 'x', 'same', 0)",
                [],
            )?)
        })
        .await;
    assert!(again.is_err(), "the database itself must refuse the same notice twice");
    // Two with no key are two notices.
    assert_eq!(hub.send(&[1], episode("y"), "").await.expect("sent"), 1);
    assert_eq!(hub.send(&[1], episode("y"), "").await.expect("sent"), 1);
    // A profile that is gone is not an error.
    assert_eq!(hub.send(&[1, 99], episode("z"), "").await.expect("sent"), 1);
}

#[test]
fn channels_are_checked() {
    for c in [
        Channel { email_on: true, ..Channel::default() },
        Channel { email_to: "a@b.c\r\nBcc: x@y.z".into(), ..Channel::default() },
        Channel { webhook_url: "ftp://x/y".into(), ..Channel::default() },
        Channel { webhook_url: "https://user:pw@hooks.example/x".into(), ..Channel::default() },
        Channel { webhook_on: true, ..Channel::default() },
        Channel { webhook_secret: Secret::new("s".repeat(201)), ..Channel::default() },
    ] {
        assert!(matches!(check_channel(&c), Err(Error::BadChannel(_))), "{c:?} was allowed");
    }
    let good = Channel {
        email_on: true,
        email_to: "me@example.com".into(),
        webhook_on: true,
        webhook_url: "http://192.168.1.5:8123/api/webhook/x".into(),
        ..Channel::default()
    };
    check_channel(&good).expect("a good channel");
    let smtp = |host: &str, port: u32, security: &str, from: &str| Smtp {
        host: host.into(),
        port,
        security: security.into(),
        from: from.into(),
        ..Smtp::default()
    };
    for s in [
        smtp("mail.example.com", 25, "none", ""),
        smtp("mail.example.com", 0, "tls", ""),
        smtp("mail.example.com", 70_000, "tls", ""),
        smtp("", 587, "starttls", ""),
        smtp("mail.example.com", 587, "starttls", "x\r\n@y"),
        smtp("mail.example.com", 587, "sometimes", ""),
        smtp("user@mail.example.com", 587, "starttls", ""),
    ] {
        assert!(check_smtp(&s).is_err(), "{s:?} was allowed");
    }
    check_smtp(&smtp("127.0.0.1", 25, "none", "")).expect("a mail server on this machine needs no encryption");
    check_smtp(&smtp("localhost", 25, "none", "")).expect("localhost too");
    check_smtp(&smtp("::1", 25, "none", "")).expect("and its other address");
    check_smtp(&smtp("mail.example.com", 587, "starttls", "Den <wms@example.com>")).expect("a good one");
}

#[tokio::test]
async fn channels_are_kept_and_the_secret_stays_in() {
    let (_dir, db) = open().await;
    let sender = Sender::new(db);
    assert_eq!(sender.channel(1).await.expect("channel"), Channel::default());
    let mut c = Channel {
        webhook_on: true,
        webhook_url: "https://hooks.example/x".into(),
        webhook_secret: Secret::new("s3cret"),
        ..Channel::default()
    };
    sender.set_channel(1, c.clone(), true).await.expect("saved");
    let kept = sender.channel(1).await.expect("channel");
    assert!(kept.secret_set());
    assert!(!format!("{kept:?}").contains("s3cret"), "the secret was printed");
    // An empty secret keeps the one there, unless it's cleared.
    c.webhook_secret = Secret::new("");
    sender.set_channel(1, c.clone(), true).await.expect("saved");
    assert!(sender.channel(1).await.expect("channel").secret_set());
    sender.set_channel(1, c.clone(), false).await.expect("saved");
    assert!(!sender.channel(1).await.expect("channel").secret_set());
    assert!(!sender.channel(2).await.expect("channel").webhook_on, "another administrator's");
    c.webhook_url = "https://u:p@hooks.example/x".into();
    assert!(sender.set_channel(1, c, true).await.is_err(), "a bad channel was saved");
}

#[tokio::test]
async fn the_mail_server_is_kept_and_the_password_stays_in() {
    let (_dir, db) = open().await;
    let sender = Sender::new(db);
    assert_eq!(sender.smtp().await.expect("smtp").port, 587);
    let s = Smtp {
        host: " mail.example.com ".into(),
        port: 0,
        security: "tls".into(),
        user: "me".into(),
        password: Secret::new("pw"),
        ..Smtp::default()
    };
    sender.set_smtp(s.clone(), false).await.expect("saved");
    let kept = sender.smtp().await.expect("smtp");
    assert_eq!((kept.host.as_str(), kept.port, kept.security.as_str()), ("mail.example.com", 465, "tls"));
    assert!(kept.password_set());
    assert!(!format!("{kept:?}").contains("pw\""), "the password was printed");
    sender.set_smtp(Smtp { password: Secret::new(""), ..s.clone() }, false).await.expect("saved");
    assert!(sender.smtp().await.expect("smtp").password_set(), "an empty password keeps the one there");
    sender.set_smtp(Smtp { password: Secret::new(""), ..s.clone() }, true).await.expect("saved");
    assert!(!sender.smtp().await.expect("smtp").password_set());
    assert!(sender.set_smtp(Smtp { security: "none".into(), ..s }, false).await.is_err());
    sender.set_smtp(Smtp::default(), false).await.expect("no mail server");
}

// ---------------------------------------------------------------- a webhook

/// What a fake webhook got: its headers (names in lower case) and its body.
type Got = (HashMap<String, String>, Vec<u8>);

/// A web server on this machine that answers each request with `answer`, and tells of what it got.
async fn fake_web(answer: &'static str) -> (u16, mpsc::UnboundedReceiver<Got>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let mut headers = HashMap::new();
                let mut first = String::new();
                reader.read_line(&mut first).await.expect("a request line");
                headers.insert(":request".to_string(), first.trim().to_string());
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).await.expect("a header");
                    let line = line.trim();
                    if line.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                let length: usize = headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).await.expect("a body");
                let _ = tx.send((headers, body));
                let _ = reader.get_mut().write_all(answer.as_bytes()).await;
                let _ = reader.get_mut().shutdown().await;
            });
        }
    });
    (port, rx)
}

const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

fn hook(port: u16, secret: &str) -> Channel {
    Channel {
        webhook_on: true,
        webhook_url: format!("http://127.0.0.1:{port}/hook?token=abc"),
        webhook_secret: Secret::new(secret),
        ..Channel::default()
    }
}

async fn named(db: &Db, name: &'static str) {
    db.write(move |tx| -> Result<(), Error> {
        tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('server-name', ?1)", [name])?;
        Ok(())
    })
    .await
    .expect("a name");
}

#[tokio::test]
async fn webhook_is_signed() {
    let (_dir, db) = open().await;
    named(&db, "Den").await;
    let (port, mut got) = fake_web(OK).await;
    let sender = Sender::new(db);
    let mut note = Note::new(Kind::Server, "Hi");
    note.at = 5;
    sender.deliver(&hook(port, "s3cret"), &note, false).await.expect("delivered");
    let (headers, body) = got.recv().await.expect("a request");
    assert_eq!(headers[":request"], "POST /hook?token=abc HTTP/1.1");
    assert_eq!(headers["user-agent"], "WittyMediaServer-notify");
    assert_eq!(headers["content-type"], "application/json");
    // RFC 4231's key-and-data pairs are checked in the crate's own tests; here the header must match the body.
    let signature = &headers["x-wittymediaserver-signature"];
    assert!(signature.starts_with("sha256=") && signature.len() == 7 + 64);
    let value: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(value, serde_json::json!({"server": "Den", "kind": "server", "title": "Hi", "at": 5}));
    let again = {
        sender.deliver(&hook(port, "s3cret"), &note, false).await.expect("delivered");
        got.recv().await.expect("a request").0["x-wittymediaserver-signature"].clone()
    };
    assert_eq!(&again, signature, "the same body is signed the same");
    sender.deliver(&hook(port, "other"), &note, false).await.expect("delivered");
    assert_ne!(&got.recv().await.expect("a request").0["x-wittymediaserver-signature"], signature);
    sender.deliver(&hook(port, ""), &note, false).await.expect("delivered");
    assert!(
        !got.recv().await.expect("a request").0.contains_key("x-wittymediaserver-signature"),
        "no secret, no signature"
    );
    // Off and not a test: nothing goes.
    let off = Channel { webhook_on: false, ..hook(port, "") };
    sender.deliver(&off, &note, false).await.expect("nothing to do");
    assert!(got.try_recv().is_err(), "a channel that's off was used");
    // A test goes through a channel that's off, and says so.
    sender.deliver(&off, &note, true).await.expect("delivered");
    let (_, body) = got.recv().await.expect("a request");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).expect("json")["test"], true);
}

#[tokio::test]
async fn a_webhook_gets_the_servers_language_and_no_marks() {
    let (_dir, db) = open().await;
    let (port, mut got) = fake_web(OK).await;
    let sender = Sender::new(db.clone());
    let mut note = Note::new(Kind::Server, "Choose at least one folder.");
    note.body = format!("Update to {}", wms_words::isolate("Settings"));
    let german = ("Wähle mindestens einen Ordner.", "Auf Settings aktualisieren");
    let english = ("Choose at least one folder.", "Update to Settings");
    for (language, (title, body)) in [("", english), ("de", german), ("en", english)] {
        db.write(move |tx| -> Result<(), Error> {
            tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('uiLanguage', ?1)", [language])?;
            Ok(())
        })
        .await
        .expect("a language");
        sender.deliver(&hook(port, ""), &note, false).await.expect("delivered");
        let sent: serde_json::Value = serde_json::from_slice(&got.recv().await.expect("a request").1).expect("json");
        assert_eq!((sent["title"].as_str(), sent["body"].as_str()), (Some(title), Some(body)), "{language}");
    }
}

#[tokio::test]
async fn webhook_does_not_follow_redirects() {
    let (_dir, db) = open().await;
    let (target, mut hit) = fake_web(OK).await;
    let answer: &'static str = Box::leak(
        format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{target}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .into_boxed_str(),
    );
    let (port, mut first) = fake_web(answer).await;
    let sender = Sender::new(db);
    let error = sender
        .deliver(&hook(port, ""), &Note::new(Kind::Server, "x"), false)
        .await
        .expect_err("a redirect is a failure");
    assert!(error.to_string().contains("307"), "{error}");
    assert!(first.recv().await.is_some());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(hit.try_recv().is_err(), "the redirect was followed");
}

#[tokio::test]
async fn a_failing_webhook_says_how_without_the_address() {
    let (_dir, db) = open().await;
    let (port, _got) = fake_web("HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
    let sender = Sender::new(db);
    let error =
        sender.deliver(&hook(port, ""), &Note::new(Kind::Server, "x"), false).await.expect_err("an error answer");
    assert!(error.to_string().contains("500") && !error.to_string().contains("token"), "{error}");
    // Nothing listening: the words don't hold the address either.
    let gone = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let closed = gone.local_addr().expect("an address").port();
    drop(gone);
    let error =
        sender.deliver(&hook(closed, ""), &Note::new(Kind::Server, "x"), false).await.expect_err("no one there");
    assert!(!error.to_string().contains("token"), "{error}");
}

// ---------------------------------------------------------------- email

/// What a fake mail server saw.
#[derive(Debug, Default)]
struct Mail {
    commands: Vec<String>,
    data: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Wire {
    Plain,
    StartTls,
    Tls,
}

struct Authority {
    acceptor: TlsAcceptor,
    cert: CertificateDer<'static>,
}

fn authority() -> Authority {
    let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).expect("a certificate");
    let cert = made.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key)
        .expect("a certificate and key");
    Authority { acceptor: TlsAcceptor::from(Arc::new(config)), cert }
}

/// How a fake mail server's talk with one connection ended.
enum Step<S> {
    /// The client asked for TLS: here is the connection to start it on.
    Upgrade(S),
    Done,
}

async fn converse<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    wire: Wire,
    secure: bool,
    greet: bool,
    mail: &mut Mail,
) -> Step<S> {
    let mut io = BufReader::new(stream);
    macro_rules! say {
        ($s:expr) => {
            if io.get_mut().write_all(format!("{}\r\n", $s).as_bytes()).await.is_err() {
                return Step::Done;
            }
        };
    }
    if greet {
        say!("220 fake");
    }
    loop {
        let mut line = String::new();
        if io.read_line(&mut line).await.unwrap_or(0) == 0 {
            return Step::Done;
        }
        let line = line.trim().to_string();
        let upper = line.to_ascii_uppercase();
        mail.commands.push(line.clone());
        if upper.starts_with("EHLO") {
            if wire == Wire::StartTls && !secure {
                say!("250-fake\r\n250 STARTTLS");
            } else {
                say!("250-fake\r\n250 AUTH PLAIN LOGIN");
            }
        } else if upper == "STARTTLS" {
            say!("220 go ahead");
            return Step::Upgrade(io.into_inner());
        } else if upper.starts_with("AUTH PLAIN") {
            say!("235 welcome");
        } else if upper == "DATA" {
            say!("354 go on");
            loop {
                let mut l = String::new();
                if io.read_line(&mut l).await.unwrap_or(0) == 0 || l == ".\r\n" {
                    break;
                }
                mail.data.push_str(&l);
            }
            say!("250 ok");
        } else if upper == "QUIT" {
            say!("221 bye");
            return Step::Done;
        } else {
            say!("250 ok");
        }
    }
}

/// A mail server on this machine that takes one message.
async fn fake_smtp(wire: Wire, tls: Option<TlsAcceptor>) -> (u16, mpsc::UnboundedReceiver<Mail>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let Ok((tcp, _)) = listener.accept().await else { return };
        let mut mail = Mail::default();
        match (wire, tls) {
            (Wire::Tls, Some(acceptor)) => {
                if let Ok(secured) = acceptor.accept(tcp).await {
                    converse(secured, wire, true, true, &mut mail).await;
                }
            }
            (Wire::StartTls, Some(acceptor)) => {
                if let Step::Upgrade(tcp) = converse(tcp, wire, false, true, &mut mail).await
                    && let Ok(secured) = acceptor.accept(tcp).await
                {
                    converse(secured, wire, true, false, &mut mail).await;
                }
            }
            _ => {
                converse(tcp, wire, false, true, &mut mail).await;
            }
        }
        let _ = tx.send(mail);
    });
    (port, rx)
}

async fn mail_setup(db: &Db, port: u16, security: &str, user: &str, password: &str) -> Sender {
    let sender = Sender::new(db.clone());
    configure(&sender, port, security, user, password).await;
    sender
}

async fn configure(sender: &Sender, port: u16, security: &str, user: &str, password: &str) {
    let smtp = Smtp {
        host: "127.0.0.1".into(),
        port: u32::from(port),
        security: security.into(),
        user: user.into(),
        from: "wms@example.com".into(),
        password: Secret::new(password),
    };
    sender.set_smtp(smtp, true).await.expect("mail settings");
}

fn me() -> Channel {
    Channel { email_on: true, email_to: "me@example.com".into(), ..Channel::default() }
}

async fn heard(got: &mut mpsc::UnboundedReceiver<Mail>) -> Mail {
    tokio::time::timeout(Duration::from_secs(5), got.recv()).await.expect("a message in time").expect("a message")
}

#[tokio::test]
async fn email_without_encryption_on_this_machine() {
    let (_dir, db) = open().await;
    named(&db, "Den").await;
    let (port, mut got) = fake_smtp(Wire::Plain, None).await;
    let sender = Sender::new(db.clone());
    // Before any mail server is set up, there is nothing to send through.
    let error = sender.deliver(&me(), &Note::new(Kind::Server, "x"), false).await.expect_err("no mail server");
    assert!(error.to_string().contains("set up the mail server first"), "{error}");
    configure(&sender, port, "none", "", "").await;
    let mut note = Note::new(Kind::Episodes, "New episode of Ünïcode");
    note.body = "S1 E2\n.a line with a dot".into();
    sender.deliver(&me(), &note, false).await.expect("delivered");
    let mail = heard(&mut got).await;
    let data = &mail.data;
    assert!(data.contains("To: <me@example.com>\r\n"), "{data}");
    assert!(data.contains("From: \"Den\" <wms@example.com>\r\n"), "{data}");
    assert!(data.contains("Subject: =?utf-8?q?"), "{data}");
    assert!(data.contains("S1 E2\r\n"), "{data}");
    assert!(data.contains("\r\n..a line with a dot\r\n"), "a line starting with a dot is doubled: {data}");
    assert!(data.contains("Auto-Submitted: auto-generated") && data.contains("charset=utf-8"));
    assert!(mail.commands.contains(&"MAIL FROM:<wms@example.com>".to_string()));
    assert!(mail.commands.contains(&"RCPT TO:<me@example.com>".to_string()));
    assert!(!mail.commands.iter().any(|c| c.starts_with("AUTH")), "no login was asked for");
}

#[tokio::test]
async fn email_logs_in_with_plain() {
    let (_dir, db) = open().await;
    let (port, mut got) = fake_smtp(Wire::Plain, None).await;
    let sender = mail_setup(&db, port, "none", "me@example.com", "pw").await;
    sender.deliver(&me(), &Note::new(Kind::Server, "x"), false).await.expect("delivered");
    let mail = heard(&mut got).await;
    // "\0me@example.com\0pw"
    assert!(mail.commands.contains(&"AUTH PLAIN AG1lQGV4YW1wbGUuY29tAHB3".to_string()), "{:?}", mail.commands);
}

#[tokio::test]
async fn email_over_tls_and_starttls() {
    let ca = authority();
    for (wire, security) in [(Wire::Tls, "tls"), (Wire::StartTls, "starttls")] {
        let (_dir, db) = open().await;
        let (port, mut got) = fake_smtp(wire, Some(ca.acceptor.clone())).await;
        let sender = Sender::trusting(db.clone(), vec![ca.cert.to_vec()]);
        configure(&sender, port, security, "me", "pw").await;
        sender.deliver(&me(), &Note::new(Kind::Server, "Secure"), false).await.expect("delivered");
        let mail = heard(&mut got).await;
        assert!(mail.data.contains("Subject: Secure"), "{security}: {}", mail.data);
        assert!(mail.commands.iter().any(|c| c.starts_with("AUTH PLAIN")), "{security}");
        if wire == Wire::StartTls {
            let hello = mail.commands.iter().filter(|c| c.starts_with("EHLO")).count();
            assert_eq!(hello, 2, "greeted again once secure");
            let at = |p: &str| mail.commands.iter().position(|c| c.starts_with(p)).expect("a command");
            assert!(at("STARTTLS") < at("AUTH"), "the login came before the line was secure");
        }
    }
}

#[tokio::test]
async fn email_does_not_trust_a_server_it_cannot_check() {
    let ca = authority();
    let (_dir, db) = open().await;
    let (port, _got) = fake_smtp(Wire::Tls, Some(ca.acceptor.clone())).await;
    // This sender was not told to trust the fake's certificate.
    let sender = mail_setup(&db, port, "tls", "me", "pw").await;
    let error = sender.deliver(&me(), &Note::new(Kind::Server, "x"), false).await.expect_err("an unknown certificate");
    assert!(error.to_string().contains("secure connection"), "{error}");
}

#[tokio::test]
async fn email_wants_starttls_offered() {
    let (_dir, db) = open().await;
    // A server that offers no STARTTLS: the message must not go in the clear.
    let (port, mut got) = fake_smtp(Wire::Plain, None).await;
    let sender = mail_setup(&db, port, "none", "", "").await;
    configure(&sender, port, "starttls", "", "").await;
    let error = sender.deliver(&me(), &Note::new(Kind::Server, "x"), false).await.expect_err("no STARTTLS");
    assert!(error.to_string().contains("STARTTLS"), "{error}");
    assert!(!heard(&mut got).await.commands.iter().any(|c| c.starts_with("MAIL")), "a message went without encryption");
}

#[tokio::test]
async fn titles_cannot_start_headers() {
    let (_dir, db) = open().await;
    let (port, mut got) = fake_smtp(Wire::Plain, None).await;
    let sender = mail_setup(&db, port, "none", "", "").await;
    let note = Note::new(Kind::Server, "Hello\r\nBcc: evil@example.com");
    sender.deliver(&me(), &note, false).await.expect("delivered");
    let data = heard(&mut got).await.data;
    let head = data.split("\r\n\r\n").next().expect("a head");
    assert!(!head.lines().any(|l| l.starts_with("Bcc:")), "{head}");
    // An address with a line break can't even be saved.
    let bad = Channel { email_to: "a@b.c\r\nBcc: x@y.z".into(), ..Channel::default() };
    assert!(matches!(check_channel(&bad), Err(Error::BadChannel(_))));
}

#[tokio::test]
async fn a_test_goes_through_both_channels_that_are_filled_in() {
    let (_dir, db) = open().await;
    let (smtp_port, mut mails) = fake_smtp(Wire::Plain, None).await;
    let (web_port, mut hooks) = fake_web(OK).await;
    let sender = mail_setup(&db, smtp_port, "none", "", "").await;
    let channel = Channel {
        email_on: false,
        email_to: "me@example.com".into(),
        webhook_on: false,
        webhook_url: format!("http://127.0.0.1:{web_port}/"),
        ..Channel::default()
    };
    sender.deliver(&channel, &Note::new(Kind::Server, "A test"), true).await.expect("delivered");
    assert!(heard(&mut mails).await.data.contains("A test"));
    assert!(hooks.recv().await.is_some());
}

#[tokio::test]
async fn each_channel_failing_is_reported_by_name() {
    let (_dir, db) = open().await;
    let (web_port, _hooks) = fake_web("HTTP/1.1 502 Bad\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
    let sender = Sender::new(db);
    let channel = Channel { email_on: true, email_to: "me@example.com".into(), ..hook(web_port, "") };
    let error =
        sender.deliver(&channel, &Note::new(Kind::Server, "x"), false).await.expect_err("both fail").to_string();
    assert!(error.contains("email: ") && error.contains("webhook: "), "{error}");
}

// ---------------------------------------------------------------- the queue

#[tokio::test]
async fn enqueue_never_waits() {
    let (_dir, db) = open().await;
    let sender = Sender::new(db);
    // Nobody is sending: the queue fills, and what doesn't fit is dropped at once.
    let started = std::time::Instant::now();
    let queued = (0..QUEUE_SIZE * 3).filter(|_| sender.enqueue(1, Note::new(Kind::Server, "x"))).count();
    assert_eq!(QUEUE_SIZE, 64);
    assert_eq!(queued, QUEUE_SIZE, "a full queue drops the rest");
    assert!(started.elapsed() < Duration::from_secs(2), "enqueue waited");
}

#[tokio::test]
async fn the_queue_is_sent_on_by_run() {
    let (_dir, db) = open().await;
    let (web_port, mut hooks) = fake_web(OK).await;
    let sender = Sender::new(db);
    sender.set_channel(1, hook(web_port, "k"), true).await.expect("saved");
    // Profile 2 has no channel: its notice goes nowhere, and costs nothing.
    sender.enqueue(2, Note::new(Kind::Server, "nobody"));
    sender.enqueue(1, Note::new(Kind::Server, "somebody"));
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = sender.clone();
    let task = tokio::spawn(async move {
        running
            .run(async {
                let _ = stopped.await;
            })
            .await
    });
    let (_, body) =
        tokio::time::timeout(Duration::from_secs(5), hooks.recv()).await.expect("in time").expect("a request");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).expect("json")["title"], "somebody");
    let _ = stop.send(());
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("stops").expect("no panic");
    assert!(hooks.try_recv().is_err());
}

#[tokio::test]
async fn a_stored_notice_reaches_the_channel_through_the_hub() {
    let (_dir, db) = open().await;
    let (web_port, mut hooks) = fake_web(OK).await;
    let hub = Notifications::new(db.clone());
    let sender = Sender::new(db);
    sender.set_channel(1, hook(web_port, ""), true).await.expect("saved");
    let out = sender.clone();
    hub.set_out(move |told| {
        if let Some(n) = told.note {
            out.enqueue(told.uid, n);
        }
    });
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = sender.clone();
    tokio::spawn(async move {
        running
            .run(async {
                let _ = stopped.await;
            })
            .await
    });
    hub.send(&[1], Note::new(Kind::Server, "Version 2"), "v2").await.expect("sent");
    hub.send(&[1], Note::new(Kind::Server, "Version 2"), "v2").await.expect("sent");
    assert!(tokio::time::timeout(Duration::from_secs(5), hooks.recv()).await.expect("in time").is_some());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(hooks.try_recv().is_err(), "the same notice was sent on twice");
    let _ = stop.send(());
}

#[tokio::test]
async fn a_notice_about_updates_says_what_still_waits() {
    let (_dir, db) = open().await;
    let hub = Notifications::new(db);
    let told = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&told);
    hub.set_out(move |t| sink.lock().expect("lock").push((t.note.is_some(), t.gone.len())));
    let titles = async |uid| hub.list(uid, 0, 0).await.expect("list").into_iter().map(|n| n.title).collect::<Vec<_>>();
    hub.send(&[1, 2], Note::new(Kind::Modules, "Updates for 2 modules"), "updates:ab").await.expect("sent");
    hub.send(&[1], Note::new(Kind::Modules, "Another matter"), "damaged:a").await.expect("sent");
    hub.mark_read(2, &[]).await.expect("read");

    let one = Some(("An update for B".to_owned(), "B 2".to_owned()));
    hub.restate("updates:", "updates:b", one).await.expect("restated");
    assert_eq!(titles(1).await, ["Another matter", "An update for B"], "the same one, true again");
    assert_eq!(titles(2).await, ["Updates for 2 modules"], "one that was read is left alone");
    assert_eq!(told.lock().expect("lock").last(), Some(&(false, 0)), "it isn't told as new");
    assert_eq!(hub.send(&[1], Note::new(Kind::Modules, "An update for B"), "updates:b").await.expect("sent"), 0);

    hub.restate("updates:", "", None).await.expect("restated");
    assert_eq!(titles(1).await, ["Another matter"], "nothing waits any more");
    assert_eq!(told.lock().expect("lock").last(), Some(&(false, 1)), "every device hears that it is gone");
}
