// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The volume correction a song's `.wittyaudio` (or its album's) gives, for playing songs at one level.

use witty_format::audio::Level;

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
    let Ok(doc) = super::wittyinfo::parse(data) else { return Gains::default() };
    if !doc.is_audio() {
        return Gains::default();
    }
    let (track, album) = witty_format::audio::loudness(&doc);
    let gain = |l: &Option<Level>| l.and_then(|l| l.gain_db()).filter(|g| (-60.0..=60.0).contains(g));
    let peak = |l: &Option<Level>| l.and_then(|l| l.sample_peak);
    Gains { track_db: gain(&track), album_db: gain(&album), track_peak: peak(&track), album_peak: peak(&album) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wittyaudio_with_values_in_range_counts() {
        let got = read(
            br#"{"format":"wittyaudio","version":2,"loudness":{"track":{"integratedLufs":-10.5,"samplePeak":0.4},"album":{"integratedLufs":99}}}"#,
        );
        assert_eq!(got, Gains { track_db: Some(-7.5), track_peak: Some(0.4), ..Gains::default() });
        assert!(read(br#"{"format":"wittyinfo","version":2}"#).is_empty());
        assert!(read(br#"{"format":"wittyaudio","version":1}"#).is_empty());
        assert!(read(b"not json").is_empty() && read(b"PK\x03\x04cut").is_empty());
    }
}
