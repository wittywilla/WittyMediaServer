// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's screens' side of the server: what they read, and the commands their buttons and forms send.
//!
//! Nothing is decided here. A read asks the same handler the JSON route has, and a command turns the form's values into
//! the body the JSON route takes, checks it the way the router would, and calls the same handler. So a screen and the
//! API can never disagree about what is allowed.
//!
//! A command answers WittyScreens' Answer. What someone typed that can't be kept comes back as the Answer's errors, by
//! the name of the control it is about, and the form stays open; anything else that fails is a Problem.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use http::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use witty_client_api::Validate;
use witty_client_api::types::*;
use witty_screens::{Action, Answer};
use wms_admin_screens::{Admin, Backend, Fault, People, PeoplePages, Read};
use wms_api::server::{
    AccountsApi, AfterUpdateApi, BackupApi, CollectionsApi, DataLocationApi, HomeAutomationApi, ItemsApi, LibrariesApi,
    LogsApi, LooksApi, MeApi, MetaApi, ModuleBoxApi, NotificationsApi, P2pApi, ProvidersApi, RemoteApi, ServerApi,
    SettingsApi, StoreApi, SystemApi, TasksApi, UpdateApi, UpdateChannelApi,
};
use wms_api::{Outcome, Problem};
use wms_core::{Origin, Viewer};
use wms_screens::BoxFuture;
use wms_words::isolate;

use super::{library_problem, number, problem};
use crate::{App, Caller};

/// What a command answers when it worked and the page should be read again.
pub(super) fn done(message: &str) -> Answer {
    Answer::refresh().with_message(message, "success")
}

/// What a command answers to say something and leave the page as it is.
pub(super) fn said(message: &str) -> Answer {
    Answer::message(message, "info")
}

/// The page again, with a note in `tone`.
pub(super) fn noted(message: impl Into<String>, tone: &str) -> Answer {
    Answer::refresh().with_message(message, tone)
}

/// What a typed password that is wrong is about: the password control, so the form shows it there.
fn on_password(p: Problem) -> Problem {
    if p.code() == "wrong_password" { p.field("/password") } else { p }
}

/// The Answer for what someone typed that can't be kept: each wrong field's words, by the control it came from. Any
/// other failure stays a Problem.
pub(super) fn answer_or_problem(op: &str, p: Problem) -> Result<Answer, Problem> {
    let typed = (400..500).contains(&p.status()) && !p.errors().is_empty();
    if !typed {
        return Err(p);
    }
    let errors: Vec<(String, String)> =
        p.errors().iter().map(|e| (control_of(op, &e.field), e.detail.clone())).collect();
    Ok(Answer::errors(errors))
}

/// The form control a field of a body came from: the body's own name for it, unless the form calls it something else.
fn control_of(op: &str, pointer: &str) -> String {
    let name = pointer.rsplit('/').find(|p| !p.is_empty() && p.parse::<usize>().is_err()).unwrap_or_default();
    let renamed = match (op, name) {
        (_, "kind") if pointer.starts_with("/nameMark") => "markKind",
        (_, "text") if pointer.starts_with("/nameMark") => "markText",
        ("admin.p2p.invite", "userId") => "user",
        ("admin.p2p.invite", "twoFactorCode") => "code",
        ("admin.p2p.join", "code") => "joinCode",
        ("you.password" | "profiles.password", "password") => "new",
        ("you.away.invite", "userId") => "user",
        ("you.away.invite", "twoFactorCode") => "code",
        ("admin.agents.save", "kinds") => "kind-movies",
        (_, "picture") => "shape",
        _ => name,
    };
    renamed.to_owned()
}

/// A form's values, read leniently: a switch may arrive as a flag, a number as text.
pub(super) struct Form<'a>(pub(super) &'a Map<String, Value>);

