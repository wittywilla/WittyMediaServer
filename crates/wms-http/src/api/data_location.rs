// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the server keeps its data, and moving it. The move itself happens at the next start (`wms_instance::movedata`).

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

use http::StatusCode;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::DataLocationApi};
use wms_config::DataFrom;
use wms_instance::{StopReason, datahome, movedata};

use super::*;
use crate::{App, Caller, KeptPlace};

fn text(path: &Path) -> String {
    path.display().to_string()
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn free(path: &Path) -> Option<u64> {
    wms_diag::machine::free_bytes(movedata::nearest_existing(path))
}

fn refused(why: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "folder_refused", "That folder can't be used").detail(why).field("/path")
}

fn conflict(why: &str) -> Problem {
    Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(why)
}

fn result(last: movedata::MoveResult) -> DataMoveResult {
    DataMoveResult {
        from: text(&last.from),
        to: text(&last.to),
        ok: last.ok,
        files: count(last.files),
        bytes: count(last.bytes),
        error: Some(last.error).filter(|e| !e.is_empty()),
    }
}

/// Reading folders takes a while on a slow drive, so it has a thread of its own.
async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Problem> {
    tokio::task::spawn_blocking(work).await.map_err(|e| Problem::internal(&e))
}

impl KeptPlace {
    /// What decided the folder: a choice made since the start counts.
    fn from(&self) -> DataFrom {
        if self.chosen.load(Ordering::Relaxed) { DataFrom::Pointer } else { self.place.from }
    }

    fn synced(&self, path: &Path) -> Option<String> {
        wms_config::synced_by(&self.place.environment, path).map(Into::into)
    }

    /// Setup asks where to keep the data on a computer with a desktop, while nothing chose and there is no library.
    fn ask(&self) -> bool {
        self.place.desktop
            && self.from() == DataFrom::Default
            && wms_backup::commands::library_folders(&self.place.data).is_empty()
    }

    fn view(&self) -> DataLocation {
        let place = &self.place;
        let movable = datahome::movable(self.from());
        let (files, bytes) = movedata::footprint(&place.data);
        let option = |p: datahome::Place| {
            let real = !p.path.as_os_str().is_empty();
            DataPlaceOption {
                choice: match p.choice {
                    datahome::Choice::Documents => DataPlaceChoice::Documents,
                    datahome::Choice::Install => DataPlaceChoice::Install,
                },
                free_bytes: free(&p.path).filter(|_| real).map(count),
                synced_by: self.synced(&p.path),
                path: text(&p.path),
                available: p.available,
                why: Some(p.why).filter(|w| !w.is_empty()),
                current: p.current,
            }
        };
        DataLocation {
            path: text(&place.data),
            movable: movable.is_ok(),
            why: movable.err().map(Into::into),
            ask: self.ask(),
            files: count(files),
            bytes: count(bytes),
            synced_by: self.synced(&place.data),
            options: if movable.is_ok() { place.options().into_iter().map(option).collect() } else { Vec::new() },
            chosen_by: Some(super::upkeep_extra::chosen_by(self.from())),
            apart: place.apart.iter().map(|p| text(p)).collect(),
            waiting: movedata::pending(&place.data).map(|r| text(&r.to)),
            last: movedata::last(&place.data).map(result),
            old: movedata::old_copy(&place.data).map(|m| text(&m.from)),
        }
    }

    /// The folder a choice means, or why it can't be had.
    fn target(&self, choice: DataPlaceChoice, path: Option<&str>) -> Result<PathBuf, String> {
        let offered = match choice {
            DataPlaceChoice::Documents => datahome::Choice::Documents,
            DataPlaceChoice::Install => datahome::Choice::Install,
            DataPlaceChoice::Custom => {
                let path = Path::new(path.unwrap_or_default().trim());
                // The parts put together again, without a slash at the end or a `.` between.
                return match path.is_absolute() {
                    true => Ok(path.components().collect()),
                    false => Err("Type the folder's whole path.".into()),
                };
            }
            // The contract's checks have refused it already.
            DataPlaceChoice::Unknown => return Err("There's no such place.".into()),
        };
        match self.place.options().into_iter().find(|o| o.choice == offered) {
            Some(o) if o.available => Ok(o.path),
            Some(o) => Err(o.why),
            None => Err("There's no such place.".into()),
        }
    }

    /// Why the data can't move to `to`, when it can't.
    fn problem(&self, to: &Path) -> Option<String> {
        let data = &self.place.data;
        movedata::check_target(data, to).or_else(|| movedata::no_room(to, movedata::footprint(data).1, free(to)))
    }
}

impl App {
    fn kept_place(&self) -> Result<Arc<KeptPlace>, Problem> {
        self.place.clone().ok_or_else(|| super::unavailable("This server can't say where its data is"))
    }

