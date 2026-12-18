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
