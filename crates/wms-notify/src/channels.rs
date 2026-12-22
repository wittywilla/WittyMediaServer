// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! An administrator's channels: where their own notifications go as well as the bell. Both are off until they're set
//! up, and only ever reach what the administrator typed in. The mail server is the server's (one for everyone who
//! sends email); each administrator gives their own address.

use std::{
    future::Future,
    net::IpAddr,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use witty_client_api::Secret;
use wms_db::{
    Db,
    rusqlite::{Connection, OptionalExtension, params},
};
use wms_net::{Client, Options, tls::TlsConnector};
use wms_words::{Words, chosen};

use crate::{Error, Kind, Note, address, mail, webhook};

/// How many notifications wait to be sent on. A full queue drops what doesn't fit.
pub const QUEUE_SIZE: usize = 64;

/// The server's name, as it is kept in the settings.
const SERVER_NAME: &str = "server-name";
const UI_LANGUAGE: &str = "uiLanguage";
const DEFAULT_NAME: &str = "WittyMediaServer";
const HOST: &str = "notify-smtp-host";
const PORT: &str = "notify-smtp-port";
const SECURITY: &str = "notify-smtp-security";
const USER: &str = "notify-smtp-user";
const FROM: &str = "notify-smtp-from";
const PASSWORD: &str = "notify-smtp-password";

/// The mail server email goes through.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Smtp {
    /// Its name or address. Empty: there is no mail server.
    pub host: String,
    /// Its port: 587 for `starttls`, 465 for `tls`.
    pub port: u32,
    /// `starttls` (the usual, port 587), `tls` (port 465) or `none`, which is only allowed for a mail server on this
    /// machine: a password never crosses a network in the clear.
    pub security: String,
    /// The login's user name. Empty: no login.
    pub user: String,
    /// The address mail comes from. Empty: the user name.
    pub from: String,
    /// The login's password. Only ever written: there is [`Smtp::password_set`] for reads.
    pub password: Secret,
}

impl Default for Smtp {
    fn default() -> Smtp {
        Smtp {
            host: String::new(),
            port: 587,
            security: "starttls".into(),
            user: String::new(),
            from: String::new(),
            password: Secret::new(""),
        }
    }
}

impl Smtp {
    /// Whether a password is kept.
    pub fn password_set(&self) -> bool {
        !self.password.expose().is_empty()
    }
}

/// One administrator's own channels.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Channel {
    /// Whether notifications go by email.
    pub email_on: bool,
    /// The address they go to.
    pub email_to: String,
    /// Whether notifications go to the webhook.
    pub webhook_on: bool,
    /// The webhook's address: http or https, with no name or password in it.
    pub webhook_url: String,
    /// Signs each delivery (`X-WittyMediaServer-Signature: sha256=...`), so the receiver can tell it came from here.
    /// Only ever written: there is [`Channel::secret_set`] for reads.
    pub webhook_secret: Secret,
}

impl Channel {
    /// Whether a secret is kept.
    pub fn secret_set(&self) -> bool {
        !self.webhook_secret.expose().is_empty()
    }
}

impl Default for Channel {
    fn default() -> Channel {
        Channel {
            email_on: false,
            email_to: String::new(),
            webhook_on: false,
            webhook_url: String::new(),
            webhook_secret: Secret::new(""),
        }
    }
}

/// What a webhook is sent, as JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Payload {
    /// This server's name.
    pub server: String,
    /// What it is about.
    pub kind: Kind,
    /// The headline.
    pub title: String,
    /// More words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// A path in the app.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// When, in Unix seconds.
    pub at: i64,
    /// Whether this is only a test.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub test: bool,
}

