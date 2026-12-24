// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starting the areas that keep tables of their own and that the HTTP layer serves.

use std::net::SocketAddr;

use wms_config::Config;
use wms_db::Db;

use super::Error;

/// Notifications: brings their tables up to date and makes the service. Nothing is sent until something happens.
pub async fn notifications(db: &Db) -> Result<wms_notify::Service, Error> {
    db.steps(wms_notify::AREA, wms_notify::STEPS).await?;
    Ok(wms_notify::Service::new(db.clone()))
}

/// Tells the administrators, once, when devices that connect from away know this server only by a key it no longer has.
pub async fn left_behind(db: &Db, p2p: &wms_p2p::Service, notify: &wms_notify::Service) {
    let Some((made, waiting)) = p2p.to_invite_again() else { return };
    let mut note = wms_notify::Note::new(wms_notify::Kind::Server, "This server has a new connection ID");
    note.body = format!(
        "It changes when a backup made without a password is restored, as such a backup can't keep it. Devices that \
         connect from away and must be invited again: {waiting}."
    );
    note.link = "/page/admin%2Fconnect".into();
    tell_administrators(db, notify, note, &format!("p2pkey:{made}")).await;
}

/// Tells the administrators when scheduled backups begin to fail: once, not at every try.
pub fn tell_of_backups(db: &Db, notify: &wms_notify::Service, backups: &wms_backup::Service) {
    let (db, notify) = (db.clone(), notify.clone());
    backups.on_failing(move |why| {
        let Some(why) = why else { return };
        let mut note = wms_notify::Note::new(wms_notify::Kind::Server, "The scheduled backup failed");
        note.body = why.to_owned();
        note.link = "/page/admin%2Fbackup".into();
        let (db, notify) = (db.clone(), notify.clone());
        tokio::spawn(async move { tell_administrators(&db, &notify, note, "").await });
    });
}

/// Tells the administrators, once for each version, that there is a newer server.
pub async fn newer_version(db: &Db, notify: &wms_notify::Service, version: &str) {
    let mut note = wms_notify::Note::new(wms_notify::Kind::Server, format!("WittyMediaServer {version} is out"));
    note.body = format!("This server runs {}. The update page has what's new.", env!("CARGO_PKG_VERSION"));
    note.link = "/page/admin%2Fupdate".into();
    tell_administrators(db, notify, note, &format!("server:{version}")).await;
}

pub(crate) async fn tell_administrators(db: &Db, notify: &wms_notify::Service, note: wms_notify::Note, about: &str) {
    let sent = async {
        let admins = db
            .read(|c| {
                let mut found = c.prepare("SELECT id FROM accounts WHERE role = 'admin'")?;
                let ids = found.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
                Ok::<_, wms_notify::Error>(ids)
            })
            .await?;
        notify.notes().send(&admins, note, about).await
    };
    if let Err(error) = sent.await {
        tracing::warn!(%error, "administrators couldn't be told something about the server");
    }
}

/// What the flags, the variables and the config file say about remote access. They outrank what Settings saved.
fn remote_keys(config: &Config) -> wms_remote::settings::RemoteConfig {
    let proxies: Vec<String> = config.trusted_proxies.iter().map(ToString::to_string).collect();
    wms_remote::settings::RemoteConfig {
        remote_access: config.remote_access.then_some(true),
        trusted_proxies: (!proxies.is_empty()).then(|| proxies.join(",")),
        public_url: config.public_url.clone(),
    }
}

/// Remote access: reads what the owner saved and puts it to use. With remote access off nothing is opened and
/// nothing wakes up. `listen` is the address the server answers on at home.
pub async fn remote(db: &Db, config: &Config, listen: SocketAddr) -> Result<wms_remote::service::Service, Error> {
    let service = wms_remote::service::Service::new(db.clone(), &config.data_dir, listen, remote_keys(config));
    service.start().await.map_err(|e| Error::System(std::io::Error::other(e)))?;
    Ok(service)
}

/// What remote control and watch parties ask of the server's settings, read when asked, so that a change shows at once.
/// Nothing is cached here: the question is two small reads.
#[derive(Debug, Clone)]
pub struct CoreSwitches {
    /// Where who may start a watch party and the remote control switch are read.
    pub core: wms_core::Core,
    /// Where the watch party switch is read: the settings table, as the settings area keeps it.
    pub db: Db,
}

/// The stored value of one setting, if it has one.
async fn stored(db: &Db, key: &'static str) -> Option<String> {
    db.read(move |c| -> Result<Option<String>, wms_db::Error> {
        use wms_db::rusqlite::OptionalExtension;
        let sql = "SELECT value FROM settings WHERE key = ?1";
        Ok(c.query_row(sql, [key], |r| r.get(0)).optional()?)
    })
    .await
    .unwrap_or(None)
}

