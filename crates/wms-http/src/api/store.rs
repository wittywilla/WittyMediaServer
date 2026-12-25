// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module manager: stores, installing from them or from a file, updating, going back, and what happened.

use std::collections::BTreeSet;

use axum::{
    extract::Request,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, StatusCode, header};
use wms_api::{Host, OPERATIONS, Outcome, Problem, server::StoreApi};
use wms_core::{Progress, TaskSpec, Unfinished};
use wms_modules::{self as modules, Actor, Modules, Risk};

use super::{
    modules::{module, receive, trouble},
    *,
};
use crate::{App, Caller};

/// Installing and updating are one kind of task, as they are done one at a time.
pub(crate) const TASK: &str = "modules";
/// Moving modules to their channels has its own place: a choice made while it goes on is taken along.
const MOVING: &str = "channels";
/// An SVG picture could hold a program; opened by itself, it may do nothing.
const PICTURE_RULES: HeaderValue = HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox");

impl StoreApi for App {
    async fn get_store(&self, _: Caller) -> Outcome<StoreOverview> {
        let m = self.running_modules()?;
        let shots = m.screenshots().await.map_err(trouble)?;
        let modules = m.offers().await.map_err(trouble)?.into_iter().map(|o| offer(o, &shots)).collect();
        let installed = m.managed().await.map_err(trouble)?.into_iter().map(managed).collect();
        Ok(StoreOverview { modules, installed, stores: stores(m.stores().await.map_err(trouble)?) }.into())
    }

    async fn check_stores(&self, _: Caller) -> Outcome<ModuleStoreList> {
        Ok(ModuleStoreList { stores: stores(self.running_modules()?.check().await.map_err(trouble)?) }.into())
    }

    async fn install_from_store(&self, caller: Caller, module_id: String, body: StoreInstall) -> Outcome<Task> {
        let accept = accepted(&caller, body.accept)?;
        let wanted = modules::Wanted {
            module: module_id,
            store: body.store,
            version: body.version,
            channel: body.channel.map(channel_in).transpose()?,
            accept,
            with_needed: body.with_needed.unwrap_or(false),
        };
        let (m, by) = (self.running_modules()?.clone(), actor(&caller)?);
        // Looked at before the task starts, so that what has to be agreed to is asked at once.
        let plan = m.plan(wanted).await.map_err(trouble)?;
        let title = format!("Installing {}", plan.title());
        let work = |progress: Progress| async move {
            let told = |percent, words: String| progress.report(percent, words);
            let now = m.carry_out(plan, &by, &told).await.map_err(unfinished)?;
            // One that asks for more than was agreed to stays beside the one that runs.
            Ok(match m.waiting(&now.id).await.map_err(unfinished)? {
                Some(v) => format!(
                    "{} {} is ready and waits for your OK on the module's page. {} keeps running until then.",
                    now.name,
                    modules::shown(&v),
                    modules::shown(&now.version)
                ),
                None => format!("{} {} is installed.", now.name, modules::shown(&now.version)),
            })
        };
        Ok(task(self.core.start_task(started(&caller, title)?, work).await.map_err(problem)?).into())
    }

    async fn update_all_modules(&self, caller: Caller) -> Outcome<Task> {
        let (m, by) = (self.running_modules()?.clone(), actor(&caller)?);
        let work = |progress: Progress| async move {
            let told = |percent, words: String| progress.report(percent, words);
            let run = m.update_all(false, &by, &told).await.map_err(unfinished)?;
            let count = |state| run.steps.iter().filter(|s| s.state == state).count();
            let (done, waiting, failed) = (
                count(modules::StepState::Done),
                count(modules::StepState::Waiting),
                count(modules::StepState::Failed),
            );
            if run.steps.is_empty() {
                return Ok("Every module is up to date.".into());
            }
            let words = format!("{done} updated, {waiting} waiting to be agreed to, {failed} failed.");
            if done + waiting == 0 { Err(Unfinished::Failed(words)) } else { Ok(words) }
        };
        Ok(task(self.core.start_task(started(&caller, "Updating modules")?, work).await.map_err(problem)?).into())
    }

    async fn get_update_run(&self, _: Caller) -> Outcome<UpdateRunAnswer> {
        Ok(UpdateRunAnswer { run: self.running_modules()?.last_run().await.map_err(trouble)?.map(run) }.into())
    }

