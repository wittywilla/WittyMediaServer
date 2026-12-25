// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's screens: settings, backup, logs, health, updates, remote access and private connections, and
//! notifications.
//!
//! They replace the hand-built admin pages. Each is a WittyScreens page the server renders for an administrator, from
//! what the server's areas say (through [`Backend`], which answers the way the areas' own JSON routes do), so every app
//! draws them the same way. The pages' data sources and commands are declared here as the server's own
//! ([`declaration`], under `server`), and the commands themselves run in the server's HTTP layer, which calls the same
//! functions as the JSON routes.
//!
//! Page ids: `admin/settings` (an index of every screen), `admin/settings/<section>`, `admin/backup`, `admin/logs`,
//! `admin/health`, `admin/update`, `admin/after-update`, `admin/data`, `admin/tasks`, `admin/connect` and `admin/notifications`.
//!
//! The same crate makes the pages for everyone else, about themselves and the profiles they look after ([`PeoplePages`]
//! and [`People`]): `you/account`, `you/devices`, `you/playing`, `you/notifications`, `profiles/all` and `profiles/<id>`.

mod after_update;
mod agents;
mod backend;
mod backup;
mod connect;
mod data;
mod declare;
mod find;
mod health;
mod home_automation;
mod logs;
mod looking_after;
mod looks;
mod notifications;
mod parts;
mod people;
mod profiles;
mod settings;
mod tasks;
mod time_asked;
mod title;
mod title_asked;
mod update;
mod values;
mod you;

use std::sync::Arc;

use serde_json::json;
use witty_screens::{Item, Page, SourceError, SourceRequest, SourceResult};
use wms_screens::{Ask, BoxFuture, Error, Pages, Source};

pub use backend::{Backend, Fault, Read};
pub use declare::{BACKUP_SCREEN, BACKUP_UPLOAD, COMMANDS, Command, LOGO_UPLOAD, declaration, is_command};
pub use logs::{module_level, module_topic};
pub use looking_after::found_at;
pub use looks::{REQUIRED_KINDS, requirement};
pub use people::People;
pub use profiles::SWITCH;
pub use title_asked::asked_found_at;
pub use values::settings_form;

use parts::{document, form, heading, item, list, notice, password, sign_in_code, text, with_control};

/// The prefix of every page's id.
pub const PREFIX: &str = "admin/";

/// What a data source answers: the rows, and how soon the page should ask again.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    pub items: Vec<Item>,
    pub refresh_sec: i64,
}

impl From<Vec<Item>> for Listing {
    fn from(items: Vec<Item>) -> Self {
        Listing { items, refresh_sec: 0 }
    }
}

/// The administrator's screens.
pub struct Admin {
    backend: Arc<dyn Backend>,
}

impl Admin {
    /// The screens, over what the server's areas say.
    pub fn new(backend: Arc<dyn Backend>) -> Arc<Admin> {
        Arc::new(Admin { backend })
    }
}

/// The pages about the person asking (`you/`) or the profiles they look after (`profiles/`).
pub struct PeoplePages {
    backend: Arc<dyn Backend>,
    prefix: &'static str,
}

impl PeoplePages {
    /// The "you" pages.
    pub fn you(backend: Arc<dyn Backend>) -> Arc<PeoplePages> {
        Arc::new(PeoplePages { backend, prefix: "you/" })
    }

    /// The profiles pages.
    pub fn profiles(backend: Arc<dyn Backend>) -> Arc<PeoplePages> {
        Arc::new(PeoplePages { backend, prefix: "profiles/" })
    }
}

