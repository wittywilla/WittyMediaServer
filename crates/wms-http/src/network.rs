// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The port, as the settings see it: which one the server answers on, what set it, and the one for the next start.

use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use axum::http::StatusCode;
use tokio::sync::Notify;
use wms_api::Problem;
use wms_config::SetBy;
use wms_instance::StopReason;

/// Where the server answers, and how to start it again.
#[derive(Debug, Clone)]
pub struct Network {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    address: SocketAddr,
    set_by: SetBy,
    file: PathBuf,
    next: Mutex<u16>,
    restart: Notify,
    why: Mutex<(StopReason, &'static str)>,
}

impl Network {
    /// The server answers on `address`, which `set_by` set. A new port goes in `file`.
    pub fn new(address: SocketAddr, set_by: SetBy, file: PathBuf) -> Network {
        let next = Mutex::new(address.port());
        Network {
            inner: Arc::new(Inner {
                address,
                set_by,
                file,
                next,
                restart: Notify::new(),
                why: Mutex::new((StopReason::Api, "")),
            }),
        }
    }

    /// Finishes once someone asks for a restart, with why: the reason for the log, and what for in a few words.
    pub async fn restart_asked(&self) -> (StopReason, &'static str) {
        self.inner.restart.notified().await;
        *self.inner.why.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.inner.address
    }

    pub(crate) fn ask_restart(&self, reason: StopReason, what: &'static str) {
        *self.inner.why.lock().unwrap_or_else(PoisonError::into_inner) = (reason, what);
        self.inner.restart.notify_one();
    }

    pub(crate) fn now(&self) -> (u16, SetBy, u16) {
        let next = *self.inner.next.lock().unwrap_or_else(PoisonError::into_inner);
        (self.inner.address.port(), self.inner.set_by, next)
    }

    /// What is wrong with answering on `port`, and what is worth knowing about it. Nothing is saved.
    pub(crate) fn examine(&self, port: i64) -> (Vec<String>, Vec<String>) {
        let (mut problems, mut warnings) = (Vec::new(), Vec::new());
        let Some(port) = u16::try_from(port).ok().filter(|p| *p != 0) else {
            problems.push("A port is a number from 1 to 65535.".into());
            return (problems, warnings);
        };
        // The port it's on now is its own.
        if port != self.inner.address.port()
            && let Err(wrong) = wms_config::check_port(self.inner.address, port)
        {
            problems.push(format!("{}. {wrong}", wrong.title()));
        }
        if port < 1024 {
            warnings.push("Ports below 1024 usually need special rights to use.".into());
        }
        if self.inner.set_by == SetBy::Command {
            warnings.push("A flag or a variable sets the port, so it can only be changed there.".into());
        }
        (problems, warnings)
    }

    /// Saves `port` for the next start, if the server can answer there.
    pub(crate) fn choose(&self, port: u16) -> Result<(), Problem> {
        let refuse = |title: &str, detail: &str| {
            Problem::new(StatusCode::BAD_REQUEST, "port_refused", title)
                .detail(format!("{title} · {detail}"))
                .field("/port")
        };
        if self.inner.set_by == SetBy::Command {
            return Err(Problem::new(
                StatusCode::CONFLICT,
                "port_set_elsewhere",
                "The port is set when the server starts",
            )
            .detail("A flag or a variable sets the port, and they outrank the settings. Change it there."));
        }
        // The port it's on now is fine, of course; any other has to be free.
        if port != self.inner.address.port()
            && let Err(wrong) = wms_config::check_port(self.inner.address, port)
        {
            return Err(refuse(wrong.title(), &wrong.to_string()));
        }
        wms_config::save_port(&self.inner.file, self.inner.address, port).map_err(|e| Problem::internal(&e))?;
        *self.inner.next.lock().unwrap_or_else(PoisonError::into_inner) = port;
        Ok(())
    }
}
