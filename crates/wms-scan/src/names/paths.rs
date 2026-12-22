// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where files may be read from (LIB-150, LIB-151). Everything here works on names and touches
//! nothing, so a path from an untrusted file can be checked without the machine contacting the
//! server a network path names. The folder walk adds the link checks that need the disk.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Component, Path, PathBuf};

/// A path with `.` and `..` worked out by name alone, like Go's `filepath.Clean`. Never goes
/// above the root of the path.
pub fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// Whether `path` is an absolute path inside one of `roots`, by name alone.
pub fn in_roots<P: AsRef<Path>>(path: &Path, roots: &[P]) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let clean = lexical_clean(path);
    roots.iter().any(|r| clean.starts_with(lexical_clean(r.as_ref())))
}

/// Pictures and files may be read only from inside a library folder or the server's own folders
/// (its cache and metadata folders). A relative path, one that climbs out with `..`, or one
/// anywhere else is refused (LIB-151).
pub fn path_allowed<P: AsRef<Path>, Q: AsRef<Path>>(path: &Path, library_roots: &[P], server_dirs: &[Q]) -> bool {
    in_roots(path, library_roots) || in_roots(path, server_dirs)
}

/// Whether an address names this machine or the local network, which a picture must never be
/// fetched from: loopback, private, link-local, unspecified, unique-local, shared (carrier-grade)
/// and multicast ranges, and IPv4 inside IPv6.
pub fn is_internal_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => internal_v4(a),
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return internal_v4(v4);
            }
            let s = a.segments();
            a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || a == Ipv6Addr::LOCALHOST
        }
    }
}

fn internal_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_unspecified()
        || a.is_multicast()
        || a.is_broadcast()
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        || o[0] == 0
}

/// Whether a web address's host is internal by name: `localhost`, `*.local`, `*.internal`,
/// `*.localhost`, a name with no dot, or an internal IP address.
pub fn is_internal_host(host: &str) -> bool {
    let h = host.trim().trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    if h.is_empty() {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_internal_ip(ip);
    }
    h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".lan")
        || !h.contains('.')
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn only_inside_a_library_or_the_servers_folders() {
        // An absolute path needs a drive on Windows.
        let abs = |p: &str| PathBuf::from(if cfg!(windows) { format!("C:{p}") } else { p.to_owned() });
        let libs = [abs("/media/films"), abs("/media/shows")];
        let own = [abs("/var/wms/cache")];
        assert!(path_allowed(&abs("/media/films/a/poster.jpg"), &libs, &own));
        assert!(path_allowed(&abs("/var/wms/cache/x.png"), &libs, &own));
        for bad in [
            "/etc/passwd",
            "relative.jpg",
            "/media/films/../../etc/passwd",
            "/media/filmsX/a.jpg",
            "/media",
            "cache:../../wms.db",
            "/var/wms/cache/../wms.db",
        ] {
            assert!(!path_allowed(&abs(bad), &libs, &own), "{bad}");
        }
        assert!(path_allowed(&abs("/media/films/./a/../b.jpg"), &libs, &own));
        assert!(!in_roots::<PathBuf>(&abs("/media/films/a.jpg"), &[]));
    }

    #[test]
    fn cleaning_by_name() {
        assert_eq!(lexical_clean(Path::new("/a/b/../c/./d")), Path::new("/a/c/d"));
        assert_eq!(lexical_clean(Path::new("/../a")), Path::new("/a"));
        assert_eq!(lexical_clean(Path::new("a/../../b")), Path::new("../b"));
    }

    #[test]
    fn internal_addresses_are_refused() {
        for h in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.5",
            "172.16.0.1",
            "169.254.1.1",
            "0.0.0.0",
            "100.64.0.1",
            "::1",
            "fe80::1",
            "fd00::5",
            "::ffff:127.0.0.1",
            "localhost",
            "printer.local",
            "nas",
            "[::1]",
            "x.internal",
            "",
        ] {
            assert!(is_internal_host(h), "{h}");
        }
        for h in ["93.184.216.34", "example.org", "2606:4700::1111"] {
            assert!(!is_internal_host(h), "{h}");
        }
    }
}