impl Pages for PeoplePages {
    fn prefix(&self) -> &str {
        self.prefix
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<Page>, Error>> {
        Box::pin(async move {
            let backend = self.backend.as_ref();
            Ok(match self.prefix {
                "you/" => you::page(backend, ask, id).await,
                _ => profiles::page(backend, ask, id).await,
            })
        })
    }
}

/// The page that says why an area has nothing to show: it isn't on this server, or it failed.
pub(crate) fn fault_page(id: &str, title: &str, icon: &str, fault: &Fault, missing: &str) -> Page {
    match fault {
        Fault::Unavailable(_) => parts::unavailable(id, title, icon, missing),
        Fault::LimitsUnread(words) | Fault::Failed(words) => document(
            id,
            title,
            icon,
            vec![
                notice("failed", "danger", "That didn't work", words),
                parts::button("again", "Try again", "refresh", json!({}), "", "primary"),
            ],
        ),
    }
}

/// A form that asks for the password again, shown only while this session has not been confirmed lately. What can't be
/// undone asks for it, and it stays good for ten minutes.
pub(crate) fn confirm_form(ask: &Ask, why: &str) -> Vec<witty_screens::Section> {
    if ask.viewer.confirmed().is_ok() {
        return Vec::new();
    }
    vec![
        heading("confirm-heading", "Confirm it's you"),
        text("confirm-why", "body", why),
        form(
            "confirm",
            "",
            "admin.confirm",
            "",
            "Confirm",
            vec![list("confirm-rows", "", "server.confirmFields", json!({}), "")],
        ),
    ]
}

/// The rows of the confirm form: the password, and the sign-in code when the account has one.
fn confirm_items(ask: &Ask) -> Vec<Item> {
    let mut rows =
        vec![with_control(item("password", "Your password", ""), password("password", false, "current-password"))];
    if ask.viewer.account.two_factor {
        rows.push(with_control(item("code", "Your sign-in code", "From your authenticator"), sign_in_code("code")));
    }
    rows
}

impl Pages for Admin {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<Page>, Error>> {
        Box::pin(async move {
            // Only administrators have these screens; for anyone else there are none.
            if !ask.viewer.is_admin() {
                return Ok(None);
            }
            let Some(rest) = id.strip_prefix(PREFIX) else { return Ok(None) };
            let backend = self.backend.as_ref();
            Ok(match rest {
                "agents" => agents::page(backend, ask, None).await,
                other if other.starts_with("agents/") => {
                    agents::page(backend, ask, Some(&other["agents/".len()..])).await
                }
                "backup" => Some(backup::page(backend, ask).await),
                "logs" => Some(logs::page(backend, ask).await),
                other if other.starts_with("logs/") => logs::follow(backend, ask, &other["logs/".len()..]).await,
                "health" => Some(health::page(backend, ask).await),
                "update" => Some(update::page(backend, ask).await),
                "after-update" => Some(after_update::page(backend, ask).await),
                "data" => Some(data::page(backend, ask).await),
                other if other.starts_with("title/") => title::page(backend, ask, &other["title/".len()..]).await,
                "tasks" => Some(tasks::page(backend, ask).await),
                "tasks/history" => Some(tasks::history(backend, ask, None).await),
                other if other.starts_with("tasks/history/") => {
                    Some(tasks::history(backend, ask, Some(&other["tasks/history/".len()..])).await)
                }
                "connect" => Some(connect::page(backend, ask).await),
                "looks" => Some(looks::all(backend, ask).await),
                "home-automation" => Some(home_automation::page(backend, ask).await),
                "notifications" => Some(notifications::page(backend, ask).await),
                other => settings::page(ask, other),
            })
        })
    }
}

impl Source for Admin {
    fn types(&self) -> &[&'static str] {
        &declare::SOURCE_TYPES
    }

    fn own_words(&self) -> bool {
        true
    }

    fn items<'a>(&'a self, ask: &'a Ask, req: SourceRequest) -> BoxFuture<'a, Result<SourceResult, SourceError>> {
        Box::pin(async move {
            // A source never answers for anyone but an administrator, whatever page asked.
            if !ask.viewer.is_admin() {
                return Err(SourceError::NotFound);
            }
            let kind = req.source.get("type").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
            let backend = self.backend.as_ref();
            let source = &req.source;
            let listing = match kind.as_str() {
                "server.confirmFields" => Ok(confirm_items(ask).into()),
                "server.settings" => settings::items(backend, ask, source).await,
                "server.settingsFound" => {
                    find::items(backend, ask, true, req.filter.get("search").map_or("", String::as_str)).await
                }
                "server.editFields" => title::items(backend, ask, source).await,
                k if k.starts_with("server.agent") => agents::items(backend, ask, k, source).await,
                k if k.starts_with("server.backup") => backup::items(backend, ask, k, source).await,
                k if k.starts_with("server.looks") => looks::items(backend, ask, k).await,
                k if k.starts_with("server.log") => logs::items(backend, ask, k, source).await,
                k if k.starts_with("server.health") => health::items(backend, ask, k, source).await,
                k if k.starts_with("server.tasks") => tasks::items(backend, ask, k, source).await,
                k if k.starts_with("server.data") => data::items(backend, ask, k).await,
                k if k.starts_with("server.update") => update::items(backend, ask, k, source).await,
                k if k.starts_with("server.remote") || k.starts_with("server.p2p") => {
                    connect::items(backend, ask, k, source).await
                }
                "server.homeAutomation" => home_automation::items(backend, ask).await,
                k if k.starts_with("server.notify") => notifications::items(backend, ask, k, source).await,
                _ => return Err(SourceError::NotFound),
            };
            match listing {
                Ok(l) => {
                    let total = l.items.len();
                    let items: Vec<Item> = l.items.into_iter().skip(req.offset).take(req.limit.max(1)).collect();
                    let more = req.offset + items.len() < total;
                    Ok(SourceResult { items, more, total, refresh_sec: l.refresh_sec, ..SourceResult::default() })
                }
                Err(fault) => Err(SourceError::Failed(fault.words().to_owned())),
            }
        })
    }
}
