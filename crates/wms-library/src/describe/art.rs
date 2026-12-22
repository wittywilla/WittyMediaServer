// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures from the services (LIB-106, LIB-120, LIB-121): fetched through the guarded transport, checked by what they
//! are, and kept in the image cache. A title's picture is never a web address.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Map, Value};
use wms_metadata::merge::TitleState;
use wms_metadata::{Details, Source};
use wms_pictures::{MAX_PICTURE_BYTES, store_fetched, web_address};

use super::Sources;
use super::store::ART_FIELDS;

/// Fetches a picture from the web into the image cache and gives its reference (`cache:NAME`). None when the address
/// isn't a plain web address, the fetch fails, or what came back isn't a picture. `from` is the source that named it:
/// a custom agent's own pictures may be on the home network.
pub(crate) async fn fetch_ref(s: &Sources, url: &str, from: Option<&Source>) -> Option<String> {
    let url = web_address(url).ok()?;
    let req = s.meta.picture_request(from, url).timeout(Duration::from_secs(20)).max_bytes(MAX_PICTURE_BYTES + 1);
    let res = s.fetch.fetch(req).await.ok()?;
    if res.status != 200 {
        return None;
    }
    let cache = s.images.clone();
    let body = res.body;
    // Decoding and writing is work for a thread that may block.
    tokio::task::spawn_blocking(move || store_fetched(&cache, &body, true).ok().map(|p| p.reference))
        .await
        .ok()
        .flatten()
}

fn art_mut<'a>(d: &'a mut Details, f: &str) -> Option<&'a mut String> {
    match f {
        "poster" => Some(&mut d.poster),
        "backdrop" => Some(&mut d.backdrop),
        "banner" => Some(&mut d.banner),
        "logo" => Some(&mut d.logo),
        _ => None,
    }
}

/// Turns the web addresses of the pictures a match will take into cached pictures. A picture that can't be fetched
/// is left as the title has it. Returns the credit of any picture from Wikimedia Commons, by field.
pub(crate) async fn localize(
    s: &Sources,
    d: &mut Details,
    state: &TitleState,
    wanted: &BTreeSet<String>,
) -> BTreeMap<String, Value> {
    let mut credits = BTreeMap::new();
    let from = d.source.clone();
    for f in ART_FIELDS {
        if !wanted.contains(f) {
            continue;
        }
        let Some(slot) = art_mut(d, f) else { continue };
        let url = slot.clone();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let credit = s.meta.commons_credits(std::slice::from_ref(&url)).await;
        match fetch_ref(s, &url, from.as_ref()).await {
            Some(r) => {
                *slot = r;
                if let Some(p) = credit.get(&url) {
                    credits.insert(f.to_string(), serde_json::to_value(p).unwrap_or(Value::Null));
                }
            }
            None => *slot = state.field(f).to_string(),
        }
    }
    credits
}

/// Records, or forgets, where a picture came from (the licence of a Commons poster), in the title's extra facts.
pub(crate) fn set_art_credits(extra: &mut Map<String, Value>, applied: &[String], credits: &BTreeMap<String, Value>) {
    let mut all: Map<String, Value> = extra.get("artCredits").and_then(|v| v.as_object().cloned()).unwrap_or_default();
    for f in applied {
        if ART_FIELDS.contains(&f.as_str()) {
            match credits.get(f) {
                Some(c) => {
                    all.insert(f.clone(), c.clone());
                }
                None => {
                    all.remove(f);
                }
            }
        }
    }
    if all.is_empty() {
        extra.remove("artCredits");
    } else {
        extra.insert("artCredits".into(), Value::Object(all));
    }
}
