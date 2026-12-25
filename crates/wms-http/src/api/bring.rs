// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bringing people's things over from another media server. The file is read by `wms_library::read_brought`, away from
//! the threads that answer requests, and is gone right after. What was read waits in memory for the one administrator
//! who sent it, and never reaches the database unless they take it in.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use wms_api::{Outcome, rt, server::BringApi};
use wms_library as lib;
use wms_modules::UploadMeta;

use super::*;
use crate::{App, Caller};

/// What a ticket is for, so that a file sent for something else can't be read here.
const OP: &str = "bring";
/// The largest file, as the contract says.
const MOST_MB: u64 = 2048;
/// How long what was read waits.
const KEPT: Duration = Duration::from_secs(12 * 3600);
/// The most titles named in each list of a preview.
const NAMED: usize = 500;

/// What was read and waits to be taken in: one for the whole server.
#[derive(Debug, Clone)]
struct Reading {
    id: String,
    account: i64,
    until: Instant,
    brought: Arc<lib::Brought>,
}

/// The reading that waits, and the turn to read: one file at a time, since a large one takes memory.
#[derive(Debug)]
pub(crate) struct Bringing {
    waits: Mutex<Option<Reading>>,
    turn: Arc<tokio::sync::Semaphore>,
}

impl Default for Bringing {
    fn default() -> Self {
        Bringing { waits: Mutex::default(), turn: Arc::new(tokio::sync::Semaphore::new(1)) }
    }
}

impl Bringing {
    /// What waits for this person. One out of time goes.
    fn of(&self, account: i64) -> Option<Reading> {
        let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
        if waits.as_ref().is_some_and(|r| r.until <= Instant::now()) {
            *waits = None;
        }
        waits.clone().filter(|r| r.account == account)
    }

    fn put(&self, reading: Option<Reading>) {
        *self.waits.lock().unwrap_or_else(PoisonError::into_inner) = reading;
    }
}

fn count(n: impl TryInto<i32>) -> i32 {
    n.try_into().unwrap_or(i32::MAX)
}

fn source(word: &str) -> BringSource {
    match word {
        "sections" => BringSource::Sections,
        "items" => BringSource::Items,
        "player" => BringSource::Player,
        "sidecars" => BringSource::Sidecars,
        _ => BringSource::List,
    }
}

fn counts(c: &lib::BroughtCounts) -> BringCounts {
    BringCounts {
        watched: count(c.watched),
        positions: count(c.positions),
        ratings: count(c.ratings),
        lists: count(c.lists),
        listed: count(c.listed),
        accounts: count(c.accounts),
        kept: count(c.kept),
        lists_left: count(c.lists_left),
    }
}

fn unread(error: lib::Unread) -> Problem {
    Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unread", "This file can’t be brought over")
        .detail(error.to_string())
}

fn wrong(field: String, words: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words).field(field)
}

impl App {
    async fn bring_preview(&self, viewer: &core::Viewer, r: &Reading) -> Result<BringPreview, Problem> {
        let came = self.library.match_brought(viewer, Arc::clone(&r.brought)).await.map_err(library_problem)?;
        let each = r.brought.each().into_iter().enumerate().map(|(at, p)| BringPerson {
            person: count(at),
            name: Some(p.name).filter(|n| !n.is_empty()),
            watched: count(p.watched),
            started: count(p.started),
            rated: count(p.rated),
            between: count(p.between),
            lists: count(p.lists),
        });
        let (found_count, missing_count) = (count(came.found.len()), count(came.missing.len()));
        let some = |list: Vec<String>| list.into_iter().take(NAMED).collect();
        Ok(BringPreview {
            reading: r.id.clone(),
            source: source(r.brought.source.word()),
            people: each.collect(),
            shared_lists: count(r.brought.shared_lists()),
            found: some(came.found),
            found_count,
            missing: some(came.missing),
            missing_count,
            names_missing: r.brought.names_missing,
        })
    }

