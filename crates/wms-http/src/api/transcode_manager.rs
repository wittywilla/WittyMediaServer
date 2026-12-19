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
    Problem::new(StatusCode::CONFLICT, "transcode_manager", e.to_string())
}

fn mapping(m: Mapping) -> api::TranscodeManagerMapping {
    api::TranscodeManagerMapping { library_id: m.library_id, manager_id: m.manager_id, from: m.from, to: m.to }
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
        let key = body.api_key.unwrap_or_default();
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
                .map(|m| Mapping { library_id: m.library_id, manager_id: m.manager_id, from: m.from, to: m.to })
                .collect(),
        };
        Ok(shown(self.library.manager_save(link, &key, clear).await.map_err(library_problem)?))
    }

    pub(super) async fn transcode_manager_test(
        &self,
        viewer: &Viewer,
        body: api::TranscodeManagerTest,
    ) -> Result<api::TranscodeManagerLook, Problem> {
        let key = body.api_key.unwrap_or_default();
        if !key.is_empty() {
            viewer.confirmed().map_err(problem)?;
        }
        let saved = self.library.manager_link().await.map_err(library_problem)?;
        let saved_key = self.library.manager_key().await.map_err(library_problem)?;
        let (address, key) = manager::credentials(&saved, &saved_key, &body.url.unwrap_or_default(), &key);
        let client = Client::new(&address, &key, self.manager_net.clone());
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
        let link = self.library.manager_link().await.map_err(library_problem)?;
        let key = self.library.manager_key().await.map_err(library_problem)?;
        let client = Client::new(&link.url, &key, self.manager_net.clone()).map_err(|e| failed(&e))?;
        let libraries = self.core.libraries_for_server().await.map_err(problem)?;
        let first = libraries
            .into_iter()
            .find(|l| l.id == body.library_id)
            .ok_or_else(Problem::not_found)?
            .folders
            .into_iter()
            .next()
            .unwrap_or_default();
        let all: Vec<SendItem> = self
            .library
            .convert_send_items(body.library_id, &body.items)
            .await
            .map_err(library_problem)?
            .into_iter()
            .map(|(id, path, video)| SendItem { id, path, video })
            .collect();
        let sent = manager::send_to_manager(&link, &client, body.library_id, &first, &all, &body.items);
        let message = tokio::time::timeout(LIMIT, sent).await.map_err(|_| timed_out())?.map_err(|e| failed(&e))?;
        Ok(api::TranscodeManagerSent { message })
    }
}
