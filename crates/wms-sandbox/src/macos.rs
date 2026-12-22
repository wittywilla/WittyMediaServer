// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The box on macOS: a profile for the system's own sandbox. It is text, so it is tested on every system.

use crate::{Network, Policy};
use std::{
    fmt::Write,
    path::{Path, PathBuf},
};

/// The system's program that starts another in a sandbox. Apple calls it deprecated, and still ships it: its own
/// programs use the same profiles.
#[cfg(target_os = "macos")]
pub(crate) const SANDBOX: &str = "/usr/bin/sandbox-exec";

/// Where people's files are. The rest of the system is the same on every Mac, and programs need it to run.
const PRIVATE: [&str; 5] = ["/Users", "/Volumes", "/private/tmp", "/private/var/folders", "/private/var/root"];

/// Where the system's programs are.
const PROGRAMS: [&str; 7] =
    ["/bin", "/sbin", "/usr/bin", "/usr/sbin", "/usr/local", "/opt", "/Library/Java/JavaVirtualMachines"];

/// Text in a profile. Only a quote and a backslash mean anything in one, so a folder's name can't add a rule.
fn text(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The path as the sandbox sees it: `/tmp`, `/var` and `/etc` are links on a Mac.
#[cfg(target_os = "macos")]
pub(crate) fn real(p: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(p) {
        return p;
    }
    // A socket that isn't there yet, in a folder that is.
    match (p.parent().map(std::fs::canonicalize), p.file_name()) {
        (Some(Ok(folder)), Some(name)) => folder.join(name),
        _ => p.to_owned(),
    }
}

/// The profile for one program. In a profile the last rule that fits decides.
pub(crate) fn profile(policy: &Policy, program: &Path, real: impl Fn(&Path) -> PathBuf) -> String {
    let path = |p: &Path| text(&real(p).to_string_lossy());
    let mut b = String::from("(version 1)(allow default)");
    let mut rule = |s: std::fmt::Arguments<'_>| b.write_fmt(s).expect("text takes all there is");

    rule(format_args!("(deny file-write*)"));
    rule(format_args!(
        "(allow file-write-data (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/stdout\") (literal \"/dev/stderr\"))"
    ));
    for p in PRIVATE {
        rule(format_args!("(deny file-read-data (subpath {}))", text(p)));
    }
    for p in policy.read.iter().chain(&policy.run).map(PathBuf::as_path).chain([program]) {
        rule(format_args!("(allow file-read-data (subpath {}))", path(p)));
    }
    for p in &policy.write {
        rule(format_args!("(allow file-read-data file-write* (subpath {}))", path(p)));
    }
    if !policy.devices.is_empty() {
        rule(format_args!("(allow file-write* (subpath \"/dev\"))"));
    }

    // Its own program too, which it is about to become.
    rule(format_args!("(deny process-exec*)(allow process-exec (literal {}))", path(program)));
    for p in &policy.run {
        // A folder of programs, or one program.
        let what = if p.is_dir() { "subpath" } else { "literal" };
        rule(format_args!("(allow process-exec ({what} {}))", path(p)));
    }
    if policy.tools {
        for p in PROGRAMS {
            rule(format_args!("(allow process-exec (subpath {}))", text(p)));
        }
    }
    if !policy.programs() {
        rule(format_args!("(deny process-fork)"));
    }
    // Asking the system to open an app would start it outside the box.
    rule(format_args!("(deny lsopen)(deny appleevent-send)"));
    // `(target others)` reads as the same, and let a program signal any of the same account.
    rule(format_args!("(deny signal)(allow signal (target same-sandbox))"));

    if !matches!(policy.network, Network::Open { .. }) {
        rule(format_args!("(deny network*)"));
        for p in &policy.write {
            let p = path(p);
            rule(format_args!("(allow network-bind network-inbound (local unix-socket (subpath {p})))"));
            rule(format_args!("(allow network-outbound (remote unix-socket (subpath {p})))"));
        }
        for p in &policy.sockets {
            rule(format_args!("(allow network-outbound (remote unix-socket (literal {})))", path(p)));
        }
    }
    match &policy.network {
        Network::None => {}
        Network::Proxy(port) => rule(format_args!("(allow network-outbound (remote tcp \"localhost:{port}\"))")),
        Network::Open { tcp, .. } => {
            // Profiles have no ranges. Taking calls from others is off unless it was asked for.
            if tcp.is_empty() {
                rule(format_args!("(deny network-inbound (local tcp \"*:*\"))"));
            }
        }
    }
    b
}

/// Whether the sandbox still takes a profile like ours, which nothing else would say.
#[cfg(target_os = "macos")]
pub(crate) fn layers() -> crate::Layers {
    let program = Path::new("/usr/bin/true");
    let profile = profile(&Policy { network: Network::Proxy(9), ..Policy::default() }, program, real);
    let tried = std::process::Command::new(SANDBOX).arg("-p").arg(profile).arg(program).status();
    if tried.is_ok_and(|s| s.success()) { crate::Layers::ALL } else { crate::Layers::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(p: &Policy) -> String {
        profile(p, Path::new("/m/bin/main"), Path::to_owned)
    }

    #[test]
    fn a_folders_name_cant_add_a_rule() {
        let p = made(&Policy { write: vec!["/d/a\")(allow default)(\"\\".into()], ..Policy::default() });
        assert!(p.contains(r#"(subpath "/d/a\")(allow default)(\"\\")"#), "{p}");
    }

    #[test]
    fn only_what_was_granted_is_in_the_profile() {
        let none = made(&Policy::default());
        assert!(none.contains("(deny network*)") && none.contains("(deny process-fork)"));
        assert!(!none.contains("localhost") && !none.contains(r#"(subpath "/usr/bin")"#));
        let proxy = made(&Policy { network: Network::Proxy(4123), ..Policy::default() });
        assert!(proxy.contains(r#"(remote tcp "localhost:4123")"#));
        let open =
            made(&Policy { network: Network::Open { tcp: vec![], udp: vec![] }, tools: true, ..Policy::default() });
        assert!(!open.contains("(deny network*)") && open.contains("(deny network-inbound"));
        assert!(!open.contains("(deny process-fork)") && open.contains(r#"(subpath "/usr/bin")"#));
    }
}