    /// Makes the accounts that were asked for, one after the other. When one can't be made, those before it go again.
    async fn accounts_to_bring_to(
        &self,
        viewer: &core::Viewer,
        people: Vec<BringTo>,
        take: &mut lib::TakeIn,
    ) -> Result<(), Problem> {
        for (at, to) in people.into_iter().enumerate() {
            let place = usize::try_from(to.person).ok().filter(|p| *p < take.accounts.len());
            let place =
                place.ok_or_else(|| wrong(format!("/people/{at}/person"), "Nobody has that place in the file."))?;
            if take.accounts[place].is_some() {
                return Err(wrong(format!("/people/{at}/person"), "Somebody is named twice."));
            }
            let account = match (to.account, to.make) {
                (Some(id), None) => {
                    let known = self.core.accounts(viewer).await.map_err(problem)?;
                    let id = number(&id)?;
                    let known = known.iter().any(|a| a.id == id);
                    known
                        .then_some(id)
                        .ok_or_else(|| wrong(format!("/people/{at}/account"), "There is no such account."))?
                }
                (None, Some(new)) => {
                    let role = match new.role {
                        Role::Adult => core::Role::Adult,
                        Role::Kids => core::Role::Kids,
                        Role::Guest => core::Role::Guest,
                        _ => {
                            return Err(wrong(
                                format!("/people/{at}/make/role"),
                                "Make an administrator under People.",
                            ));
                        }
                    };
                    let password = new.password.map(text);
                    let made = self
                        .core
                        .create_account(viewer, &new.name, role, password, kept_picture(new.picture)?)
                        .await
                        .map_err(|e| {
                            let part = match &e {
                                core::Error::Invalid { field, .. } => field.clone(),
                                _ => "/name".to_owned(),
                            };
                            problem(e).field(format!("/people/{at}/make{part}"))
                        })?;
                    take.made.push(made.id);
                    made.id
                }
                _ => return Err(wrong(format!("/people/{at}"), "Choose an account, or have one made.")),
            };
            take.accounts[place] = Some(account);
        }
        Ok(())
    }

    /// Removes accounts an import made. Returns how many went.
    async fn unmake(&self, viewer: &core::Viewer, accounts: &[i64]) -> i64 {
        let mut gone = 0;
        for id in accounts {
            match self.core.delete_account(viewer, *id).await {
                Ok(()) => gone += 1,
                Err(error) => tracing::warn!(%error, account = id, "an account made for an import couldn't be removed"),
            }
        }
        gone
    }
}

impl BringApi for App {
    async fn get_bring(&self, caller: Caller) -> Outcome<Bring> {
        let viewer = caller.viewer()?;
        let preview = match self.bringing.of(viewer.account.id) {
            Some(reading) => Some(self.bring_preview(viewer, &reading).await?),
            None => None,
        };
        let runs = self.library.brought_runs(viewer).await.map_err(library_problem)?;
        let runs = runs.into_iter().map(|r| BringRun {
            id: r.id.to_string(),
            at: when(r.at),
            source: source(&r.source),
            counts: counts(&r.counts),
            undone_at: r.undone_at.map(when),
        });
        Ok(Bring { preview, runs: runs.collect() }.into())
    }

    async fn forget_bring(&self, caller: Caller) -> Outcome<()> {
        if self.bringing.of(caller.viewer()?.account.id).is_some() {
            self.bringing.put(None);
        }
        Ok(().into())
    }

    async fn send_bring_file(&self, caller: Caller, mut body: rt::Upload) -> Outcome<BringFile> {
        let account = caller.viewer()?.account.id;
        let meta = UploadMeta { content_type: body.kind.clone(), size: 0, name: String::new() };
        match self.keep_upload(account, OP, None, &mut body, MOST_MB, meta).await {
            Ok(file) => Ok(BringFile { file }.into()),
            Err(problem) => Err(body.refuse(problem).await),
        }
    }