    async fn forget_update_run(&self, _: Caller) -> Outcome<()> {
        self.running_modules()?.forget_run().await.map_err(trouble)?;
        Ok(().into())
    }

    async fn undo_update_run(&self, caller: Caller) -> Outcome<Task> {
        // What an older version lacks may be a fix that matters.
        caller.viewer()?.confirmed().map_err(problem)?;
        let (m, by) = (self.running_modules()?.clone(), actor(&caller)?);
        if m.last_run().await.map_err(trouble)?.is_none() {
            return Err(Problem::not_found());
        }
        let work = |_: Progress| async move {
            let run = m.undo_run(&by).await.map_err(unfinished)?;
            let undone = run.steps.iter().filter(|s| s.state == modules::StepState::Undone).count();
            Ok(format!("{undone} went back to the version before."))
        };
        Ok(task(self.core.start_task(started(&caller, "Taking updates back")?, work).await.map_err(problem)?).into())
    }

    async fn list_module_stores(&self, _: Caller) -> Outcome<ModuleStoreList> {
        Ok(ModuleStoreList { stores: stores(self.running_modules()?.stores().await.map_err(trouble)?) }.into())
    }

    async fn add_module_store(&self, caller: Caller, body: NewModuleStore) -> Outcome<ModuleStore> {
        // Whoever holds a store's key can offer programs to run here.
        caller.viewer()?.confirmed().map_err(problem)?;
        let new =
            modules::NewStore { name: body.name, url: body.url, key: body.key, private: body.private.unwrap_or(false) };
        Ok(store(self.running_modules()?.add_store(new, actor(&caller)?).await.map_err(trouble)?).into())
    }

    async fn preview_module_store(&self, caller: Caller, body: ModuleStoreAddress) -> Outcome<ModuleStorePreview> {
        // The server would otherwise look around the home network for whoever got hold of a session.
        if body.private == Some(true) {
            caller.viewer()?.confirmed().map_err(problem)?;
        }
        let m = self.running_modules()?;
        let p = m.preview_store(&body.url, body.private.unwrap_or(false)).await.map_err(trouble)?;
        Ok(ModuleStorePreview { key: p.key, fingerprint: p.fingerprint, modules: p.modules }.into())
    }

    async fn set_module_store(
        &self,
        caller: Caller,
        store_id: String,
        body: ModuleStoreChange,
    ) -> Outcome<ModuleStore> {
        let changed = self.running_modules()?.set_store(&store_id, body.enabled, actor(&caller)?).await;
        Ok(store(changed.map_err(trouble)?).into())
    }

    async fn remove_module_store(&self, caller: Caller, store_id: String) -> Outcome<()> {
        self.running_modules()?.remove_store(&store_id, actor(&caller)?).await.map_err(trouble)?;
        Ok(().into())
    }

    async fn check_module_store(&self, _: Caller, store_id: String) -> Outcome<ModuleStore> {
        Ok(store(self.running_modules()?.check_store(&store_id).await.map_err(trouble)?).into())
    }

    async fn remove_module(&self, caller: Caller, module_id: String, query: RemoveModuleQuery) -> Outcome<()> {
        let keep = query.keep_data.unwrap_or(true);
        self.running_modules()?.remove(&module_id, keep, &actor(&caller)?).await.map_err(trouble)?;
        Ok(().into())
    }

    async fn set_module_updates(
        &self,
        caller: Caller,
        module_id: String,
        body: ModuleUpdatesChange,
    ) -> Outcome<ManagedModule> {
        let m = self.running_modules()?;
        m.set_updates(&module_id, body.pinned, body.auto_update, &actor(&caller)?).await.map_err(trouble)?;
        let now = m.managed().await.map_err(trouble)?.into_iter().find(|(id, _)| *id == module_id);
        Ok(managed(now.ok_or_else(Problem::not_found)?).into())
    }

    async fn get_module_channels(&self, _: Caller) -> Outcome<ModuleChannels> {
        Ok(channels(self.running_modules()?.channels().await.map_err(trouble)?).into())
    }

    async fn set_default_module_channel(
        &self,
        caller: Caller,
        body: DefaultModuleChannel,
    ) -> Outcome<ModuleChannelsChanged> {
        let (m, by) = (self.running_modules()?, actor(&caller)?);
        let due = m.set_default_channel(channel_in(body.default)?, &by).await.map_err(trouble)?;
        self.channels_changed(&caller, by, due).await
    }