fn loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Says what's wrong with a mail server's settings, if anything.
pub fn check_smtp(s: &Smtp) -> Result<(), Error> {
    let host = s.host.trim();
    if host.is_empty() {
        return Err(Error::bad("the mail server's name is missing"));
    }
    if host.len() > 253 || host.contains([' ', '/', '\\', '@', ':', '\r', '\n']) && host.parse::<IpAddr>().is_err() {
        return Err(Error::bad("the mail server's name isn't a name or an address"));
    }
    if !(1..=65_535).contains(&s.port) {
        return Err(Error::bad("the port must be between 1 and 65535"));
    }
    match s.security.as_str() {
        "starttls" | "tls" => {}
        "none" => {
            if !loopback(host) {
                return Err(Error::bad("without encryption, only a mail server on this machine can be used"));
            }
        }
        _ => return Err(Error::bad("security must be starttls, tls or none")),
    }
    if !s.from.is_empty() && address::parse(&s.from).is_none() {
        return Err(Error::bad("the From address isn't an email address"));
    }
    let password = s.password.expose();
    if !address::no_crlf(&s.user) || !address::no_crlf(password) || s.user.len() > 200 || password.len() > 500 {
        return Err(Error::bad("the user name or password can't be used"));
    }
    Ok(())
}

/// Says what's wrong with an administrator's channels, if anything.
pub fn check_channel(c: &Channel) -> Result<(), Error> {
    if !c.email_to.is_empty() && (address::parse(&c.email_to).is_none() || c.email_to.len() > 254) {
        return Err(Error::bad("the email address isn't one"));
    }
    if c.email_on && c.email_to.is_empty() {
        return Err(Error::bad("give an email address to send to"));
    }
    if !c.webhook_url.is_empty() {
        webhook::check_url(&c.webhook_url)?;
    }
    if c.webhook_on && c.webhook_url.is_empty() {
        return Err(Error::bad("give the webhook's address"));
    }
    if c.webhook_secret.expose().len() > 200 {
        return Err(Error::bad("the secret is too long"));
    }
    Ok(())
}

struct Job {
    uid: i64,
    note: Note,
}

struct Inner {
    db: Db,
    extra_roots: Vec<Vec<u8>>,
    client: OnceLock<Client>,
    connector: OnceLock<TlsConnector>,
    queue: mpsc::Sender<Job>,
    waiting: Mutex<Option<mpsc::Receiver<Job>>>,
}

/// Keeps channels and sends notifications through them, one at a time, off whatever made them. A queue that is full
/// drops what doesn't fit, with a line in the log. Cloning it is cheap.
#[derive(Clone)]
pub struct Sender {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Sender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sender").finish_non_exhaustive()
    }
}

