// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Fetches one address the way the server does: the system's trusted certificates and the system's proxy settings.
//! For checking a computer by hand: `cargo run -p wms-net --example fetch -- https://example.org/`.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::process::ExitCode;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let Some(address) = std::env::args().nth(1) else {
        eprintln!("Give an address, such as https://example.org/");
        return ExitCode::from(2);
    };
    let uri = match address.parse() {
        Ok(uri) => uri,
        Err(error) => {
            eprintln!("That isn't an address: {error}");
            return ExitCode::from(2);
        }
    };
    let client = match wms_net::Client::new(wms_net::Options::new("WittyMediaServer-fetch-check")) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("No client: {error}");
            return ExitCode::FAILURE;
        }
    };
    match client.send(wms_net::Request::get(uri)).await {
        Ok(response) => {
            let status = response.status();
            let size = response.read_all(8 << 20).await.map(|body| body.len());
            println!("{status}, {} bytes", size.map_or_else(|e| format!("unread ({e})"), |n| n.to_string()));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Failed: {error}");
            ExitCode::FAILURE
        }
    }
}
