// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The box on Linux. Landlock says which files, ports, sockets and other programs a program reaches; what it can't say
//! is said by seccomp, which sees a call's numbers but never a path or an address.
//!
//! An older kernel lacks some of Landlock. What it has is used, and [`layers`] says the rest is missing.

use crate::{Error, Layers, Network, Policy};
use landlock::{
    ABI, Access, AccessFs, AccessNet, BitFlags, LandlockStatus, NetPort, RestrictionStatus, Ruleset, RulesetAttr,
    RulesetCreatedAttr, RulesetStatus, Scope, make_bitflags, path_beneath_rules,
};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule, TargetArch,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const NEWEST: ABI = ABI::V10;

const READ: BitFlags<AccessFs> = make_bitflags!(AccessFs::{ ReadFile | ReadDir });
const RUN: BitFlags<AccessFs> = make_bitflags!(AccessFs::{ ReadFile | ReadDir | Execute });
const USE: BitFlags<AccessFs> = make_bitflags!(AccessFs::{ ReadFile | ReadDir | WriteFile | IoctlDev });
const CONNECT: BitFlags<AccessFs> = make_bitflags!(AccessFs::{ ResolveUnix });

/// What every program may read: the system's own files, which any account can.
const SYSTEM: [&str; 8] = ["/usr", "/lib", "/lib64", "/bin", "/proc", "/sys", "/nix/store", "/var/cache/fontconfig"];
/// Of the system's settings, only what the C library and TLS read in every program. The rest says how this computer is
/// set up, and holds secrets where the server's account may read them.
const SETTINGS: [&str; 27] = [
    // The loader.
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/ld.so.preload",
    "/etc/ld-musl-x86_64.path",
    "/etc/ld-musl-aarch64.path",
    // Finding addresses by name.
    "/etc/resolv.conf",
    "/etc/hosts",
    "/etc/host.conf",
    "/etc/nsswitch.conf",
    "/etc/gai.conf",
    "/etc/services",
    "/etc/protocols",
    // The time zone.
    "/etc/localtime",
    "/etc/timezone",
    // Whose certificates are trusted, and never the folders where private keys are.
    "/etc/ssl/certs",
    "/etc/ssl/cert.pem",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/openssl.cnf",
    "/etc/pki/tls/certs",
    "/etc/pki/tls/cert.pem",
    "/etc/pki/tls/openssl.cnf",
    "/etc/pki/ca-trust/extracted",
    "/etc/ca-certificates/extracted",
    "/etc/crypto-policies",
    // The names of accounts and groups.
    "/etc/passwd",
    "/etc/group",
];
/// Where the system's programs are.
const PROGRAMS: [&str; 7] = ["/usr", "/bin", "/sbin", "/lib", "/lib64", "/opt", "/nix/store"];
/// Devices that are no device.
const PLAIN: [&str; 6] = ["/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom", "/dev/tty"];
/// Who answers for names, where the C library asks another program.
const NAMES: [&str; 3] = ["/run/systemd/resolve", "/run/nscd", "/run/avahi-daemon"];

/// Limits this process, and whatever it becomes and starts. Says which parts of the box hold it now.
pub(crate) fn limit(policy: &Policy, program: &Path) -> Result<Layers, Error> {
    let status = landlock(policy, program)?;
    let filtered = seccomp(&policy.network)?;
    let abi = match status.landlock {
        LandlockStatus::Available { effective_abi, .. } if status.ruleset != RulesetStatus::NotEnforced => {
            effective_abi
        }
        _ => ABI::Unsupported,
    };
    Ok(parts(abi, filtered))
}

/// Which parts hold, from which rules the kernel took and whether calls are filtered.
fn parts(abi: ABI, filtered: bool) -> Layers {
    Layers {
        files: abi >= ABI::V3, // before that a file could be emptied
        network: filtered,
        ports: abi >= ABI::V4,
        programs: abi >= ABI::V1,
        others: abi >= ABI::V6,
        sockets: abi >= ABI::V9,
        packets: abi >= ABI::V10,
    }
}