fn setting(c: &Connection, key: &str) -> Result<Option<String>, Error> {
    Ok(c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
}

/// The error for a secure connection that could not be set up.
fn secure_setup(e: wms_net::Error) -> Error {
    Error::Delivery(format!("secure connections could not be set up: {e}"))
}

impl Sender {
    /// Makes the sender. The database must have had this crate's steps.
    pub fn new(db: Db) -> Sender {
        Sender::trusting(db, Vec::new())
    }

    /// Makes a sender that also trusts these certificate authorities, for a mail server or webhook that has its own.
    pub fn trusting(db: Db, extra_roots: Vec<Vec<u8>>) -> Sender {
        let (queue, waiting) = mpsc::channel(QUEUE_SIZE);
        Sender {
            inner: Arc::new(Inner {
                db,
                extra_roots,
                client: OnceLock::new(),
                connector: OnceLock::new(),
                queue,
                waiting: Mutex::new(Some(waiting)),
            }),
        }
    }

    fn connector(&self) -> Result<&TlsConnector, Error> {
        if let Some(c) = self.inner.connector.get() {
            return Ok(c);
        }
        let made = wms_net::tls::connector(&self.inner.extra_roots).map_err(secure_setup)?;
        Ok(self.inner.connector.get_or_init(|| made))
    }

    /// The web client for webhooks: no redirects, 15 seconds at most, the system's proxy.
    fn client(&self) -> Result<&Client, Error> {
        if let Some(c) = self.inner.client.get() {
            return Ok(c);
        }
        let mut options = Options::new("WittyMediaServer-notify");
        options.connect_timeout = webhook::TIMEOUT;
        options.read_timeout = webhook::TIMEOUT;
        options.extra_roots = self.inner.extra_roots.clone();
        let made = Client::new(options).map_err(secure_setup)?;
        Ok(self.inner.client.get_or_init(|| made))
    }

    /// Sends on what's queued until `stop` is ready. Call it once, as the server starts; it does nothing while the
    /// queue is empty. A second call returns at once.
    pub async fn run(&self, stop: impl Future<Output = ()>) {
        let taken = self.inner.waiting.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(mut queue) = taken else { return };
        tokio::pin!(stop);
        loop {
            let job = tokio::select! {
                () = &mut stop => return,
                job = queue.recv() => match job {
                    Some(job) => job,
                    None => return,
                },
            };
            let Ok(channel) = self.channel(job.uid).await else { continue };
            if !channel.email_on && !channel.webhook_on {
                continue;
            }
            if let Err(error) = self.deliver(&channel, &job.note, false).await {
                tracing::warn!(cat = "notify", account = job.uid, %error, "a notification could not be sent on");
            }
        }
    }

    /// Queues a notification to be sent on. It never waits: with the queue full it is left in the app only.
    /// Returns whether it was queued. This is what `Notifications::set_out` is given.
    pub fn enqueue(&self, uid: i64, note: Note) -> bool {
        match self.inner.queue.try_send(Job { uid, note }) {
            Ok(()) => true,
            Err(_) => {
                tracing::warn!(
                    cat = "notify",
                    account = uid,
                    "too many notifications to send on at once; one was left in the app only"
                );
                false
            }
        }
    }

    /// An administrator's channels, secret included. None set up: all off.
    pub async fn channel(&self, uid: i64) -> Result<Channel, Error> {
        self.inner
            .db
            .read(move |c| -> Result<Channel, Error> {
                let found = c
                    .query_row(
                        "SELECT email_on, email_to, webhook_on, webhook_url, webhook_secret FROM notify_channels \
                         WHERE account_id = ?1",
                        [uid],
                        |r| {
                            Ok(Channel {
                                email_on: r.get::<_, i64>(0)? == 1,
                                email_to: r.get(1)?,
                                webhook_on: r.get::<_, i64>(2)? == 1,
                                webhook_url: r.get(3)?,
                                webhook_secret: Secret::new(r.get::<_, String>(4)?),
                            })
                        },
                    )
                    .optional()?;
                Ok(found.unwrap_or_default())
            })
            .await
    }

    /// Saves an administrator's channels, once they check out. An empty secret keeps the one there if `keep_secret`,
    /// and removes it if not.
    pub async fn set_channel(&self, uid: i64, mut c: Channel, keep_secret: bool) -> Result<(), Error> {
        check_channel(&c)?;
        if c.webhook_secret.expose().is_empty() && keep_secret {
            c.webhook_secret = self.channel(uid).await?.webhook_secret;
        }
        self.inner
            .db
            .write(move |tx| -> Result<(), Error> {
                tx.execute(
                    "INSERT INTO notify_channels (account_id, email_on, email_to, webhook_on, webhook_url, webhook_secret) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (account_id) DO UPDATE SET \
                     email_on = excluded.email_on, email_to = excluded.email_to, webhook_on = excluded.webhook_on, \
                     webhook_url = excluded.webhook_url, webhook_secret = excluded.webhook_secret",
                    params![
                        uid,
                        i64::from(c.email_on),
                        c.email_to.trim(),
                        i64::from(c.webhook_on),
                        c.webhook_url.trim(),
                        c.webhook_secret.expose()
                    ],
                )?;
                Ok(())
            })
            .await
    }

    /// The server's mail settings, password included. None set up: no host, port 587, `starttls`.
    pub async fn smtp(&self) -> Result<Smtp, Error> {
        self.inner
            .db
            .read(|c| -> Result<Smtp, Error> {
                let get = |key: &str| setting(c, key);
                let defaults = Smtp::default();
                Ok(Smtp {
                    host: get(HOST)?.unwrap_or_default(),
                    port: get(PORT)?.map_or(defaults.port, |p| p.trim().parse().unwrap_or(0)),
                    security: get(SECURITY)?.unwrap_or(defaults.security),
                    user: get(USER)?.unwrap_or_default(),
                    from: get(FROM)?.unwrap_or_default(),
                    password: Secret::new(get(PASSWORD)?.unwrap_or_default()),
                })
            })
            .await
    }

    /// Replaces the server's mail settings once they check out (an empty host means no mail server and isn't
    /// checked). A port of 0 is the usual one for the security; an empty security is `starttls`. An empty password
    /// keeps the one there, unless `clear_password`.
    pub async fn set_smtp(&self, mut s: Smtp, clear_password: bool) -> Result<(), Error> {
        s.host = s.host.trim().to_string();
        if s.security.is_empty() {
            s.security = "starttls".into();
        }
        if s.port == 0 {
            s.port = match s.security.as_str() {
                "tls" => 465,
                "none" => 25,
                _ => 587,
            };
        }
        if !s.host.is_empty() {
            check_smtp(&s)?;
        }
        self.inner
            .db
            .write(move |tx| -> Result<(), Error> {
                let put = |key: &str, value: &str| -> Result<(), Error> {
                    tx.execute(
                        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                        params![key, value],
                    )?;
                    Ok(())
                };
                put(HOST, &s.host)?;
                put(PORT, &s.port.to_string())?;
                put(SECURITY, &s.security)?;
                put(USER, &s.user)?;
                put(FROM, &s.from)?;
                if !s.password.expose().is_empty() || clear_password {
                    put(PASSWORD, s.password.expose())?;
                }
                Ok(())
            })
            .await
    }

    /// The server's name, for what is sent.
    async fn name(&self) -> String {
        let read = self.inner.db.read(|c| -> Result<Option<String>, Error> { setting(c, SERVER_NAME) }).await;
        read.ok()
            .flatten()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| DEFAULT_NAME.into())
    }

    /// The words for what is sent. Nobody asks for it, so they are in the language the server is set to, or English.
    async fn words(&self) -> Words {
        let read = self.inner.db.read(|c| -> Result<Option<String>, Error> { setting(c, UI_LANGUAGE) }).await;
        Words::of(chosen(&read.ok().flatten().unwrap_or_default(), ""))
    }

    /// Sends `note` through the channels that are on, or, with `test`, through both that are filled in. Says what went
    /// wrong, in words that hold no address with a token in it.
    pub async fn deliver(&self, c: &Channel, note: &Note, test: bool) -> Result<(), Error> {
        let note = &note.clone().said(&self.words().await);
        let mut errors = Vec::new();
        if (c.email_on || test)
            && !c.email_to.is_empty()
            && let Err(e) = self.email(&c.email_to, note).await
        {
            errors.push(format!("email: {e}"));
        }
        if (c.webhook_on || test)
            && !c.webhook_url.is_empty()
            && let Err(e) = self.webhook(c, note, test).await
        {
            errors.push(format!("webhook: {e}"));
        }
        if errors.is_empty() { Ok(()) } else { Err(Error::Delivery(errors.join("; "))) }
    }

    async fn webhook(&self, c: &Channel, note: &Note, test: bool) -> Result<(), Error> {
        webhook::check_url(&c.webhook_url)?;
        let payload = Payload {
            server: self.name().await,
            kind: note.kind,
            title: note.title.clone(),
            body: note.body.clone(),
            link: note.link.clone(),
            at: note.at,
            test,
        };
        let body = serde_json::to_vec(&payload).map_err(|e| Error::Delivery(e.to_string()))?;
        webhook::post(&c.webhook_url, c.webhook_secret.expose(), body, self.client()?).await
    }

    async fn email(&self, to: &str, note: &Note) -> Result<(), Error> {
        let cfg = self.smtp().await?;
        if check_smtp(&cfg).is_err() {
            return Err(Error::Delivery("set up the mail server first".into()));
        }
        let to = address::parse(to).ok_or_else(|| Error::bad("the email address isn't one"))?;
        let from = if cfg.from.is_empty() { &cfg.user } else { &cfg.from };
        let from =
            address::parse(from).ok_or_else(|| Error::bad("give a From address in the mail server's settings"))?;
        let name = self.name().await;
        let message = mail::compose(&name, &from, &to, note);
        mail::send(&cfg, &from.address, &to.address, &message, self.connector()?).await
    }
}
