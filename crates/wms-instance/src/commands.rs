// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The commands of this area: `wittymediaserver health`.

use std::{net::SocketAddr, time::Duration};

use crate::{HEALTH_PATH, probe};

/// The commands this crate runs.
#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Exit 0 when the server on this computer answers (the container's health check).
    Health(HealthArgs),
}

/// The options of `health`: the same flags and variables that say where the server listens.
#[derive(Debug, clap::Args)]
pub struct HealthArgs {
    /// Where the server listens.
    #[command(flatten)]
    pub options: wms_config::Options,
}

/// Runs a command and returns the process's exit code.
pub fn run(command: Command) -> i32 {
    match command {
        Command::Health(args) => match wms_config::Config::load(args.options) {
            Ok(config) => run_health(config.listen),
            Err(e) => {
                eprintln!("{e}");
                2
            }
        },
    }
}

/// Asks the server that listens on `listen` whether it answers. 0 when it does, 1 when it doesn't. An address for every
/// network card is asked on this computer's own.
pub fn run_health(listen: SocketAddr) -> i32 {
    match check(listen) {
        Ok(()) => 0,
        Err(words) => {
            eprintln!("{words}");
            1
        }
    }
}

/// Whether the server answers, and in words why not.
pub fn check(listen: SocketAddr) -> Result<(), String> {
    let mut addr = listen;
    if addr.ip().is_unspecified() {
        addr.set_ip(if addr.is_ipv4() { [127, 0, 0, 1].into() } else { std::net::Ipv6Addr::LOCALHOST.into() });
    }
    let base = format!("http://{addr}");
    match probe::http_get(&base, HEALTH_PATH, Duration::from_secs(4)) {
        Err(e) => Err(format!("not answering: {e}")),
        Ok(answer) if answer.status != 200 => Err(format!("answered {}", answer.status)),
        Ok(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_follows_the_listen_address() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for (status, stream) in [200, 503].into_iter().zip(listener.incoming()) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
            }
        });
        // An address for every network card is asked on this computer's own.
        assert_eq!(run_health(SocketAddr::from(([0, 0, 0, 0], port))), 0);
        assert_eq!(run_health(SocketAddr::from(([127, 0, 0, 1], port))), 1, "an error answer");
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let free = closed.local_addr().unwrap().port();
        drop(closed);
        assert_eq!(run_health(SocketAddr::from(([127, 0, 0, 1], free))), 1, "nobody there");
    }

    #[test]
    fn health_reads_the_flags() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(subcommand)]
            command: Command,
        }
        let Command::Health(args) = Cli::parse_from(["x", "health", "--listen", "127.0.0.1:9"]).command;
        assert_eq!(args.options.listen.as_deref(), Some("127.0.0.1:9"));
    }
}