/// What starts every program that isn't whole in itself. It has to be runnable, or nothing is.
fn loaders() -> Vec<PathBuf> {
    let folders = ["/lib", "/lib64", "/usr/lib", "/usr/lib64"].map(PathBuf::from);
    // Debian keeps them in a folder per architecture.
    let deeper = folders.iter().map(|f| f.join(format!("{}-linux-gnu", std::env::consts::ARCH))).collect::<Vec<_>>();
    let starts = |n: &str| n.starts_with("ld-linux") || n.starts_with("ld-musl");
    folders
        .iter()
        .chain(&deeper)
        .filter_map(|f| std::fs::read_dir(f).ok())
        .flat_map(|entries| entries.flatten())
        .filter(|e| e.file_name().to_str().is_some_and(starts))
        .map(|e| e.path())
        .collect()
}

/// The entries of a folder whose names start with one of these.
fn starting(folder: &Path, starts: &[&str]) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let fits = |e: &std::fs::DirEntry| starts.iter().any(|s| e.file_name().to_string_lossy().starts_with(s));
    entries.filter(fits).map(|e| e.path()).collect()
}

/// The files of the USB devices with this maker and product, as `usb:1234:abcd` names them, from what the system says is
/// plugged in now.
fn usb(name: &str, plugged: &Path, bus: &Path) -> Vec<PathBuf> {
    let Some((maker, product)) = name.split_once(':') else { return Vec::new() };
    let entries = std::fs::read_dir(plugged).into_iter().flatten().flatten();
    let file = |e: std::fs::DirEntry| {
        let said = |what: &str| std::fs::read_to_string(e.path().join(what)).ok().map(|s| s.trim().to_owned());
        let same = said("idVendor")?.eq_ignore_ascii_case(maker) && said("idProduct")?.eq_ignore_ascii_case(product);
        let (on, number): (u16, u16) = (said("busnum")?.parse().ok()?, said("devnum")?.parse().ok()?);
        same.then(|| bus.join(format!("{on:03}/{number:03}")))
    };
    entries.filter_map(file).collect()
}

/// The files of the kinds of devices a module was granted, as they are now. One that is plugged in later is reached once
/// the module starts again.
fn devices(kinds: &[String]) -> Vec<PathBuf> {
    let dev = Path::new("/dev");
    let mut all = Vec::new();
    for kind in kinds {
        match kind.as_str() {
            "tuner" => {
                all.extend(["/dev/dvb", "/dev/v4l"].map(PathBuf::from));
                all.extend(starting(dev, &["video", "vbi", "radio", "swradio"]));
            }
            "gpu" => {
                all.extend(["/dev/dri", "/dev/kfd", "/dev/shm", "/dev/dxg"].map(PathBuf::from));
                all.extend(starting(dev, &["nvidia"]));
            }
            "optical" => all.extend(starting(dev, &["sr"])),
            "audio" => all.push("/dev/snd".into()),
            k => {
                if let Some(name) = k.strip_prefix("usb:") {
                    all.extend(usb(name, Path::new("/sys/bus/usb/devices"), Path::new("/dev/bus/usb")));
                }
            }
        }
    }
    all
}

/// Every port of some ranges.
fn each(ranges: &[(u16, u16)]) -> impl Iterator<Item = u16> {
    ranges.iter().flat_map(|(a, b)| *a..=*b)
}

