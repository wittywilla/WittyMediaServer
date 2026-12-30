// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a `.wittyinfo` says, read from its manifest. Entries that were set aside are not here, and neither are marks
//! for another cut than the base one.

use std::borrow::Cow;

use serde_json::{Map, Value};

use crate::Document;
use crate::fit::on_base_cut;
use crate::time;

type Obj = Map<String, Value>;

/// The segment types known today; the first seven are used.
pub const SEGMENT_TYPES: [&str; 12] = [
    "intro",
    "recap",
    "credits",
    "preview",
    "postcredits",
    "commercial",
    "custom",
    "studio",
    "sponsor",
    "intermission",
    "black",
    "silence",
];
/// The types a video has at most one of.
pub const ONE_OF_EACH: [&str; 5] = ["intro", "recap", "credits", "preview", "postcredits"];

pub(crate) fn text(o: &Obj, key: &str) -> Option<String> {
    o.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

pub(crate) fn texts(o: &Obj, key: &str) -> Vec<String> {
    o.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

pub(crate) fn number(o: &Obj, key: &str) -> Option<f64> {
    o.get(key).and_then(Value::as_f64)
}

pub(crate) fn whole(o: &Obj, key: &str) -> Option<u32> {
    o.get(key).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok())
}

pub(crate) fn moment(o: &Obj, key: &str) -> Option<f64> {
    o.get(key).and_then(time::seconds)
}

/// What a player does with a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Offer a button.
    Button,
    /// Skip by itself, if the viewer allows it.
    Auto,
    /// Only mark it.
    Mark,
}

/// A part to skip or know about.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// Its id.
    pub id: Option<String>,
    /// What it is; an unknown word stays.
    pub kind: String,
    /// Where it starts.
    pub start: f64,
    /// Where it ends; none for the end of the video.
    pub end: Option<f64>,
    /// What to call it.
    pub label: Option<String>,
    /// What a player does.
    pub action: Action,
}

fn segment(o: &Obj) -> Option<Segment> {
    let kind = text(o, "type")?;
    let quiet = kind == "postcredits" || !SEGMENT_TYPES.contains(&kind.as_str());
    let action = match o.get("action").and_then(Value::as_str) {
        Some("button") => Action::Button,
        Some("auto") => Action::Auto,
        Some(_) => Action::Mark,
        None if quiet => Action::Mark,
        None => Action::Button,
    };
    Some(Segment {
        id: text(o, "id"),
        start: moment(o, "start")?,
        end: moment(o, "end"),
        label: text(o, "label"),
        kind,
        action,
    })
}

/// One of each of [`ONE_OF_EACH`]: the first counts, for the credits the last.
fn one_of_each(mut all: Vec<Segment>) -> Vec<Segment> {
    for kind in ONE_OF_EACH {
        let found: Vec<usize> = all.iter().enumerate().filter(|(_, s)| s.kind == kind).map(|(i, _)| i).collect();
        let keep = if kind == "credits" { found.last() } else { found.first() }.copied();
        for i in found.into_iter().rev().filter(|i| Some(*i) != keep) {
            all.remove(i);
        }
    }
    all
}

/// The segments, on the base cut.
pub fn segments(doc: &Document) -> Vec<Segment> {
    one_of_each(
        doc.entries("/segments").iter().filter(|(_, o)| on_base_cut(doc, o)).filter_map(|(_, o)| segment(o)).collect(),
    )
}

/// The segment types the video has none of: nothing else may guess one.
pub fn absent(doc: &Document) -> Vec<String> {
    doc.get("/absent")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter(|(i, _)| !doc.report.is_aside(&format!("/absent/{i}")))
        .filter_map(|(_, v)| v.as_str().map(str::to_owned))
        .collect()
}

/// A chapter or scene.
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    /// Its id.
    pub id: Option<String>,
    /// Its name.
    pub title: String,
    /// Where it starts.
    pub start: f64,
    /// Where it ends; none for where the next one starts.
    pub end: Option<f64>,
    /// The moment to picture it by.
    pub thumbnail_at: f64,
    /// A picture to show instead.
    pub picture: Option<String>,
}