    /// Refuses a path on another machine from an administrator who isn't at the server's own computer.
    pub(super) fn admin_path(&self, caller: &Caller, path: &str, field: &str) -> Result<(), Problem> {
        if self.allow_network_paths || caller.origin.here || !crate::place::other_machine(path) {
            return Ok(());
        }
        Err(Problem::new(StatusCode::BAD_REQUEST, "other_machine", "That folder is on another machine")
            .detail(
                "The server would sign in there with its own account, so it can't be chosen from this device. Choose it \
                 on the server's own computer, give it a drive letter or mount it on the server, or, if this is your \
                 own storage, set allow-network-paths in the server's config file.",
            )
            .field(field))
    }
}

impl DataLocationApi for App {
    async fn get_data_location(&self, _: Caller) -> Outcome<DataLocation> {
        let kept = self.kept_place()?;
        Ok(off_thread(move || kept.view()).await?.into())
    }

    async fn check_data_location(&self, caller: Caller, body: DataChoice) -> Outcome<DataTarget> {
        let kept = self.kept_place()?;
        self.admin_path(&caller, body.path.as_deref().unwrap_or_default(), "/path")?;
        let target = move || match kept.target(body.choice, body.path.as_deref()) {
            Ok(to) => {
                let current = datahome::same(&to, &kept.place.data);
                DataTarget {
                    problem: if current { None } else { kept.problem(&to) },
                    current,
                    free_bytes: free(&to).map(count),
                    synced_by: kept.synced(&to),
                    path: text(&to),
                }
            }
            Err(why) => DataTarget {
                path: body.path.unwrap_or_default(),
                problem: Some(why),
                current: false,
                free_bytes: None,
                synced_by: None,
            },
        };
        Ok(off_thread(target).await?.into())
    }

    async fn move_data(&self, caller: Caller, body: DataChoice) -> Outcome<DataMove> {
        let kept = self.kept_place()?;
        self.admin_path(&caller, body.path.as_deref().unwrap_or_default(), "/path")?;
        let by = caller.viewer()?.account.id;
        let done = off_thread(move || {
            datahome::movable(kept.from()).map_err(conflict)?;
            let data = &kept.place.data;
            let to = kept.target(body.choice, body.path.as_deref()).map_err(|why| refused(&why))?;
            if datahome::same(&to, data) {
                // Only the choice is new: it's remembered, so that setup doesn't ask again.
                let choice = match body.choice {
                    DataPlaceChoice::Documents => wms_config::Choice::Documents,
                    DataPlaceChoice::Install => wms_config::Choice::Install,
                    DataPlaceChoice::Custom => wms_config::Choice::Custom,
                    DataPlaceChoice::Unknown => return Err(refused("There's no such place.")),
                };
                let pointer = wms_config::Pointer { data_dir: data.clone(), choice: Some(choice), at: 0 };
                wms_config::write_pointer(&kept.place.environment, pointer).map_err(|e| Problem::internal(&e))?;
                kept.chosen.store(true, Ordering::Relaxed);
                // A move asked for earlier would take the data away from the folder just chosen.
                movedata::cancel(data).map_err(|e| Problem::internal(&e))?;
                tracing::info!(folder = %data.display(), by, "the data folder stays where it is");
                return Ok(DataMove { restarting: false, path: text(data) });
            }
            if let Some(why) = kept.problem(&to) {
                return Err(refused(&why));
            }
            let request = movedata::Request { to: to.clone(), keep_old: !kept.ask() };
            movedata::ask(data, &request).map_err(|e| Problem::internal(&e))?;
            tracing::warn!(from = %data.display(), to = %to.display(), keep_old = request.keep_old, by,
                "the data folder moves when the server starts again");
            Ok(DataMove { restarting: true, path: text(&to) })
        })
        .await??;
        if done.restarting {
            self.restart_soon(StopReason::RestartSetting, "moving the data folder");
        }
        Ok(done.into())
    }

    async fn cancel_data_move(&self, _: Caller) -> Outcome<Cancelled> {
        let cancelled = movedata::cancel(&self.kept_place()?.place.data).map_err(|e| Problem::internal(&e))?;
        Ok(Cancelled { cancelled }.into())
    }

    async fn delete_old_data(&self, caller: Caller) -> Outcome<OldDataDeleted> {
        let kept = self.kept_place()?;
        caller.viewer()?.confirmed().map_err(problem)?;
        let old =
            off_thread(move || movedata::delete_old(&kept.place.data)).await?.map_err(|e| conflict(&e.to_string()))?;
        tracing::info!(folder = %old.display(), by = caller.viewer()?.account.id, "the old copy of the data was deleted");
        Ok(OldDataDeleted { path: text(&old) }.into())
    }

    async fn get_data_move_progress(&self, _: Caller) -> Outcome<DataMoveProgress> {
        let data = self.kept_place()?.place.data.clone();
        Ok(DataMoveProgress {
            moving: false,
            done: None,
            total: None,
            last: movedata::last(&data).map(result),
            path: Some(text(&data)),
        }
        .into())
    }
}
