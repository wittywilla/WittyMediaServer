// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittymediaserver-connect`: see the library for what it does. Nothing secret is ever on its command line, where
//! other programs could read it: keys and secrets come on standard input.
//!
//!   wittymediaserver-connect            the desktop app's connection (client mode): a JSON hello is the first line on
//!                                       standard input; it ends when its input closes
//!   wittymediaserver-connect keygen     prints a new device key and its ID, as JSON
//!   wittymediaserver-connect join       shows a code and waits for a server to take it: a JSON join request (the
//!                                       device key, its name and platform) is the first line on standard input
//!   wittymediaserver-connect give       hands an invitation to a TV on the same network: a JSON request (the code on
//!                                       its screen) is the first line on standard input
//!   wittymediaserver-connect version    prints the version of the line protocol the apps speak (3 has give)
//!   wittymediaserver-connect server     the helper the server starts: the secret is the first line on standard input
//!
//! Anything else exits with 2.

use std::process::ExitCode;

use tokio::io::BufReader;
use wms_connect::{APP_PROTOCOL, VERSION, client, joiner, server, tv};

fn usage() -> ExitCode {
    eprintln!("wittymediaserver-connect is started by the WittyMediaServer server and apps, not by hand.");
    eprintln!("Commands: keygen | join | give | version | server; with none, the app's connection.");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map_or("client", String::as_str);
    if args.len() > 1 {
        return usage();
    }
    match mode {
        "version" => {
            println!("wittymediaserver-connect {APP_PROTOCOL} {VERSION}");
            return ExitCode::SUCCESS;
        }
        "keygen" => {
            return match wms_p2p::Seed::generate() {
                Ok(seed) => {
                    println!("{}", serde_json::json!({ "key": seed.text(), "deviceId": seed.id() }));
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("The system gave no random numbers: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        "server" | "client" | "join" | "give" => {}
        _ => return usage(),
    }
    // One thread: this program waits for the network nearly all of the time, and a low-end computer has none to spare.
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("The program couldn't start: {e}");
            return ExitCode::FAILURE;
        }
    };
    let input = BufReader::new(tokio::io::stdin());
    let output = tokio::io::stdout();
    let done = runtime.block_on(async {
        match mode {
            "server" => {
                let options = server::Options { version: VERSION.to_owned(), ..Default::default() };
                server::run(input, output, options).await.map(|()| 0)
            }
            "client" => {
                let options = client::ClientOptions { version: VERSION.to_owned(), ..Default::default() };
                client::run(input, output, options).await
            }
            "give" => tv::give(input, output, tv::GiveOptions::default()).await,
            _ => joiner::run(input, output, joiner::JoinOptions::default()).await,
        }
    });
    // A node that is shutting down may hold a task that never ends: the process doesn't wait for it.
    runtime.shutdown_background();
    match done {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
