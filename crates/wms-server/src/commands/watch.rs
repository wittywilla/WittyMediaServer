// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The hang watch: a server that has stopped answering leaves a report beside its crash reports, with what it
//! was doing and the flight recorder's last minutes.

use std::{net::SocketAddr, path::PathBuf, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use wms_db::Db;
use wms_instance::watchdog::{Check, CheckResult, Hang, Timings, Watchdog};
use wms_log::Logger;

/// Four small questions a minute, so that a server with nothing to do stays as good as asleep. A hang is one that lasts.
const TIMINGS: Timings = Timings {
    every: Duration::from_secs(15),
    limit: Duration::from_secs(5),
    hang_after: Duration::from_secs(30),
    again: Duration::from_secs(60),
    gap: Duration::from_secs(10 * 60),
    heartbeat_lag: Duration::from_secs(10),
};

/// Starts watching the server that answers on `address`. It ends when what this returns is dropped.
pub fn start(address: SocketAddr, db: Db, crash_dir: PathBuf, logger: Logger) -> Watchdog {
    watch(address, db, crash_dir, logger, TIMINGS)
}

fn watch(address: SocketAddr, db: Db, crash_dir: PathBuf, logger: Logger, timings: Timings) -> Watchdog {
    let checks = vec![
        Check::new("web address", 0, move || answers(address)),
        // A long scan keeps the database busy, which is slow and not stuck.
        Check::new("database", 4, move || {
            let db = db.clone();
            async move {
                let one = db.read(|c| c.query_row("SELECT 1", [], |r| r.get::<_, i64>(0)).map_err(wms_db::Error::from));
                one.await.map(drop).map_err(|e| e.to_string())
            }
        }),
    ];
    Watchdog::start(checks, timings, move |hang: &Hang| {
        let message = format!("{}\n\n{}", hang.summary, hang.details);
        // The two looks at one hang are two reports: comparing them tells stuck from slow.
        let signature = format!("{}{}", hang.look, hang.failing);
        match wms_log::crashes::write_evidence(&crash_dir, &logger, "hang", &signature, &message) {
            Ok(Some(report)) => tracing::warn!(target: "server", report = %report.display(), "wrote down the hang"),
            Ok(None) => {}
            Err(error) => tracing::warn!(target: "server", %error, "the hang couldn't be written down"),
        }
    })
}

/// Asks the web address the way a browser does. Any answer will do: this is about whether there is one.
async fn answers(address: SocketAddr) -> CheckResult {
    let mut stream = connect(address).await.map_err(|e| e.to_string())?;
    let ask = format!("GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n", wms_instance::HEALTH_PATH);
    stream.write_all(ask.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut start = [0; 7];
    stream.read_exact(&mut start).await.map_err(|e| e.to_string())?;
    if &start == b"HTTP/1." { Ok(()) } else { Err("something else answered".into()) }
}

/// Connects to the server's own port. One that listens on every address is reached on this computer's own.
async fn connect(address: SocketAddr) -> std::io::Result<TcpStream> {
    if !address.ip().is_unspecified() {
        return TcpStream::connect(address).await;
    }
    match TcpStream::connect(("127.0.0.1", address.port())).await {
        Err(_) if address.is_ipv6() => TcpStream::connect(("::1", address.port())).await,
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something that takes connections and never answers is a hang, and it's written down with what was asked.
    #[tokio::test]
    async fn a_server_that_stops_answering_leaves_a_report() {
        let dir = tempfile::tempdir().expect("folder");
        let db = Db::open(dir.path()).expect("db");
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("port");
        let timings = Timings {
            every: Duration::from_millis(50),
            limit: Duration::from_millis(100),
            hang_after: Duration::from_millis(200),
            heartbeat_lag: Duration::from_secs(60),
            ..TIMINGS
        };
        let crash = dir.path().join("crash");
        let log = wms_log::start(&dir.path().join("logs"), "info").expect("log");
        let dog = watch(silent.local_addr().expect("address"), db, crash.clone(), log.logger(), timings);
        let mut reports = Vec::new();
        for _ in 0..200 {
            reports = wms_log::crash::list(&crash);
            if !reports.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        dog.stop();
        let text = std::fs::read_to_string(reports.first().expect("a report")).expect("read");
        assert!(text.contains("crash report: hang") && text.contains("web address: failing"), "{text}");
        assert!(reports[0].with_extension("flight").exists());
    }

    #[tokio::test]
    async fn any_answer_counts_and_every_address_means_this_computer() {
        let server = tokio::net::TcpListener::bind("0.0.0.0:0").await.expect("port");
        let address = server.local_addr().expect("address");
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = server.accept().await {
                let mut asked = [0; 512];
                let _ = stream.read(&mut asked).await;
                let _ = stream.write_all(b"HTTP/1.1 503 Busy\r\n\r\n").await;
            }
        });
        assert_eq!(answers(address).await, Ok(()));
    }
}
