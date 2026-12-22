// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The connection to a separately installed transcode manager (RT2-032 to RT2-035): its settings, a look at it, and
//! sending it files. The key is kept apart from the settings and is never sent back.

use std::time::Duration;

use axum::http::StatusCode;
use witty_client_api::types as api;
use wms_api::Problem;
use wms_core::Viewer;
use wms_play::convert::manager::{self, Client, Link, ManagerError, Mapping, SendItem};

use super::{library_problem, problem};
use crate::App;

/// How long a look or a send may take.
const LIMIT: Duration = Duration::from_secs(30);

fn failed(e: &ManagerError) -> Problem {
    Problem::new(StatusCode::CONFLICT, "transcode_manager", &e.to_string())
}

fn mapping(m: Mapping) -> api::TranscodeManagerMapping {
    api::TranscodeManagerMapping {
        library_id: m.library_id.to_string(),
        manager_id: m.manager_id,
        from: m.from,
        to: m.to,
    }
}

fn shown(link: Link) -> api::TranscodeManager {
    api::TranscodeManager {
        enabled: link.enabled,
        url: link.url,
        key_set: link.key_set,
        mappings: link.mappings.into_iter().map(mapping).collect(),
    }
}

fn timed_out() -> Problem {
    Problem::new(StatusCode::CONFLICT, "transcode_manager", "The transcode manager took too long to answer")
}

impl App {
    pub(super) async fn transcode_manager(&self) -> Result<api::TranscodeManager, Problem> {
        Ok(shown(self.library.manager_link().await.map_err(library_problem)?))
    }

    pub(super) async fn transcode_manager_save(
        &self,
        viewer: &Viewer,
        body: api::TranscodeManagerSave,
    ) -> Result<api::TranscodeManager, Problem> {
        let key = body.api_key.map(|k| k.expose().to_owned()).unwrap_or_default();
        let clear = body.clear_key.unwrap_or(false);
        if !key.is_empty() || clear {
            viewer.confirmed().map_err(problem)?;
        }
        let link = Link {
            enabled: body.enabled,
            url: body.url,
            key_set: false,
            mappings: body
                .mappings
                .into_iter()
                .map(|m| {
                    let library_id = m.library_id.parse().map_err(|_| {
                        Problem::from(witty_client_api::Invalid::new(
                            "/mappings",
                            "names something that isn't a library",
                        ))
                    })?;
                    Ok(Mapping { library_id, manager_id: m.manager_id, from: m.from, to: m.to })
                })
                .collect::<Result<_, Problem>>()?,
        };
        Ok(shown(self.library.manager_save(link, &key, clear).await.map_err(library_problem)?))
    }

    pub(super) async fn transcode_manager_test(
        &self,
        viewer: &Viewer,
        body: api::TranscodeManagerTest,
    ) -> Result<api::TranscodeManagerLook, Problem> {
        let key = body.api_key.map(|k| k.expose().to_owned()).unwrap_or_default();
        if !key.is_empty() {
            viewer.confirmed().map_err(problem)?;
        }
        let saved = self.library.manager_link().await.map_err(library_problem)?;
        let saved_key = self.library.manager_key().await.map_err(library_problem)?;
        let (address, key) = manager::credentials(&saved, &saved_key, &body.url.unwrap_or_default(), &key);
        let client = Client::new(&address, &key, self.manager_net.0.clone());
        let r = tokio::time::timeout(LIMIT, manager::look(client)).await.map_err(|_| timed_out())?;
        Ok(api::TranscodeManagerLook {
            ok: r.ok,
            error: (!r.error.is_empty()).then_some(r.error),
            version: (!r.version.is_empty()).then_some(r.version),
            status: (!r.status.is_empty()).then_some(r.status),
            nodes: r
                .nodes
                .into_iter()
                .map(|n| api::TranscodeManagerNode {
                    id: n.id,
                    name: n.name,
                    paused: n.paused,
                    workers: n
                        .workers
                        .into_iter()
                        .map(|w| api::TranscodeManagerWorker {
                            id: w.id,
                            file: w.file,
                            percent: w.percent,
                            mode: w.mode,
                            fps: w.fps,
                            eta: w.eta,
                        })
                        .collect(),
                })
                .collect(),
            libraries: r
                .libraries
                .into_iter()
                .map(|l| api::TranscodeManagerLibrary { id: l.id, name: l.name, folder: l.folder })
                .collect(),
        })
    }

