// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Fetches the signed list of relays for everybody once a day, while private connections are on.

use std::time::Duration;

use wms_net::{Client, Options, Request};
use wms_p2p::{Service, public::LIST_AT};

/// The most the list may be, in bytes: as much as the reader takes.
const MOST: u64 = 256 << 10;

/// Runs for as long as the server does. Without a place to fetch it from, it ends at once.
pub async fn keep(p2p: Service) {
    // Another place, or a file, for whoever keeps a list of their own.
    let at = std::env::var("WITTY_PUBLIC_RELAYS").unwrap_or_else(|_| LIST_AT.to_owned());
    if at.is_empty() {
        return;
    }
    loop {
        let wait = if !p2p.running() {
            Duration::from_secs(60)
        } else {
            match take(&p2p, &at).await {
                Ok(()) => Duration::from_secs(24 * 3600),
                Err(error) => {
                    tracing::warn!(target: "p2p", %error, "the list of free public relays couldn't be read");
                    Duration::from_secs(3600)
                }
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn take(p2p: &Service, at: &str) -> Result<(), String> {
    let text = match at.parse::<http::Uri>() {
        Ok(uri) if uri.scheme().is_some() => {
            let client = Client::new(Options::new("WittyMediaServer")).map_err(|e| e.to_string())?;
            let answer = client.send(Request::get(uri)).await.map_err(|e| e.to_string())?;
            if !answer.status().is_success() {
                return Err(format!("the answer was {}", answer.status()));
            }
            String::from_utf8(answer.read_all(MOST).await.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?
        }
        _ => tokio::fs::read_to_string(at).await.map_err(|e| e.to_string())?,
    };
    p2p.take_public_list(text).await.map_err(|e| e.to_string())
}
