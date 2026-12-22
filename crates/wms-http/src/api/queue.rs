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

pub(super) fn queue(q: lib::Queue) -> Queue {
    Queue {
        version: q.version,
        items: q.items.into_iter().map(entry).collect(),
        current: q.current.map(|c| c.to_string()),
        shuffle: q.shuffle,
        repeat: match q.repeat {
            lib::Repeat::Off => RepeatMode::Off,
            lib::Repeat::One => RepeatMode::One,
            lib::Repeat::All => RepeatMode::All,
        },
    }
}

fn entry(e: lib::QueueEntry) -> QueueEntry {
    QueueEntry {
        entry_id: e.entry_id.to_string(),
        item_id: e.item_id.to_string(),
        title: e.title,
        subtitle: e.subtitle,
        picture: e.picture,
        kind: items::kind(e.kind),
        module: e.module,
        module_kind: e.module_kind,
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

impl QueueApi for App {
    async fn get_queue(&self, caller: Caller) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        Ok(queue(self.library.queue(viewer).await.map_err(library_problem)?).into())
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
                return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                    .detail("Give items, or from (and nothing else), not both."));
            }
        };
        Ok(queue(self.library.queue_start(viewer, wanted, start).await.map_err(library_problem)?).into())
    }

    async fn change_queue(&self, caller: Caller, query: ChangeQueueQuery, body: QueueSettings) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let repeat = body.repeat.map(repeat);
        Ok(queue(self.library.queue_set(viewer, wanted, body.shuffle, repeat).await.map_err(library_problem)?).into())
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
        Ok(queue(found.map_err(library_problem)?).into())
    }

    async fn remove_from_queue(&self, caller: Caller, entry_id: String, query: RemoveFromQueueQuery) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let found = self.library.queue_remove(viewer, wanted, number(&entry_id)?).await;
        Ok(queue(found.map_err(library_problem)?).into())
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
        Ok(queue(found.map_err(library_problem)?).into())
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
        Ok(queue(found.map_err(library_problem)?).into())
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
        let moved =
            self.library.queue_advance(viewer, query.version, direction, from).await.map_err(library_problem)?;
        match moved {
            lib::Advance::Unchanged(q) => Ok(QueueAdvance { queue: queue(q), playback: None, ended: None }.into()),
            lib::Advance::End => {
                let q = self.library.queue(viewer).await.map_err(library_problem)?;
                Ok(QueueAdvance { queue: queue(q), playback: None, ended: Some(true) }.into())
            }
            lib::Advance::Moved(q, item) => {
                // Playing it is the same as asking to play any title.
                let request = PlaybackRequest {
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
                Ok(QueueAdvance { queue: queue(q), playback: Some(playback), ended: None }.into())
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
