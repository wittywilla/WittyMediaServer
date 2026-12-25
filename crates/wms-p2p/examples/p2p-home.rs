// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The home end of `scripts/p2p-networks.sh`: the server's private connection service with its helper, over a database
//! of its own, and a small web server with one large file. It reads `invite`, `file` (makes a
//! .wittyrelay file, opens it as an app does and says what it holds), `let-in <number>`, `status`, `remove <id>` and `quit`.
//!
//!   p2p-home <data folder> <helper program> [<relay address> <relay key>]

use std::{io::SeekFrom, path::PathBuf, sync::Arc};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};
use wms_db::rusqlite::params;
use wms_p2p::{DEVICE_HEADER, PATH_HEADER, ProcessHelper, SECRET_HEADER, Service, SettingsChange};

const BIG: u64 = 200 * 1024 * 1024;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [data, helper, rest @ ..] = args.as_slice() else { return Err("p2p-home <data> <helper> [relay key]".into()) };
    std::fs::create_dir_all(data)?;
    let big = PathBuf::from(data).join("big.bin");
    tokio::fs::File::create(&big).await?.set_len(BIG).await?;
    let web = TcpListener::bind("127.0.0.1:0").await?;
    let port = web.local_addr()?.port();

    let db = wms_db::Db::open(std::path::Path::new(data))?;
    let (events, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let service = Service::start(db.clone(), Arc::new(ProcessHelper::new(Some(helper.into()), events))).await?;
    let (account, session) = db
        .write(|tx| {
            tx.execute(
                "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?1, 'admin', '', 1)",
                params!["home"],
            )?;
            let account = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO sessions (account_id, token_hash, device, created_at, last_seen_at, expires_at) \
                 VALUES (?1, x'00', 'lab', 1, 1, 9999999999)",
                params![account],
            )?;
            Ok::<_, wms_p2p::Error>((account, tx.last_insert_rowid()))
        })
        .await?;
    service.set_http_port(port);
    service.signs_in_with(Arc::new(|_, _, _| Some("LAB".into())));
    let requests = service.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = web.accept().await {
            tokio::spawn(answer(stream, big.clone(), requests.clone()));
        }
    });
    let listener = service.clone();
    tokio::spawn(async move {
        while let Some(event) = heard.recv().await {
            listener.event(event).await;
        }
    });
    let rest_relay: Vec<String> = rest.iter().filter_map(|c| wms_p2p::own_relay(c).ok()).map(|r| r.id).collect();
    let change = SettingsChange { enabled: Some(true), accept: true, relay_kbps: Some(0), ..SettingsChange::default() };
    service.change_settings(change, "Home").await?;
    for code in rest {
        service.add_relay(code, true, "Home").await?;
    }

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let (word, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        match word {
            "invite" => {
                let invite = service
                    .make_invite(wms_p2p::Maker { by: account, session, device: String::new(), account })
                    .await?;
                let status = service.status().await?;
                let own: Vec<String> = rest_relay.clone();
                let addrs = wms_p2p::invite_addrs(&status.addrs, &own);
                println!("invite {}", invite.link(&status.server_id, "Home", &addrs, &service.web_addrs()));
            }
            // `file open`: one that lets in whoever has it, without asking.
            "file" => {
                let open = rest == "open";
                let made = service
                    .make_file(wms_p2p::FileWish {
                        maker: wms_p2p::Maker { by: account, session, device: String::new(), account },
                        profile: "home".into(),
                        administrator: !open,
                        from: "home".into(),
                        color: String::new(),
                        name: "A try".into(),
                        hours: 24,
                        uses: 1,
                        asks: !open,
                        lock: wms_p2p::Lock::Made,
                        tv: false,
                    })
                    .await?;
                let words = made.password.unwrap_or_default();
                let wittyrelay_file::Opened::Locked(locked) = wittyrelay_file::open(&made.bytes)? else {
                    return Err("a file for an administrator wasn't locked".into());
                };
                let held = locked.unlock(&words)?;
                let secret = held.invite.map(|i| i.secret).unwrap_or_default();
                let said = serde_json::json!({
                    "server": held.server.id, "addrs": held.addrs, "secret": secret, "bytes": made.bytes.len(),
                    "file": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &made.bytes), "password": words,
                });
                println!("file {said}");
            }
            "let-in" => {
                for i in service.invitations(account, true).await? {
                    for d in i.waiting {
                        let done = service.answer_invitation(&i.id, &d.device, Some(rest), account, true).await;
                        println!("let-in {} {}", d.name, done.is_ok());
                    }
                }
            }
            "status" => {
                let status = service.status().await?;
                let devices: Vec<_> = service
                    .devices(account, true)
                    .into_iter()
                    .map(|d| serde_json::json!({"id": d.device.id, "path": d.way, "why": d.why}))
                    .collect();
                let said = serde_json::json!({
                    "addrs": status.addrs,
                    "relays": status.state.own_relays.iter().map(|r| r.state.clone()).collect::<Vec<_>>(),
                    "verdict": status.verdict.map(|v| v.title),
                    "devices": devices,
                });
                println!("status {said}");
            }
            "remove" => {
                let removed = service.remove_device(rest, account, true, false).await.is_ok();
                println!("removed {removed}");
            }
            "quit" => break,
            _ => {}
        }
    }
    service.shutdown();
    Ok(())
}

/// One request, taken only from the helper as the server takes it: the large file from where `Range` says.
async fn answer(mut stream: TcpStream, big: PathBuf, service: Service) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 16 * 1024 {
        if stream.read(&mut byte).await? == 0 {
            return Ok(());
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head);
    let header = |name: &str| {
        head.lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map_or("", |(_, v)| v.trim())
    };
    if !service.verify_secret(header(SECRET_HEADER).as_bytes()) {
        return stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
    }
    service.seen(header(DEVICE_HEADER), header(PATH_HEADER));
    let head = head.to_lowercase();
    if !head.starts_with("get /big ") {
        return stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").await;
    }
    let from: u64 = head
        .split_once("range: bytes=")
        .and_then(|(_, r)| r.split_once('-'))
        .and_then(|(n, _)| n.parse().ok())
        .unwrap_or(0)
        .min(BIG);
    let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
    let top = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", BIG - from);
    stream.write_all(top.as_bytes()).await?;
    let mut file = tokio::fs::File::open(big).await?;
    file.seek(SeekFrom::Start(from)).await?;
    tokio::io::copy(&mut file, &mut stream).await?;
    stream.shutdown().await
}