/// The chapters on the base cut, in order. Hidden ones are left out.
pub fn chapters(doc: &Document) -> Vec<Chapter> {
    let mut out: Vec<Chapter> = doc
        .entries("/chapters")
        .iter()
        .filter(|(_, o)| on_base_cut(doc, o) && o.get("hidden") != Some(&Value::Bool(true)))
        .filter_map(|(_, o)| {
            let start = moment(o, "start")?;
            Some(Chapter {
                id: text(o, "id"),
                title: text(o, "title")?,
                start,
                end: moment(o, "end"),
                thumbnail_at: moment(o, "thumbnailAt").unwrap_or(start),
                picture: text(o, "picture"),
            })
        })
        .collect();
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// Corrected details of a film or episode.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    /// The title.
    pub title: Option<String>,
    /// The title in its own language.
    pub original_title: Option<String>,
    /// The title to sort by.
    pub sort_title: Option<String>,
    /// The year.
    pub year: Option<u32>,
    /// The day it came out.
    pub release_date: Option<String>,
    /// What it is about.
    pub overview: Option<String>,
    /// One line.
    pub tagline: Option<String>,
    /// Genres.
    pub genres: Vec<String>,
    /// Tags.
    pub tags: Vec<String>,
    /// Where it was made.
    pub countries: Vec<String>,
    /// The age rating.
    pub content_rating: Option<String>,
    /// Studios; the server uses the first.
    pub studios: Vec<String>,
    /// The collection it is in.
    pub collection: Option<String>,
}

/// A value without what is set aside in it.
fn readable(doc: &Document, at: &str, v: &Value) -> Option<Value> {
    if doc.report.is_aside(at) {
        return None;
    }
    Some(match v {
        Value::Object(o) => Value::Object(
            o.iter().filter_map(|(k, v)| Some((k.clone(), readable(doc, &format!("{at}/{k}"), v)?))).collect(),
        ),
        Value::Array(a) => {
            Value::Array(a.iter().enumerate().filter_map(|(i, v)| readable(doc, &format!("{at}/{i}"), v)).collect())
        }
        v => v.clone(),
    })
}

/// A group of fields of the manifest, without what is set aside.
pub(crate) fn part(doc: &Document, name: &str) -> Obj {
    let at = format!("/{name}");
    match doc.manifest.get(name).and_then(|v| readable(doc, &at, v)) {
        Some(Value::Object(o)) => o,
        _ => Obj::new(),
    }
}

/// The corrected details.
pub fn details(doc: &Document) -> Details {
    let o = part(doc, "details");
    Details {
        title: text(&o, "title"),
        original_title: text(&o, "originalTitle"),
        sort_title: text(&o, "sortTitle"),
        year: whole(&o, "year"),
        release_date: text(&o, "releaseDate"),
        overview: text(&o, "overview"),
        tagline: text(&o, "tagline"),
        genres: texts(&o, "genres"),
        tags: texts(&o, "tags"),
        countries: texts(&o, "countries"),
        content_rating: text(&o, "contentRating"),
        studios: texts(&o, "studios"),
        collection: text(&o, "collection"),
    }
}

/// A picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Its id.
    pub id: String,
    /// What it is for.
    pub role: String,
    /// The member.
    pub file: String,
    /// The language of the words on it.
    pub language: Option<String>,
    /// What it shows.
    pub alt: Option<String>,
}

/// The pictures, in the file's order: the first of a role is the one shown.
pub fn pictures(doc: &Document) -> Vec<Picture> {
    doc.entries("/pictures")
        .iter()
        .filter_map(|(_, o)| {
            Some(Picture {
                id: text(o, "id")?,
                role: text(o, "role")?,
                file: text(o, "file")?,
                language: text(o, "language"),
                alt: text(o, "alt"),
            })
        })
        .collect()
}

