// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the box around a module's program lets it do, from what its manifest asks for and an administrator granted.

use crate::{folders::Picked, native::on_path};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use witty_manifest::{BUNDLED, Manifest};
use wms_sandbox::{Network, Policy};

/// The folders and addresses one program is given.
pub(crate) struct Given<'a> {
    /// The installed version.
    pub(crate) package: &'a Path,
    /// Its data folder, when it has one.
    pub(crate) data: Option<&'a Path>,
    /// The folder of what it can make again, when it has one.
    pub(crate) cache: Option<&'a Path>,
    /// The folder of the libraries a helper brings.
    pub(crate) libraries: Option<&'a Path>,
    /// Its folder for temporary files.
    pub(crate) temporary: &'a Path,
    /// The folder its socket is in.
    pub(crate) sockets: &'a Path,
    /// The folder of the channels of its rooms, when it may have any.
    pub(crate) rooms: Option<&'a Path>,
    /// The address of the Host API.
    pub(crate) host: &'a str,
    /// The port of its way out, when it has one.
    pub(crate) way_out: Option<u16>,
    /// The folders an administrator picked in its settings.
    pub(crate) folders: &'a Picked,
    /// The folder of the native files that were checked for it.
    pub(crate) native: Option<&'a Path>,
    /// The server's own tools, by name.
    pub(crate) tools: &'a BTreeMap<String, PathBuf>,
    /// Whether it may also start the other programs installed on the system. Only for WittyTuner, which then runs what
    /// an administrator typed, and only when the owner allowed that at the server.
    pub(crate) others: bool,
    /// The socket of the container engine, when one answers.
    pub(crate) engine: Option<&'a Path>,
    /// Folders the server was started with for this module to read, and only read.
    pub(crate) own_read: &'a [PathBuf],
}

/// The limits of a program that was granted `capabilities`.
pub(crate) fn policy(m: &Manifest, capabilities: &[String], platform: &str, given: &Given<'_>) -> Policy {
    let granted = |c: &str| m.permission(c).filter(|_| capabilities.iter().any(|x| x == c));
    let mut p = Policy {
        read: vec![given.package.to_owned()],
        write: vec![given.temporary.to_owned(), given.sockets.to_owned()],
        sockets: vec![given.host.into()],
        libraries: given.libraries.map(Path::to_owned),
        ..Policy::default()
    };
    p.write.extend(given.data.into_iter().chain(given.cache).map(Path::to_owned));
    // It opens the channels that are made there, and makes nothing there itself.
    p.sockets.extend(given.rooms.map(Path::to_owned));
    if let Some(asked) = granted("programs") {
        for name in &asked.programs {
            if let Some(tool) = name.strip_prefix("tool:") {
                p.tools |= given.others;
                // A tool installed there still reads what belongs to it. The system's other folders it reads anyway.
                p.read.push("/opt".into());
                // Where `listTools` says it is, which may be none of the system's folders.
                p.run.extend(given.tools.get(tool).cloned().or_else(|| on_path(tool)));
            } else {
                // By its path in the package, or its name among the package's programs for this system.
                let places = ["bin", BUNDLED].map(|f| given.package.join(f).join(platform).join(name));
                p.run.extend([given.package.join(name)].into_iter().chain(places).filter(|f| f.is_file()));
            }
        }
    }
    // Whoever reaches the engine controls the computer: only with the permission for it.
    if granted("containers").is_some() {
        p.sockets.extend(given.engine.map(Path::to_owned));
    }
    if granted("native.run").is_some() {
        p.run.extend(given.native.map(Path::to_owned));
    }
    p.read.extend_from_slice(given.own_read);
    if granted("files.read").is_some() {
        p.read.extend_from_slice(&given.folders.read);
    }
    if granted("files.write").is_some() {
        p.write.extend_from_slice(&given.folders.write);
    }
    if let Some(asked) = granted("devices") {
        p.devices.clone_from(&asked.devices);
    }
    let (network, lan) = (granted("network"), granted("network.listen.lan"));
    let ranges = |protocol: &str| -> Vec<(u16, u16)> {
        let all = network.into_iter().chain(lan).flat_map(|a| &a.ports);
        let port = |n: u32| u16::try_from(n).ok();
        all.filter(|r| r.protocol == protocol).filter_map(|r| Some((port(r.from)?, port(r.to)?))).collect()
    };
    let (tcp, udp) = (ranges("tcp"), ranges("udp"));
    // With listed hosts, or `network.internet`, every connection goes through the way out, which refuses the others.
    let way_out = given.way_out.filter(|_| network.is_some() || granted("network.internet").is_some());
    p.network = if network.is_some_and(|n| n.any) {
        Network::Open { tcp, udp }
    } else if !tcp.is_empty() || !udp.is_empty() {
        Network::Listen { proxy: way_out, tcp, udp }
    } else {
        way_out.map_or(Network::None, Network::Proxy)
    };
    p
}

