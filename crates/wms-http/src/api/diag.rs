// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logs, crash reports, the system screen and the statistics. The rules are in `wms_diag::service`.

use std::{collections::BTreeMap, convert::Infallible};

use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::stream;
use http::{HeaderName, HeaderValue, StatusCode, header};
use serde::{Serialize, de::DeserializeOwned};
use witty_client_api::types::*;
use wms_api::{
    Outcome, Problem,
    server::{LogsApi, SystemApi},
};
use wms_core as core;
use wms_diag::service::{self as diag, Diag};

use super::{problem, unavailable};
use crate::{App, Caller};

/// What the service says went wrong, as the contract says it.
fn failed(error: diag::Error) -> Problem {
    let words = error.to_string();
    match error {
        diag::Error::Invalid { field, .. } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words).field(field)
        }
        diag::Error::NotFound => Problem::not_found(),
        diag::Error::Busy => Problem::new(StatusCode::TOO_MANY_REQUESTS, "busy", "Another search is running")
            .detail(words)
            .retry_after(std::time::Duration::from_secs(5)),
        diag::Error::TooSoon(_) => {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_soon", "That was done a moment ago")
                .detail(words)
                .retry_after(std::time::Duration::from_secs(10))
        }
        diag::Error::Limited(_) => Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many", "Too many")
            .detail(words)
            .retry_after(std::time::Duration::from_secs(60)),
        diag::Error::Db(_) | diag::Error::System(_) => Problem::internal(&words),
    }
}

/// The same words on both sides: a view of the service as the contract's type.
fn same<T: Serialize, U: DeserializeOwned>(view: &T) -> Result<U, Problem> {
    let value = serde_json::to_value(view).map_err(|e| Problem::internal(&e))?;
    serde_json::from_value(value).map_err(|e| Problem::internal(&e))
}

fn text(body: String, extra: &[(HeaderName, String)]) -> Response {
    let mut response = (StatusCode::OK, body).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for (name, value) in extra {
        if let Ok(value) = HeaderValue::from_str(value) {
            headers.insert(name.clone(), value);
        }
    }
    response
}

fn attachment(name: &str) -> (HeaderName, String) {
    (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))
}

/// Whether a request asks for a yes: anything but a plain no.
fn flag(v: Option<bool>) -> bool {
    v.unwrap_or(false)
}

impl App {
    fn diag(&self, what: &str) -> Result<&Diag, Problem> {
        self.diag.as_ref().ok_or_else(|| unavailable(what))
    }

    fn logs(&self) -> Result<&Diag, Problem> {
        self.diag("Logs")
    }

    fn system(&self) -> Result<&Diag, Problem> {
        self.diag("The system screen and statistics")
    }

    /// What this account may see of the statistics: whether any, and whether the whole machine.
    async fn metrics_access(&self, caller: &Caller) -> Result<(bool, bool), Problem> {
        let viewer = caller.viewer()?;
        if viewer.is_admin() {
            return Ok((true, true));
        }
        let visible = match self.system()?.stats_viewers().await.as_str() {
            "everyone" => true,
            "adults" => viewer.account.role.is_adult(),
            _ => false,
        };
        Ok((visible, false))
    }

    async fn metrics_visible(&self, caller: &Caller) -> Result<bool, Problem> {
        let (visible, full) = self.metrics_access(caller).await?;
        if visible {
            Ok(full)
        } else {
            Err(Problem::new(StatusCode::FORBIDDEN, "stats_hidden", "Statistics aren't available to this account")
                .detail("The owner has chosen who may see statistics, and this account isn't one of them."))
        }
    }

    async fn metrics_now(&self, caller: &Caller, full: bool, sections: &Option<String>) -> Result<MetricsNow, Problem> {
        let diag = self.system()?;
        let asked: Vec<&str> = sections.as_deref().unwrap_or_default().split(',').filter(|s| !s.is_empty()).collect();
        let want = |id: &str| (full || id == "server") && (asked.is_empty() || asked.contains(&id));
        let sample = if full
            && ["cpu", "temperature", "memory", "disks", "diskio", "network", "process"].iter().any(|s| want(s))
        {
            Some(diag.reading().await)
        } else {
            None
        };
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let mut out = serde_json::json!({ "time": sample.as_ref().map_or(now, |s| s.time.max(now)) });
        if let Some(map) = out.as_object_mut() {
            let mut put = |k: &str, v: serde_json::Value| {
                map.insert(k.into(), v);
            };
            if want("server") {
                let name = if full { self.core.settings().await.map_err(problem)?.server_name } else { String::new() };
                put(
                    "server",
                    serde_json::json!({
                        "name": (!name.is_empty()).then_some(name),
                        "version": env!("CARGO_PKG_VERSION"),
                        "os": std::env::consts::OS,
                        "arch": std::env::consts::ARCH,
                        "uptimeSec": diag.uptime_secs(),
                    }),
                );
            }
            if let Some(s) = sample {
                let mut keep = |on: bool, k: &str, v: serde_json::Value| {
                    if on && !v.is_null() {
                        put(k, v);
                    }
                };
                let json = |v: &dyn erased::Json| v.value();
                keep(want("cpu") || want("temperature"), "cpu", json(&s.cpu));
                keep(want("memory"), "memory", json(&s.memory));
                keep(want("disks") || want("diskio"), "disks", json(&s.disks));
                keep(want("disks") || want("diskio"), "volumes", json(&s.volumes));
                keep(want("network"), "net", json(&s.net));
                keep(want("process"), "process", json(&s.process));
            }
            if want("gpu") {
                let gpus = diag.gpus().await;
                if !gpus.is_empty() {
                    map.insert("gpu".into(), serde_json::to_value(gpus).map_err(|e| Problem::internal(&e))?);
                }
            }
        }
        let _ = caller;
        serde_json::from_value(out).map_err(|e| Problem::internal(&e))
    }
}

mod erased {
    /// Something that can be written as JSON.
    pub trait Json {
        fn value(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Json for T {
        fn value(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or_default()
        }
    }
}
