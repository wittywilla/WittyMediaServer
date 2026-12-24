// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a `.wittyaudio` says, read from its manifest.

use serde_json::{Map, Value};

use crate::info::{moment, number, part, text, texts, whole};
use crate::{Document, Error, json};

type Obj = Map<String, Value>;

/// Corrected details of a song, album, artist or book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    /// The title.
    pub title: Option<String>,
    /// The artists, as shown.
    pub artists: Vec<String>,
    /// The album.
    pub album: Option<String>,
    /// The album's artist.
    pub album_artist: Option<String>,
    /// The track number.
    pub track: Option<u32>,
    /// The disc number.
    pub disc: Option<u32>,
    /// The year.
    pub year: Option<u32>,
    /// Genres.
    pub genres: Vec<String>,
    /// Moods.
    pub moods: Vec<String>,
    /// The label or publisher.
    pub publisher: Option<String>,
    /// An artist's life.
    pub biography: Option<String>,
}

/// The corrected details.
pub fn details(doc: &Document) -> Details {
    let o = part(doc, "details");
    Details {
        title: text(&o, "title"),
        artists: texts(&o, "artists"),
        album: text(&o, "album"),
        album_artist: text(&o, "albumArtist"),
        track: whole(&o, "track"),
        disc: whole(&o, "disc"),
        year: whole(&o, "year"),
        genres: texts(&o, "genres"),
        moods: texts(&o, "moods"),
        publisher: text(&o, "publisher"),
        biography: text(&o, "biography"),
    }
}

/// One singer or group.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    /// Its id.
    pub id: String,
    /// The label, or the person's name.
    pub name: Option<String>,
    /// `left`, `right` or `centre`.
    pub side: Option<String>,
}

/// A part of a line by time.
#[derive(Debug, Clone, PartialEq)]
pub struct Syllable {
    /// When it is sung.
    pub start: f64,
    /// Until when; none for the next one's start.
    pub end: Option<f64>,
    /// The letters, with the space after them if a word ends here.
    pub text: String,
}

/// One line.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Its id.
    pub id: Option<String>,
    /// When it starts.
    pub start: Option<f64>,
    /// When it ends; none for the next line's start.
    pub end: Option<f64>,
    /// The words.
    pub text: String,
    /// Who sings it; empty for the first voice.
    pub voices: Vec<String>,
    /// Background voices; may overlap the line before.
    pub background: bool,
    /// The parts by time.
    pub syllables: Vec<Syllable>,
    /// In a second text: the line it stands beside.
    pub of: Option<String>,
}

/// One text of a song: the words, a translation or a pronunciation.
#[derive(Debug, Clone, PartialEq)]
pub struct Lyrics {
    /// Its id.
    pub id: String,
    /// `words`, `translation` or `pronunciation`.
    pub kind: String,
    /// Its language.
    pub language: Option<String>,
    /// The words it goes beside.
    pub of: Option<String>,
    /// The singers.
    pub voices: Vec<Voice>,
    /// The lines, in the file's order; several may be current at once.
    pub lines: Vec<Line>,
    /// The words without times.
    pub plain: Option<String>,
}

fn line(o: &Obj) -> Option<Line> {
    let syllables = o.get("syllables").and_then(Value::as_array);
    Some(Line {
        id: text(o, "id"),
        start: moment(o, "start"),
        end: moment(o, "end"),
        text: o.get("text").and_then(Value::as_str)?.to_owned(),
        voices: texts(o, "voices"),
        background: o.get("background") == Some(&Value::Bool(true)),
        syllables: syllables
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let s = s.as_object()?;
                Some(Syllable {
                    start: moment(s, "start")?,
                    end: moment(s, "end"),
                    text: s.get("text").and_then(Value::as_str)?.to_owned(),
                })
            })
            .collect(),
        of: text(o, "of"),
    })
}