/// The port of a proxy's address, `http://name:secret@127.0.0.1:port`.
pub(crate) fn port(env: &[(String, String)]) -> Option<u16> {
    env.first()?.1.trim_end_matches('/').rsplit(':').next()?.parse().ok()
}

/// Makes a folder that only this account opens.
pub(crate) fn own(folder: PathBuf) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(&folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(folder)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn limits(permissions: Value, granted: &[&str], way_out: Option<u16>) -> Policy {
        limits_of(permissions, granted, way_out, false)
    }

    fn limits_of(permissions: Value, granted: &[&str], way_out: Option<u16>, others: bool) -> Policy {
        let m: Manifest = serde_json::from_value(json!({
            "id":"echo","name":"Echo","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable",
            "summary":"Says hello.","api":"7","server":">=0.10.0-alpha",
            "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},"permissions":permissions
        }))
        .unwrap();
        let granted: Vec<String> = granted.iter().map(ToString::to_string).collect();
        let given = Given {
            package: Path::new("/m/echo"),
            data: None,
            cache: None,
            libraries: None,
            temporary: Path::new("/t"),
            sockets: Path::new("/s"),
            rooms: None,
            host: "/run/host.sock",
            way_out,
            folders: &Picked { read: vec!["/films".into()], write: vec!["/recordings".into()], ..Picked::default() },
            native: Some(Path::new("/n")),
            tools: &BTreeMap::from([("ffmpeg".to_owned(), PathBuf::from("/server/ffmpeg"))]),
            others,
            engine: Some(Path::new("/run/engine.sock")),
            own_read: &[],
        };
        policy(&m, &granted, "linux-x64", &given)
    }

    #[test]
    fn nothing_granted_is_nothing_allowed() {
        let asks = json!([
            {"capability":"network","why":"It asks others.","any":true},
            {"capability":"programs","why":"It converts.","programs":["tool:ffmpeg"]},
            {"capability":"devices","why":"It tunes in.","devices":["tuner"]}
        ]);
        let p = limits(asks.clone(), &[], None);
        assert_eq!((p.network.clone(), p.programs(), p.devices.len()), (Network::None, false, 0));
        assert_eq!(p.sockets, [PathBuf::from("/run/host.sock")]);
        let p = limits(asks, &["network", "programs", "devices"], Some(4000));
        assert_eq!(p.network, Network::Open { tcp: vec![], udp: vec![] });
        assert!(!p.tools && p.programs() && p.devices == ["tuner"]);
    }

    #[test]
    fn the_container_engine_is_reached_only_with_the_permission() {
        let asks = json!([{"capability":"containers","why":"It runs one.","images":["registry.example.org/a:1"]}]);
        assert_eq!(limits(asks.clone(), &[], None).sockets, [PathBuf::from("/run/host.sock")]);
        let with = limits(asks, &["containers"], None).sockets;
        assert_eq!(with, [PathBuf::from("/run/host.sock"), PathBuf::from("/run/engine.sock")]);
    }

    #[test]
    fn picked_folders_native_files_and_the_servers_tools_are_each_asked_for() {
        let asks = json!([
            {"capability":"programs","why":"It converts.","programs":["tool:ffmpeg"]},
            {"capability":"native.run","why":"It plays."},
            {"capability":"files.read","why":"It reads."},
            {"capability":"files.write","why":"It records."}
        ]);
        let has = |all: &[PathBuf], one: &str| all.iter().any(|p| p == Path::new(one));
        let none = limits(asks.clone(), &[], None);
        assert!(none.run.is_empty() && !has(&none.read, "/films") && !has(&none.write, "/recordings"));
        let p = limits(asks.clone(), &["files.read"], None);
        assert!(has(&p.read, "/films") && !has(&p.write, "/films") && !has(&p.write, "/recordings"));
        let p = limits(asks, &["programs", "native.run", "files.write"], None);
        assert!(has(&p.run, "/server/ffmpeg") && has(&p.run, "/n") && has(&p.write, "/recordings"));
        assert!(!has(&p.read, "/films"));
    }

    #[test]
    fn only_wittytuner_is_told_of_the_owners_programs_and_only_when_allowed() {
        assert_eq!(crate::own_programs("wittytuner", true), Some(("WMS_TUNER_COMMANDS".into(), "1".into())));
        assert_eq!(crate::own_programs("wittytuner", false), None);
        for other in ["wittytv", "WittyTuner", "wittytuner2", ""] {
            assert_eq!(crate::own_programs(other, true), None, "{other}");
        }
        assert!(!crate::Setup::default().tuner_commands, "off unless it is said");
    }

    #[test]
    fn a_module_goes_by_the_time_zone_the_server_was_started_in() {
        let zone = |own: &str| crate::started_in_zone(Some(own.to_owned()));
        assert_eq!(zone("Europe/Madrid"), Some(("TZ".into(), "Europe/Madrid".into())));
        assert_eq!((zone(""), zone(" "), crate::started_in_zone(None)), (None, None, None));
    }

    #[test]
    fn cores_somebody_adds_stay_off_unless_the_computers_owner_allows_them() {
        assert_eq!(crate::cores_lock("wittyplay", false), Some(("WMS_GAMING_NO_CUSTOM_CORES".into(), "1".into())));
        assert_eq!(crate::cores_lock("wittyplay", true), None);
        assert_eq!(crate::cores_lock("wittytv", false), None);
        assert!(!crate::Setup::default().custom_cores, "off unless it is said");
    }

    #[test]
    fn only_wittyplay_is_told_of_the_test_console() {
        assert_eq!(crate::test_console("wittyplay", true), Some(("WMS_GAMING_TESTCORE".into(), "1".into())));
        assert!(crate::test_console("wittyplay", false).is_none() && crate::test_console("wittytuner", true).is_none());
    }

    #[test]
    fn only_wittytuner_gets_the_folders_named_at_the_server_and_only_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let (server, lists) = (dir.path().join("outer/server"), dir.path().join("lists"));
        std::fs::create_dir_all(server.join("module-data")).unwrap();
        std::fs::create_dir_all(&lists).unwrap();
        std::fs::write(dir.path().join("a-file"), "x").unwrap();
        let kept = |named: PathBuf| crate::tuner_folders(&[named], &server);
        assert_eq!(kept(lists.clone()), [lists.canonicalize().unwrap()]);
        let root = dir.path().ancestors().last().unwrap().to_owned();
        for (named, why) in [
            (PathBuf::from("lists"), "relative"),
            (dir.path().join("nowhere"), "not there"),
            (dir.path().join("a-file"), "a file"),
            (root, "a root"),
            (server.clone(), "the server's data"),
            (server.join("module-data"), "inside it"),
            (dir.path().join("outer"), "above it"),
        ] {
            assert!(kept(named).is_empty(), "{why}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&server, lists.join("in")).unwrap();
            assert!(kept(lists.join("in")).is_empty(), "a link to the server's data");
        }
        let folders = kept(lists.clone());
        let told = crate::own_files("wittytuner", &folders).unwrap();
        assert_eq!((told.0.as_str(), PathBuf::from(told.1)), ("WMS_TUNER_FILES", folders[0].clone()));
        assert_eq!(crate::own_folders("wittytuner", &folders), folders);
        for other in ["wittytv", "WittyTuner", "wittytuner2", ""] {
            assert_eq!(crate::own_files(other, &folders), None, "{other}");
            assert!(crate::own_folders(other, &folders).is_empty(), "{other}");
        }
        assert!(crate::own_files("wittytuner", &[]).is_none() && crate::Setup::default().tuner_files.is_empty());
    }

    #[test]
    fn a_named_tool_is_the_only_program_it_starts() {
        let asks = || json!([{"capability":"programs","why":"It converts.","programs":["tool:ffmpeg"]}]);
        let unknown = json!([{"capability":"programs","why":"It converts.","programs":["tool:wms-no-such-tool"]}]);
        let none = limits(unknown, &["programs"], None);
        assert!(!none.tools && none.run.is_empty(), "one that isn't here opens nothing else");
        let kept = limits_of(asks(), &["programs"], None, false);
        assert!(!kept.tools && kept.run == [PathBuf::from("/server/ffmpeg")]);
        assert!(limits_of(asks(), &["programs"], None, true).tools, "what the owner allowed at the server");
        assert!(!limits_of(asks(), &[], None, true).programs(), "and nothing without the permission");
    }

    #[test]
    fn a_module_with_listed_hosts_goes_through_its_way_out() {
        let asks = json!([
            {"capability":"network","why":"It asks others.","hosts":["example.com"]},
            {"capability":"network.listen.lan","why":"It streams at home.",
             "ports":[{"protocol":"udp","from":47998,"to":48000,"why":"Video and sound."}]}
        ]);
        assert_eq!(limits(asks.clone(), &["network"], Some(4000)).network, Network::Proxy(4000));
        let both = limits(asks.clone(), &["network", "network.listen.lan"], Some(4000));
        let udp = vec![(47998, 48000)];
        let listens = |proxy| Network::Listen { proxy, tcp: vec![], udp: udp.clone() };
        assert_eq!(both.network, listens(Some(4000)), "connections still go through the way out");
        let alone = limits(asks.clone(), &["network.listen.lan"], Some(4000));
        assert_eq!(alone.network, listens(None), "a way out it wasn't granted isn't one");
        assert_eq!(limits(asks, &["network", "network.listen.lan"], None).network, listens(None));
        let asks = json!([{"capability":"network.internet","why":"It asks anyone."}]);
        assert_eq!(limits(asks.clone(), &["network.internet"], Some(4000)).network, Network::Proxy(4000));
        assert_eq!(limits(asks, &[], Some(4000)).network, Network::None);
        let env = vec![("HTTPS_PROXY".to_owned(), "http://m:s3cret@127.0.0.1:4123".to_owned())];
        assert_eq!(port(&env), Some(4123));
    }
}