/// How it plays best.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playback {
    /// Where the first play starts.
    pub start_at: Option<f64>,
    /// Louder or quieter by this much.
    pub volume_db: Option<f64>,
    /// The sound to choose.
    pub audio_language: Option<String>,
    /// The subtitles to choose.
    pub subtitle_language: Option<String>,
    /// `off`, `forced` or `always`.
    pub subtitle_mode: Option<String>,
    /// The picture's shape, for media that says it wrong.
    pub aspect_ratio: Option<String>,
}

/// How it plays best.
pub fn playback(doc: &Document) -> Playback {
    let o = part(doc, "playback");
    Playback {
        start_at: moment(&o, "startAt"),
        volume_db: number(&o, "volumeDb"),
        audio_language: text(&o, "audioLanguage"),
        subtitle_language: text(&o, "subtitleLanguage"),
        subtitle_mode: text(&o, "subtitleMode").filter(|m| ["off", "forced", "always"].contains(&m.as_str())),
        aspect_ratio: text(&o, "aspectRatio"),
    }
}

/// What a filter suggests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterAction {
    /// Jump over it.
    Skip,
    /// Silence it.
    Mute,
    /// Blur the picture.
    Blur,
    /// Say what comes.
    Warn,
}

/// Content someone may not want.
#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    /// Its id.
    pub id: Option<String>,
    /// Where it starts.
    pub start: f64,
    /// Where it ends.
    pub end: f64,
    /// What it is; an unknown one is shown by its label and is off.
    pub category: String,
    /// The file's `level`: what the player calls severity, 1 to 3. None: not said.
    pub severity: Option<u8>,
    /// What the file suggests; an unknown word counts as warn.
    pub action: Option<FilterAction>,
    /// What to call it.
    pub label: Option<String>,
    /// Hide the subtitles too while it is muted.
    pub hide_subtitles: bool,
}

/// The filters on the base cut. No player acts on them yet, so nothing may promise that anything is filtered.
pub fn filters(doc: &Document) -> Vec<Filter> {
    doc.entries("/filters")
        .iter()
        .filter(|(_, o)| on_base_cut(doc, o))
        .filter_map(|(_, o)| {
            Some(Filter {
                id: text(o, "id"),
                start: moment(o, "start")?,
                end: moment(o, "end")?,
                category: text(o, "category")?,
                severity: whole(o, "level").and_then(|l| u8::try_from(l).ok()),
                action: text(o, "action").map(|a| match a.as_str() {
                    "skip" => FilterAction::Skip,
                    "mute" => FilterAction::Mute,
                    "blur" => FilterAction::Blur,
                    _ => FilterAction::Warn,
                }),
                label: text(o, "label"),
                hide_subtitles: o.get("hideSubtitles") == Some(&Value::Bool(true)),
            })
        })
        .collect()
}

/// A subtitle file, inside or beside.
#[derive(Debug, Clone, PartialEq)]
pub struct Subtitle {
    /// Its id.
    pub id: String,
    /// The member that holds it.
    pub file: Option<String>,
    /// Or the file in the same folder.
    pub beside: Option<String>,
    /// Its language.
    pub language: Option<String>,
    /// What to call it.
    pub label: Option<String>,
    /// What it is for.
    pub kind: String,
    /// Seconds to show it later.
    pub offset: f64,
}

/// The subtitles.
pub fn subtitles(doc: &Document) -> Vec<Subtitle> {
    doc.entries("/subtitles")
        .iter()
        .filter(|(_, o)| on_base_cut(doc, o))
        .filter_map(|(_, o)| {
            Some(Subtitle {
                id: text(o, "id")?,
                file: text(o, "file"),
                beside: text(o, "beside"),
                language: text(o, "language"),
                label: text(o, "label"),
                kind: text(o, "kind").unwrap_or_else(|| "full".to_owned()),
                offset: number(o, "offset").unwrap_or(0.0),
            })
        })
        .collect()
}

