// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittymediaserver-connect`: see the library for what it does.
//!
//!   wittymediaserver-connect server            the helper the server starts (the secret is the first line on stdin)
//!   wittymediaserver-connect client            the desktop app's node (a JSON hello is the first line on stdin)
//!   wittymediaserver-connect keygen            prints a new device key, and below it the ID it makes
//!   wittymediaserver-connect join [--name N] [--platform P]
//!                                              shows a code and waits (the device key is the first line on stdin)
//!   wittymediaserver-connect version

use std::process::ExitCode;

use tokio::io::BufReader;
use wms_connect::{VERSION, client, joiner, server};

fn usage() -> ExitCode {
    eprintln!(
        "Usage: wittymediaserver-connect server | client | keygen | join [--name NAME] [--platform PLATFORM] | version"
    );
    ExitCode::from(2)
}

fn option(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(mode) = args.first().map(String::as_str) else { return usage() };
    match mode {
        "version" | "--version" | "-v" => {
            println!("wittymediaserver-connect {VERSION}");
            return ExitCode::SUCCESS;
        }
        "keygen" => {
            return match wms_p2p::Seed::generate() {
                Ok(seed) => {
                    println!("{}\n{}", seed.text(), seed.id());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("The system gave no random numbers: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        "server" | "client" | "join" => {}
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
                server::run(input, output, server::Options { version: VERSION.to_owned(), ..Default::default() }).await
            }
            "client" => {
                client::run(input, output, client::ClientOptions { version: VERSION.to_owned(), local: false }).await
            }
            _ => {
                let name = option(&args, "--name").unwrap_or_else(|| "This device".to_owned());
                let platform = option(&args, "--platform").unwrap_or_else(|| "desktop".to_owned());
                joiner::run(input, output, name, platform, false).await
            }
        }
    });
    // A node that is shutting down may hold a task that never ends: the process doesn't wait for it.
    runtime.shutdown_background();
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
