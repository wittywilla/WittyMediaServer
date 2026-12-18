// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starting the areas that keep tables of their own and that the HTTP layer serves.

use std::{net::SocketAddr, path::Path};

use clap::Parser;
use wms_db::Db;

use super::Error;

/// Notifications: brings their tables up to date and makes the service. Nothing is sent until something happens.
pub async fn notifications(db: &Db) -> Result<wms_notify::Service, Error> {
    db.steps(wms_notify::AREA, wms_notify::STEPS).await?;
    Ok(wms_notify::Service::new(db.clone()))
}

/// The start-up keys of remote access that are read from the environment (`WITTY_REMOTE_ACCESS`,
/// `WITTY_TRUSTED_PROXIES`). The flags and the config file come with `wms-config`.
#[derive(Debug, Parser)]
struct Keys {
    #[command(flatten)]
    remote: wms_remote::settings::RemoteConfig,
}

/// Remote access: reads what the owner saved and puts it to use. With remote access off nothing is opened and
/// nothing wakes up. `listen` is the address the server answers on at home.
pub async fn remote(db: &Db, data_dir: &Path, listen: SocketAddr) -> Result<wms_remote::service::Service, Error> {
    let keys = Keys::try_parse_from(["wittymediaserver"]).map(|k| k.remote).unwrap_or_default();
    let service = wms_remote::service::Service::new(db.clone(), data_dir, listen, keys);
    service.start().await.map_err(|e| Error::System(std::io::Error::other(e)))?;
    Ok(service)
}

/// What remote control and watch parties ask of the server's settings, read from the core when asked, so that a change
/// shows at once. Nothing is cached here: the question is one small read.
#[derive(Debug, Clone)]
pub struct CoreSwitches(pub wms_core::Core);

impl wms_together::Switches for CoreSwitches {
    fn read(&self) -> wms_together::service::Answer<'_, wms_together::TogetherSettings> {
        Box::pin(async move {
            // Unreadable settings leave the features as they are by default.
            let Ok(settings) = self.0.settings().await else { return wms_together::TogetherSettings::default() };
            wms_together::TogetherSettings {
                // There is no switch for watch parties as a whole: who may start one covers it.
                syncplay: true,
                syncplay_create: match settings.syncplay_create {
                    wms_core::SyncplayCreate::Everyone => wms_together::WhoMayStart::Everyone,
                    wms_core::SyncplayCreate::Adults => wms_together::WhoMayStart::Adults,
                    wms_core::SyncplayCreate::Admins => wms_together::WhoMayStart::Admins,
                },
                remote_control: settings.remote_control,
            }
        })
    }
}

/// What discovery announces and whether it does, kept where its synchronous questions can read it.
#[derive(Debug)]
struct Announced {
    name: String,
    on: bool,
}

/// The name now and whether the `lanDiscovery` setting is on (it is, unless it says 0).
async fn announced(core: &wms_core::Core, db: &Db) -> Announced {
    let stored = db
        .read(|c| -> Result<Option<String>, wms_db::Error> {
            use wms_db::rusqlite::OptionalExtension;
            let sql = "SELECT value FROM settings WHERE key = ?1";
            Ok(c.query_row(sql, [wms_remote::settings::LAN_DISCOVERY_KEY], |r| r.get(0)).optional()?)
        })
        .await
        .unwrap_or(None);
    let name = core.settings().await.map(|s| s.server_name).unwrap_or_default();
    Announced { name, on: wms_remote::settings::lan_discovery_on(stored.as_deref()) }
}

/// Finding the server on the home network, started and stopped with the server.
pub struct Discovery {
    running: wms_remote::discovery::Running,
    watching: tokio::task::JoinHandle<()>,
}

impl Discovery {
    /// Starts finding the server on the home network, unless the listen address can't be reached from other devices
    /// (loopback), or is only on IPv6, which has no address to announce. `address` is where the server answers; `listen`
    /// is what was asked for. It follows the `lanDiscovery` setting and the server's name, and sleeps on sockets and
    /// on those changes: nothing wakes it while nothing happens.
    pub async fn start(core: &wms_core::Core, db: &Db, listen: SocketAddr, port: u16, id: &str) -> Option<Discovery> {
        let (reachable, only) = wms_remote::discovery::reachable(&listen.to_string());
        if !reachable {
            tracing::debug!(%listen, "the server answers on this computer only, so it isn't announced");
            return None;
        }
        let bind = match only {
            Some(std::net::IpAddr::V4(ip)) => Some(ip),
            Some(std::net::IpAddr::V6(_)) => return None,
            None => None,
        };
        // Watching first, so that a change between the first look and the wait isn't lost.
        let mut watch = core.watch_server();
        let state = std::sync::Arc::new(std::sync::Mutex::new(announced(core, db).await));
        let (info_state, enabled_state, id) = (state.clone(), state.clone(), id.to_owned());
        let running = wms_remote::discovery::Service::spawn(wms_remote::discovery::Config {
            info: std::sync::Arc::new(move || wms_remote::discovery::Info {
                id: id.clone(),
                name: info_state.lock().map(|s| s.name.clone()).unwrap_or_default(),
                version: env!("CARGO_PKG_VERSION").into(),
                api: wms_http::api_number(),
                port,
                tls: false,
            }),
            enabled: std::sync::Arc::new(move || enabled_state.lock().is_ok_and(|s| s.on)),
            bind,
            udp_port: wms_remote::discovery::UDP_PORT,
            mdns: true,
            network: None,
        });
        let refresh = running.refresher();
        let (core, db) = (core.clone(), db.clone());
        let watching = tokio::spawn(async move {
            while watch.changed().await {
                let now = announced(&core, &db).await;
                if let Ok(mut s) = state.lock() {
                    *s = now;
                }
                refresh();
            }
        });
        Some(Discovery { running, watching })
    }

    /// Says goodbye on every network and stops.
    pub async fn stop(self) {
        self.watching.abort();
        self.running.stop().await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    async fn rig() -> (tempfile::TempDir, Db, wms_core::Core) {
        let folder = tempfile::tempdir().unwrap();
        let db = Db::open(folder.path()).unwrap();
        let core = wms_core::Core::new(db.clone()).await.unwrap();
        (folder, db, core)
    }

    /// A server that answers on this computer only has no network to be found on, so nothing starts.
    #[tokio::test]
    async fn a_server_on_loopback_is_not_announced() {
        let (_folder, db, core) = rig().await;
        for listen in ["127.0.0.1:8123", "[::1]:8123"] {
            let started = Discovery::start(&core, &db, listen.parse().unwrap(), 8123, core.server_id()).await;
            assert!(started.is_none(), "{listen}");
        }
    }
}