/// The lines of a `data/` member, checked as the manifest's own are. A wrong line is left out.
fn lines_of(data: &[u8]) -> Result<Vec<Line>, Error> {
    let value = json::parse_with(data, usize::MAX).map_err(|e| Error::one("data", e))?;
    let lines = value.get("lines").and_then(Value::as_array).ok_or_else(|| Error::one("data", "it has no lines"))?;
    Ok(lines
        .iter()
        .filter_map(|v| v.as_object().and_then(line))
        .filter(|l| {
            let fine = |t: f64| (0.0..=crate::limits::MAX_TIME).contains(&t);
            l.text.chars().count() <= 1000
                && l.syllables.len() <= 400
                && l.start.is_none_or(fine)
                && l.end.is_none_or(fine)
                && l.end.zip(l.start).is_none_or(|(e, s)| e > s)
        })
        .collect())
}

/// The lyrics. `member` gives a member of the archive, for long texts that lie in `data/`; a text whose member can't be
/// read has no lines. A second text's line without times of its own takes those of the line it stands beside.
pub fn lyrics(doc: &Document, mut member: impl FnMut(&str) -> Option<Vec<u8>>) -> Vec<Lyrics> {
    let people = doc.entries("/people");
    let name_of = |id: &str| {
        people.iter().find(|(_, p)| p.get("id").and_then(Value::as_str) == Some(id)).and_then(|(_, p)| text(p, "name"))
    };
    let mut out: Vec<Lyrics> = doc
        .entries("/lyrics")
        .iter()
        .filter_map(|(at, o)| {
            let lines = match text(o, "file") {
                Some(file) => member(&file).and_then(|d| lines_of(&d).ok()).unwrap_or_default(),
                None => doc.entries(&format!("{at}/lines")).iter().filter_map(|(_, l)| line(l)).collect(),
            };
            Some(Lyrics {
                id: text(o, "id")?,
                kind: text(o, "kind")?,
                language: text(o, "language"),
                of: text(o, "of"),
                voices: doc
                    .entries(&format!("{at}/voices"))
                    .iter()
                    .filter_map(|(_, v)| {
                        Some(Voice {
                            id: text(v, "id")?,
                            name: text(v, "label").or_else(|| text(v, "person").and_then(|p| name_of(&p))),
                            side: text(v, "side"),
                        })
                    })
                    .collect(),
                lines,
                plain: text(o, "plain"),
            })
        })
        .collect();
    for i in 0..out.len() {
        let Some(of) = out[i].of.clone() else { continue };
        let Some(words) = out.iter().find(|l| l.id == of).map(|l| l.lines.clone()) else { continue };
        for l in &mut out[i].lines {
            if let Some(first) = l.of.as_deref().and_then(|id| words.iter().find(|w| w.id.as_deref() == Some(id))) {
                l.start = l.start.or(first.start);
                l.end = l.end.or(first.end);
            }
        }
    }
    out
}

/// How loud a song or album is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Level {
    /// The whole, in LUFS.
    pub integrated_lufs: Option<f64>,
    /// The true peak, in dBTP.
    pub true_peak_db: Option<f64>,
    /// The highest sample, 1 being full scale.
    pub sample_peak: Option<f64>,
}

impl Level {
    /// The gain a player uses, in dB: to -18 LUFS, held back so that the peak stays under full scale.
    pub fn gain_db(&self) -> Option<f64> {
        let gain = -18.0 - self.integrated_lufs?;
        let peak_db = self.sample_peak.filter(|p| *p > 0.0).map(|p| 20.0 * p.log10()).or(self.true_peak_db);
        Some(peak_db.map_or(gain, |p| gain.min(-p)))
    }
}

/// The loudness of the song and of its album.
pub fn loudness(doc: &Document) -> (Option<Level>, Option<Level>) {
    let loudness = part(doc, "loudness");
    let level = |which: &str| {
        let o = loudness.get(which).and_then(Value::as_object)?;
        Some(Level {
            integrated_lufs: number(o, "integratedLufs"),
            true_peak_db: number(o, "truePeakDb"),
            sample_peak: number(o, "samplePeak"),
        })
    };
    (level("track"), level("album"))
}

/// The chapters, as in a `.wittyinfo`.
pub fn chapters(doc: &Document) -> Vec<crate::info::Chapter> {
    crate::info::chapters(doc)
}