/// One title of a disc.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscTitle {
    /// Its id.
    pub id: String,
    /// The title number the disc player uses.
    pub number: u32,
    /// What it is; those of [`crate::check::HIDDEN_TITLES`] are never shown.
    pub kind: String,
    /// Its name.
    pub title: Option<String>,
    /// For an extra: what sort.
    pub extra_kind: Option<String>,
    /// An episode's season and number.
    pub season: Option<u32>,
    /// The episode's number.
    pub episode: Option<u32>,
    /// Its length.
    pub duration: Option<f64>,
    /// A picture in `pictures`.
    pub picture: Option<String>,
    /// Names for its chapters, by their number on the disc.
    pub chapters: Vec<(u32, String)>,
    /// Its own parts to skip, on its own clock. The film has none: the file's own are its.
    pub segments: Vec<Segment>,
}

/// The titles of a disc. Use them only once the disc is known to be this one.
pub fn disc_titles(doc: &Document) -> Vec<DiscTitle> {
    doc.entries("/disc/titles")
        .iter()
        .filter_map(|(at, o)| {
            Some(DiscTitle {
                id: text(o, "id")?,
                number: whole(o, "number")?,
                kind: text(o, "kind")?,
                title: text(o, "title"),
                extra_kind: text(o, "extraKind"),
                season: whole(o, "season"),
                episode: whole(o, "episode"),
                duration: number(o, "duration"),
                picture: text(o, "picture"),
                chapters: doc
                    .entries(&format!("{at}/chapters"))
                    .iter()
                    .filter_map(|(_, c)| Some((whole(c, "number")?, text(c, "title")?)))
                    .collect(),
                segments: one_of_each(
                    doc.entries(&format!("{at}/segments")).iter().filter_map(|(_, s)| segment(s)).collect(),
                ),
            })
        })
        .collect()
}

/// The text fields a translation may say again, on the entries of the file.
pub const TRANSLATED_FIELDS: [&str; 7] = ["label", "title", "note", "description", "text", "alt", "about"];

/// The words of `translations` nearest to what someone reads, `wanted` most wanted first: for each, the same tag, then
/// the same language. A translation that doesn't have what is looked for (`has`) is passed over for the next nearest.
/// None when the file's own words are to be shown: its own language is reached first, or nothing fits.
fn translation_for<'a>(doc: &'a Document, wanted: &[String], has: impl Fn(&Obj) -> bool) -> Option<&'a Obj> {
    let all = doc.manifest.get("translations").and_then(Value::as_object)?;
    let usual = |tag: &str| crate::lang::canonical(tag).unwrap_or_else(|| tag.to_owned()).to_ascii_lowercase();
    let base = |tag: &str| tag.split('-').next().unwrap_or_default().to_owned();
    let own = doc.manifest.get("language").and_then(Value::as_str).map(usual);
    for tag in wanted {
        let tag = usual(tag);
        if own.as_ref() == Some(&tag) {
            return None;
        }
        let fits = |(t, v): (&String, &'a Value), near: bool| {
            let t = usual(t);
            v.as_object().filter(|v| if near { base(&t) == base(&tag) } else { t == tag } && has(v))
        };
        if let Some(v) = all.iter().find_map(|e| fits(e, false)) {
            return Some(v);
        }
        if own.as_deref().is_some_and(|o| base(o) == base(&tag)) {
            return None;
        }
        if let Some(v) = all.iter().find_map(|e| fits(e, true)) {
            return Some(v);
        }
    }
    None
}

/// The title, overview and tagline in the reader's language; each only when the translation says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranslatedDetails {
    /// The title.
    pub title: Option<String>,
    /// What it is about.
    pub overview: Option<String>,
    /// One line.
    pub tagline: Option<String>,
}

/// The longest title, in characters, as the format has it.
pub const MAX_TITLE: usize = 200;

/// A text of a translation's `details`. A title over its limit counts as not said: half a name is no name.
fn said(translation: &Obj, key: &str) -> Option<String> {
    text(translation.get("details")?.as_object()?, key)
        .filter(|s| !s.trim().is_empty() && (key != "title" || s.chars().count() <= MAX_TITLE))
}