fn landlock(policy: &Policy, program: &Path) -> Result<RestrictionStatus, Error> {
    // A program can't be put in the folders it writes in and then run, and no device made there.
    let write = AccessFs::from_all(NEWEST) & !make_bitflags!(AccessFs::{ Execute | MakeChar | MakeBlock });
    let mut rules = Ruleset::default()
        .handle_access(AccessFs::from_all(NEWEST))?
        .handle_access(AccessNet::BindTcp)?
        .scope(Scope::from_all(NEWEST))?;
    let mut ports: Vec<(u16, BitFlags<AccessNet>)> = Vec::new();
    match &policy.network {
        Network::None => rules = rules.handle_access(AccessNet::ConnectTcp)?,
        Network::Proxy(port) => {
            rules = rules.handle_access(AccessNet::ConnectTcp)?;
            ports.push((*port, AccessNet::ConnectTcp.into()));
        }
        Network::Listen { proxy, tcp, udp } => {
            rules = rules.handle_access(AccessNet::ConnectTcp)?.handle_access(AccessNet::BindUdp)?;
            ports.extend(proxy.map(|p| (p, AccessNet::ConnectTcp.into())));
            ports.extend(each(tcp).map(|p| (p, AccessNet::BindTcp.into())));
            ports.extend(each(udp).map(|p| (p, AccessNet::BindUdp.into())));
        }
        Network::Open { tcp, udp } => {
            // A port the system picks, too.
            ports.extend(each(tcp).chain([0]).map(|p| (p, AccessNet::BindTcp.into())));
            if !udp.is_empty() {
                rules = rules.handle_access(AccessNet::BindUdp)?;
                ports.extend(each(udp).chain([0]).map(|p| (p, AccessNet::BindUdp.into())));
            }
        }
    }

    // A path that isn't there is left out: there is nothing to reach.
    let mut made = rules
        .create()?
        .add_rules(path_beneath_rules(SYSTEM, READ))?
        .add_rules(path_beneath_rules(SETTINGS, READ))?
        .add_rules(path_beneath_rules(PLAIN, USE))?
        .add_rules(path_beneath_rules(&policy.read, READ))?
        .add_rules(path_beneath_rules(&policy.write, write))?
        .add_rules(path_beneath_rules(&policy.sockets, CONNECT))?
        .add_rules(path_beneath_rules(devices(&policy.devices), USE))?
        .add_rules(path_beneath_rules(loaders(), RUN))?
        .add_rules(path_beneath_rules(policy.run.iter().map(PathBuf::as_path).chain([program]), RUN))?;
    if policy.tools {
        made = made.add_rules(path_beneath_rules(PROGRAMS, RUN))?;
    }
    if policy.programs() {
        made = made.add_rules(path_beneath_rules(["/dev/shm"], write))?;
        // A module that boxes in what it starts gives it accounts of its own there. Root could change the system.
        if !rustix::process::geteuid().is_root() {
            made = made.add_rules(path_beneath_rules(["/proc"], READ | AccessFs::WriteFile))?;
        }
    }
    if matches!(policy.network, Network::Open { .. }) {
        made = made.add_rules(path_beneath_rules(NAMES, READ | CONNECT))?;
    }
    if policy.devices.iter().any(|d| d == "audio") {
        let own = format!("/run/user/{}", rustix::process::geteuid().as_raw());
        let sound = ["pulse", "pipewire-0"].map(|n| Path::new(&own).join(n));
        made = made.add_rules(path_beneath_rules(sound, READ | CONNECT))?;
    }
    for (port, access) in ports {
        made = made.add_rule(NetPort::new(port, access))?;
    }
    Ok(made.restrict_self()?)
}

