// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The stream of live events, as server-sent events.

use std::{convert::Infallible, time::Duration};

use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::stream;
use http::{HeaderName, HeaderValue, header};
use serde::Serialize;
use tokio::sync::mpsc;
use witty_client_api::types::{EventKind, ModuleSettingsScope, ServerEvent};
use wms_core::{Change, Events};

use crate::api::{self, problem};

/// How often a line is sent when there's no news. It shows the device that the connection works, and shows the
/// server when it doesn't.
const QUIET: Duration = Duration::from_secs(30);

pub(crate) fn answer(events: Events) -> Response {
    // Something is sent at once, so the device knows it's connected.
    let first = Bytes::from_static(b":\n\n");
    let body = stream::unfold((events, Some(first)), |(mut events, first)| async move {
        let sent = match first {
            Some(first) => first,
            None => next(&mut events).await?,
        };
        Some((Ok::<_, Infallible>(sent), (events, None)))
    });
    respond(Body::from_stream(body))
}

fn respond(body: Body) -> Response {
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream")),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        // Asks nginx not to hold events back until it has a bufferful.
        (HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no")),
    ];
    (headers, body).into_response()
}

/// A stream whose events are written by a task of its own, such as a device's channel. The stream ends when the task
/// lets go of its end. The task learns the client has gone when `closed` finishes on its end.
pub(crate) fn fed(events: mpsc::Receiver<Bytes>) -> Response {
    let first = Bytes::from_static(b":\n\n");
    let body = stream::unfold((events, Some(first)), |(mut events, first)| async move {
        let sent = match first {
            Some(first) => first,
            None => events.recv().await?,
        };
        Some((Ok::<_, Infallible>(sent), (events, None)))
    });
    respond(Body::from_stream(body))
}

/// One named event, as it is written to the stream.
pub(crate) fn named(name: &str, data: &impl Serialize) -> Option<Bytes> {
    match serde_json::to_string(data) {
        Ok(json) => Some(Bytes::from(format!("event: {name}\ndata: {json}\n\n"))),
        Err(error) => {
            tracing::error!(%error, "an event couldn't be written");
            None
        }
    }
}

/// A line that only shows the connection works.
pub(crate) fn still_here() -> Bytes {
    Bytes::from_static(b": still here\n\n")
}

async fn next(events: &mut Events) -> Option<Bytes> {
    let (id, change) = match tokio::time::timeout(QUIET, events.next()).await {
        Err(_) => return Some(Bytes::from_static(b":\n\n")),
        Ok(Ok(next)) => next?,
        Ok(Err(error)) => {
            // Logs it. The stream ends, and the device comes back for the rest.
            let _ = problem(error);
            return None;
        }
    };
    match serde_json::to_string(&event(change)) {
        Ok(json) => Some(Bytes::from(format!("id: {id}\ndata: {json}\n\n"))),
        Err(error) => {
            tracing::error!(%error, "an event couldn't be written");
            None
        }
    }
}

fn event(change: Change) -> ServerEvent {
    let only = |kind| ServerEvent { kind, id: None, task: None, scope: None };
    match change {
        Change::Resync => only(EventKind::Resync),
        Change::Me(_) => only(EventKind::Me),
        Change::Server => only(EventKind::Server),
        Change::Accounts => only(EventKind::Accounts),
        Change::Libraries(id) => ServerEvent { id: Some(id.to_string()), ..only(EventKind::Libraries) },
        Change::Items { library } => ServerEvent { id: Some(library.to_string()), ..only(EventKind::Items) },
        Change::Progress { .. } => only(EventKind::Progress),
        Change::Module(id) => ServerEvent { id: Some(id), ..only(EventKind::Module) },
        Change::ModuleSettings { module, account } => {
            let scope = if account.is_some() { ModuleSettingsScope::Person } else { ModuleSettingsScope::Server };
            ServerEvent { id: Some(module), scope: Some(scope), ..only(EventKind::ModuleSettings) }
        }
        Change::Queue { version, .. } => ServerEvent { id: Some(version.to_string()), ..only(EventKind::Queue) },
        Change::Offline { item, .. } => ServerEvent { id: Some(item.to_string()), ..only(EventKind::Offline) },
        Change::Notifications { version, .. } => {
            ServerEvent { id: Some(version.to_string()), ..only(EventKind::Notifications) }
        }
        Change::Task(task) => {
            ServerEvent { id: Some(task.id.to_string()), task: Some(api::task(*task)), ..only(EventKind::Tasks) }
        }
    }
}