    pub(super) async fn transcode_manager_send(
        &self,
        body: api::TranscodeManagerSend,
    ) -> Result<api::TranscodeManagerSent, Problem> {
        let library_id = super::number(&body.library_id)?;
        let link = self.library.manager_link().await.map_err(library_problem)?;
        let key = self.library.manager_key().await.map_err(library_problem)?;
        let client = Client::new(&link.url, &key, self.manager_net.0.clone()).map_err(|e| failed(&e))?;
        let libraries = self.core.libraries_for_server().await.map_err(problem)?;
        let first = libraries
            .into_iter()
            .find(|l| l.id == library_id)
            .ok_or_else(Problem::not_found)?
            .folders
            .into_iter()
            .next()
            .unwrap_or_default();
        let all: Vec<SendItem> = self
            .library
            .convert_send_items(library_id, &body.items)
            .await
            .map_err(library_problem)?
            .into_iter()
            .map(|(id, path, video)| SendItem { id, path, video })
            .collect();
        let sent = manager::send_to_manager(&link, &client, library_id, &first, &all, &body.items);
        let message = tokio::time::timeout(LIMIT, sent).await.map_err(|_| timed_out())?.map_err(|e| failed(&e))?;
        Ok(api::TranscodeManagerSent { message })
    }

    /// The page's save: the form's values, as the page sent them.
    pub(crate) async fn transcode_manager_form(
        &self,
        viewer: &Viewer,
        params: Option<&serde_json::Map<String, serde_json::Value>>,
    ) -> Result<serde_json::Value, Problem> {
        use serde_json::{Value, json};
        if !viewer.is_admin() {
            return Err(Problem::forbidden());
        }
        let empty = serde_json::Map::new();
        let params = params.unwrap_or(&empty);
        // A form may send its values as they are or under `values`.
        let values = params.get("values").and_then(Value::as_object).unwrap_or(params);
        let libraries = self.core.libraries_for_server().await.map_err(problem)?;
        let ids: Vec<i64> = libraries.iter().map(|l| l.id).collect();
        let (link, key, clear) = wms_library_screens::transcode::link_from_form(values, &ids);
        if !key.is_empty() || clear {
            viewer.confirmed().map_err(problem)?;
        }
        match self.library.manager_save(link, &key, clear).await {
            Ok(_) => Ok(json!({"message": "Saved", "tone": "success", "refresh": true})),
            Err(wms_library::Error::Invalid { message, .. }) => Ok(json!({"errors": {"url": message}})),
            Err(e) => Err(library_problem(e)),
        }
    }

    /// The page's Test: what the saved address answers, in a sentence.
    pub(crate) async fn transcode_manager_look(&self, viewer: &Viewer) -> Result<serde_json::Value, Problem> {
        if !viewer.is_admin() {
            return Err(Problem::forbidden());
        }
        let look = self.transcode_manager_test(viewer, api::TranscodeManagerTest { url: None, api_key: None }).await?;
        let busy = look.nodes.iter().flat_map(|n| &n.workers).filter(|w| !w.file.is_empty()).count();
        let (message, tone) = if look.ok {
            let version = look.version.unwrap_or_default();
            let said = format!(
                "It answered{}: {} machine{}, {} file{} being worked on, {} librar{}.",
                if version.is_empty() { String::new() } else { format!(" (version {version})") },
                look.nodes.len(),
                if look.nodes.len() == 1 { "" } else { "s" },
                busy,
                if busy == 1 { "" } else { "s" },
                look.libraries.len(),
                if look.libraries.len() == 1 { "y" } else { "ies" },
            );
            match look.error {
                Some(problem) => (format!("{said} But: {problem}"), "warning"),
                None => (said, "success"),
            }
        } else {
            (look.error.unwrap_or_else(|| "It could not be reached.".into()), "danger")
        };
        Ok(serde_json::json!({"message": message, "tone": tone}))
    }

    /// A page's send: one title (its number), or a whole library to look through (`library-3`).
    pub(crate) async fn transcode_manager_send_item(
        &self,
        viewer: &Viewer,
        item: Option<&str>,
    ) -> Result<serde_json::Value, Problem> {
        if !viewer.is_admin() {
            return Err(Problem::forbidden());
        }
        let item = item.ok_or_else(Problem::not_found)?;
        let (library_id, items) = match item.strip_prefix("library-") {
            Some(id) => (id.parse::<i64>().map_err(|_| Problem::not_found())?, Vec::new()),
            None => {
                let id = item.parse::<i64>().map_err(|_| Problem::not_found())?;
                (self.library.library_of(id).await.map_err(library_problem)?, vec![id])
            }
        };
        let sent = self
            .transcode_manager_send(api::TranscodeManagerSend { library_id: library_id.to_string(), items })
            .await?;
        Ok(serde_json::json!({"message": sent.message, "tone": "success"}))
    }
}
