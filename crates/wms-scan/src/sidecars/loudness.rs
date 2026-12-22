// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The volume correction a song's `.wittyaudio` (or its album's) gives, for playing songs at one level.

use serde_json::Value;

use super::wittyinfo::zip_manifest;

/// The largest manifest read when the file isn't an archive.
const MAX_BARE: usize = 1 << 20;

/// Gains in decibels and peaks as a share of full scale. What isn't said is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Gains {
    /// The song's own correction.
    pub track_db: Option<f64>,
    /// The album's.
    pub album_db: Option<f64>,
    /// The song's loudest sample.
    pub track_peak: Option<f64>,
    /// The album's.
    pub album_peak: Option<f64>,
}

impl Gains {
    /// Whether nothing is said.
    pub fn is_empty(&self) -> bool {
        *self == Gains::default()
    }

    /// This, with what it doesn't say taken from `other`.
    pub fn or(self, other: Gains) -> Gains {
        Gains {
            track_db: self.track_db.or(other.track_db),
            album_db: self.album_db.or(other.album_db),
            track_peak: self.track_peak.or(other.track_peak),
            album_peak: self.album_peak.or(other.album_peak),
        }
    }
}

/// What a `.wittyaudio`'s bytes say of loudness: nothing for a file that isn't one, and values out of range are left out.
pub fn read(data: &[u8]) -> Gains {
    let manifest = if data.starts_with(b"PK\x03\x04") {
        match zip_manifest(data) {
            Ok((manifest, ..)) => manifest,
            Err(_) => return Gains::default(),
        }
    } else if data.len() <= MAX_BARE {
        data.to_vec()
    } else {
        return Gains::default();
    };
    let manifest = manifest.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&manifest);
    let Ok(json) = serde_json::from_slice::<Value>(manifest) else { return Gains::default() };
    if json["format"] != "wittyaudio" {
        return Gains::default();
    }
    let said = &json["audio"]["loudness"];
    let number = |key: &str, range: std::ops::RangeInclusive<f64>| said[key].as_f64().filter(|v| range.contains(v));
    Gains {
        track_db: number("trackGain", -60.0..=60.0),
        album_db: number("albumGain", -60.0..=60.0),
        track_peak: number("trackPeak", 0.0..=10.0),
        album_peak: number("albumPeak", 0.0..=10.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wittyaudio_with_values_in_range_counts() {
        let got =
            read(br#"{"format":"wittyaudio","audio":{"loudness":{"trackGain":-7.5,"trackPeak":0.9,"albumGain":99}}}"#);
        assert_eq!(got, Gains { track_db: Some(-7.5), track_peak: Some(0.9), ..Gains::default() });
        assert!(read(br#"{"format":"wittyinfo","audio":{"loudness":{"trackGain":-7.5}}}"#).is_empty());
        assert!(read(b"not json").is_empty() && read(b"PK\x03\x04cut").is_empty());
    }
}
