// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files sent for a page's upload action: `POST /api/v2/uploads?action=<screen>/<name>`.
//!
//! The page last sent to the person for that screen has to have offered an upload action of that name, and its `maxMb`
//! is the most it takes. What arrives is handed to the area the action is for, which keeps it where it belongs, and
//! the answer is an id. The action's command is then run with that id as `params.upload`, and takes it once, within an
//! hour, for the same person and the same action.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::{
    body::Body,
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use http::{HeaderValue, Method, StatusCode, header};
use wms_api::{Host, OPERATIONS, Problem};

use crate::App;

/// How long an upload waits for its command.
const WAIT: Duration = Duration::from_secs(3600);

/// The most uploads that wait at once. The oldest goes first.
const MOST_WAITING: usize = 64;

/// The uploads that wait for their command.
#[derive(Clone, Default)]
pub(crate) struct Uploads(Arc<Mutex<HashMap<String, Kept>>>);

impl std::fmt::Debug for Uploads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner).len();
        f.debug_struct("Uploads").field("waiting", &waiting).finish()
    }
}

struct Kept {
    session: i64,
    action: String,
    /// What the area made of it, such as a backup's file name.
    value: String,
    at: Instant,
}

impl Uploads {
    /// Keeps what an upload became until its command takes it, and answers its id.
    fn keep(&self, session: i64, action: &str, value: String) -> Result<String, Problem> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| Problem::internal(&e))?;
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|_, k| k.at.elapsed() < WAIT);
        while kept.len() >= MOST_WAITING {
            let Some(oldest) = kept.iter().min_by_key(|(_, k)| k.at).map(|(id, _)| id.clone()) else { break };
            kept.remove(&oldest);
        }
        kept.insert(id.clone(), Kept { session, action: action.to_owned(), value, at: Instant::now() });
        Ok(id)
    }

    /// What upload `id` became, once: only for the session that sent it, for the same action, within the hour.
    pub(crate) fn take(&self, session: i64, action: &str, id: &str) -> Option<String> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|_, k| k.at.elapsed() < WAIT);
        let good = kept.get(id).is_some_and(|k| k.session == session && k.action == action);
        if good { kept.remove(id).map(|k| k.value) } else { None }
    }
}

/// Takes an upload before the router does: the generated routes can only hand a handler a JSON body, and this one is a
/// file of any size, written where it belongs as it arrives.
pub(crate) async fn before_router(State(app): State<App>, request: Request, next: Next) -> Response {
    if request.method() != Method::POST || !request.uri().path().ends_with("/uploads") {
        return next.run(request).await;
    }
    app.receive(request).await.unwrap_or_else(IntoResponse::into_response)
}

impl App {
    async fn receive(&self, request: Request) -> Result<Response, Problem> {
        let (parts, body) = request.into_parts();
        let operation = OPERATIONS
            .iter()
            .find(|o| o.id == "uploadForCommand")
            .ok_or_else(|| Problem::internal(&"no upload operation"))?;
        let caller = self.authorize(operation, &parts).await?;
        let viewer = caller.viewer()?;
        let action = parts.uri.query().and_then(|q| query_value(q, "action")).unwrap_or_default();
        let Some((screen, name)) = action.rsplit_once('/').filter(|(s, n)| !s.is_empty() && !n.is_empty()) else {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                .detail("`action` is the page and the upload's name: <screen>/<name>.")
                .field("/action"));
        };
        let Some(most_mb) = self.screens.upload_limit(viewer.session, screen, name) else {
            return Err(Problem::new(StatusCode::FORBIDDEN, "not_offered", "That page didn't offer this upload")
                .detail("Ask for the page again: the upload has to be on the page this device was last sent."));
        };
        let most = most_mb.saturating_mul(1 << 20);
        let length: Option<u64> =
            parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        if length.is_some_and(|n| n > most) {
            return Err(too_large(most_mb));
        }
        let value = self.upload_for(&caller, screen, name, body, length, most).await?;
        let id = self.uploads.keep(viewer.session, &action, value)?;
        let json = serde_json::json!({ "upload": id });
        let mut answer = (StatusCode::CREATED, json.to_string()).into_response();
        answer.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        answer.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(answer)
    }

    /// Hands an upload's bytes to the area its action is for, and answers what it made of them.
    async fn upload_for(
        &self,
        caller: &crate::Caller,
        screen: &str,
        name: &str,
        body: Body,
        length: Option<u64>,
        most: u64,
    ) -> Result<String, Problem> {
        match (screen, name) {
            (wms_admin_screens::BACKUP_SCREEN, wms_admin_screens::BACKUP_UPLOAD) => {
                self.receive_backup(caller, body, length, most).await
            }
            _ => Err(Problem::not_found().detail("Nothing takes this upload.")),
        }
    }
}

/// An upload over its action's size.
pub(crate) fn too_large(most_mb: u64) -> Problem {
    Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The file is too large")
        .detail(format!("This takes files of up to {most_mb} MB."))
}

/// One value of a query string, with its `%xx` and `+` read back.
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').filter_map(|pair| pair.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| unescape(v))
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_query_value_is_read_back() {
        assert_eq!(
            query_value("action=admin%2Fbackup%2Fbackup-file", "action").as_deref(),
            Some("admin/backup/backup-file")
        );
        assert_eq!(query_value("x=1&action=a/b", "action").as_deref(), Some("a/b"));
        assert_eq!(query_value("action=100%", "action").as_deref(), Some("100%"));
        assert_eq!(query_value("action=a+b", "action").as_deref(), Some("a b"));
        assert_eq!(query_value("other=1", "action"), None);
    }

    #[test]
    fn an_upload_is_taken_once_by_whoever_sent_it_for_its_action() {
        let uploads = Uploads::default();
        let id = uploads.keep(7, "admin/backup/backup-file", "a.zip".into()).unwrap();
        assert_eq!(uploads.take(8, "admin/backup/backup-file", &id), None);
        assert_eq!(uploads.take(7, "admin/logs/other", &id), None);
        assert_eq!(uploads.take(7, "admin/backup/backup-file", &id).as_deref(), Some("a.zip"));
        assert_eq!(uploads.take(7, "admin/backup/backup-file", &id), None);
    }
}
