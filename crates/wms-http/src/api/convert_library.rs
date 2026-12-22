// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Converting a library's files ahead of time (RT2-016 to RT2-031, SET-180): the choices, the settings, each library's
//! recipe, a look at one title, the runs, and the originals they kept. Not the conversion that happens while something
//! plays, which leaves files alone.

use std::sync::Arc;

use serde_json::Value;
use witty_client_api::types as api;
use wms_api::{Outcome, Problem, server::ConversionsApi};
use wms_core::{Retry, TaskSpec, Unfinished, Viewer};
use wms_library::{ConvertBlock, ConvertHooks, ConvertedFile, RunAsk};
use wms_media::hw::hardware_family;
use wms_play::convert::engine::Engine;
use wms_play::convert::policy::Output;
use wms_play::convert::{
    FileState, Plan, Policy, PresetId, RunControl, RunRecord, RunState, Settings, preset_policy, presets,
};

use super::{library_problem, number, problem, same, unavailable, when};
use crate::{App, Caller};

/// How many titles a search shows, how many runs the list has, and how many leftovers.
const ITEMS: usize = 100;
const RUNS: u32 = 30;
const LEFTOVERS: usize = 200;

fn invalid(why: &str, field: &str) -> Problem {
    Problem::new(http::StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(why).field(field)
}

/// The same thing in the contract's words.
fn told<A: serde::Serialize, B: serde::de::DeserializeOwned>(a: &A) -> Result<B, Problem> {
    same(a).ok_or_else(|| Problem::internal(&"a conversion's words"))
}

/// Puts what `with` says over what `into` has, object by object; a list replaces the list there was.
fn lay_over(into: &mut Value, with: Value) {
    match (into, with) {
        (Value::Object(into), Value::Object(with)) => {
            for (k, v) in with {
                lay_over(into.entry(k).or_insert(Value::Null), v);
            }
        }
        (into, with) => *into = with,
    }
}

/// `body` laid over what there is, read again as what it was.
fn changed<T: serde::Serialize + serde::de::DeserializeOwned>(
    now: &T,
    body: &impl serde::Serialize,
    field: &str,
) -> Result<T, Problem> {
    let mut whole = serde_json::to_value(now).map_err(|e| Problem::internal(&e))?;
    lay_over(&mut whole, serde_json::to_value(body).map_err(|e| Problem::internal(&e))?);
    serde_json::from_value(whole).map_err(|e| invalid(&e.to_string(), field))
}

/// The recipe a request asks for: what it says over the preset it names, or over what is saved.
fn recipe(asked: Option<&api::ConversionPolicy>, saved: &Policy) -> Result<Policy, Problem> {
    let Some(asked) = asked else { return Ok(saved.clone()) };
    let preset = asked.preset.as_ref().and_then(same::<_, PresetId>);
    let base = preset.and_then(preset_policy).unwrap_or_else(|| saved.clone());
    let mut policy: Policy = changed(&base, asked, "/policy")?;
    policy.validate().map_err(|e| invalid(&e.to_string(), "/policy"))?;
    if preset_policy(policy.preset).is_some_and(|p| p != policy) {
        policy.preset = PresetId::Custom;
    }
    Ok(policy)
}

fn plan(p: Plan) -> Result<api::ConversionPlan, Problem> {
    let refused = p.ext.is_empty();
    Ok(api::ConversionPlan {
        verdict: told(&p.verdict)?,
        reason: p.reason,
        container: if refused { None } else { Some(told(&p.container)?) },
        encoder: (!p.encoder.is_empty()).then_some(p.encoder),
        steps: p
            .steps
            .into_iter()
            .map(|s| {
                Ok(api::ConversionStep {
                    kind: told(&s.kind)?,
                    action: told(&s.action)?,
                    from: s.from,
                    to: (!s.to.is_empty()).then_some(s.to),
                    why: (!s.why.is_empty()).then_some(s.why),
                })
            })
            .collect::<Result<_, Problem>>()?,
        warnings: p.warnings,
        notes: p.notes,
        est_bytes: p.est_bytes,
        est_seconds: p.est_sec,
    })
}

fn count(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn bytes(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn run(r: RunRecord) -> Result<api::ConversionRun, Problem> {
    let words = r.summary.words(r.dry);
    let s = r.summary;
    Ok(api::ConversionRun {
        id: r.id.to_string(),
        library: r.library_id.to_string(),
        dry: r.dry,
        auto: r.auto,
        policy: told(&r.policy)?,
        output: told(&r.output)?,
        state: told(&r.state)?,
        by: (!r.by.is_empty()).then_some(r.by),
        created_at: when(r.created_at),
        finished_at: r.finished_at.map(when),
        words,
        summary: api::ConversionSummary {
            files: count(s.files),
            convert: count(s.convert),
            remux: count(s.remux),
            skip: count(s.skip),
            refuse: count(s.refuse),
            done: count(s.done),
            failed: count(s.failed),
            not_worth: count(s.not_worth),
            postponed: count(s.postponed),
            changed: count(s.changed),
            bytes_before: s.bytes_before,
            bytes_after: s.bytes_after,
            est_bytes: s.est_bytes,
            est_seconds: s.est_sec,
            needs_bytes: bytes(s.needs_bytes),
            drives: s
                .drives
                .into_iter()
                .map(|d| api::ConversionDrive {
                    folder: d.folder,
                    free: d.free.map(bytes),
                    needs: bytes(d.needs),
                    enough: d.enough,
                })
                .collect(),
        },
    })
}

fn file(f: ConvertedFile) -> Result<api::ConversionFile, Problem> {
    Ok(api::ConversionFile {
        id: f.id.to_string(),
        run: f.run.to_string(),
        item: f.item.to_string(),
        part: i32::try_from(f.part).unwrap_or(0),
        state: told(&f.state)?,
        path: f.path.to_string_lossy().into_owned(),
        message: f.message,
        bytes_before: f.size_before,
        bytes_after: f.size_after,
        made_path: f.made.map(|p| p.to_string_lossy().into_owned()),
        kept_path: f.kept.map(|r| r.moved.to_string_lossy().into_owned()),
        plan: f.plan.map(plan).transpose()?,
    })
}

fn files(all: Vec<ConvertedFile>) -> Result<Vec<api::ConversionFile>, Problem> {
    all.into_iter().map(file).collect()
}

fn library(l: &wms_core::Library, b: ConvertBlock) -> Result<api::ConversionLibrary, Problem> {
    Ok(api::ConversionLibrary {
        id: l.id.to_string(),
        name: l.name.clone(),
        kind: l.kind.word().to_owned(),
        items: b.items,
        read_only: b.read_only,
        policy: told(&b.rule.policy)?,
        output: told(&b.rule.output)?,
        allow_writes: b.rule.allow_writes,
        auto: b.rule.auto,
        saved: b.rule.saved,
        blocked: b.blocked.map(str::to_owned),
    })
}

/// What a run says of who asked for it.
fn called(viewer: &Viewer) -> String {
    viewer.account.display_name.clone().unwrap_or_else(|| viewer.account.name.clone())
}

/// A library a list is kept to: none for all of them.
fn only(library: Option<&str>) -> Result<Option<i64>, Problem> {
    library.filter(|l| !l.is_empty()).map(number).transpose()
}

impl App {
    /// What converts, or why there is nothing to convert with.
    async fn converter(&self) -> Result<(Arc<Engine>, Arc<ConvertHooks>), Problem> {
        let ready = self.scan.shared.convert_ready().await;
        ready.cloned().ok_or_else(|| unavailable("FFmpeg isn't available here, so nothing can be converted."))
    }

    async fn saves_beside(&self) -> Result<bool, Problem> {
        Ok(self.core.settings().await.map_err(problem)?.save_metadata)
    }

    async fn conversion_library(&self, id: i64) -> Result<(wms_core::Library, ConvertBlock), Problem> {
        let all = self.core.libraries_for_server().await.map_err(problem)?;
        let found = all.into_iter().find(|l| l.id == id).ok_or_else(Problem::not_found)?;
        let block = self.library.convert_standing(id, self.saves_beside().await?).await.map_err(library_problem)?;
        Ok((found, block))
    }

    async fn begin_conversion(
        &self,
        caller: &Caller,
        library_id: i64,
        body: api::ConversionStart,
    ) -> Result<api::ConversionStarted, Problem> {
        let (found, block) = self.conversion_library(library_id).await?;
        let viewer = caller.viewer()?;
        let mut ask = RunAsk {
            library: library_id,
            items: body.items.unwrap_or_default().iter().map(|i| number(i)).collect::<Result<_, _>>()?,
            policy: block.rule.policy.clone(),
            output: block.rule.output,
            dry: body.dry,
            auto: false,
            by: called(viewer),
        };
        if body.dry {
            // A recipe can be tried out before it is saved.
            ask.policy = recipe(body.policy.as_ref(), &block.rule.policy)?;
            if let Some(output) = body.output {
                ask.output = told(&output)?;
            }
        } else if !block.rule.saved {
            // What happened can then always be found from what is set.
            return Err(library_problem(wms_library::Error::Conflict(
                "Save what this library's files should become first.".into(),
            )));
        } else if body.policy.is_some() || body.output.is_some() {
            return Err(invalid("Only a dry run can try a recipe that isn't saved.", "/policy"));
        }
        self.run_conversion(viewer, found, ask).await
    }

    /// Starts again a run that failed or was stopped, with the recipe it had, for the titles it didn't finish. Gives the
    /// number of its new task.
    pub(super) async fn convert_again(&self, viewer: &Viewer, run: i64) -> Result<i64, Problem> {
        let old = self.library.convert_run(run).await.map_err(library_problem)?;
        let items = self.library.convert_unfinished(&old).await.map_err(library_problem)?;
        if items.is_empty() {
            return Err(library_problem(wms_library::Error::Conflict("Every file of that conversion is done.".into())));
        }
        let (found, block) = self.conversion_library(old.library_id).await?;
        // Originals are deleted only while the library's own rule still says so.
        let output = if old.output == Output::Replace { block.rule.output } else { old.output };
        let ask = RunAsk {
            library: old.library_id,
            items,
            policy: old.policy,
            output,
            dry: old.dry,
            auto: false,
            by: called(viewer),
        };
        let started = self.run_conversion(viewer, found, ask).await?;
        number(&started.task)
    }

    async fn run_conversion(
        &self,
        viewer: &Viewer,
        found: wms_core::Library,
        ask: RunAsk,
    ) -> Result<api::ConversionStarted, Problem> {
        let (engine, hooks) = self.converter().await?;
        let dry = ask.dry;
        let begun = self.library.convert_begin(ask, self.saves_beside().await?).await.map_err(library_problem)?;
        let title =
            if dry { format!("Checking {} for conversion", found.name) } else { format!("Converting {}", found.name) };
        let id = begun.id;
        let spec = TaskSpec {
            key: Some(id.to_string()),
            by: Some(viewer.account.id),
            library: Some((found.id, found.name)),
            retry: Some(Retry::Conversion { run: id }),
            ..TaskSpec::new("convert-library", title)
        };
        let store = self.library.clone();
        let work = move |progress: wms_core::Progress| async move {
            let control = RunControl::new();
            let asked = control.clone();
            let went = store
                .convert_go(&engine, &hooks, begun, control, move |news| {
                    if progress.check().is_err() {
                        asked.cancel();
                    }
                    progress.report(None, news.detail);
                    if news.total > 0 {
                        let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
                        progress.report_count(count(news.done), count(news.total), "files");
                    }
                })
                .await;
            match went {
                Ok(r) if r.state == RunState::Cancelled => Err(Unfinished::Cancelled),
                Ok(r) => Ok(r.summary.words(dry)),
                Err(e) => Err(Unfinished::Failed(e.to_string())),
            }
        };
        let task = self.core.start_task(spec, work).await.map_err(problem)?;
        Ok(api::ConversionStarted { run: id.to_string(), task: task.id.to_string() })
    }
}

impl ConversionsApi for App {
    async fn get_conversion_options(&self, _: Caller) -> Outcome<api::ConversionOptions> {
        let (engine, _) = self.converter().await?;
        let env = engine.env(self.saves_beside().await?).await;
        let made = |software: &str, codec: &str| {
            let codec = format!("{codec}_");
            env.encoders.contains(software) || env.hardware.iter().any(|h| h.starts_with(&codec))
        };
        let mut hardware: Vec<String> = env.hardware.iter().map(|h| hardware_family(h).to_string()).collect();
        hardware.sort();
        hardware.dedup();
        let presets = presets()
            .into_iter()
            .map(|p| {
                Ok(api::ConversionPreset {
                    id: told(&p.id)?,
                    name: p.name.into(),
                    summary: p.summary.into(),
                    details: p.details.into_iter().map(str::to_owned).collect(),
                    cost: p.cost.into(),
                    policy: told(&p.policy)?,
                })
            })
            .collect::<Result<_, Problem>>()?;
        Ok(api::ConversionOptions {
            presets,
            outputs: [Output::Keep, Output::Replace, Output::Beside].iter().map(told).collect::<Result<_, _>>()?,
            save_metadata: env.sidecars,
            capabilities: api::ConversionCapabilities {
                h264: made("libx264", "h264"),
                hevc: made("libx265", "hevc"),
                av1: made("libsvtav1", "av1"),
                opus: env.encoders.contains("libopus"),
                tone_map: (env.has_filter)("zscale") && (env.has_filter)("tonemap"),
                burn_text: (env.has_filter)("subtitles"),
                hardware,
                cores: std::thread::available_parallelism().map_or(1, |n| i32::try_from(n.get()).unwrap_or(i32::MAX)),
            },
        }
        .into())
    }

    async fn get_conversion_settings(&self, _: Caller) -> Outcome<api::ConversionSettings> {
        Ok(told::<_, api::ConversionSettings>(&self.library.convert_settings().await.map_err(library_problem)?)?.into())
    }

    async fn set_conversion_settings(
        &self,
        _: Caller,
        body: api::ConversionSettingsChange,
    ) -> Outcome<api::ConversionSettings> {
        let now = self.library.convert_settings().await.map_err(library_problem)?;
        let new: Settings = changed(&now, &body, "")?;
        let saved = self.library.convert_settings_save(new).await.map_err(library_problem)?;
        // A run that is going follows them from its next look.
        if let Some((engine, _)) = self.scan.shared.convert.get() {
            engine.set_settings(saved.clone());
        }
        Ok(told::<_, api::ConversionSettings>(&saved)?.into())
    }

    async fn list_conversion_libraries(&self, _: Caller) -> Outcome<api::ConversionLibraries> {
        let save = self.saves_beside().await?;
        let mut libraries = Vec::new();
        for l in self.core.libraries_for_server().await.map_err(problem)? {
            match self.library.convert_standing(l.id, save).await {
                Ok(block) => libraries.push(library(&l, block)?),
                // It holds no video files, or was deleted meanwhile.
                Err(wms_library::Error::Invalid { .. } | wms_library::Error::NotFound) => {}
                Err(e) => return Err(library_problem(e)),
            }
        }
        Ok(api::ConversionLibraries { libraries }.into())
    }

    async fn set_conversion_rule(
        &self,
        caller: Caller,
        library_id: String,
        body: api::ConversionRule,
    ) -> Outcome<api::ConversionLibrary> {
        let id = number(&library_id)?;
        let (_, block) = self.conversion_library(id).await?;
        let mut rule = block.rule;
        let output: Output = told(&body.output)?;
        let policy = recipe(Some(&body.policy), &rule.policy)?;
        // This deletes people's files.
        if output == Output::Replace && rule.output != Output::Replace {
            caller.viewer()?.confirmed().map_err(problem)?;
        }
        rule.policy = policy;
        rule.output = output;
        rule.allow_writes = body.allow_writes;
        rule.auto = body.auto;
        self.library.convert_rule_save(rule).await.map_err(library_problem)?;
        self.choose_read_only(&library_id, body.read_only).await?;
        let (found, block) = self.conversion_library(id).await?;
        Ok(library(&found, block)?.into())
    }

    async fn list_conversion_items(
        &self,
        _: Caller,
        library_id: String,
        q: api::ListConversionItemsQuery,
    ) -> Outcome<api::ConversionItems> {
        let id = number(&library_id)?;
        self.conversion_library(id).await?;
        let found = self
            .library
            .convert_items(id, q.search.as_deref().unwrap_or_default(), ITEMS)
            .await
            .map_err(library_problem)?;
        let items = found
            .into_iter()
            .map(|i| api::ConversionItem { id: i.id.to_string(), title: i.title, kind: i.kind })
            .collect();
        Ok(api::ConversionItems { items }.into())
    }

    async fn preview_conversion(
        &self,
        _: Caller,
        library_id: String,
        body: api::ConversionTry,
    ) -> Outcome<api::ConversionPreview> {
        let (engine, _) = self.converter().await?;
        let id = number(&library_id)?;
        let rule = self.conversion_library(id).await?.1.rule;
        let policy = recipe(body.policy.as_ref(), &rule.policy)?;
        let sidecars = self.saves_beside().await? || rule.allow_writes;
        let looked = self.library.convert_look(&engine, id, number(&body.item)?, &policy, sidecars).await;
        let (item, parts) = looked.map_err(library_problem)?;
        let parts = parts
            .into_iter()
            .map(|p| {
                Ok(api::ConversionPreviewPart {
                    path: p.path.to_string_lossy().into_owned(),
                    bytes: p.size,
                    seconds: p.duration,
                    plan: plan(p.plan)?,
                })
            })
            .collect::<Result<_, Problem>>()?;
        Ok(api::ConversionPreview { item: item.id.to_string(), title: item.title, parts }.into())
    }

    async fn sample_conversion(
        &self,
        _: Caller,
        library_id: String,
        body: api::ConversionTry,
    ) -> Outcome<api::ConversionSample> {
        let (engine, hooks) = self.converter().await?;
        let id = number(&library_id)?;
        let rule = self.conversion_library(id).await?.1.rule;
        let policy = recipe(body.policy.as_ref(), &rule.policy)?;
        let sidecars = self.saves_beside().await? || rule.allow_writes;
        let work = self.scan.shared.meta_dir.with_file_name("convert-samples");
        let item = number(&body.item)?;
        let tried = self.library.convert_try(&engine, &hooks, id, item, &policy, sidecars, &work).await;
        let s = tried.map_err(library_problem)?;
        Ok(api::ConversionSample {
            seconds: s.seconds,
            took: s.took,
            speed: s.speed,
            bytes: s.bytes,
            est_file_bytes: s.est_bytes,
            est_file_seconds: s.est_sec,
        }
        .into())
    }

    async fn start_conversion(
        &self,
        caller: Caller,
        library_id: String,
        body: api::ConversionStart,
    ) -> Outcome<api::ConversionStarted> {
        Ok(self.begin_conversion(&caller, number(&library_id)?, body).await?.into())
    }

    async fn list_conversion_runs(&self, _: Caller, q: api::ListConversionRunsQuery) -> Outcome<api::ConversionRuns> {
        let found = self.library.convert_runs_newest(only(q.library.as_deref())?, RUNS).await;
        let runs = found.map_err(library_problem)?.into_iter().map(run).collect::<Result<_, _>>()?;
        Ok(api::ConversionRuns { runs }.into())
    }

    async fn get_conversion_run(&self, _: Caller, run_id: String) -> Outcome<api::ConversionRun> {
        Ok(run(self.library.convert_run(number(&run_id)?).await.map_err(library_problem)?)?.into())
    }

    async fn list_conversion_files(
        &self,
        _: Caller,
        run_id: String,
        q: api::ListConversionFilesQuery,
    ) -> Outcome<api::ConversionFiles> {
        let state: Option<FileState> = q.state.as_ref().map(told).transpose()?;
        let limit = q.limit.and_then(|l| u32::try_from(l).ok()).unwrap_or(100);
        let offset = q.offset.and_then(|o| u32::try_from(o).ok()).unwrap_or(0);
        let found = self.library.convert_files(number(&run_id)?, state, limit, offset).await;
        let (found, total) = found.map_err(library_problem)?;
        Ok(api::ConversionFiles { files: files(found)?, total }.into())
    }

    async fn list_conversion_leftovers(
        &self,
        _: Caller,
        q: api::ListConversionLeftoversQuery,
    ) -> Outcome<api::ConversionLeftovers> {
        let found = self.library.convert_leftovers(only(q.library.as_deref())?, LEFTOVERS).await;
        let (found, total_bytes) = found.map_err(library_problem)?;
        Ok(api::ConversionLeftovers { files: files(found)?, total_bytes }.into())
    }

    async fn undo_conversion(&self, _: Caller, file_id: String) -> Outcome<()> {
        let (engine, hooks) = self.converter().await?;
        self.library.convert_undo(&engine, &hooks, number(&file_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn use_converted_copy(&self, _: Caller, file_id: String) -> Outcome<()> {
        let (engine, hooks) = self.converter().await?;
        self.library.convert_use_copy(&engine, &hooks, number(&file_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn delete_conversion_leftover(&self, _: Caller, file_id: String) -> Outcome<()> {
        let (engine, _) = self.converter().await?;
        self.library.convert_delete_leftover(&engine, number(&file_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }
}
