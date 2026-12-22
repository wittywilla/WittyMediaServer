// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's own update: its status, checking for a release, installing it, and the installer to save.

use std::time::Duration;

use axum::{body::Body, response::Response};
use bytes::Bytes;
use http::{HeaderValue, StatusCode, header};
use tokio::io::AsyncReadExt;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::UpdateApi};
use wms_update as up;

use super::{unavailable, *};
use crate::{App, Caller};

/// An answer to a check is reused for this long, so the button can't be used to flood GitHub.
const REUSE_CHECK: Duration = Duration::from_secs(60);
/// The installer is sent in pieces this big.
const PIECE: usize = 64 << 10;

impl App {
    fn updating(&self) -> Result<&up::Updater, Problem> {
        self.updater.as_ref().ok_or_else(|| unavailable("Updates aren't available on this server."))
    }

    /// The status, with the modules the new version would turn off.
    async fn update_status(&self, s: up::Status) -> UpdateStatus {
        let before = match (&self.modules, &s.latest) {
            (Some(m), Some(latest)) => match m.turned_off_by(&latest.version).await {
                Ok(off) => up::before_update::before_update(off, &latest.version),
                Err(error) => {
                    tracing::warn!(%error, "it isn't known which modules an update would turn off");
                    None
                }
            },
            _ => None,
        };
        status(s, before)
    }
}

/// Milliseconds since 1970, as a time.
fn at(millis: i64) -> String {
    when(millis.div_euclid(1000))
}

/// A size or count that can't be negative; what doesn't fit is as large as the contract goes.
fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn phase(p: up::Phase) -> UpdatePhase {
    match p {
        up::Phase::Idle => UpdatePhase::Idle,
        up::Phase::Downloading => UpdatePhase::Downloading,
        up::Phase::Verifying => UpdatePhase::Verifying,
        up::Phase::Installing => UpdatePhase::Installing,
        up::Phase::Restarting => UpdatePhase::Restarting,
        up::Phase::Failed => UpdatePhase::Failed,
    }
}

fn installer(i: up::installer::Installer) -> UpdateInstaller {
    use up::installer::InstallerPhase as P;
    let phase = match i.phase {
        P::Idle => InstallerPhase::Idle,
        P::Downloading => InstallerPhase::Downloading,
        P::Verifying => InstallerPhase::Verifying,
        P::Ready => InstallerPhase::Ready,
        P::Failed => InstallerPhase::Failed,
    };
    // Where the file is on the server's computer is nobody's business but the server's.
    UpdateInstaller {
        name: i.name,
        size: count(i.size),
        phase,
        done: count(i.done),
        error: i.error,
        command: i.command,
    }
}

fn before_update(b: up::before_update::BeforeUpdate) -> BeforeUpdate {
    let module = |m: up::before_update::UpdateImpact| UpdateImpact {
        id: m.id,
        name: m.name,
        from: m.from,
        to: m.to,
        ready: m.ready,
        line: m.line,
    };
    BeforeUpdate {
        next: b.next,
        title: b.title,
        message: b.message,
        modules: b.modules.into_iter().map(module).collect(),
        all_ready: b.all_ready,
        button: b.button,
        not_now: b.not_now,
    }
}

fn status(s: up::Status, before: Option<up::before_update::BeforeUpdate>) -> UpdateStatus {
    let release = |i: up::Info| UpdateRelease {
        version: i.version,
        title: i.title,
        notes: i.notes,
        url: i.url,
        published_at: i.published.map(at),
        prerelease: i.prerelease,
        signed: i.signed,
        size: count(i.size),
    };
    UpdateStatus {
        current: s.current,
        latest: s.latest.map(release),
        withdrawn: s.withdrawn,
        checked_at: s.checked_at.map(at),
        check_error: s.check_error,
        phase: phase(s.phase),
        done: count(s.done),
        total: count(s.total),
        error: s.error,
        can_apply: s.can_apply,
        reason: s.reason,
        page: s.page,
        method: s.method.map(|m| match m {
            up::Method::Apply => UpdateMethod::Apply,
            up::Method::Installer => UpdateMethod::Installer,
            up::Method::Docker => UpdateMethod::Docker,
        }),
        installer: s.installer.map(installer),
        image: s.image,
        before_update: before.map(before_update),
    }
}

/// An update that was asked for and can't be done now, with the reason in words.
fn refused(error: up::Error) -> Problem {
    Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(error.to_string())
}

impl UpdateApi for App {
    async fn get_update(&self, _: Caller) -> Outcome<UpdateStatus> {
        Ok(self.update_status(self.updating()?.status()).await.into())
    }

    async fn check_for_update(&self, _: Caller) -> Outcome<UpdateStatus> {
        // A check that failed says why in the status, and is in the log.
        Ok(self.update_status(self.updating()?.check(REUSE_CHECK).await).await.into())
    }

    async fn apply_update(&self, caller: Caller) -> Outcome<UpdateStatus> {
        let updater = self.updating()?;
        if let Err(error) = updater.apply() {
            tracing::warn!(cat = "update", %error, "an update was refused");
            return Err(refused(error));
        }
        tracing::info!(cat = "update", by = caller.viewer()?.account.id, "an update was asked for");
        Ok(self.update_status(updater.status()).await.into())
    }

    async fn fetch_update_installer(&self, caller: Caller) -> Outcome<UpdateStatus> {
        let updater = self.updating()?;
        if let Err(error) = updater.fetch_installer() {
            tracing::warn!(cat = "update", %error, "an installer download was refused");
            return Err(refused(error));
        }
        tracing::info!(cat = "update", by = caller.viewer()?.account.id, "an installer download was asked for");
        Ok(self.update_status(updater.status()).await.into())
    }

    async fn get_update_installer(&self, _: Caller) -> Outcome<Response> {
        let nothing = || Problem::not_found().detail("No installer has been downloaded and checked yet.");
        let Some((path, name)) = self.updating()?.installer_file() else { return Err(nothing()) };
        let file = tokio::fs::File::open(&path).await.map_err(|_| nothing())?;
        let size = file.metadata().await.map_err(|_| nothing())?.len();
        let pieces = futures_util::stream::unfold(file, |mut file| async move {
            let mut piece = vec![0; PIECE];
            match file.read(&mut piece).await {
                Ok(0) => None,
                Ok(n) => {
                    piece.truncate(n);
                    Some((Ok::<Bytes, std::io::Error>(Bytes::from(piece)), file))
                }
                Err(error) => Some((Err(error), file)),
            }
        });
        let quoted = name.replace(['"', '\\', '\r', '\n'], "_");
        let disposition =
            HeaderValue::from_str(&format!("attachment; filename=\"{quoted}\"")).map_err(|_| nothing())?;
        let mut response = Response::new(Body::from_stream(pieces));
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
        headers.insert(header::CONTENT_DISPOSITION, disposition);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        Ok(response.into())
    }
}