    async fn set_module_channel(
        &self,
        caller: Caller,
        module_id: String,
        body: ModuleChannelChoice,
    ) -> Outcome<ModuleChannelsChanged> {
        let (m, by) = (self.running_modules()?, actor(&caller)?);
        let to = body.channel.map(channel_in).transpose()?;
        let due = m.set_channel(&module_id, to, &by).await.map_err(trouble)?;
        self.channels_changed(&caller, by, due).await
    }

    async fn roll_back_module(&self, caller: Caller, module_id: String) -> Outcome<Module> {
        Ok(self
            .related_one(module(self.running_modules()?.go_back(&module_id, &actor(&caller)?).await.map_err(trouble)?))
            .await?
            .into())
    }

    async fn agree_to_update(&self, caller: Caller, module_id: String, body: UpdateAgreement) -> Outcome<Module> {
        let by = actor(&caller)?;
        let now = self.running_modules()?.agree_seen(&module_id, body.grants, &body.version, &by).await;
        Ok(self.related_one(module(now.map_err(trouble)?)).await?.into())
    }

    async fn decline_update(&self, caller: Caller, module_id: String) -> Outcome<()> {
        self.running_modules()?.drop_pending(&module_id, &actor(&caller)?).await.map_err(trouble)?;
        Ok(().into())
    }

    async fn take_back_acceptance(&self, caller: Caller, module_id: String) -> Outcome<Module> {
        caller.viewer()?.confirmed().map_err(problem)?;
        Ok(self
            .related_one(module(
                self.running_modules()?.take_back(&module_id, &actor(&caller)?).await.map_err(trouble)?,
            ))
            .await?
            .into())
    }

    async fn report_module_page(&self, caller: Caller, module_id: String, body: PageFailure) -> Outcome<()> {
        let (admin, by) = (caller.viewer()?.is_admin(), actor(&caller)?);
        let told = self.running_modules()?.page_failed(&module_id, &body.version, &body.why, admin, &by).await;
        told.map_err(trouble)?;
        Ok(().into())
    }

    async fn get_module_icon(&self, _: Caller, module_id: String) -> Outcome<Response> {
        let icon = self.running_modules()?.icon(&module_id).await.map_err(trouble)?;
        let (kind, bytes) = icon.ok_or_else(Problem::not_found)?;
        let mut answer = bytes.into_response();
        let headers = answer.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
        headers.insert(header::CONTENT_SECURITY_POLICY, PICTURE_RULES);
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
        Ok(answer.into())
    }

    async fn get_module_world_picture(
        &self,
        caller: Caller,
        module_id: String,
        query: GetModuleWorldPictureQuery,
    ) -> Outcome<Response> {
        // Only what a world names, and only for a person the module is on for.
        let named = self.screens.names_world_picture(caller.viewer()?, &module_id, &query.file).await;
        if !named.map_err(super::screens::screen_problem)? {
            return Err(Problem::not_found());
        }
        let found = self.running_modules()?.picture(&module_id, &query.file).await.map_err(trouble)?;
        let (kind, bytes) = found.ok_or_else(Problem::not_found)?;
        let mut answer = super::screens::kept_picture(&caller, kind, bytes);
        let headers = answer.headers_mut();
        headers.insert(header::CONTENT_SECURITY_POLICY, PICTURE_RULES);
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        Ok(answer.into())
    }

    async fn get_module_notices(&self, _: Caller, module_id: String) -> Outcome<ModuleNotices> {
        let text = self.running_modules()?.notices(&module_id).await.map_err(trouble)?;
        Ok(ModuleNotices { text: text.unwrap_or_default() }.into())
    }

    async fn list_module_events(&self, _: Caller, query: ListModuleEventsQuery) -> Outcome<ModuleEventList> {
        let most = query.limit.and_then(|n| u32::try_from(n).ok()).unwrap_or(200);
        let lines = self.running_modules()?.audit(query.module, query.before, most).await.map_err(trouble)?;
        let event = |l: modules::Line| ModuleEvent {
            id: l.id,
            at: when(l.at),
            module: Some(l.module).filter(|m| !m.is_empty()),
            what: l.what,
            version: l.version,
            actor: l.actor,
            detail: l.detail,
        };
        Ok(ModuleEventList { events: lines.into_iter().map(event).collect() }.into())
    }

    async fn list_module_kinds(&self, _: Caller) -> Outcome<ModuleKindList> {
        Ok(kinds(self.running_modules()?).await?.into())
    }

