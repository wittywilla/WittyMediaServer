// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The port, as the settings see it: which one the server answers on, what set it, and the one for the next start.

use std::{
    net::{SocketAddr, TcpListener},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use axum::http::StatusCode;
use tokio::sync::Notify;
use wms_api::Problem;
use wms_config::SetBy;

/// The ports browsers refuse to open a page on, from the Fetch standard's list of bad ports.
const BAD_PORTS: [u16; 81] = [
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110,
    111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532,
    540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061,
    6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697,
];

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
}

impl Network {
    /// The server answers on `address`, which `set_by` set. A new port goes in `file`.
    pub fn new(address: SocketAddr, set_by: SetBy, file: PathBuf) -> Network {
        let next = Mutex::new(address.port());
        Network { inner: Arc::new(Inner { address, set_by, file, next, restart: Notify::new() }) }
    }

    /// Finishes once someone asks for a restart.
    pub async fn restart_asked(&self) {
        self.inner.restart.notified().await;
    }

    pub(crate) fn ask_restart(&self) {
        self.inner.restart.notify_one();
    }

    pub(crate) fn now(&self) -> (u16, SetBy, u16) {
        let next = *self.inner.next.lock().unwrap_or_else(PoisonError::into_inner);
        (self.inner.address.port(), self.inner.set_by, next)
    }

    /// Saves `port` for the next start, if the server can answer there.
    pub(crate) fn choose(&self, port: u16) -> Result<(), Problem> {
        let refuse = |title: &str, detail: &str| {
            Problem::new(StatusCode::BAD_REQUEST, "port_refused", title).detail(detail).field("/port")
        };
        if self.inner.set_by == SetBy::Command {
            return Err(Problem::new(
                StatusCode::CONFLICT,
                "port_set_elsewhere",
                "The port is set when the server starts",
            )
            .detail("A flag or a variable sets the port, and they outrank the settings. Change it there."));
        }
        if BAD_PORTS.contains(&port) {
            return Err(refuse("Browsers refuse that port", "Choose another, such as 9797 or one from 1024 up."));
        }
        if port == 0 {
            return Err(refuse("Choose a port", "From 1 to 65535."));
        }
        // The port it's on now is fine, of course; any other has to be free.
        if port != self.inner.address.port()
            && let Err(e) = TcpListener::bind(SocketAddr::new(self.inner.address.ip(), port))
        {
            return Err(match e.kind() {
                std::io::ErrorKind::AddrInUse => {
                    refuse("That port is in use", "Something else on this computer answers there.")
                }
                std::io::ErrorKind::PermissionDenied => refuse(
                    "This computer keeps that port for itself",
                    "Ports below 1024 usually need the administrator. Choose one from 1024 up.",
                ),
                _ => refuse("The server can't answer on that port", &e.to_string()),
            });
        }
        wms_config::save_port(&self.inner.file, self.inner.address, port).map_err(|e| Problem::internal(&e))?;
        *self.inner.next.lock().unwrap_or_else(PoisonError::into_inner) = port;
        Ok(())
    }
}
