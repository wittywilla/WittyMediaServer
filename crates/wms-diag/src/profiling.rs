// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The developer profiling port. Only in debug builds, and only when `WITTY_PROFILE` names a local address. A release
//! build contains none of it: the functions below only say so.
//!
//! The port answers a plain-text snapshot of the process (its uptime, memory and the threads it has), enough to see
//! whether a build is hungry. It is for developers: it listens on loopback only and takes no input.

/// The variable that names the address, such as `127.0.0.1:6060`.
pub const VARIABLE: &str = "WITTY_PROFILE";

/// Why the port wasn't opened.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// This is a release build.
    #[error("This build has no profiling port. Only builds made for developers (debug builds) have one.")]
    NotInThisBuild,
    /// The address isn't local.
    #[error("The profiling port only listens on this computer. `{0}` isn't a local address such as 127.0.0.1:6060.")]
    NotLocal(String),
    /// The port couldn't be opened.
    #[error("The profiling port couldn't be opened: {0}")]
    Bind(String),
}

/// Whether this build can open the port.
pub const fn available() -> bool {
    cfg!(debug_assertions)
}

/// Whether an address names this computer only.
pub fn is_local(address: &str) -> bool {
    address.parse::<std::net::SocketAddr>().is_ok_and(|a| a.ip().is_loopback())
}

/// Opens the port when `WITTY_PROFILE` names a local address. Returns the address listening, or `None` when the
/// variable isn't set. The thread blocks in `accept`, so nothing runs while nobody asks.
pub fn start_from_env() -> Result<Option<std::net::SocketAddr>, Error> {
    match std::env::var(VARIABLE) {
        Ok(a) if !a.trim().is_empty() => start(a.trim()).map(Some),
        _ => Ok(None),
    }
}

/// Opens the port on `address`.
pub fn start(address: &str) -> Result<std::net::SocketAddr, Error> {
    if !available() {
        return Err(Error::NotInThisBuild);
    }
    if !is_local(address) {
        return Err(Error::NotLocal(address.into()));
    }
    #[cfg(debug_assertions)]
    {
        use std::io::Write;
        let listener = std::net::TcpListener::bind(address).map_err(|e| Error::Bind(e.to_string()))?;
        let local = listener.local_addr().map_err(|e| Error::Bind(e.to_string()))?;
        let began = std::time::Instant::now();
        std::thread::Builder::new()
            .name("profile-port".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut stream = stream;
                    let mut ask = [0u8; 1024];
                    let _ = std::io::Read::read(&mut stream, &mut ask);
                    let body = snapshot(began.elapsed());
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
            })
            .map_err(|e| Error::Bind(e.to_string()))?;
        Ok(local)
    }
    #[cfg(not(debug_assertions))]
    {
        Err(Error::NotInThisBuild)
    }
}

#[cfg(debug_assertions)]
fn snapshot(up: std::time::Duration) -> String {
    let mut s = format!("uptime: {up:?}\nthreads: {}\n", std::thread::available_parallelism().map_or(0, usize::from));
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for l in
            status.lines().filter(|l| l.starts_with("VmRSS") || l.starts_with("Threads") || l.starts_with("VmPeak"))
        {
            s.push_str(l);
            s.push('\n');
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_addresses_are_accepted() {
        assert!(is_local("127.0.0.1:6060") && is_local("[::1]:6060"));
        assert!(!is_local("0.0.0.0:6060") && !is_local("192.168.1.2:6060") && !is_local("nonsense"));
        assert_eq!(
            start("192.168.1.2:6060"),
            Err(if available() { Error::NotLocal("192.168.1.2:6060".into()) } else { Error::NotInThisBuild })
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_debug_build_answers_on_loopback() {
        use std::io::{Read, Write};
        let addr = start("127.0.0.1:0").expect("start");
        let mut c = std::net::TcpStream::connect(addr).expect("connect");
        c.write_all(b"GET / HTTP/1.0\r\n\r\n").expect("write");
        let mut text = String::new();
        c.read_to_string(&mut text).expect("read");
        assert!(text.starts_with("HTTP/1.1 200") && text.contains("uptime"));
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn a_release_build_has_none() {
        assert_eq!(start("127.0.0.1:0"), Err(Error::NotInThisBuild));
    }
}