    async fn name_module_kind(&self, _: Caller, kind: String, body: KindName) -> Outcome<ModuleKindList> {
        let m = self.running_modules()?;
        m.name_kind(&kind, Some(body.label)).await.map_err(trouble)?;
        Ok(kinds(m).await?.into())
    }

    async fn upload_module(&self, _: Caller) -> Outcome<Response> {
        // `upload_before_router` answers every one of these before it gets here.
        Err(Problem::internal(&"an upload reached the generated route"))
    }

    async fn discard_upload(&self, _: Caller, token: String) -> Outcome<()> {
        self.running_modules()?.discard(&token).map_err(trouble)?;
        Ok(().into())
    }

    async fn install_upload(&self, caller: Caller, token: String, body: UploadInstall) -> Outcome<Module> {
        let accept = accepted(&caller, body.accept)?;
        let now = self.running_modules()?.install_held(&token, accept, &actor(&caller)?).await;
        Ok(self.related_one(module(now.map_err(trouble)?)).await?.into())
    }
}

impl App {
    /// The channels after a choice, with the task that moves the modules in `due`, whose title names them.
    async fn channels_changed(
        &self,
        caller: &Caller,
        by: Actor,
        due: Vec<modules::Due>,
    ) -> Outcome<ModuleChannelsChanged> {
        let m = self.running_modules()?;
        // Read before anything moves, so that the answer says what is going to.
        let now = channels(m.channels().await.map_err(trouble)?);
        if due.is_empty() {
            return Ok(ModuleChannelsChanged { channels: now, task: None }.into());
        }
        let names: Vec<_> = due.iter().map(|d| format!("{} to {}", d.name, modules::shown(&d.to))).collect();
        let spec = started(caller, format!("Moving {}", names.join(", ")))?;
        let spec = TaskSpec { key: Some(MOVING.into()), ..spec };
        let m = m.clone();
        let work = |progress: Progress| async move {
            let told = |percent, words: String| progress.report(percent, words);
            let moved = m.move_due(&by, &told).await.map_err(unfinished)?;
            let mut words: Vec<String> = Vec::new();
            words.extend(moved.done.iter().map(|(name, version)| format!("{name} has {version} now.")));
            words.extend(moved.waiting.iter().map(|name| format!("{name} waits.")));
            words.extend(moved.failed.iter().map(|(name, why)| format!("{name} couldn't move: {why}")));
            let words = if words.is_empty() { "Every module is on its channel.".into() } else { words.join(" ") };
            if moved.failed.is_empty() { Ok(words) } else { Err(Unfinished::Failed(words)) }
        };
        let going = match self.core.start_task(spec, work).await {
            Ok(t) => Some(task(t)),
            // The one that is moving modules already takes these along.
            Err(wms_core::Error::Conflict(_)) => None,
            Err(e) => return Err(problem(e)),
        };
        Ok(ModuleChannelsChanged { channels: now, task: going }.into())
    }

    /// `POST /store/uploads`: a package in the body, held until its sender decides.
    pub(crate) async fn hold_module(&self, request: Request) -> Result<Response, Problem> {
        let (parts, body) = request.into_parts();
        let operation = OPERATIONS.iter().find(|o| o.id == "uploadModule");
        self.authorize(operation.ok_or_else(|| Problem::internal(&"no upload"))?, &parts).await?;
        let m = self.running_modules()?;
        let held = m.hold(receive(m, body).await?).await.map_err(trouble)?;
        let upload = ModuleUpload {
            token: held.token,
            id: held.id,
            name: held.name,
            version: held.version,
            summary: held.summary,
            fingerprint: held.fingerprint,
            asks: held.asks.into_iter().map(super::modules::ask).collect(),
            warnings: held.warnings.into_iter().map(warning).collect(),
        };
        let json = serde_json::to_vec(&upload).map_err(|e| Problem::internal(&e))?;
        let mut answer = (StatusCode::CREATED, json).into_response();
        answer.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        answer.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(answer)
    }
}

/// The task of a change to the modules, with who started it.
fn started(caller: &Caller, title: impl Into<String>) -> Result<TaskSpec, Problem> {
    Ok(TaskSpec { by: Some(caller.viewer()?.account.id), ..TaskSpec::new(TASK, title) })
}

/// Whoever asks, by the name they sign in with.
pub(super) fn actor(caller: &Caller) -> Result<Actor, Problem> {
    Ok(Actor(Some(caller.viewer()?.account.name.clone())))
}