/// Calls no module needs, and that reach past Landlock.
const NEVER: &[libc::c_long] = &[
    // Who may use a file. `fchmod` stays: it takes a file the program could open, and copying one needs it.
    libc::SYS_fchmodat,
    libc::SYS_fchmodat2,
    libc::SYS_fchown,
    libc::SYS_fchownat,
    // An access list is one of these.
    libc::SYS_setxattr,
    libc::SYS_lsetxattr,
    libc::SYS_fsetxattr,
    libc::SYS_removexattr,
    libc::SYS_lremovexattr,
    libc::SYS_fremovexattr,
    463, // setxattrat, on every architecture
    466, // removexattrat
    // Other programs.
    libc::SYS_ptrace,
    libc::SYS_process_vm_readv,
    libc::SYS_process_vm_writev,
    // The kernel's more exposed corners.
    libc::SYS_bpf,
    libc::SYS_perf_event_open,
    libc::SYS_userfaultfd,
    libc::SYS_keyctl,
    libc::SYS_add_key,
    libc::SYS_request_key,
    libc::SYS_setns,
    // It makes sockets with no call to see.
    libc::SYS_io_uring_setup,
    libc::SYS_io_uring_enter,
    libc::SYS_io_uring_register,
    // The older names, which newer architectures never had.
    #[cfg(target_arch = "x86_64")]
    libc::SYS_chmod,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_chown,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_lchown,
];

fn is(arg: u8, op: SeccompCmpOp, value: libc::c_int) -> Result<SeccompCondition, seccompiler::BackendError> {
    SeccompCondition::new(arg, SeccompCmpArgLen::Dword, op, value.cast_unsigned().into())
}

/// The sockets a program may not make. Any one of the rules refuses.
fn sockets(network: &Network) -> Result<Vec<SeccompRule>, seccompiler::BackendError> {
    use SeccompCmpOp::{Eq, MaskedEq, Ne};
    const KIND: u64 = 0xf; // the rest of the type is flags
    let away = || is(0, Ne, libc::AF_UNIX);
    // TCP, packets when there are some, and nothing else: Landlock holds only those to a port.
    let few = |packets: bool| {
        let mut protocol = vec![away()?, is(2, Ne, 0)?, is(2, Ne, libc::IPPROTO_TCP)?];
        let mut never = vec![libc::SOCK_RAW, libc::SOCK_RDM, libc::SOCK_SEQPACKET, libc::SOCK_DCCP];
        if packets {
            protocol.push(is(2, Ne, libc::IPPROTO_UDP)?);
        } else {
            never.push(libc::SOCK_DGRAM);
        }
        let mut v = vec![
            SeccompRule::new(vec![away()?, is(0, Ne, libc::AF_INET)?, is(0, Ne, libc::AF_INET6)?])?,
            SeccompRule::new(protocol)?,
        ];
        for kind in never {
            v.push(SeccompRule::new(vec![away()?, is(1, MaskedEq(KIND), kind)?])?);
        }
        Ok::<_, seccompiler::BackendError>(v)
    };
    Ok(match network {
        Network::None => vec![SeccompRule::new(vec![away()?])?],
        Network::Proxy(_) => few(false)?,
        Network::Listen { udp, .. } => few(!udp.is_empty())?,
        // These would take calls on any port.
        Network::Open { .. } => vec![
            SeccompRule::new(vec![away()?, is(2, Eq, libc::IPPROTO_MPTCP)?])?,
            SeccompRule::new(vec![away()?, is(2, Eq, libc::IPPROTO_SCTP)?])?,
            SeccompRule::new(vec![is(0, Eq, libc::AF_PACKET)?])?,
        ],
    })
}

/// The filter for a program, or `None` on an architecture that has none.
fn filter(network: &Network) -> Result<Option<BpfProgram>, Error> {
    let Ok(arch) = TargetArch::try_from(std::env::consts::ARCH) else { return Ok(None) };
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = NEVER.iter().map(|n| (*n, vec![])).collect();
    rules.insert(libc::SYS_socket, sockets(network)?);
    // The same calls under the numbers of the x32 programs of the same processor, some of which have their own.
    #[cfg(target_arch = "x86_64")]
    {
        const X32: i64 = 0x4000_0000;
        let mut same: BTreeMap<i64, Vec<SeccompRule>> = rules.iter().map(|(n, r)| (n | X32, r.clone())).collect();
        same.extend([521, 539, 540].map(|n| (n | X32, vec![])));
        rules.append(&mut same);
    }
    let refuse = SeccompAction::Errno(libc::EPERM.cast_unsigned());
    Ok(Some(SeccompFilter::new(rules, SeccompAction::Allow, refuse, arch)?.try_into()?))
}

