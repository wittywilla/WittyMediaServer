// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The play queue of a sign-in: what is playing and what comes next. Every change names the version it was made from.

use http::StatusCode;
use wms_api::{
    Outcome, Problem,
    server::{PlaybackApi, QueueApi},
};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

/// The queue as someone sees it who may be told of these modules ([`App::told_modules`]). None: every one.
pub(super) fn queue(q: lib::Queue, told: Option<&[String]>) -> Queue {
    Queue {
        version: q.version,
        items: q.items.into_iter().map(|e| entry(e, told)).collect(),
        current: q.current.map(|c| c.to_string()),
        shuffle: q.shuffle,
        repeat: match q.repeat {
            lib::Repeat::Off => RepeatMode::Off,
            lib::Repeat::One => RepeatMode::One,
            lib::Repeat::All => RepeatMode::All,
        },
    }
}

fn entry(e: lib::QueueEntry, told: Option<&[String]>) -> QueueEntry {
    let (module, module_kind) = items::by_module(e.module, e.module_kind, told);
    QueueEntry {
        entry_id: e.entry_id.to_string(),
        item_id: e.item_id.to_string(),
        album_id: e.album_id.map(|id| id.to_string()),
        title: e.title,
        subtitle: e.subtitle,
        picture: e.picture,
        kind: items::kind(e.kind),
        module,
        module_kind,
        has_video: e.has_video,
        runtime_ms: e.runtime_ms,
        played: e.played,
    }
}

/// The version a change was made from. A change that doesn't say is refused.
pub(super) fn version(wanted: Option<i64>) -> Result<i64, Problem> {
    wanted.ok_or_else(|| {
        Problem::new(
            StatusCode::PRECONDITION_REQUIRED,
            "version_needed",
            "Say which version of the queue this is based on",
        )
        .fix("Ask for the queue, and send its version in the version query.")
    })
}

fn titles(items: &[String]) -> Result<Vec<i64>, Problem> {
    items.iter().map(|t| collections::title(t)).collect()
}

impl App {
    /// The answer to a call about the queue.
    pub(super) fn queue_answer(
        &self,
        viewer: &wms_core::Viewer,
        found: Result<lib::Queue, lib::Error>,
    ) -> Outcome<Queue> {
        let found = found.map_err(|e| self.queue_problem(viewer, e))?;
        Ok(queue(found, self.told_modules(viewer).as_deref()).into())
    }

    /// An error of the queue. One that was changed first comes with the queue as it is now.
    fn queue_problem(&self, viewer: &wms_core::Viewer, error: lib::Error) -> Problem {
        match error {
            lib::Error::Stale(now) => Problem::stale_queue(queue(*now, self.told_modules(viewer).as_deref())),
            error => library_problem(error),
        }
    }
}

