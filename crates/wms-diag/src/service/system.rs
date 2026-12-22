// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the administrator's system screen shows: the machine, the addresses and the hardware encoders.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use serde::Serialize;

use super::Diag;
use crate::hardware::{self, GpuDevice, HwStatus};

/// What the hardware test found, or how far it has got.
#[derive(Debug, Default)]
pub(crate) enum Hardware {
    #[default]
    NotAsked,
    Testing,
    Done(Box<Result<hardware::Report, String>>),
}

/// The machine and server, for the administrator's system screen.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemFacts {
    /// Addresses other devices on the home network can open.
    pub lan_urls: Vec<String>,
    /// The address this computer has on the home network, even while the server listens on this computer only.
    pub lan_guess: String,
    /// Whether the server listens on this computer only.
    pub local_only: bool,
    /// The server's version.
    pub version: String,
    /// `linux`, `windows` or `macos`.
    pub os: String,
    /// The processor family.
    pub arch: String,
    /// This computer's name.
    pub hostname: String,
    /// The data folder.
    pub data_dir: String,
    /// The FFmpeg that was tested, when there is one.
    pub ffmpeg: String,
    /// The hardware video encoders this FFmpeg has.
    pub encoders: Vec<String>,
    /// Each hardware encoder and whether it works.
    pub hardware: Vec<HwStatus>,
    /// Whether the hardware has been tested yet.
    pub hw_tested: bool,
    /// Why the hardware couldn't be tested, when it couldn't.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hw_problem: String,
    /// The graphics devices.
    pub gpus: Vec<GpuDevice>,
    /// What the graphics chip is used for, in a line.
    pub graphics: String,
    /// Whether the server runs in a container.
    pub container: bool,
    /// Windows only: whether Smart App Control is on, in words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub smart_app_control: String,
}

fn private4(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

/// The addresses to give out, from where the server listens, the computer's own addresses and its main one.
/// Returns the addresses others can use, the best guess at the home address, and whether the server listens on this
/// computer only.
pub fn home_urls(listen: IpAddr, port: u16, ips: &[IpAddr], main: Option<IpAddr>) -> (Vec<String>, String, bool) {
    let url = |ip: Ipv4Addr| format!("http://{ip}:{port}");
    let mut home: Vec<Ipv4Addr> = Vec::new();
    for ip in main.into_iter().chain(ips.iter().copied()) {
        if let IpAddr::V4(v4) = ip
            && private4(v4)
            && !home.contains(&v4)
        {
            home.push(v4);
        }
    }
    let guess = home.first().map(|ip| url(*ip)).unwrap_or_default();
    if !listen.is_unspecified() {
        if listen.is_loopback() {
            return (Vec::new(), guess, true);
        }
        // One address of this computer: only that one answers.
        return match listen {
            IpAddr::V4(v4) if private4(v4) => (vec![url(v4)], url(v4), false),
            _ => (Vec::new(), guess, false),
        };
    }
    (home.iter().map(|ip| url(*ip)).collect(), guess, false)
}

/// The address this computer's traffic to the rest of the network leaves from. A datagram socket is pointed at a
/// documentation address to ask the system which; nothing is sent.
fn main_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

fn own_addresses() -> Vec<IpAddr> {
    let Ok(networks) = sysinfo::Networks::new_with_refreshed_list() else { return Vec::new() };
    networks.values().flat_map(|n| n.ip_networks().iter().map(|i| i.addr)).collect()
}

/// The address devices at home open a server listening on `listen` with, found as things are now; this computer's own
/// when it has no address at home.
pub async fn home_address(listen: std::net::SocketAddr) -> String {
    let (ips, main) = tokio::task::spawn_blocking(|| (own_addresses(), main_address())).await.unwrap_or_default();
    let (urls, _, _) = home_urls(listen.ip(), listen.port(), &ips, main);
    let own = || match listen.ip() {
        ip if ip.is_unspecified() => format!("http://127.0.0.1:{}", listen.port()),
        _ => format!("http://{listen}"),
    };
    urls.into_iter().next().unwrap_or_else(own)
}

impl Diag {
    /// The machine and server facts. The first ask starts testing the hardware encoders in the background (when the
    /// server may), and later asks show how far it got.
    pub async fn system(&self, listen: IpAddr, port: u16) -> SystemFacts {
        let setup = &self.inner().setup;
        let start = {
            let mut h = self.inner().hardware.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let first = matches!(*h, Hardware::NotAsked) && setup.probe_hardware;
            if first {
                *h = Hardware::Testing;
            }
            first
        };
        if start {
            let inner = self.arc();
            tokio::task::spawn_blocking(move || {
                let found = hardware::locate_ffmpeg(inner.setup.ffmpeg.clone())
                    .and_then(|p| hardware::probe(&p))
                    .map_err(|e| e.to_string());
                *inner.hardware.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Hardware::Done(Box::new(found));
            });
        }
        let (ips, main) = tokio::task::spawn_blocking(|| (own_addresses(), main_address())).await.unwrap_or_default();
        let (lan_urls, lan_guess, local_only) = home_urls(listen, port, &ips, main);
        let mut facts = SystemFacts {
            lan_urls,
            lan_guess,
            local_only,
            version: env!("CARGO_PKG_VERSION").into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            hostname: sysinfo::System::host_name().unwrap_or_default(),
            data_dir: setup.data_dir.display().to_string(),
            ffmpeg: setup.ffmpeg.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            encoders: Vec::new(),
            hardware: Vec::new(),
            hw_tested: false,
            hw_problem: String::new(),
            gpus: Vec::new(),
            graphics: String::new(),
            container: crate::machine::info::in_container(),
            smart_app_control: crate::appcontrol::state().map(|s| s.words().to_owned()).unwrap_or_default(),
        };
        match &*self.inner().hardware.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Hardware::Done(done) => {
                facts.hw_tested = true;
                match done.as_ref() {
                    Ok(r) => {
                        facts.ffmpeg.clone_from(&r.ffmpeg);
                        facts.encoders = r.encoders.iter().filter(|e| e.compiled).map(|e| e.name.clone()).collect();
                        facts.hardware.clone_from(&r.encoders);
                        facts.gpus.clone_from(&r.gpus);
                        facts.graphics = r.graphics.line();
                    }
                    Err(e) => facts.hw_problem.clone_from(e),
                }
            }
            Hardware::Testing | Hardware::NotAsked => {}
        }
        facts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().expect("address")
    }

    #[test]
    fn addresses_follow_where_the_server_listens() {
        let ips = [ip("127.0.0.1"), ip("192.168.1.20"), ip("10.0.0.4"), ip("203.0.113.5"), ip("fe80::1")];
        let all = home_urls(ip("0.0.0.0"), 9797, &ips, Some(ip("10.0.0.4")));
        assert_eq!(
            all,
            (
                vec!["http://10.0.0.4:9797".into(), "http://192.168.1.20:9797".into()],
                "http://10.0.0.4:9797".into(),
                false
            )
        );
        let local = home_urls(ip("127.0.0.1"), 9797, &ips, None);
        assert_eq!((local.0.len(), local.1.as_str(), local.2), (0, "http://192.168.1.20:9797", true));
        let one = home_urls(ip("192.168.1.20"), 80, &ips, None);
        assert_eq!(one, (vec!["http://192.168.1.20:80".into()], "http://192.168.1.20:80".into(), false));
        assert!(home_urls(ip("203.0.113.5"), 80, &ips, None).0.is_empty());
        assert!(home_urls(ip("::"), 80, &[ip("8.8.8.8")], None).0.is_empty());
    }
}