/// The risks accepted. The serious ones need the password again.
pub(super) fn accepted(caller: &Caller, risks: Option<Vec<ModuleRisk>>) -> Result<BTreeSet<Risk>, Problem> {
    let known = |r: ModuleRisk| match r {
        ModuleRisk::Unfinished => Some(Risk::Unfinished),
        ModuleRisk::Broken => Some(Risk::Broken),
        ModuleRisk::Failed => Some(Risk::Failed),
        ModuleRisk::Older => Some(Risk::Older),
        ModuleRisk::Server => Some(Risk::Server),
        ModuleRisk::Key => Some(Risk::Key),
        ModuleRisk::Publisher => Some(Risk::Publisher),
        // The contract's checks have refused it already.
        ModuleRisk::Unknown => None,
    };
    let risks: BTreeSet<Risk> = risks.unwrap_or_default().into_iter().filter_map(known).collect();
    if risks.iter().any(|r| r.serious()) {
        caller.viewer()?.confirmed().map_err(problem)?;
    }
    Ok(risks)
}

/// Why a task failed, in the module manager's words, unless they're only fit for the log.
fn unfinished(e: modules::Error) -> Unfinished {
    Unfinished::Failed(e.told().unwrap_or_else(|| {
        tracing::error!(error = %e, "a module task failed");
        "Something went wrong on the server. Its log has the details.".into()
    }))
}

fn risk(r: Risk) -> ModuleRisk {
    match r {
        Risk::Unfinished => ModuleRisk::Unfinished,
        Risk::Broken => ModuleRisk::Broken,
        Risk::Failed => ModuleRisk::Failed,
        Risk::Older => ModuleRisk::Older,
        Risk::Server => ModuleRisk::Server,
        Risk::Key => ModuleRisk::Key,
        Risk::Publisher => ModuleRisk::Publisher,
    }
}

pub(super) fn channel_in(c: ModuleChannel) -> Result<modules::Channel, Problem> {
    let unknown = || Problem::new(StatusCode::BAD_REQUEST, "invalid", "There's no such channel");
    c.as_str().parse().map_err(|_| unknown())
}

pub(super) fn channel_out(c: modules::Channel) -> ModuleChannel {
    match c {
        modules::Channel::Nightly => ModuleChannel::Nightly,
        modules::Channel::Testing => ModuleChannel::Testing,
        modules::Channel::Alpha => ModuleChannel::Alpha,
        modules::Channel::Beta => ModuleChannel::Beta,
        modules::Channel::Stable => ModuleChannel::Stable,
    }
}

fn newest(n: modules::Newest) -> ChannelNewest {
    let (version, published_at) = n.build.unzip();
    ChannelNewest {
        channel: channel_out(n.channel),
        in_progress: n.channel.in_progress(),
        shown: version.as_deref().map(modules::shown),
        version,
        published_at,
        installs: n.installs.map(|i| ChannelInstall {
            channel: channel_out(i.channel),
            version: i.version,
            shown: i.shown,
            older: i.older,
        }),
    }
}

fn channels(all: modules::Channels) -> ModuleChannels {
    let wait = |(to, w): (modules::Channel, modules::Wait)| ChannelWait {
        channel: channel_out(to),
        version: w.version,
        why: match w.why {
            modules::WaitReason::NothingPublished => ChannelWaitReason::NothingPublished,
            modules::WaitReason::NewerData => ChannelWaitReason::NewerData,
            modules::WaitReason::OlderData => ChannelWaitReason::OlderData,
            modules::WaitReason::NeedsAccepting => ChannelWaitReason::NeedsAccepting,
            modules::WaitReason::NotForServer => ChannelWaitReason::NotForServer,
        },
        words: w.words,
    };
    let followed = |f: modules::Followed| FollowedChannel {
        id: f.id,
        name: f.name,
        shown: modules::shown(&f.version),
        version: f.version,
        channel: f.channel.map(channel_out),
        follows: channel_out(f.follows),
        newest: f.newest.into_iter().map(newest).collect(),
        waiting: f.waiting.map(wait),
    };
    ModuleChannels { default: channel_out(all.default), modules: all.modules.into_iter().map(followed).collect() }
}

fn warning(w: modules::Warning) -> ModuleWarning {
    ModuleWarning { risk: risk(w.risk), detail: w.words }
}

