// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Each profile's notifications, and an administrator's channels for them.

use http::StatusCode;
use witty_client_api::{Secret, types::*};
use wms_api::{Outcome, Problem, server::NotificationsApi};
use wms_notify as notify;
use wms_words::{Words, isolate};

use super::*;
use crate::{App, Caller};

fn service(app: &App) -> Result<&notify::Service, Problem> {
    app.notify.as_ref().ok_or_else(|| unavailable("Notifications aren't available on this server."))
}

/// An error from the rules, as the contract says it.
fn fail(error: notify::Error) -> Problem {
    let words = error.to_string();
    match error {
        notify::Error::BadChannel(_) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words)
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
        notify::Kind::Episodes => NotificationKind::Episodes,
        notify::Kind::Recordings => NotificationKind::Recordings,
        notify::Kind::Scans => NotificationKind::Scans,
        notify::Kind::Modules => NotificationKind::Modules,
        notify::Kind::Server => NotificationKind::Server,
        notify::Kind::Messages => NotificationKind::Messages,
    }
}

fn kind_of(k: NotificationKind) -> Result<notify::Kind, Problem> {
    Ok(match k {
        NotificationKind::Episodes => notify::Kind::Episodes,
        NotificationKind::Recordings => notify::Kind::Recordings,
        NotificationKind::Scans => notify::Kind::Scans,
        NotificationKind::Modules => notify::Kind::Modules,
        NotificationKind::Server => notify::Kind::Server,
        NotificationKind::Messages => notify::Kind::Messages,
        // The contract's checks have refused it already.
        NotificationKind::Unknown => {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That isn't a kind of notification"));
        }
    })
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

fn note(n: notify::Note) -> Notification {
    Notification {
        id: n.id.to_string(),
        kind: kind(n.kind),
        title: n.title,
        body: Some(n.body).filter(|b| !b.is_empty()),
        link: Some(n.link).filter(|l| !l.is_empty()),
        created_at: when(n.at),
        read: n.read,
    }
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
        let said = |n: notify::Note| if let Some(words) = &words { n.said(words) } else { n };
        Ok(NotificationList {
            notifications: notes.into_iter().map(|n| note(said(n))).collect(),
            unread: counted.unread,
            latest: counted.latest,
        })
    }

    /// A page of someone's notifications. One about a show their limits have come to hide since is forgotten, not shown:
    /// its words name the show.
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
            for note in notes.iter().filter(|n| n.kind == notify::Kind::Episodes) {
                // One that doesn't say which show it is about can't be checked, so it isn't shown either.
                let show = note.link.strip_prefix("/show/").and_then(|id| id.parse().ok());
                let seen = match show {
                    Some(show) => self.library.may_open(viewer, show).await.map_err(library_problem)?,
                    None => false,
                };
                if !seen {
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

    async fn get_notification_choices(&self, ctx: Caller) -> Outcome<NotificationChoices> {
        let viewer = ctx.viewer()?;
        let choices = service(self)?.notes().choices(viewer.account.id, viewer.is_admin()).await.map_err(fail)?;
        Ok(NotificationChoices { choices: choices.into_iter().map(choice).collect() }.into())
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
        service.notes().set_choices(uid, &list).await.map_err(fail)?;
        let choices = service.notes().choices(uid, viewer.is_admin()).await.map_err(fail)?;
        Ok(NotificationChoices { choices: choices.into_iter().map(choice).collect() }.into())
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