impl wms_together::Switches for CoreSwitches {
    fn read(&self) -> wms_together::service::Answer<'_, wms_together::TogetherSettings> {
        Box::pin(async move {
            let defaults = wms_together::TogetherSettings::default();
            // The watch party switch is on unless it says 0, like every other on/off setting.
            let syncplay = stored(&self.db, wms_together::settings::SYNCPLAY).await;
            let syncplay = syncplay.map_or(defaults.syncplay, |v| v != "0");
            // Unreadable settings leave the features as they are by default.
            let Ok(settings) = self.core.settings().await else {
                return wms_together::TogetherSettings { syncplay, ..defaults };
            };
            wms_together::TogetherSettings {
                syncplay,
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
    let stored = stored(db, wms_remote::settings::LAN_DISCOVERY_KEY).await;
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

    #[tokio::test]
    async fn administrators_hear_once_that_devices_must_be_invited_again() {
        let (_folder, db, _core) = rig().await;
        let notify = notifications(&db).await.unwrap();
        db.area(wms_p2p::area()).await.unwrap();
        let ann = db.write(|tx| {
            tx.execute(
                "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES ('ann', 'ann', 'admin', '', 1)",
                [],
            )?;
            let ann = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO p2p_devices (id, account_id, name, platform, how, created_at, last_seen, last_path) \
                 VALUES ('12D3', ?1, 'TV', 'desktop', 'invite', 1000, 2000, 'direct')",
                [ann],
            )?;
            tx.execute("INSERT INTO p2p_identity (id, seed, made_at) VALUES (1, 'x', 3000)", [])?;
            Ok::<_, wms_db::Error>(ann)
        });
        let ann = ann.await.unwrap();
        let p2p = wms_p2p::Service::start(db.clone(), std::sync::Arc::new(wms_p2p::NoHelper));
        let p2p = p2p.await.unwrap();
        for _ in 0..2 {
            left_behind(&db, &p2p, &notify).await;
        }
        let told: Vec<(i64, String, String)> = db
            .read(|c| {
                let mut q = c.prepare("SELECT account_id, title, body FROM notifications")?;
                let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
                Ok::<_, wms_db::Error>(rows)
            })
            .await
            .unwrap();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!((told[0].0, told[0].1.as_str()), (ann, "This server has a new connection ID"));
        assert!(told[0].2.ends_with("invited again: 1."), "{}", told[0].2);
        // And of a new version, once.
        for version in ["9.9.9", "9.9.9", "9.9.10"] {
            newer_version(&db, &notify, version).await;
        }
        let titles: Vec<_> =
            notify.notes().list(ann, 0, 10).await.unwrap().into_iter().map(|n| n.title).take(2).collect();
        assert_eq!(titles, ["WittyMediaServer 9.9.10 is out", "WittyMediaServer 9.9.9 is out"]);
    }

    /// Remote access named when the server starts is on whatever Settings says, however it was named.
    #[test]
    fn remote_access_is_what_the_server_was_started_with() {
        let dir = tempfile::tempdir().unwrap();
        let env = wms_config::Environment::empty(dir.path());
        let load = |options| {
            let options = wms_config::Options { data_dir: Some(dir.path().join("data")), ..options };
            remote_keys(&Config::load_in(options, &env).unwrap())
        };
        assert_eq!(load(wms_config::Options::default()), Default::default());
        let file = "remote-access = true\ntrusted-proxies = \"10.0.0.5, 172.16.0.0/12\"\npublic-url = \"https://tv.example.org\"\n";
        std::fs::write(dir.path().join("config.toml"), file).unwrap();
        let keys = load(wms_config::Options::default());
        assert_eq!(keys.remote_access, Some(true));
        assert_eq!(keys.trusted_proxies.as_deref(), Some("10.0.0.5/32,172.16.0.0/12"));
        assert_eq!(keys.public_url.as_deref(), Some("https://tv.example.org"));
        let flag = wms_config::Options { trusted_proxies: Some("10.0.0.9".into()), ..Default::default() };
        assert_eq!(load(flag).trusted_proxies.as_deref(), Some("10.0.0.9/32"));
    }

    /// The watch party switch is read from the settings table at each question: on by default, off when it says 0.
    #[tokio::test]
    async fn the_watch_party_switch_is_read_each_time() {
        use wms_together::Switches;
        let (_folder, db, core) = rig().await;
        let switches = CoreSwitches { core, db: db.clone() };
        assert!(switches.read().await.syncplay, "off by default");
        for (value, on) in [("0", false), ("1", true)] {
            db.write(move |tx| {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES ('syncplay', ?1) ON CONFLICT(key) DO UPDATE SET value = ?1",
                    [value],
                )
                .map(|_| ())
                .map_err(wms_db::Error::from)
            })
            .await
            .unwrap();
            assert_eq!(switches.read().await.syncplay, on, "{value}");
        }
    }

    /// Who may start a watch party, and playing on other devices, are the server's settings as they are saved.
    #[tokio::test]
    async fn who_may_start_a_party_and_remote_control_come_from_the_settings() {
        use wms_together::{Switches, WhoMayStart};
        let (_folder, db, core) = rig().await;
        let now = CoreSwitches { core, db: db.clone() }.read().await;
        assert!(now.remote_control && now.syncplay_create == WhoMayStart::Everyone, "the defaults");
        db.write(|tx| {
            let sql = "INSERT OR REPLACE INTO settings (key, value) VALUES ('syncplayCreate', 'admins'), ('remoteControl', '0')";
            tx.execute(sql, []).map(|_| ()).map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
        // A server started on what was saved.
        let core = wms_core::Core::new(db.clone()).await.unwrap();
        let now = CoreSwitches { core, db }.read().await;
        assert!(!now.remote_control && now.syncplay_create == WhoMayStart::Admins);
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
