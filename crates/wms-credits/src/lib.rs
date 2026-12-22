// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The open-source components in the server and their licences. `scripts/rust/credits.py` writes `credits.json`;
//! the build keeps it deflated, and it is only inflated when asked for.

use std::io::Read;

use flate2::read::DeflateDecoder;

static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/credits.json.z"));

/// The credits as JSON: `{"credits": 1, "entries": [...]}`. Inflated on each call and not kept.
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
    fn credits_are_json_with_a_text_for_every_entry() {
        let json: serde_json::Value = serde_json::from_slice(&credits_json()).expect("valid JSON");
        assert_eq!(json["credits"], 1);
        let entries = json["entries"].as_array().expect("entries");
        assert!(entries.len() > 50);
        for e in entries {
            assert!(!e["text"].as_str().unwrap_or_default().is_empty(), "{} has no text", e["name"]);
        }
    }
}
