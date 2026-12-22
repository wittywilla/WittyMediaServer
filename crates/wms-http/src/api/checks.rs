// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Small questions an app asks: could the server answer on a port, how fast is the way here, and which device profiles
//! and picture sizes there are.

use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::ChecksApi};
use wms_play::plan;

use super::*;
use crate::{App, Caller};

/// The zeros a speed test sends, a piece at a time.
static ZEROS: [u8; 64 << 10] = [0; 64 << 10];

fn zeros(total: usize) -> Body {
    let pieces = futures_util::stream::unfold(total, |left| async move {
        let now = left.min(ZEROS.len());
        (now > 0).then(|| (Ok::<_, std::io::Error>(bytes::Bytes::from_static(&ZEROS[..now])), left - now))
    });
    Body::from_stream(pieces)
}

/// A built-in device as the contract writes one. The server's own also knows things a player doesn't send.
fn device(d: &plan::PlaybackDevice) -> Result<PlaybackDevice, Problem> {
    let mut value = serde_json::to_value(d).map_err(|e| Problem::internal(&e))?;
    let drop_from = |value: &mut serde_json::Value, keys: &[&str]| {
        if let Some(map) = value.as_object_mut() {
            map.retain(|k, _| !keys.contains(&k.as_str()));
        }
    };
    drop_from(&mut value, &["surround", "switchAudio"]);
    for (list, keys) in [("video", &["codecTags"][..]), ("subtitles", &["embedded", "sidecar", "hls"])] {
        for entry in value.get_mut(list).and_then(serde_json::Value::as_array_mut).into_iter().flatten() {
            drop_from(entry, keys);
        }
    }
    serde_json::from_value(value).map_err(|e| Problem::internal(&e))
}

impl ChecksApi for App {
    async fn check_port(&self, _: Caller, body: PortCheckRequest) -> Outcome<PortCheck> {
        let network = self.network.clone();
        // Trying the port is a bind, which may wait on the system.
        let (problems, warnings) =
            tokio::task::spawn_blocking(move || network.examine(body.port)).await.map_err(|e| Problem::internal(&e))?;
        Ok(PortCheck { problems, warnings }.into())
    }

    async fn speed_test(&self, _: Caller, query: SpeedTestQuery) -> Outcome<Response> {
        let kb = query.kb.unwrap_or(512);
        if !(64..=4096).contains(&kb) {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "kb should be from 64 to 4096"));
        }
        let total = usize::try_from(kb).unwrap_or(512) * 1024;
        let mut answer = zeros(total).into_response();
        let headers = answer.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(total));
        Ok(answer.into())
    }

    async fn list_playback_profiles(&self, _: Caller) -> Outcome<PlaybackProfiles> {
        let profiles = plan::presets()
            .iter()
            .map(|p| Ok(BuiltInProfile { id: p.id.into(), name: p.name.into(), device: device(&p.device)? }))
            .collect::<Result<Vec<_>, Problem>>()?;
        let qualities = plan::QUALITY_PRESETS
            .iter()
            .map(|q| PictureQuality {
                name: q.name.into(),
                height: i32::try_from(q.height).unwrap_or(i32::MAX),
                kbps: i32::try_from(q.kbps).unwrap_or(i32::MAX),
            })
            .collect();
        Ok(PlaybackProfiles { profiles, qualities }.into())
    }
}
