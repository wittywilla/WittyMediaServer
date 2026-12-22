// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Notifications: where the server sends what an administrator ought to know, and what has been sent.

use serde_json::json;
use witty_client_api::types::{Notification, NotificationChannels, NotificationChoices, NotificationList};
use witty_screens::{Item, Page, Props};
use wms_screens::Ask;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-notifications";
const TITLE: &str = "Notifications";

/// The kinds of notification, in the words the contract writes them, and what each is about.
const KINDS: [(&str, &str, &str); 6] = [
    ("episodes", "New episodes", "When a show you follow has a new episode"),
    ("recordings", "Recordings", "When a recording finishes or fails"),
    ("scans", "Library scans", "When a scan finishes or finds a problem"),
    ("modules", "Modules", "When a module has an update or stops working"),
    (
        "server",
        "The server",
        "Updates, backups, drives that are filling up and other things only an administrator needs",
    ),
    ("messages", "Messages from modules", "When a module has something to tell you"),
];

/// How mail is secured with the mail server.
const SECURITY: [(&str, &str); 3] =
    [("starttls", "Starts as plain, then secures (usual)"), ("tls", "Secure from the start"), ("none", "Not secured")];

/// The notifications page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let list: NotificationList = match get(backend, &ask.viewer, Read::Notifications).await {
        Ok(v) => v,
        Err(fault) => return fault_page(ID, TITLE, "info", &fault, "Notifications aren't available on this server."),
    };
    let mut s = vec![text(
        "about",
        "body",
        "Notifications are kept for each person. An administrator can also have what happens to the server sent by email or to a web address.",
    )];
    s.push(heading("channels-heading", "Where they go"));
    s.push(form(
        "channels",
        "",
        "admin.notifications.saveChannels",
        "",
        "Save",
        vec![list_of("channels-rows", "server.notifyChannels", "")],
    ));
    s.push(button("test", "Send a test notification", "admin.notifications.test", json!({}), "", "secondary"));
    s.push(heading("choices-heading", "What you want to hear about"));
    s.push(form(
        "choices",
        "",
        "admin.notifications.saveChoices",
        "",
        "Save",
        vec![list_of("choices-rows", "server.notifyChoices", "")],
    ));
    s.push(heading("recent-heading", &format!("Yours ({} unread)", list.unread)));
    s.push(list_of("recent", "server.notifyRecent", "You have no notifications."));
    if !list.notifications.is_empty() {
        s.push(row(
            "recent-tools",
            vec![
                button("read", "Mark them all read", "admin.notifications.read", json!({}), "", "secondary"),
                button(
                    "clear",
                    "Clear them",
                    "admin.notifications.clear",
                    json!({}),
                    "Clear every notification of yours?",
                    "secondary",
                ),
            ],
        ));
    }
    document(ID, TITLE, "info", s)
}

/// What a notification says under its title, and when.
pub(crate) fn note_line(n: &Notification) -> String {
    let when = when(&n.created_at);
    n.body.as_deref().filter(|b| !b.is_empty()).map_or_else(|| when.clone(), |b| format!("{b} · {when}"))
}

/// A list of one of this page's sources.
fn list_of(id: &str, kind: &str, empty: &str) -> witty_screens::Section {
    list(id, "", kind, json!({}), empty)
}

/// The rows of one of the notifications page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, _source: &Props) -> Result<Listing, Fault> {
    let v = &ask.viewer;
    Ok(match kind {
        "server.notifyChannels" => {
            let c: NotificationChannels = get(backend, v, Read::NotificationChannels).await?;
            let (m, ch) = (&c.smtp, &c.channel);
            vec![
                with_control(
                    item("emailOn", "Send them by email", "Needs a mail server below"),
                    switch("emailOn", ch.email_on),
                ),
                with_control(
                    item("emailTo", "Send them to", "The address that gets the email"),
                    field("emailTo", &ch.email_to, "text", "you@example.com"),
                ),
                with_control(
                    item("host", "Mail server", "Its name, such as smtp.example.com"),
                    field("host", &m.host, "text", "smtp.example.com"),
                ),
                with_control(
                    item("port", "Mail server port", "Usually 587, or 465 when secure from the start"),
                    number("port", i64::from(m.port), 1, 65535, ""),
                ),
                with_control(
                    item("security", "How it is secured", ""),
                    select("security", &word(&m.security), &SECURITY),
                ),
                with_control(item("user", "Mail user name", ""), field("user", &m.user, "text", "")),
                with_control(
                    item("from", "Send as", "The address the email comes from"),
                    field("from", &m.from, "text", "server@example.com"),
                ),
                with_control(
                    item(
                        "password",
                        "Mail password",
                        if m.password_set {
                            "A password is set. Type a new one to change it."
                        } else {
                            "No password is set."
                        },
                    ),
                    password("password", m.password_set, ""),
                ),
                with_control(item("clearPassword", "Forget the mail password", ""), switch("clearPassword", false)),
                with_control(
                    item("webhookOn", "Send them to a web address", "Each one is sent as a signed message"),
                    switch("webhookOn", ch.webhook_on),
                ),
                with_control(
                    item("webhookUrl", "Web address", ""),
                    field("webhookUrl", &ch.webhook_url, "url", "https://example.com/hook"),
                ),
                with_control(
                    item(
                        "webhookSecret",
                        "Signing secret",
                        if ch.secret_set {
                            "A secret is set. Type a new one to change it."
                        } else {
                            "No secret is set."
                        },
                    ),
                    password("webhookSecret", ch.secret_set, ""),
                ),
                with_control(item("clearSecret", "Forget the signing secret", ""), switch("clearSecret", false)),
            ]
            .into()
        }
        "server.notifyChoices" => {
            let c: NotificationChoices = get(backend, v, Read::NotificationChoices).await?;
            KINDS
                .iter()
                .filter_map(|(id, title, about)| {
                    // A kind the server doesn't offer this person is left out.
                    let choice = c.choices.iter().find(|c| word(&c.kind) == *id)?;
                    Some(with_control(item(id, title, about), switch(id, choice.on)))
                })
                .collect::<Vec<_>>()
                .into()
        }
        "server.notifyRecent" => {
            let l: NotificationList = get(backend, v, Read::Notifications).await?;
            l.notifications
                .iter()
                .map(|n| {
                    let mut it = item(&n.id, &n.title, &note_line(n));
                    it.trailing = if n.read { String::new() } else { "New".into() };
                    with_actions(
                        it,
                        vec![("remove", "Remove", command("admin.notifications.remove", json!({"id": n.id}), ""))],
                    )
                })
                .collect::<Vec<Item>>()
                .into()
        }
        _ => Vec::<Item>::new().into(),
    })
}
