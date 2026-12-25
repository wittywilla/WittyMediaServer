// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Books read aloud: the sound a person sends, kept as one file every device plays, and the page turns with it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::response::Response;
use http::{HeaderValue, StatusCode, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, rt::Upload, server::ReadAloudApi};
use wms_core::{Feature, Role as CoreRole, Viewer};
use wms_library as lib;
use wms_media::{Tools, proc};

use super::canvas::{Sent, receive};
use super::{library_problem, number, problem, when};
use crate::{App, Caller};

/// The longest one that is kept.
const MOST_HOURS: u32 = 6;
/// How long making one may take.
const MOST_WORK: Duration = Duration::from_secs(20 * 60);
/// A half-made file this old was left by an earlier run.
const LEFT_BEHIND: Duration = Duration::from_secs(6 * 3600);

fn told(a: lib::ReadAloud) -> ReadAloud {
    ReadAloud {
        id: a.id.to_string(),
        name: a.name,
        mine: a.mine,
        for_everyone: a.for_everyone,
        duration_ms: (!a.file.is_empty()).then_some(a.duration_ms),
        turns: a.turns.into_iter().map(|t| PageTurn { at_ms: t.at_ms, position_ms: t.position_ms }).collect(),
        created_at: when(a.created_at),
    }
}

/// Whether this person may leave something for everyone: as with comments, not a child's profile.
fn may_share(viewer: &Viewer) -> bool {
    viewer.account.role != CoreRole::Child && viewer.limits.can(Feature::Comments)
}

fn change(viewer: &Viewer, body: ReadAloudEdit) -> Result<lib::ReadAloudChange, Problem> {
    if body.for_everyone == Some(true) && !may_share(viewer) {
        return Err(Problem::new(StatusCode::FORBIDDEN, "not_allowed", "This profile can't share it with everyone")
            .detail("It can still be kept for this profile."));
    }
    let turn = |t: PageTurn| lib::Turn { at_ms: t.at_ms, position_ms: t.position_ms };
    Ok(lib::ReadAloudChange {
        name: body.name,
        for_everyone: body.for_everyone,
        turns: body.turns.map(|all| all.into_iter().map(turn).collect()),
    })
}