/// See [`TranslatedDetails`]. Each is looked for by itself, so a translation with only a title doesn't hide the
/// overview of the next nearest.
pub fn translated_details(doc: &Document, wanted: &[String]) -> TranslatedDetails {
    let find = |key: &str| translation_for(doc, wanted, |t| said(t, key).is_some()).and_then(|t| said(t, key));
    TranslatedDetails { title: find("title"), overview: find("overview"), tagline: find("tagline") }
}

/// Every title `translations` has, with its language.
pub fn translated_titles(doc: &Document) -> Vec<(String, String)> {
    let all = doc.manifest.get("translations").and_then(Value::as_object);
    let one = |(tag, t): (&String, &Value)| Some((tag.clone(), said(t.as_object()?, "title")?));
    all.into_iter().flatten().filter_map(one).collect()
}

/// The file with the words of its entries in the reader's language; what the translation leaves out stays as it is.
pub fn in_language<'a>(doc: &'a Document, wanted: &[String]) -> Cow<'a, Document> {
    let has = |t: &Obj| t.get("entries").and_then(Value::as_object).is_some_and(|e| !e.is_empty());
    let Some(entries) = translation_for(doc, wanted, has).and_then(|t| t.get("entries")).and_then(Value::as_object)
    else {
        return Cow::Borrowed(doc);
    };
    fn say(v: &mut Value, entries: &Obj) {
        match v {
            Value::Array(all) => all.iter_mut().for_each(|v| say(v, entries)),
            Value::Object(o) => {
                if let Some(words) = o.get("id").and_then(Value::as_str).and_then(|id| entries.get(id)) {
                    for key in TRANSLATED_FIELDS {
                        if let Some(said) = words.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                            o.insert(key.to_owned(), said.into());
                        }
                    }
                }
                o.values_mut().for_each(|v| say(v, entries));
            }
            _ => {}
        }
    }
    let mut out = doc.clone();
    for (key, value) in &mut out.manifest {
        if !matches!(key.as_str(), "translations" | "extensions" | "record") {
            say(value, entries);
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod title_tests {
    use super::*;
    use crate::{Package, WITTYAUDIO};
    use serde_json::json;

    fn wanted(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|t| (*t).to_owned()).collect()
    }

    #[test]
    fn each_word_is_looked_for_in_the_nearest_language_that_has_it() {
        let mut a = Package::new(&WITTYAUDIO);
        a.change(|m| {
            m.insert("language".into(), "en".into());
            m.insert("details".into(), json!({"title": "Harbour Song"}));
            m.insert(
                "translations".into(),
                json!({
                    "de-AT": {"details": {"tagline": "Am Hafen."}},
                    "de": {"details": {"title": "Hafenlied", "tagline": "Vom Meer."}},
                    "fr": {"details": {"title": "Chanson du port", "overview": "Une chanson."}},
                    "it": {"details": {"title": " "}},
                }),
            );
        })
        .expect("a file");
        let said = |tags: &[&str]| translated_details(&a.doc, &wanted(tags));
        let austrian = said(&["de-AT", "fr"]);
        assert_eq!(austrian.title.as_deref(), Some("Hafenlied"), "the language itself has it, its region doesn't");
        assert_eq!(austrian.tagline.as_deref(), Some("Am Hafen."));
        assert_eq!(austrian.overview.as_deref(), Some("Une chanson."), "the next language they read");
        assert_eq!(said(&["de-CH"]).title.as_deref(), Some("Hafenlied"));
        assert_eq!(said(&["it"]).title, None, "an empty name is none");
        assert_eq!(said(&["en", "de"]), TranslatedDetails::default(), "the file's own language is reached first");
        assert_eq!(said(&["it", "en", "fr"]).title, None);
        assert_eq!(translated_titles(&a.doc).len(), 2);
    }

    #[test]
    fn a_title_over_the_limit_is_left_out() {
        let t = |n: usize| json!({"details": {"title": "x".repeat(n)}}).as_object().cloned().unwrap_or_default();
        assert!(said(&t(MAX_TITLE), "title").is_some());
        assert_eq!(said(&t(MAX_TITLE + 1), "title"), None);
    }
}