impl Form<'_> {
    /// Text, when the form has the control. A number is read as its digits.
    pub(super) fn text(&self, key: &str) -> Option<String> {
        match self.0.get(key)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }

    /// Text that was typed in, when there is some.
    pub(super) fn typed(&self, key: &str) -> Option<String> {
        self.text(key).filter(|s| !s.trim().is_empty())
    }

    /// A switch, when the form has it.
    pub(super) fn flag(&self, key: &str) -> Option<bool> {
        match self.0.get(key)? {
            Value::Bool(b) => Some(*b),
            Value::String(s) => Some(matches!(s.as_str(), "true" | "on" | "yes" | "1")),
            _ => None,
        }
    }

    /// A whole number, when the form has one.
    pub(super) fn int(&self, key: &str) -> Option<i64> {
        match self.0.get(key)? {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    /// The ids of the controls named `<prefix><id>` that are on.
    pub(super) fn chosen(&self, prefix: &str) -> Vec<String> {
        self.0
            .keys()
            .filter_map(|k| k.strip_prefix(prefix).map(|id| (k, id)))
            .filter(|(k, _)| self.flag(k).unwrap_or(false))
            .map(|(_, id)| id.to_owned())
            .collect()
    }
}

/// A body for the JSON route's handler, read from what a form sent and checked the way the router checks it.
pub(super) fn body<T: DeserializeOwned + Validate>(value: Value) -> Result<T, Problem> {
    let read: T = serde_json::from_value(value).map_err(|e| {
        Problem::new(StatusCode::BAD_REQUEST, "unreadable", "The request couldn't be read").detail(e.to_string())
    })?;
    read.validate("")?;
    Ok(read)
}

/// Puts a value in a body, when there is one.
pub(super) fn put(map: &mut Map<String, Value>, key: &str, value: Option<impl Into<Value>>) {
    if let Some(v) = value {
        map.insert(key.into(), v.into());
    }
}

/// The text of an id a command was given: in its `params`, or else the item that was pressed.
pub(super) fn id_of(form: &Form<'_>, request: &CommandRequest, key: &str) -> Result<String, Problem> {
    form.typed(key).or_else(|| request.item.clone()).ok_or_else(|| {
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
            .detail(format!("`{key}` is needed."))
    })
}

impl App {
    /// A caller for the screens' own reads: this server asking for an administrator who is already known.
    fn inside(viewer: &Viewer) -> Caller {
        Caller {
            viewer: Some(viewer.clone()),
            origin: Origin {
                address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                here: true,
                home: true,
                secure: false,
                proxied: false,
            },
            home_host: None,
            device_key: None,
            token: None,
            page: None,
            last_event: None,
            if_none_match: None,
            setup_code: None,
            range: None,
            agent: None,
            languages: None,
            secure: false,
            site: None,
            road: crate::gate::Road::default(),
            person_clock: wms_screens::PersonClock::default(),
        }
    }

    /// The server's own screens, over its areas, beside the library's: the administrator's, and the pages about each
    /// person and the profiles they look after. Call it once the areas are added.
    pub fn server_screens(self) -> App {
        self.server_screens_and(Vec::new())
    }

    /// The server's own screens and `more` pages beside them, such as a module's until modules draw their own.
    pub fn server_screens_and(self, more: Vec<Arc<dyn wms_screens::Pages>>) -> App {
        let backend: Arc<dyn Backend> = Arc::new(self.clone());
        let admin = Admin::new(backend.clone());
        let people = People::new(backend.clone());
        let mut builder = self
            .page_screens()
            .pages(admin.clone())
            .pages(PeoplePages::you(backend.clone()))
            .pages(PeoplePages::profiles(backend));
        for pages in more {
            builder = builder.pages(pages);
        }
        let screens = builder.source(admin).source(people).declare(wms_admin_screens::declaration()).build();
        self.screens(screens)
    }

    /// One answer for the screens, as the JSON route would give it.
    async fn read_for(&self, viewer: &Viewer, what: Read) -> Result<Value, Problem> {
        fn value<T: serde::Serialize>(v: Outcome<T>) -> Result<Value, Problem> {
            serde_json::to_value(v?.into_value()).map_err(|e| Problem::internal(&e))
        }
        let c = App::inside(viewer);
        match what {
            Read::Settings => value(self.get_settings(c).await),
            Read::Backup => value(self.get_backup(c).await),
            Read::LogSettings => value(self.get_log_settings(c).await),
            Read::LogLines { level, session, kind, limit } => {
                let level = Some(level);
                let query = SearchLogEntriesQuery { level, session, kind, limit: Some(limit), ..Default::default() };
                value(self.search_log_entries(c, query).await)
            }
            Read::Crashes => value(self.list_crashes(c).await),
            Read::LogBundle { days, sanitize } => {
                let query = PreviewLogBundleQuery { days: Some(days), sanitize: Some(sanitize) };
                value(self.preview_log_bundle(c, query).await)
            }
            Read::LogSummary => value(self.get_log_summary(c).await),
            Read::System => value(self.get_system(c).await),
            Read::MetricsNow => value(self.get_metrics_now(c, GetMetricsNowQuery::default()).await),
            Read::Title(id) => serde_json::to_value(self.editor(id).await?).map_err(|e| Problem::internal(&e)),
            Read::Update => value(self.get_update(c).await),
            Read::AfterUpdate => value(self.get_after_update(c).await),
            Read::DataLocation => value(self.get_data_location(c).await),
            Read::Tasks => value(self.list_tasks(c).await),
            Read::TaskHistory(before) => {
                let query = ListTaskHistoryQuery { before, ..ListTaskHistoryQuery::default() };
                value(self.list_task_history(c, query).await)
            }
            Read::ModuleJobs => value(self.list_module_jobs(c).await),
            Read::ModuleBox => value(self.get_module_box(c).await),
            Read::Remote => value(self.get_remote(c).await),
            Read::Security => value(self.get_security(c).await),
            Read::P2pSettings => value(self.get_p2p_settings(c).await),
            Read::P2pDevices => value(self.list_p2p_devices(c, ListP2pDevicesQuery::default()).await),
            Read::P2pStatus => value(self.get_p2p_status(c).await),
            Read::P2pAttempts => value(self.list_p2p_attempts(c, ListP2pAttemptsQuery::default()).await),
            Read::NotificationChannels => value(self.get_notification_channels(c).await),
            Read::HomeAutomation => value(self.get_home_automation(c).await),
            Read::NotificationChoices => value(self.get_notification_choices(c).await),
            Read::Notifications => {
                // Unsaid: the page is said as a whole, in the language it was asked for in.
                let list = self.notifications(&c, ListNotificationsQuery::default(), None).await?;
                serde_json::to_value(list).map_err(|e| Problem::internal(&e))
            }
            Read::Accounts => value(self.list_accounts(c).await),
            Read::Me => value(self.get_me(c).await),
            Read::Preferences => value(self.get_my_preferences(c).await),
            Read::Sessions => value(self.list_sessions(c).await),
            Read::TwoFactor => value(self.get_two_factor(c).await),
            Read::Limits(id) => value(self.get_limits(c, id).await),
            Read::ContentFilters(id) => value(self.get_content_filters(c, id).await),
            Read::ModuleSwitches(id) => value(self.get_module_switches(c, id).await),
            Read::NewModuleSwitches => value(self.list_new_module_switches(c).await),
            Read::ScreenTime(id) => value(self.get_screen_time(c, id).await),
            Read::TitlesAsked(id) => value(self.get_title_requests(c, id).await),
            Read::MyTitlesAsked => value(self.get_my_title_requests(c).await),
            Read::TimeAsked(id) => value(self.get_time_request(c, id).await),
            Read::HiddenByRating(id) => {
                if !viewer.is_admin() {
                    return Err(problem(wms_core::Error::NotAllowed("Only an administrator may see this.")));
                }
                let account = self.core.viewer_for(number(&id)?).await.map_err(problem)?;
                let limits = account.ok_or_else(|| problem(wms_core::Error::NotFound))?.limits;
                Ok(json!(self.library.hidden_for_unknown_rating(&limits).await.map_err(library_problem)?))
            }
            Read::Activity(id) => value(self.get_activity(c, id, GetActivityQuery::default()).await),
            Read::Genres => {
                // As titles write them: a limit matches that, and not a category's name.
                let found = self.library.genres(viewer, None).await.map_err(library_problem)?;
                Ok(json!(found.into_iter().map(|g| g.name).collect::<Vec<_>>()))
            }
            Read::Collections => value(self.list_collections(c).await),
            Read::Titles(ids) => {
                let mut found = Vec::with_capacity(ids.len());
                for id in ids {
                    // One that is gone, or that this person may not see, is left out.
                    if let Ok(title) = self.get_item(c.clone(), id).await {
                        found.push(title.into_value());
                    }
                }
                Ok(json!(found))
            }
            Read::Find(q) => {
                let query = SearchItemsQuery {
                    q,
                    library: None,
                    kind: None,
                    module: None,
                    module_kind: None,
                    limit: Some(50),
                    cursor: None,
                };
                value(self.search_items(c, query).await)
            }
            Read::Libraries => value(self.list_libraries(c).await),
            Read::P2pInfo => value(self.get_p2p(c, GetP2pQuery::default()).await),
            Read::Agents => value(self.list_metadata_agents(c).await),
            Read::Legal => {
                let mut page = serde_json::to_value(wms_diag::legal::full()).map_err(|e| Problem::internal(&e))?;
                page["note"] = json!(super::about::in_english(&c.words(&self.core)));
                Ok(page)
            }
            Read::OwnerNotice => Ok(json!(self.owner_notice().await?)),
            Read::Notices => serde_json::to_value(wms_diag::legal::short()).map_err(|e| Problem::internal(&e)),
            Read::Looks => value(self.list_looks(c).await),
            Read::LookPolicy => {
                let policy = self.screens.look_policy().await.map_err(super::screens::screen_problem)?;
                serde_json::to_value(policy).map_err(|e| Problem::internal(&e))
            }
            Read::Themes => value(self.list_themes(c).await),
            Read::MyColours => {
                value(self.get_colours(c, GetColoursQuery { r#for: PersonalFor::Me, module: None }).await)
            }
        }
    }

    /// Runs one of the admin screens' commands, answering WittyScreens' Answer. The caller is checked again here,
    /// whatever page offered it.
    pub(crate) async fn admin_command(
        &self,
        caller: &Caller,
        op: &str,
        request: &CommandRequest,
        upload: Option<&crate::uploads::Taken>,
    ) -> Result<Value, Problem> {
        if !caller.viewer()?.is_admin() {
            return Err(Problem::forbidden());
        }
        let answer = match self.run_admin(caller, op, request, upload).await {
            Ok(answer) => answer,
            Err(p) => answer_or_problem(op, p)?,
        };
        serde_json::to_value(answer).map_err(|e| Problem::internal(&e))
    }

    async fn run_admin(
        &self,
        caller: &Caller,
        op: &str,
        request: &CommandRequest,
        upload: Option<&crate::uploads::Taken>,
    ) -> Result<Answer, Problem> {
        let empty = Map::new();
        let form = Form(request.params.as_ref().unwrap_or(&empty));
        let c = caller.clone();
        match op {
            "admin.confirm" => {
                let password = form.text("password").unwrap_or_default();
                let confirmation: Confirmation = body(json!({"password": password, "code": form.typed("code")}))?;
                self.confirm_me(c, confirmation).await.map_err(on_password)?;
                Ok(done("Thank you. You can go ahead."))
            }
            "settings.save" => {
                let change = self.settings_change(&form, request.item.as_deref().unwrap_or_default())?;
                self.change_settings(c, change).await?;
                Ok(done("Saved."))
            }
            "admin.title.save" => {
                let id = request.item.clone().unwrap_or_default();
                let number: i64 = id.parse().map_err(|_| Problem::not_found())?;
                let info = self.library.title_info(number).await.map_err(library_problem)?;
                let target = if info.kind == "show" { "show" } else { "item" };
                // Only what differs from what is kept becomes the administrator's and is locked.
                let fields: Vec<Value> =
                    form.0.keys().filter_map(|name| Some(json!({"name": name, "value": form.text(name)?}))).collect();
                self.edit_title(c, target.to_owned(), id, body(json!({"fields": fields}))?).await?;
                Ok(done("Saved."))
            }
            "admin.legal.save" => {
                let change: SettingsChange = body(json!({
                    "ownerNotice": form.text("ownerNotice").unwrap_or_default(),
                    "ownerContact": form.text("ownerContact").unwrap_or_default(),
                }))?;
                self.change_settings(c, change).await?;
                Ok(done("Saved. It is at the top of the Legal page for everyone."))
            }
            "admin.settings.clearPin" => {
                let change: SettingsChange = body(json!({"parentsPin": ""}))?;
                self.change_settings(c, change).await?;
                Ok(done("The parents' PIN was taken away."))
            }
            "admin.settings.clearSecret" => {
                let key = form.text("key").unwrap_or_default();
                if !wms_settings::find(&key).is_some_and(wms_settings::Def::is_secret) {
                    return Err(Problem::not_found().detail("There's no such key."));
                }
                self.change_settings(c, body(json!({"values": {key: ""}}))?).await?;
                Ok(done("It was taken away."))
            }
            "admin.logo.set" => {
                let sent =
                    upload.ok_or_else(|| Problem::new(StatusCode::BAD_REQUEST, "invalid", "Choose a picture first"))?;
                if sent.size > crate::brand::MAX_MB << 20 {
                    return Err(crate::uploads::too_large(crate::brand::MAX_MB));
                }
                let bytes = tokio::fs::read(sent.path()).await.map_err(|e| Problem::internal(&e))?;
                self.set_brand_picture(bytes).await?;
                Ok(done("The picture is beside the server's name now."))
            }
            "admin.logo.remove" => {
                self.remove_brand_picture().await?;
                Ok(done("The picture was taken away."))
            }
            op if op.starts_with("admin.look.") => self.look_command(c, op, request, &form, upload).await,
            op if op.starts_with("admin.agents.") => self.agents_command(op, request, &form).await,
            "admin.legal.read" => {
                // Only the wording that was on the page counts as read.
                let shown = request.params.as_ref().and_then(|p| p.get("version")).and_then(Value::as_u64);
                if shown != Some(wms_diag::legal::short().ack_version.into()) {
                    return Ok(noted("These words have changed since. Please read them again.", "info"));
                }
                wms_api::server::AboutApi::acknowledge_legal_notice(self, c).await?;
                Ok(done("Thank you, that's noted."))
            }
            "admin.restart" => {
                self.restart_server(c).await?;
                Ok(done("The server is restarting. It is back in a minute."))
            }
            op if op.starts_with("admin.backup.") => self.backup_command(c, op, request, &form, upload).await,
            op if op.starts_with("admin.logs.") => self.logs_command(c, op, request, &form).await,
            op if op.starts_with("admin.update.") => {
                match op {
                    "admin.update.check" => self.check_for_update(c).await?,
                    "admin.update.channel" => {
                        // Left empty, it's the running version's own.
                        let channel = form.typed("channel").map(Value::from).unwrap_or_default();
                        self.set_update_channel(c, body(json!({"channel": channel}))?).await?
                    }
                    "admin.update.apply" => self.apply_update(c).await?,
                    "admin.update.installer" => self.fetch_update_installer(c).await?,
                    _ => return Err(Problem::not_found().detail("There's no such command.")),
                };
                Ok(done("Done."))
            }
            op if op.starts_with("admin.afterUpdate.") => {
                let module = form.text("module").unwrap_or_default();
                Ok(match op {
                    "admin.afterUpdate.check" => {
                        self.check_stores(c).await?;
                        done("The stores were asked again.")
                    }
                    "admin.afterUpdate.update" => {
                        let newest = StoreInstall {
                            store: None,
                            version: None,
                            channel: None,
                            accept: None,
                            with_needed: Some(true),
                        };
                        self.install_from_store(c, module, newest).await?;
                        noted("It's being updated. This page changes when it's done.", "info")
                    }
                    "admin.afterUpdate.keepOff" => {
                        self.keep_module_off(c, module).await?;
                        done("It stays off for now.")
                    }
                    "admin.afterUpdate.remove" => {
                        let waiting = self.remove_unfit_module(c, module).await?.into_value().waiting;
                        match waiting.as_slice() {
                            [] => done("It was removed. What it saved is kept."),
                            some => done(&format!(
                                "It was removed. These libraries wait for it to come back: {}.",
                                isolate(&some.join(", "))
                            )),
                        }
                    }
                    _ => return Err(Problem::not_found().detail("There's no such command.")),
                })
            }
            "admin.data.move" => {
                let choice = form.text("choice").unwrap_or_else(|| "custom".into());
                let moved = self.move_data(c, body(json!({"choice": choice, "path": form.typed("path")}))?).await?;
                Ok(match moved.into_value().restarting {
                    true => {
                        noted("The server is restarting to move the data. This page comes back when it's done.", "info")
                    }
                    false => done("The data stays where it is."),
                })
            }
            "admin.data.cancel" => {
                self.cancel_data_move(c).await?;
                Ok(done("The move was taken back."))
            }
            "admin.data.deleteOld" => {
                self.delete_old_data(c).await?;
                Ok(done("The old copy was deleted."))
            }
            "admin.tasks.cancel" => {
                self.cancel_task(c, id_of(&form, request, "id")?).await?;
                Ok(done("It stops at the next safe place."))
            }
            "admin.tasks.pause" => {
                self.pause_task(c, id_of(&form, request, "id")?).await?;
                Ok(done("Paused."))
            }
            "admin.tasks.resume" => {
                self.resume_task(c, id_of(&form, request, "id")?).await?;
                Ok(done("It goes on."))
            }
            "admin.tasks.retry" => {
                self.retry_task(c, id_of(&form, request, "id")?).await?;
                Ok(done("Started again."))
            }
            "admin.tasks.forget" => {
                self.forget_task(c, id_of(&form, request, "id")?).await?;
                Ok(done("Forgotten."))
            }
            "admin.tasks.clear" => {
                self.clear_task_history(c).await?;
                Ok(done("The history is empty."))
            }
            "admin.tasks.housekeeping" => {
                self.start_task(c, TaskStart { job: Job::Housekeeping }).await?;
                Ok(done("Started."))
            }
            "admin.tasks.start" => {
                let which = |key| form.text(key).unwrap_or_default();
                self.start_module_job(c, which("module"), which("job")).await?;
                Ok(done("Started."))
            }
            op if op.starts_with("admin.remote.") => self.remote_command(c, op, &form).await,
            op if op.starts_with("admin.p2p.") => self.p2p_command(c, op, request, &form).await,
            "admin.home.save" => {
                let mut save = Map::new();
                save.insert("on".into(), form.flag("on").unwrap_or(false).into());
                save.insert("url".into(), form.text("url").unwrap_or_default().trim().into());
                put(&mut save, "secret", form.typed("secret"));
                put(&mut save, "music", form.flag("music"));
                self.save_home_automation(c, body(Value::Object(save))?).await?;
                Ok(done("Saved."))
            }
            "admin.home.test" => {
                self.test_home_automation(c).await?;
                Ok(done("Your hub took the call."))
            }
            "admin.home.forget" => {
                self.forget_home_automation(c).await?;
                Ok(done("Forgotten."))
            }
            op if op.starts_with("admin.notifications.") => self.notifications_command(c, op, request, &form).await,
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }

    /// The change the settings form for `section` asks for.
    fn settings_change(&self, form: &Form<'_>, section: &str) -> Result<SettingsChange, Problem> {
        let mut m = Map::new();
        match section {
            "general" => {
                put(&mut m, "serverName", form.typed("serverName"));
                put(&mut m, "nameColouring", form.typed("nameColouring"));
                if let Some(kind) = form.typed("markKind") {
                    m.insert(
                        "nameMark".into(),
                        json!({"kind": kind, "text": form.text("markText").unwrap_or_default()}),
                    );
                }
                put(&mut m, "ratingCountry", form.typed("ratingCountry"));
                put(&mut m, "updateCheck", form.flag("updateCheck"));
                put(&mut m, "lanDiscovery", form.flag("lanDiscovery"));
                // Nothing chosen is a choice too: each device's own language.
                put(&mut m, "uiLanguage", form.text("uiLanguage"));
            }
            "people" => {
                put(&mut m, "signInScreen", form.typed("signInScreen"));
                put(&mut m, "profilesAway", form.flag("profilesAway"));
                put(&mut m, "adultsManageKids", form.flag("adultsManageKids"));
                put(&mut m, "pairingPin", form.flag("pairingPin"));
                put(&mut m, "parentsPin", form.typed("parentsPin"));
            }
            "playback" => {
                put(&mut m, "hwEncoders", form.typed("hwEncoders"));
                put(&mut m, "remoteStreaming", form.typed("remoteStreaming"));
                put(&mut m, "remoteControl", form.flag("remoteControl"));
                put(&mut m, "syncplayCreate", form.typed("syncplayCreate"));
            }
            "updates" => put(&mut m, "updateCheck", form.flag("updateCheck")),
            other => {
                let values = wms_admin_screens::settings_form(other, form.0)
                    .ok_or_else(|| Problem::not_found().detail("There's no such section of the settings."))?;
                m.insert("values".into(), Value::Object(values));
            }
        }
        body(Value::Object(m))
    }

    async fn backup_command(
        &self,
        c: Caller,
        op: &str,
        request: &CommandRequest,
        form: &Form<'_>,
        upload: Option<&crate::uploads::Taken>,
    ) -> Result<Answer, Problem> {
        match op {
            "admin.backup.run" => {
                let create: BackupCreate =
                    body(json!({"parts": form.chosen("part-"), "password": form.typed("password")}))?;
                self.create_backup(c, create).await?;
                Ok(done("The backup has started."))
            }
            "admin.backup.cancel" => {
                self.cancel_backup(c).await?;
                Ok(done("Stopped."))
            }
            "admin.backup.delete" => {
                self.delete_backup(c, id_of(form, request, "name")?).await?;
                Ok(done("The backup was deleted."))
            }
            "admin.backup.download" => {
                let name = id_of(form, request, "name")?;
                let link = self.link_backup(c, name.clone()).await?.into_value();
                let save =
                    Action { kind: "download".into(), url: link.url, ..Action::default() }.with("filename", name);
                Ok(Answer::go(save).with_message("The backup is downloading.", "info"))
            }
            "admin.backup.folder" => {
                let folder: BackupFolder = body(json!({"folder": form.text("folder").unwrap_or_default()}))?;
                self.set_backup_folder(c, folder).await?;
                Ok(done("Backups will be kept there."))
            }
            "admin.backup.schedule" => {
                let mut m = Map::new();
                put(&mut m, "frequency", form.typed("frequency"));
                put(&mut m, "hour", form.int("hour"));
                put(&mut m, "weekday", form.int("weekday"));
                put(&mut m, "keep", form.int("keep"));
                put(&mut m, "password", form.typed("password"));
                put(&mut m, "clearPassword", form.flag("clearPassword"));
                let change: BackupScheduleChange = body(Value::Object(m))?;
                self.set_backup_schedule(c, change).await?;
                Ok(done("The schedule was saved."))
            }
            "admin.backup.check" => {
                // A backup just sent by the page's upload, which the backups folder takes its own copy of, or one of
                // those in the folder.
                let file = match upload {
                    Some(sent) => self.keep_backup(&c, sent).await?,
                    None => id_of(form, request, "file")?,
                };
                let inspect: BackupInspect = body(json!({"file": file, "password": form.typed("password")}))?;
                self.inspect_backup(c, inspect).await?;
                Ok(done("Looking inside the backup. What is in it, and Restore, come up on this page."))
            }
            "admin.backup.restore" => {
                let start: BackupRestoreStart =
                    body(json!({"confirm": form.text("confirm").unwrap_or_default(), "parts": form.chosen("part-")}))?;
                self.start_restore(c, start).await?;
                Ok(done("The server restarts by itself to bring the backup in."))
            }
            "admin.backup.cancelRestore" => {
                self.cancel_restore(c).await?;
                Ok(done("The restore was taken back."))
            }
            "admin.backup.undo" => {
                let undo: BackupUndo = body(json!({"copy": id_of(form, request, "copy")?}))?;
                self.undo_restore(c, undo).await?;
                Ok(done("Going back to that copy. The server restarts."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }

    async fn logs_command(
        &self,
        c: Caller,
        op: &str,
        request: &CommandRequest,
        form: &Form<'_>,
    ) -> Result<Answer, Problem> {
        match op {
            "admin.logs.saveSettings" => {
                let mut m = Map::new();
                put(&mut m, "level", form.typed("level"));
                put(&mut m, "flight", form.flag("flight"));
                put(&mut m, "trace", form.flag("trace"));
                put(&mut m, "recordMinutes", form.int("recordMinutes").filter(|n| *n > 0));
                let levels: Vec<Value> = form
                    .0
                    .keys()
                    .filter_map(|k| k.strip_prefix("area-"))
                    .filter_map(|area| {
                        form.typed(&format!("area-{area}")).map(|level| json!({"area": area, "level": level}))
                    })
                    .collect();
                if !levels.is_empty() {
                    m.insert("levels".into(), Value::Array(levels));
                }
                let mut modules = Vec::new();
                for module in self.log_settings(&c).await?.modules {
                    let asked = form.typed(&wms_admin_screens::module_level(&module.id));
                    let level = asked.clone().map_or(module.level, |l| Some(l).filter(|l| l != "usual"));
                    let mut topics = module.topics;
                    let mut said = asked.is_some();
                    for t in module.offers {
                        if let Some(on) = form.flag(&wms_admin_screens::module_topic(&module.id, &t.id)) {
                            said = true;
                            topics.retain(|had| !had.eq_ignore_ascii_case(&t.id));
                            topics.extend(on.then_some(t.id));
                        }
                    }
                    if said {
                        modules.push(json!({"id": module.id, "level": level.unwrap_or_default(), "topics": topics}));
                    }
                }
                if !modules.is_empty() {
                    m.insert("modules".into(), Value::Array(modules));
                }
                let change: LogSettingsChange = body(Value::Object(m))?;
                self.change_log_settings(c, change).await?;
                Ok(done("Saved."))
            }
            "admin.logs.save" => {
                let save: SaveRequest = body(json!({"note": form.typed("note")}))?;
                self.save_log_evidence(c, save).await?;
                Ok(done("A copy of the log was kept."))
            }
            "admin.logs.openFolder" => {
                self.open_log_folder(c).await?;
                Ok(said("The log folder was opened on the server's computer."))
            }
            "admin.logs.crashSeen" => {
                self.mark_crash_seen(c, id_of(form, request, "id")?).await?;
                Ok(done("Marked as seen."))
            }
            "admin.logs.crashDelete" => {
                self.delete_crash(c, id_of(form, request, "id")?).await?;
                Ok(done("The crash report was deleted."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }

    async fn remote_command(&self, c: Caller, op: &str, form: &Form<'_>) -> Result<Answer, Problem> {
        match op {
            "admin.remote.change" => {
                let mut m = Map::new();
                for key in [
                    "method",
                    "publicUrl",
                    "trustedProxies",
                    "homeNets",
                    "awayNets",
                    "maxBitrate",
                    "domain",
                    "email",
                    "certFile",
                    "keyFile",
                ] {
                    put(&mut m, key, form.text(key));
                }
                put(&mut m, "httpsMode", form.typed("httpsMode"));
                for key in ["enabled", "acceptTerms", "portMapping", "allowPlainAway"] {
                    put(&mut m, key, form.flag(key));
                }
                // Turning on what sends sign-ins unencrypted is the one change that has to be agreed to.
                if form.flag("allowPlainAway") == Some(true) {
                    m.insert("acceptPlainAway".into(), Value::Bool(true));
                }
                for key in ["maxHeight", "httpsPort", "externalPort"] {
                    put(&mut m, key, form.int(key));
                }
                let change: RemoteChange = body(Value::Object(m))?;
                self.change_remote(c, change).await?;
                Ok(done("Saved."))
            }
            "admin.remote.check" => {
                let check = self.check_remote(c).await?.into_value();
                let bad = check.steps.iter().filter(|s| word(&s.state) != "ok").count();
                let lines: Vec<String> = check.steps.iter().map(|s| format!("{} · {}", s.name, s.detail)).collect();
                Ok(if bad == 0 {
                    noted(format!("Everything checks out. · {}", lines.join(" · ")), "success")
                } else {
                    noted(lines.join(" · "), "warning")
                })
            }
            "admin.remote.router" => {
                let r = self.look_for_router(c).await?.into_value();
                Ok(if r.found {
                    noted("A router that opens ports was found.", "success")
                } else {
                    noted("No router that opens ports was found.", "warning")
                })
            }
            "admin.remote.certificate" => {
                self.obtain_certificate(c).await?;
                Ok(done("Asked for a certificate."))
            }
            "admin.remote.clearLockouts" => {
                self.clear_remote_lockouts(c).await?;
                Ok(done("Everyone may try again."))
            }
            "admin.remote.test" => {
                let start: RemoteTestStart = body(json!({"address": form.text("address").unwrap_or_default()}))?;
                self.start_remote_test(c, start).await?;
                Ok(done("A test link is ready. Open it from outside your network."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }

    async fn p2p_command(
        &self,
        c: Caller,
        op: &str,
        request: &CommandRequest,
        form: &Form<'_>,
    ) -> Result<Answer, Problem> {
        match op {
            "admin.p2p.settings" => {
                let mut m = Map::new();
                put(&mut m, "enabled", form.flag("enabled"));
                put(&mut m, "port", form.int("port"));
                if ["dht", "relay", "holePunch", "portMap", "ipv6"].iter().any(|k| form.flag(k).is_some()) {
                    let on = |k: &str| form.flag(k).unwrap_or(false);
                    m.insert(
                        "layers".into(),
                        json!({"dht": on("dht"), "relay": on("relay"), "holePunch": on("holePunch"), "portMap": on("portMap"), "ipv6": on("ipv6")}),
                    );
                }
                put(&mut m, "devicesOnly", form.flag("devicesOnly"));
                put(&mut m, "relayKbps", form.int("relayKbps"));
                put(&mut m, "relayOn", form.flag("relayOn"));
                put(&mut m, "shareKbps", form.int("shareKbps"));
                put(&mut m, "shareMaxHeight", form.int("shareMaxHeight"));
                if let Some(list) = form.text("staticRelays") {
                    let relays: Vec<&str> = list.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
                    m.insert("staticRelays".into(), json!(relays));
                }
                put(&mut m, "accept", form.flag("accept"));
                let change: P2pSettingsChange = body(Value::Object(m))?;
                self.update_p2p_settings(c, change).await?;
                Ok(done("Saved."))
            }
            "admin.p2p.check" => {
                let r = self.check_p2p(c).await?.into_value();
                let (words, good) = match &r.verdict {
                    Some(v) => (format!("{} · {}", v.title, v.detail), word(&v.state) == "ok"),
                    None => ("The check is done.".to_owned(), true),
                };
                Ok(noted(words, if good { "success" } else { "warning" }))
            }
            "admin.p2p.rotate" => {
                // The key is only made new after the password is typed again.
                let confirmation: Confirmation = body(json!({
                    "password": form.text("password").unwrap_or_default(),
                    "code": form.typed("code"),
                }))?;
                self.rotate_p2p(c, confirmation).await.map_err(on_password)?;
                Ok(done("A new key was made. Connect your devices again."))
            }
            "admin.p2p.invite" => {
                let invite: P2pInviteRequest = body(json!({
                    "userId": form.typed("user"),
                    "password": form.typed("password"),
                    "twoFactorCode": form.typed("code"),
                }))?;
                let made = self.create_p2p_invite(c, invite).await.map_err(on_password)?.into_value();
                // The link is a way in: it goes on the clipboard, never in a page or a message.
                let words = format!(
                    "The invitation was copied. Open it on the device: it works once, for {} minutes. The server's id ends in {}.",
                    made.expires_in_sec / 60,
                    isolate(&made.id_ending)
                );
                Ok(Answer::go(Action { kind: "copy".into(), ..Action::default() }.with("text", made.link))
                    .with_message(words, "success"))
            }
            "admin.p2p.join" => {
                let join: P2pJoinRequest = body(json!({
                    "code": form.text("joinCode").unwrap_or_default(),
                    "password": form.typed("password"),
                }))?;
                self.join_p2p(c, join).await.map_err(on_password)?;
                Ok(done("The code was taken. Finish on the device."))
            }
            "admin.p2p.addDevice" => {
                let new: P2pDeviceNew = body(json!({
                    "id": form.text("id").unwrap_or_default(),
                    "name": form.typed("name"),
                    "platform": form.typed("platform"),
                }))?;
                self.add_p2p_device(c, new).await?;
                Ok(done("The device was added."))
            }
            "admin.p2p.removeDevice" => {
                self.remove_p2p_device(c, id_of(form, request, "id")?, RemoveP2pDeviceQuery::default()).await?;
                Ok(done("The device was removed."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }

    /// The page of custom metadata agents.
    async fn agents_command(&self, op: &str, request: &CommandRequest, form: &Form<'_>) -> Result<Answer, Problem> {
        const PAGE: &str = "/page/admin%2Fagents";
        let mut agents = self.agents_as_written().await?;
        let id = form.typed("id").or_else(|| request.item.clone()).filter(|id| !id.is_empty());
        let at = id.as_ref().map(|id| agents.iter().position(|a| a.id == *id).ok_or_else(Problem::not_found));
        let at = at.transpose()?;
        match (op, at) {
            ("admin.agents.save", at) => {
                let id = id.unwrap_or_else(|| {
                    let taken = |id: &str| agents.iter().any(|a| a.id == id);
                    free_id(&form.text("name").unwrap_or_default(), taken)
                });
                let header =
                    if form.flag("clearHeader") == Some(true) { Some(String::new()) } else { form.typed("header") };
                let mut agent = json!({
                    "id": id,
                    "name": form.text("name").unwrap_or_default(),
                    "url": form.text("url").unwrap_or_default(),
                    "kinds": form.chosen("kind-"),
                    "enabled": form.flag("enabled").unwrap_or(true),
                });
                if let Some(header) = header {
                    agent["header"] = header.into();
                }
                let agent: MetadataAgentInput = body(agent)?;
                match at {
                    Some(at) => agents[at] = agent,
                    None => agents.push(agent),
                }
                self.save_agents(MetadataAgentsInput { agents }).await?;
                Ok(match at {
                    Some(_) => done("Saved."),
                    None => Answer::go(Action::navigate(PAGE)).with_message("The agent was added.", "success"),
                })
            }
            ("admin.agents.first", Some(at)) => {
                agents[..=at].rotate_right(1);
                self.save_agents(MetadataAgentsInput { agents }).await?;
                Ok(done("It's asked first now."))
            }
            ("admin.agents.remove", Some(at)) => {
                agents.remove(at);
                self.save_agents(MetadataAgentsInput { agents }).await?;
                Ok(Answer::go(Action::navigate(PAGE)).with_message("The agent was removed.", "success"))
            }
            ("admin.agents.test", Some(at)) => {
                let year = match form.typed("year") {
                    Some(year) => {
                        Some(year.trim().parse::<i32>().ok().filter(|y| (1800..=3000).contains(y)).ok_or_else(
                            || witty_client_api::Invalid::new("/year", "A year has four digits, such as 1998."),
                        )?)
                    }
                    None => None,
                };
                let title = form.text("title").unwrap_or_default();
                let test = MetadataAgentTest { agent: agents.swap_remove(at), title, year, kind: None };
                Ok(match self.try_agent(test).await {
                    Ok(found) => {
                        let title = isolate(&found.title);
                        let what = match found.year {
                            Some(year) => format!("It found {title} ({year})."),
                            None => format!("It found {title}."),
                        };
                        Answer::message(what, "success")
                    }
                    Err(p) if p.code() == "nothing_found" => said("It found nothing for that title."),
                    Err(p) => return Err(p),
                })
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }

    async fn notifications_command(
        &self,
        c: Caller,
        op: &str,
        request: &CommandRequest,
        form: &Form<'_>,
    ) -> Result<Answer, Problem> {
        match op {
            "admin.notifications.saveChannels" => {
                let mut smtp = Map::new();
                smtp.insert("host".into(), Value::String(form.text("host").unwrap_or_default()));
                put(&mut smtp, "port", form.int("port"));
                put(&mut smtp, "security", form.typed("security"));
                put(&mut smtp, "user", form.text("user"));
                put(&mut smtp, "from", form.text("from"));
                put(&mut smtp, "password", form.typed("password"));
                put(&mut smtp, "clearPassword", form.flag("clearPassword"));
                let mut channel = Map::new();
                put(&mut channel, "emailOn", form.flag("emailOn"));
                put(&mut channel, "emailTo", form.text("emailTo"));
                put(&mut channel, "webhookOn", form.flag("webhookOn"));
                put(&mut channel, "webhookUrl", form.text("webhookUrl"));
                put(&mut channel, "webhookSecret", form.typed("webhookSecret"));
                put(&mut channel, "clearSecret", form.flag("clearSecret"));
                let save: NotificationChannelsSave = body(json!({"smtp": smtp, "channel": channel}))?;
                self.save_notification_channels(c, save).await?;
                Ok(done("Saved."))
            }
            "admin.notifications.saveChoices" => {
                let kinds = ["episodes", "recordings", "scans", "modules", "server", "messages"];
                let choices: Vec<Value> =
                    kinds.iter().filter_map(|k| form.flag(k).map(|on| json!({"kind": k, "on": on}))).collect();
                let set: NotificationChoices = body(json!({"choices": choices}))?;
                self.set_notification_choices(c, set).await?;
                Ok(done("Saved."))
            }
            "admin.notifications.test" => {
                self.test_notification_channels(c).await?;
                Ok(said("A test was sent."))
            }
            "admin.notifications.read" => {
                let read: NotificationsRead = body(json!({}))?;
                self.read_notifications(c, read).await?;
                Ok(done("Marked as read."))
            }
            "admin.notifications.clear" => {
                self.clear_notifications(c).await?;
                Ok(done("Cleared."))
            }
            "admin.notifications.remove" => {
                self.remove_notification(c, id_of(form, request, "id")?).await?;
                Ok(done("Removed."))
            }
            _ => Err(Problem::not_found().detail("There's no such command.")),
        }
    }
}

/// An ID made from a name: its letters and digits in lower case with hyphens between, and a number when it's `taken`.
fn free_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let words: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    let mut id = words.split_whitespace().collect::<Vec<_>>().join("-");
    id.truncate(30);
    let id = if id.is_empty() { "agent" } else { id.trim_end_matches('-') };
    let numbered = (2..).map(|n| format!("{id}-{n}"));
    std::iter::once(id.to_owned()).chain(numbered).find(|id| !taken(id)).unwrap_or_default()
}

/// The word the contract writes for an enum.
fn word<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

impl Backend for App {
    fn read<'a>(&'a self, viewer: &'a Viewer, what: Read) -> BoxFuture<'a, Result<Value, Fault>> {
        Box::pin(async move {
            self.read_for(viewer, what).await.map_err(|p| {
                // A server started without the area says so; anything else is a failure to tell.
                if p.status() == StatusCode::SERVICE_UNAVAILABLE.as_u16() {
                    Fault::Unavailable(p.words())
                } else if p.code() == "limits_unreadable" {
                    Fault::LimitsUnread(p.words())
                } else {
                    Fault::Failed(p.words())
                }
            })
        })
    }
}