/// Makes the sound as it is kept: one voice, evenly loud, able to start anywhere, and without what the recorder wrote
/// about itself or the place.
async fn make(tools: &Tools, sent: &Path, out: &Path) -> Result<(), wms_media::MediaError> {
    let mut args = proc::args(["-v", "error", "-nostdin", "-y"]);
    args.extend(wms_media::formats::file_input(sent));
    args.extend(proc::args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1", "-t"]));
    args.push((MOST_HOURS * 3600).to_string().into());
    args.extend(proc::args(["-af", "loudnorm=I=-18:TP=-2:LRA=11", "-ar", "48000", "-ac", "1"]));
    args.extend(proc::args(["-c:a", "aac", "-b:a", "80k", "-movflags", "+faststart", "-f", "mp4"]));
    args.push(out.as_os_str().to_owned());
    let opts = proc::RunOptions { low_priority: true, timeout: Some(MOST_WORK), ..Default::default() };
    proc::run_checked(&tools.ffmpeg, &args, &opts).await.map(|_| ())
}

impl App {
    /// A new file's name in the folder they are kept in.
    async fn read_aloud_name(&self) -> Result<String, Problem> {
        tokio::fs::create_dir_all(&self.read_aloud_dir).await.map_err(|e| Problem::internal(&e))?;
        let mut mark = [0u8; 16];
        getrandom::fill(&mut mark).map_err(|e| Problem::internal(&e))?;
        Ok(format!("{:032x}", u128::from_ne_bytes(mark)))
    }

    fn read_aloud_file(&self, name: &str) -> PathBuf {
        self.read_aloud_dir.join(name)
    }

    /// Removes the sound of what is gone: with its book, its account or by hand.
    pub(crate) async fn sweep_read_alouds(&self) {
        let Ok(mut dir) = tokio::fs::read_dir(&self.read_aloud_dir).await else { return };
        // Looked at before the library, so one that is being kept meanwhile isn't taken for left over.
        let mut there = Vec::new();
        while let Ok(Some(entry)) = dir.next_entry().await {
            let old = entry.metadata().await.ok().and_then(|m| m.modified().ok()?.elapsed().ok());
            there.push((entry.file_name().to_string_lossy().into_owned(), old.is_some_and(|age| age > LEFT_BEHIND)));
        }
        let Ok(wanted) = self.library.read_aloud_files().await else { return };
        for (name, old) in there {
            if old && !wanted.contains(&name) {
                let _ = tokio::fs::remove_file(self.read_aloud_file(&name)).await;
            }
        }
    }
}

impl ReadAloudApi for App {
    async fn list_read_alouds(&self, caller: Caller, item_id: String) -> Outcome<ReadAloudList> {
        let viewer = caller.viewer()?;
        let all = self.library.read_alouds(viewer, number(&item_id)?).await.map_err(library_problem)?;
        Ok(ReadAloudList { read_alouds: all.into_iter().map(told).collect(), may_share: may_share(viewer) }.into())
    }

    async fn begin_read_aloud(&self, caller: Caller, item_id: String, body: ReadAloudEdit) -> Outcome<ReadAloud> {
        let viewer = caller.viewer()?;
        let said = change(viewer, body)?;
        let begun = self.library.begin_read_aloud(viewer, number(&item_id)?, said).await.map_err(library_problem)?;
        Ok(told(begun).into())
    }

    async fn change_read_aloud(
        &self,
        caller: Caller,
        item_id: String,
        read_aloud_id: String,
        body: ReadAloudEdit,
    ) -> Outcome<ReadAloud> {
        let viewer = caller.viewer()?;
        let said = change(viewer, body)?;
        let (item, id) = (number(&item_id)?, number(&read_aloud_id)?);
        Ok(told(self.library.change_read_aloud(viewer, item, id, said).await.map_err(library_problem)?).into())
    }

    async fn delete_read_aloud(&self, caller: Caller, item_id: String, read_aloud_id: String) -> Outcome<()> {
        let (item, id) = (number(&item_id)?, number(&read_aloud_id)?);
        let file = self.library.forget_read_aloud(caller.viewer()?, item, id).await.map_err(library_problem)?;
        if !file.is_empty() {
            let _ = tokio::fs::remove_file(self.read_aloud_file(&file)).await;
        }
        Ok(().into())
    }

    async fn get_read_aloud_sound(&self, caller: Caller, item_id: String, read_aloud_id: String) -> Outcome<Response> {
        let (item, id) = (number(&item_id)?, number(&read_aloud_id)?);
        let found = self.library.read_aloud(caller.viewer()?, item, id).await.map_err(library_problem)?;
        if found.file.is_empty() {
            return Err(Problem::not_found().detail("Its sound wasn't sent yet."));
        }
        let path = self.read_aloud_file(&found.file);
        let mut response = super::ranged::serve(&path, "audio/mp4", caller.range(), None, None).await?;
        let headers = response.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        Ok(response.into())
    }

    async fn send_read_aloud_sound(
        &self,
        caller: Caller,
        item_id: String,
        read_aloud_id: String,
        body: Upload,
    ) -> Outcome<ReadAloud> {
        let viewer = caller.viewer()?;
        let (item, id) = (number(&item_id)?, number(&read_aloud_id)?);
        // Whose it is and whether it waits for its sound, before any of it is taken.
        let found = self.library.read_aloud(viewer, item, id).await.map_err(library_problem)?;
        if !found.mine {
            return Err(Problem::not_found());
        }
        if !found.file.is_empty() {
            return Err(problem(wms_core::Error::Conflict("Its sound is here already.".into())));
        }
        let tools = self.engine()?.tools.clone();
        let name = self.read_aloud_name().await?;
        let sent = Sent(self.read_aloud_file(&format!("{name}.sent.tmp")));
        receive(body, &sent.0).await?;
        let unreadable = || {
            Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unreadable_file", "That sound can't be read")
                .detail("Record it again, or send it in another format.")
        };
        if !tools.probe(&sent.0).await.is_ok_and(|p| p.audio().next().is_some()) {
            return Err(unreadable());
        }
        let made = Sent(self.read_aloud_file(&format!("{name}.made.tmp")));
        if let Err(error) = make(&tools, &sent.0, &made.0).await {
            tracing::warn!(%error, "a book read aloud couldn't be kept");
            return Err(unreadable());
        }
        // A recorder's own file often doesn't say how long it is; the one made from it does.
        let length = tools.probe(&made.0).await.ok().and_then(|p| p.duration_ms).filter(|ms| *ms > 0);
        let Some(length) = length else { return Err(unreadable()) };
        let file = format!("{name}.m4a");
        let to = self.read_aloud_file(&file);
        tokio::fs::rename(&made.0, &to).await.map_err(|e| Problem::internal(&e))?;
        match self.library.keep_read_aloud(viewer, item, id, file, length).await {
            Ok(kept) => Ok(told(kept).into()),
            Err(e) => {
                let _ = tokio::fs::remove_file(&to).await;
                Err(library_problem(e))
            }
        }
    }
}
