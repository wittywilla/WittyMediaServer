// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The reset page: starting the server's data over, and the copies earlier resets kept. Administrators only. A running
//! server has its files open, so a reset is written down here and carried out at the next start (`wms_backup::reset`).

use std::path::PathBuf;

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::ResetApi};
use wms_backup::{self as backup, reset};

use super::*;
use crate::{App, Caller};

fn mode(m: reset::Mode) -> ResetMode {
    match m {
        reset::Mode::KeepCopy => ResetMode::KeepCopy,
        reset::Mode::Delete => ResetMode::Delete,
        reset::Mode::Restore => ResetMode::Restore,
    }
}

/// The folders set elsewhere a reset would clear, or why this install can't be reset. It reads the database.
fn allowed(folders: &reset::Folders) -> Result<Vec<PathBuf>, backup::Error> {
    reset::check(folders, &backup::commands::library_folders(&folders.data))
}

impl App {
    fn reset_folders(&self) -> Result<reset::Folders, Problem> {
        self.reset.clone().ok_or_else(|| unavailable("Reset isn't available on this server."))
    }

    /// Nothing that a restart would cut off may be going on.
    fn nothing_running(&self) -> Result<(), &'static str> {
        if self.backup.as_ref().is_some_and(backup::Service::busy) {
            return Err("A backup or restore is running. Wait for it to finish.");
        }
        if self.repair.as_ref().is_some_and(wms_diag::doctor::Service::busy) {
            return Err("A check or repair is running. Wait for it to finish.");
        }
        Ok(())
    }
}

impl ResetApi for App {
    async fn get_reset(&self, caller: Caller) -> Outcome<ResetView> {
        let folders = self.reset_folders()?;
        let two_factor = caller.viewer()?.account.two_factor;
        let running = self.nothing_running().err();
        let view = tokio::task::spawn_blocking(move || {
            let (outside, blocked) = match allowed(&folders) {
                Ok(outside) => (outside, running.map(str::to_owned)),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            let data = &folders.data;
            ResetView {
                data_dir: data.to_string_lossy().into_owned(),
                outside: outside.into_iter().map(|p| p.to_string_lossy().into_owned()).collect(),
                copies: reset::copies(data)
                    .into_iter()
                    .map(|c| ResetCopy {
                        name: c.name,
                        at: when(c.at),
                        bytes: i64::try_from(c.bytes).unwrap_or(i64::MAX),
                    })
                    .collect(),
                pending: reset::pending(data).map(|r| ResetWaiting {
                    mode: mode(r.mode),
                    copy: Some(r.copy).filter(|c| !c.is_empty()),
                    at: when(r.at),
                }),
                last: reset::last(data).map(|r| ResetOutcome {
                    ok: r.ok,
                    mode: mode(r.mode),
                    copy: Some(r.copy).filter(|c| !c.is_empty()),
                    error: Some(r.error).filter(|c| !c.is_empty()),
                    notes: r.notes,
                    at: when(r.at),
                }),
                can_restart: true,
                two_factor,
                blocked,
            }
        })
        .await
        .map_err(|e| Problem::internal(&e))?;
        Ok(view.into())
    }

    async fn request_reset(&self, caller: Caller, body: ResetAsk) -> Outcome<Restarting> {
        let folders = self.reset_folders()?;
        if body.confirm != "RESET" {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "Type RESET to confirm")
                .detail("The confirmation must be exactly RESET.")
                .field("/confirm"));
        }
        caller.viewer()?.confirmed().map_err(problem)?;
        self.nothing_running()
            .map_err(|why| Problem::new(StatusCode::CONFLICT, "busy", "Something is running").detail(why))?;
        let mode = if body.delete { reset::Mode::Delete } else { reset::Mode::KeepCopy };
        tokio::task::spawn_blocking(move || {
            let outside = allowed(&folders)?;
            reset::ask(&folders.data, reset::Request::new(mode, outside))
        })
        .await
        .map_err(|e| Problem::internal(&e))?
        .map_err(|e| match e {
            backup::Error::Failed(words) => {
                Problem::new(StatusCode::CONFLICT, "reset_blocked", "This server can't be reset as it's set up")
                    .detail(words)
            }
            other => Problem::internal(&other),
        })?;
        tracing::warn!(by = caller.viewer()?.account.id, delete = body.delete, "the server was asked to start over");
        self.restart_soon(wms_instance::StopReason::RestartSetting, "resetting the server");
        Ok(Restarting { restarting: true }.into())
    }

    async fn delete_reset_copy(&self, caller: Caller, name: String) -> Outcome<()> {
        let folders = self.reset_folders()?;
        caller.viewer()?.confirmed().map_err(problem)?;
        let which = name.clone();
        tokio::task::spawn_blocking(move || reset::delete_copy(&folders.data, &which))
            .await
            .map_err(|e| Problem::internal(&e))?
            .map_err(|e| match e {
                backup::Error::Failed(_) => Problem::not_found(),
                other => Problem::internal(&other),
            })?;
        tracing::warn!(copy = %name, by = caller.viewer()?.account.id, "a copy from a reset was deleted");
        Ok(().into())
    }

    async fn cancel_reset(&self, caller: Caller) -> Outcome<Cancelled> {
        let folders = self.reset_folders()?;
        let cancelled = reset::cancel(&folders.data).map_err(|e| Problem::internal(&e))?;
        if cancelled {
            tracing::info!(by = caller.viewer()?.account.id, "a waiting reset was taken back");
        }
        Ok(Cancelled { cancelled }.into())
    }
}