impl QueueApi for App {
    async fn get_queue(&self, caller: Caller) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        self.queue_answer(viewer, self.library.queue(viewer).await)
    }

    async fn start_queue(&self, caller: Caller, query: StartQueueQuery, body: QueueStart) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let start = match (body.items, body.from) {
            (Some(items), None) => {
                let start = body
                    .start
                    .map(|n| usize::try_from(n).map_err(|_| Problem::from(Invalid::new("/start", "is not an index"))))
                    .transpose()?;
                lib::QueueStart::Items { items: titles(&items)?, start, shuffle: body.shuffle.unwrap_or(false) }
            }
            (None, Some(from)) if body.start.is_none() && body.shuffle.is_none() => {
                lib::QueueStart::Session(number(&from)?)
            }
            _ => {
                return Err(Problem::new(
                    StatusCode::BAD_REQUEST,
                    "invalid",
                    "That didn't work. Reload the page and try again.",
                )
                .detail("Give items, or from (and nothing else), not both."));
            }
        };
        self.queue_answer(viewer, self.library.queue_start(viewer, wanted, start).await)
    }

    async fn change_queue(&self, caller: Caller, query: ChangeQueueQuery, body: QueueSettings) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let repeat = body.repeat.map(repeat);
        self.queue_answer(viewer, self.library.queue_set(viewer, wanted, body.shuffle, repeat).await)
    }

    async fn list_queues(&self, caller: Caller) -> Outcome<QueueList> {
        let viewer = caller.viewer()?;
        let found = self.library.queues(viewer).await.map_err(library_problem)?;
        Ok(QueueList {
            queues: found
                .into_iter()
                .map(|q| QueueSummary {
                    session_id: q.session_id.to_string(),
                    device_name: q.device,
                    current: q.current.map(|c| QueueCurrent {
                        title: c.title,
                        subtitle: c.subtitle,
                        picture: c.picture,
                    }),
                    changed_at: when(q.updated_at),
                })
                .collect(),
        }
        .into())
    }

    async fn add_to_queue(&self, caller: Caller, query: AddToQueueQuery, body: QueueAdd) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let place = match body.at {
            QueuePlace::Next => lib::Place::Next,
            QueuePlace::End => lib::Place::End,
            QueuePlace::Unknown => return Err(Problem::from(Invalid::new("/at", "is next or end"))),
        };
        let found = self.library.queue_add(viewer, wanted, titles(&body.items)?, place).await;
        self.queue_answer(viewer, found)
    }

    async fn remove_from_queue(&self, caller: Caller, entry_id: String, query: RemoveFromQueueQuery) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let found = self.library.queue_remove(viewer, wanted, number(&entry_id)?).await;
        self.queue_answer(viewer, found)
    }

    async fn move_in_queue(
        &self,
        caller: Caller,
        entry_id: String,
        query: MoveInQueueQuery,
        body: QueuePosition,
    ) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let index =
            usize::try_from(body.index).map_err(|_| Problem::from(Invalid::new("/index", "is not an index")))?;
        let found = self.library.queue_move(viewer, wanted, number(&entry_id)?, index).await;
        self.queue_answer(viewer, found)
    }

    async fn set_queue_current(
        &self,
        caller: Caller,
        query: SetQueueCurrentQuery,
        body: QueueCurrentInput,
    ) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let found = self.library.queue_play(viewer, wanted, number(&body.entry_id)?).await;
        self.queue_answer(viewer, found)
    }

    async fn advance_queue(
        &self,
        caller: Caller,
        query: AdvanceQueueQuery,
        body: QueueAdvanceInput,
    ) -> Outcome<QueueAdvance> {
        let viewer = caller.viewer()?;
        let direction = match body.direction {
            QueueDirection::Next => lib::Direction::Next,
            QueueDirection::Previous => lib::Direction::Previous,
            QueueDirection::Unknown => return Err(Problem::from(Invalid::new("/direction", "is next or previous"))),
        };
        let from = number(&body.from)?;
        let moved = self.library.queue_advance(viewer, query.version, direction, from).await;
        let moved = moved.map_err(|e| self.queue_problem(viewer, e))?;
        let told = self.told_modules(viewer);
        match moved {
            lib::Advance::Unchanged(q) => {
                Ok(QueueAdvance { queue: queue(q, told.as_deref()), playback: None, ended: None }.into())
            }
            lib::Advance::End => {
                let q = self.library.queue(viewer).await.map_err(library_problem)?;
                Ok(QueueAdvance { queue: queue(q, told.as_deref()), playback: None, ended: Some(true) }.into())
            }
            lib::Advance::Moved(q, item) => {
                // Playing it is the same as asking to play any title.
                let request = PlaybackRequest {
                    version: None,
                    screen_height: None,
                    device: body.device,
                    position_ms: Some(0),
                    max_bitrate_kbps: body.max_bitrate_kbps,
                    audio_track: None,
                    subtitle_track: None,
                    audio_language: None,
                    subtitle_language: None,
                    force_transcode: None,
                    burn_subtitles: None,
                    video_track: None,
                    measured_kbps: None,
                    collection: None,
                    quality: None,
                    flatten3d: None,
                    keep_styling: None,
                    streaming: None,
                };
                let playback = self.start_playback(caller, item.to_string(), request).await?.into_value();
                Ok(QueueAdvance { queue: queue(q, told.as_deref()), playback: Some(playback), ended: None }.into())
            }
        }
    }
}

fn repeat(r: RepeatMode) -> lib::Repeat {
    match r {
        RepeatMode::One => lib::Repeat::One,
        RepeatMode::All => lib::Repeat::All,
        RepeatMode::Off | RepeatMode::Unknown => lib::Repeat::Off,
    }
}