fn offer(o: modules::Offer, shots: &std::collections::BTreeMap<(String, String), Vec<modules::Shot>>) -> StoreModule {
    let shot = |s: &modules::Shot| StoreScreenshot {
        url: s.url.clone(),
        width: (s.width > 0).then(|| i64::from(s.width)),
        height: (s.height > 0).then(|| i64::from(s.height)),
        caption: s.caption.clone(),
    };
    let screenshots =
        shots.get(&(o.store.clone(), o.id.clone())).map(|all| all.iter().map(shot).collect()).unwrap_or_default();
    let version = |v: modules::Offered| StoreVersion {
        version: v.version,
        shown: v.shown,
        channel: channel_out(v.channel),
        status: match v.status.as_str() {
            "stable" => ModuleReleaseStatus::Stable,
            "beta" => ModuleReleaseStatus::Beta,
            "experimental" => ModuleReleaseStatus::Experimental,
            _ => ModuleReleaseStatus::Incomplete,
        },
        published_at: v.published,
        changelog: v.changelog,
        size: v.size.map(|n| i64::try_from(n).unwrap_or(i64::MAX)),
        capabilities: v.capabilities,
        refused: v.refused.map(|r| match r {
            modules::Refusal::NoBuild => ModuleRefusal::NoBuild,
            modules::Refusal::NewerServer => ModuleRefusal::NewerServer,
            modules::Refusal::OlderServer => ModuleRefusal::OlderServer,
            modules::Refusal::Withdrawn => ModuleRefusal::Withdrawn,
            modules::Refusal::Fork => ModuleRefusal::Fork,
        }),
        warnings: v.warnings.into_iter().map(warning).collect(),
    };
    StoreModule {
        id: o.id,
        store: o.store,
        name: o.name,
        summary: o.summary,
        categories: o.categories,
        repo: o.repo,
        fingerprint: o.fingerprint,
        installed: o.installed,
        other_maker: o.other_maker,
        versions: o.versions.into_iter().map(version).collect(),
        newest: o.newest.into_iter().map(newest).collect(),
        screenshots,
    }
}

fn managed((id, m): (String, modules::Managed)) -> ManagedModule {
    ManagedModule {
        id,
        previous: m.previous,
        pending: m.pending.map(|p| PendingUpdate {
            version: p.version,
            asks: p.asks.into_iter().map(super::modules::ask).collect(),
            new: p.new,
        }),
        latest: m.latest,
        pinned: m.pinned,
        auto_update: m.auto_update,
        store: m.store,
        accepted: m.accepted.into_iter().map(risk).collect(),
        needs_update: m.needs_update,
        withdrawn: m.withdrawn,
        failed: m.failed.into_iter().map(|(version, why)| FailedVersion { version, why }).collect(),
        damaged: m.damaged,
    }
}

fn store(s: modules::Store) -> ModuleStore {
    ModuleStore {
        official: s.official(),
        fingerprint: s.fingerprint(),
        id: s.id,
        name: s.name,
        url: s.url,
        private: s.private,
        enabled: s.enabled,
        checked_at: s.checked_at.map(when),
        problem: s.problem,
    }
}

fn stores(all: Vec<modules::Store>) -> Vec<ModuleStore> {
    all.into_iter().map(store).collect()
}

fn run(r: modules::UpdateRun) -> UpdateRun {
    let step = |s: modules::Step| UpdateStep {
        module: s.module,
        name: s.name,
        from: s.from,
        to: s.to,
        state: match s.state {
            modules::StepState::Queued => UpdateStepState::Queued,
            modules::StepState::Working => UpdateStepState::Working,
            modules::StepState::Done => UpdateStepState::Done,
            modules::StepState::Waiting => UpdateStepState::Waiting,
            modules::StepState::Failed => UpdateStepState::Failed,
            modules::StepState::Undone => UpdateStepState::Undone,
        },
        detail: s.detail,
    };
    UpdateRun {
        started_at: when(r.started_at),
        ended_at: r.ended_at.map(when),
        steps: r.steps.into_iter().map(step).collect(),
    }
}

async fn kinds(m: &Modules) -> Result<ModuleKindList, Problem> {
    let kind = |k: modules::Kind| ModuleKind {
        id: k.id,
        label: k.label,
        module_label: k.module_label,
        module: k.module,
        enabled: k.enabled,
    };
    Ok(ModuleKindList { kinds: m.kinds().await.map_err(trouble)?.into_iter().map(kind).collect() })
}