    async fn look_at_bring(&self, caller: Caller, body: BringLook) -> Outcome<BringPreview> {
        let viewer = caller.viewer()?;
        let account = viewer.account.id;
        // Every file is taken before anything is said, so that none of them stays behind.
        let taken: Vec<_> = body.files.iter().map(|ticket| self.uploads.take(account, OP, ticket)).collect();
        let files: Option<Vec<_>> = taken.into_iter().collect();
        let files = files.ok_or_else(|| wrong("/files".into(), "The file isn’t here any more. Choose it again."))?;
        let turn = Arc::clone(&self.bringing.turn).try_acquire_owned().map_err(|_| {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "busy", "Another file is being read")
                .detail("Wait until it is done, and choose the file again.")
                .retry_after(Duration::from_secs(30))
        })?;
        let read = tokio::task::spawn_blocking(move || {
            // The turn lasts as long as the reading, also when nobody waits for the answer any more.
            let _turn = turn;
            let paths: Vec<PathBuf> = files.iter().map(|f| f.path().to_owned()).collect();
            let paths: Vec<&std::path::Path> = paths.iter().map(PathBuf::as_path).collect();
            let brought = lib::read_brought(&paths);
            drop(files);
            brought
        });
        let brought = read.await.map_err(|e| Problem::internal(&e))?.map_err(unread)?;
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|e| Problem::internal(&e))?;
        let reading = Reading {
            id: id.iter().map(|b| format!("{b:02x}")).collect(),
            account,
            until: Instant::now() + KEPT,
            brought: Arc::new(brought),
        };
        let preview = self.bring_preview(viewer, &reading).await?;
        self.bringing.put(Some(reading));
        Ok(preview.into())
    }

    async fn take_bring(&self, caller: Caller, body: BringTake) -> Outcome<BringCounts> {
        let viewer = caller.viewer()?;
        viewer.confirmed().map_err(problem)?;
        let reading = self.bringing.of(viewer.account.id).filter(|r| r.id == body.reading).ok_or_else(|| {
            Problem::new(StatusCode::CONFLICT, "forgotten", "The file has to be read again")
                .detail("What was read isn’t here any more. Choose the file again. Nothing was changed.")
        })?;
        let mut take = lib::TakeIn {
            accounts: vec![None; reading.brought.people.len()],
            made: Vec::new(),
            watched: body.watched,
            positions: body.positions,
            ratings: body.ratings,
            lists: body.lists,
        };
        let done = match self.accounts_to_bring_to(viewer, body.people, &mut take).await {
            Ok(()) => {
                let brought = Arc::clone(&reading.brought);
                self.library.take_brought(viewer, brought, take.clone()).await.map_err(library_problem)
            }
            Err(problem) => Err(problem),
        };
        let came = match done {
            Ok(came) => came,
            Err(problem) => {
                self.unmake(viewer, &take.made).await;
                return Err(problem);
            }
        };
        self.bringing.put(None);
        let mut told: Vec<i64> = take.accounts.into_iter().flatten().chain([viewer.account.id]).collect();
        told.sort_unstable();
        told.dedup();
        told.into_iter().for_each(|account| self.core.tell(core::Change::Progress { account }));
        Ok(counts(&came).into())
    }

    async fn undo_bring(&self, caller: Caller, run_id: String) -> Outcome<BringUndone> {
        let viewer = caller.viewer()?;
        let done = self.library.undo_brought(viewer, number(&run_id)?).await.map_err(library_problem)?;
        let gone = self.unmake(viewer, &done.unused).await;
        let left = done.accounts.into_iter().filter(|a| !done.unused.contains(a));
        left.for_each(|account| self.core.tell(core::Change::Progress { account }));
        Ok(BringUndone {
            removed: count(done.removed),
            kept: count(done.kept + done.unused.len() as i64 - gone),
            accounts_removed: count(gone),
        }
        .into())
    }
}