fn seccomp(network: &Network) -> Result<bool, Error> {
    let Some(filter) = filter(network)? else { return Ok(false) };
    seccompiler::apply_filter(&filter)?;
    Ok(true)
}

/// Whether a program that may reach any address is still kept from the sockets of other programs. It is tried on a
/// thread of its own, as the limits are a thread's.
fn open_keeps_from_sockets() -> bool {
    let Ok(other) = crate::Other::new() else { return false };
    let at = other.at.clone();
    let tried = std::thread::spawn(move || {
        let policy = Policy { network: Network::Open { tcp: vec![], udp: vec![] }, ..Policy::default() };
        limit(&policy, Path::new("/")).is_ok() && crate::refused(&at)
    });
    tried.join().unwrap_or(false)
}

/// Which parts there are, by limiting this process.
pub(crate) fn layers() -> Layers {
    let kept = open_keeps_from_sockets();
    let has = limit(&Policy::default(), Path::new("/")).unwrap_or_default();
    Layers { sockets: has.sockets && kept, ..has }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_is_made_for_every_network() {
        let udp = vec![(5000, 5001)];
        for n in [
            Network::None,
            Network::Proxy(1),
            Network::Listen { proxy: Some(1), tcp: vec![], udp: udp.clone() },
            Network::Listen { proxy: None, tcp: vec![(8009, 8009)], udp: vec![] },
            Network::Open { tcp: vec![], udp },
        ] {
            assert!(filter(&n).unwrap().is_some_and(|f| !f.is_empty()));
        }
    }

    #[test]
    fn a_kernel_without_the_rules_or_the_filter_lacks_parts() {
        assert_eq!(parts(ABI::Unsupported, false), Layers::default());
        assert_eq!(parts(ABI::Unsupported, true), Layers { network: true, ..Layers::default() });
        assert_eq!(parts(NEWEST, false), Layers { network: false, ..Layers::ALL });
        assert_eq!(parts(ABI::V8, true).lacking(&[]), ["sockets", "packets"]);
        assert_eq!(parts(NEWEST, true), Layers::ALL);
    }

    #[test]
    fn a_usb_permission_reaches_the_device_it_names() {
        let dir = tempfile::tempdir().unwrap();
        let plug = |name: &str, says: [(&str, &str); 4]| {
            std::fs::create_dir(dir.path().join(name)).unwrap();
            says.iter().for_each(|(file, text)| std::fs::write(dir.path().join(name).join(file), text).unwrap());
        };
        plug("1-2", [("idVendor", "0a1b\n"), ("idProduct", "00ff\n"), ("busnum", "1\n"), ("devnum", "7\n")]);
        plug("1-3", [("idVendor", "0a1b\n"), ("idProduct", "0100\n"), ("busnum", "1\n"), ("devnum", "8\n")]);
        std::fs::create_dir(dir.path().join("1-3:1.0")).unwrap();
        let found = |name: &str| usb(name, dir.path(), Path::new("/dev/bus/usb"));
        assert_eq!(found("0a1b:00ff"), [PathBuf::from("/dev/bus/usb/001/007")]);
        for none in ["0a1b:9999", "0a1b", "", ":"] {
            assert!(found(none).is_empty(), "{none}");
        }
    }

    #[test]
    fn a_tuner_is_not_every_device() {
        let all = devices(&["tuner".into()]);
        assert!(all.contains(&"/dev/dvb".into()) && !all.contains(&"/dev".into()));
        assert!(!SYSTEM.contains(&"/etc") && !SETTINGS.contains(&"/etc"));
    }

    #[test]
    fn what_starts_programs_is_found() {
        assert!(!loaders().is_empty());
    }
}
