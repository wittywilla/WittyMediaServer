// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The open-source components in the server and their licences. `scripts/rust/credits.py` writes `credits.json`;
//! the build keeps it deflated, and it is only inflated when asked for.

use std::io::Read;

use flate2::read::DeflateDecoder;

static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/credits.json.z"));

/// The credits as JSON: `{"components": [...], "texts": {id: text}}`. Inflated on each call and not kept.
pub fn credits_json() -> Vec<u8> {
    let mut out = Vec::new();
    // The bytes were deflated by build.rs, so they always inflate.
    if DeflateDecoder::new(PACKED).read_to_end(&mut out).is_err() {
        out.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::credits_json;

    #[test]
    fn credits_are_json_with_texts_for_every_component() {
        let json: serde_json::Value = serde_json::from_slice(&credits_json()).expect("valid JSON");
        let components = json["components"].as_array().expect("components");
        assert!(components.len() > 50);
        let texts = json["texts"].as_object().expect("texts");
        for c in components {
            for id in c["texts"].as_array().into_iter().flatten() {
                assert!(texts.contains_key(id.as_str().unwrap_or_default()), "{} has no text", c["name"]);
            }
        }
    }
}
