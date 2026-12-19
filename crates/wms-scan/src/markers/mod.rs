// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Skip markers (LIB-102, and the NFO half of LIB-122 is in [`crate::sidecars::people`]): where the intro, a recap of
//! earlier episodes, the credits and adverts left in a recording are, so a player can offer to skip them. From a
//! `.wittyinfo` come also a preview of the next episode, a scene after the credits and anything else someone marked.
//!
//! They come from, in order of trust: the video's own `.wittyinfo`, what an administrator set by hand, a
//! `<file>.skip.json`, a `<file>.edl`, the season's and then the show's `.wittyinfo`, the file's chapter names, what
//! comparing the season's episodes by ear found ([`detect`]), and the intro set for the whole show. [`merge`] takes each
//! kind from the most trusted layer that has it.
//!
//! A scan rewrites only what it read itself ([`Stored::rewrite_scanned`]); what an administrator set is never touched.

pub mod detect;

use std::collections::BTreeSet;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use wms_media::{Chapter, MediaInfo};

use crate::sidecars::wittyinfo::{self, parse_clock};

/// A kind of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The title sequence.
    Intro,
    /// A recap of earlier episodes.
    Recap,
    /// The end credits.
    Credits,
    /// An advert left in a recording.
    Commercial,
    /// A preview of the next episode (a `.wittyinfo` only).
    Preview,
    /// A scene after the credits (a `.wittyinfo` only).
    #[serde(rename = "postcredits")]
    PostCredits,
    /// Anything else someone marked (a `.wittyinfo` only).
    Custom,
}

impl Kind {
    /// The word for it in files.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Intro => "intro",
            Kind::Recap => "recap",
            Kind::Credits => "credits",
            Kind::Commercial => "commercial",
            Kind::Preview => "preview",
            Kind::PostCredits => "postcredits",
            Kind::Custom => "custom",
        }
    }
    /// The kind a word names.
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "intro" => Kind::Intro,
            "recap" => Kind::Recap,
            "credits" => Kind::Credits,
            "commercial" | "commercials" => Kind::Commercial,
            "preview" => Kind::Preview,
            "postcredits" => Kind::PostCredits,
            "custom" => Kind::Custom,
            _ => return None,
        })
    }
    /// Whether a video has at most one of this kind.
    fn single(self) -> bool {
        !matches!(self, Kind::Commercial | Kind::Custom)
    }
}

/// What the player does with a range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// A skip button while it plays.
    Button,
    /// Skipped by itself when the viewer allows that.
    Auto,
    /// Only shown where it is.
    Mark,
}

impl Action {
    /// The action a word names.
    pub fn parse(s: &str) -> Option<Action> {
        match s {
            "button" => Some(Action::Button),
            "auto" => Some(Action::Auto),
            "mark" => Some(Action::Mark),
            _ => None,
        }
    }
}

/// Where a marker came from, most trusted first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Source {
    /// The video's own `.wittyinfo` (or the copy kept by the server).
    #[serde(rename = "wittyinfo")]
    Wittyinfo,
    /// What an administrator set.
    #[serde(rename = "manual")]
    Manual,
    /// A `<file>.skip.json`.
    #[serde(rename = "skip.json")]
    SkipJson,
    /// A `<file>.edl`.
    #[serde(rename = "edl")]
    Edl,
    /// The season's `.wittyinfo`.
    #[serde(rename = "wittyinfo-season")]
    SeasonInfo,
    /// The show's `.wittyinfo`.
    #[serde(rename = "wittyinfo-show")]
    ShowInfo,
    /// The file's chapter names.
    #[serde(rename = "chapters")]
    Chapters,
    /// Found by comparing the sound of a season's episodes.
    #[serde(rename = "detected")]
    Detected,
    /// The intro set for the whole show.
    #[serde(rename = "show")]
    Show,
}

impl Source {
    /// The word for it.
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Wittyinfo => "wittyinfo",
            Source::Manual => "manual",
            Source::SkipJson => "skip.json",
            Source::Edl => "edl",
            Source::SeasonInfo => "wittyinfo-season",
            Source::ShowInfo => "wittyinfo-show",
            Source::Chapters => "chapters",
            Source::Detected => "detected",
            Source::Show => "show",
        }
    }
}

/// One range of a video. An end of 0 means it runs to the end of the video ([`fill_ends`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    /// What it is.
    pub kind: Kind,
    /// Where it starts.
    pub start_ms: i64,
    /// Where it ends; 0 runs to the end.
    pub end_ms: i64,
    /// Where it came from.
    pub source: Source,
    /// A label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// What the player does; none is the default for the kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
}

impl Marker {
    /// A marker with no label and the default action.
    pub fn new(kind: Kind, start_ms: i64, end_ms: i64, source: Source) -> Marker {
        Marker { kind, start_ms, end_ms, source, label: String::new(), action: None }
    }
    /// What the player does with it: a button, except a scene after the credits, which is only marked.
    pub fn effective_action(&self) -> Action {
        self.action.unwrap_or(if self.kind == Kind::PostCredits { Action::Mark } else { Action::Button })
    }
}

/// The most ranges kept from one file.
pub const MAX_RANGES: usize = 200;
/// The most read of a `.edl` or `.skip.json`.
pub const MAX_SIDECAR: usize = 256 << 10;
const MAX_TIME_MS: i64 = 7 * 24 * 3600 * 1000;

// ------------------------------------------------------------------ chapter names

struct Names {
    recap: Regex,
    opening_credits: Regex,
    credits: Regex,
    ed: Regex,
    intro: Regex,
}

fn names() -> &'static Names {
    static N: std::sync::OnceLock<Names> = std::sync::OnceLock::new();
    N.get_or_init(|| {
        let re = |s: &str| Regex::new(s).expect("a fixed pattern");
        Names {
            // "Previously on...", "Recap", and the same in German, French, Spanish and Japanese.
            recap: re(r"(?i)(\bpreviously\b|\brecap\b|\brecapitulation\b|\bzuvor\b|was bisher geschah|\bbisher bei\b|\brückblick\b|\bruckblick\b|précédemment|precedemment|\banteriormente\b|\bpreviamente\b|lo que pasó|lo que paso|\bresumen\b|\barasuji\b|あらすじ|前回)"),
            // An intro that also says "credits".
            opening_credits: re(r"(?i)(opening credits|générique de début|generique de debut|générique d'ouverture|generique d'ouverture|créditos iniciales|creditos iniciales|créditos de apertura)"),
            // End credits and endings, in the same languages. "ED" only in capitals.
            credits: re(r"(?i)(\bcredits\b|\bend credits\b|\bclosing\b|\boutro\b|\bending\b|\bend titles\b|\babspann\b|\bnachspann\b|\babschluss\b|générique de fin|generique de fin|générique fin|\bcrédits\b|\bcréditos\b|\bcreditos\b|\bcréditos finales\b|\bcierre\b|\bstaff ?roll\b|\bsutaffu\b|エンディング|スタッフロール)"),
            ed: re(r"(^|[^A-Za-z])ED([^A-Za-z]|$)"),
            intro: re(r"(?i)(\bintro\b|\bopening\b|\bop\b|\btheme\b|\btitle sequence\b|\bvorspann\b|\bgénérique\b|\bgenerique\b|\bintroducción\b|\bintroduccion\b|\bapertura\b|\bcabecera\b|\bopuningu\b|オープニング)"),
        }
    })
}

/// What a chapter's name marks: intro, recap, credits, or none for an ordinary chapter. "Opening Credits" is an intro,
/// "Ending Theme" credits.
pub fn chapter_kind(title: &str) -> Option<Kind> {
    let t = title.trim();
    if t.is_empty() {
        return None;
    }
    let n = names();
    if n.recap.is_match(t) {
        Some(Kind::Recap)
    } else if n.opening_credits.is_match(t) {
        Some(Kind::Intro)
    } else if n.credits.is_match(t) || n.ed.is_match(t) {
        Some(Kind::Credits)
    } else if n.intro.is_match(t) {
        Some(Kind::Intro)
    } else {
        None
    }
}

/// Longest each kind of chapter can be and still be taken for what its name says: a chapter called "Intro" that runs
/// twenty minutes is something else.
fn max_chapter_ms(k: Kind) -> i64 {
    match k {
        Kind::Credits => 900_000,
        _ => 300_000,
    }
}

/// Reads the markers chapter names give. The first chapter of each kind counts, except credits, where the last does (a
/// cold open can have "credits" too).
pub fn from_chapters(chs: &[Chapter]) -> Vec<Marker> {
    let (mut intro, mut recap, mut credits) = (None, None, None);
    for c in chs {
        let Some(kind) = c.title.as_deref().and_then(chapter_kind) else { continue };
        if c.end_ms <= c.start_ms || c.start_ms < 0 || c.end_ms - c.start_ms > max_chapter_ms(kind) {
            continue;
        }
        let m = Marker::new(kind, c.start_ms, c.end_ms, Source::Chapters);
        match kind {
            Kind::Intro if intro.is_none() => intro = Some(m),
            Kind::Recap if recap.is_none() => recap = Some(m),
            Kind::Credits => credits = Some(m),
            _ => {}
        }
    }
    let mut out: Vec<Marker> = [recap, intro, credits].into_iter().flatten().collect();
    out.sort_by_key(|m| m.start_ms);
    out
}

/// What a probed file's chapter names say.
pub fn from_media(info: &MediaInfo) -> Vec<Marker> {
    from_chapters(&info.chapters)
}

/// Whether a chapter's name says it is the intro.
pub fn is_intro_chapter(title: &str) -> bool {
    chapter_kind(title) == Some(Kind::Intro)
}

// ------------------------------------------------------------------ EDL

fn secs_to_ms(s: f64) -> Option<i64> {
    if !s.is_finite() || s < 0.0 {
        return None;
    }
    let ms = (s * 1000.0).round() as i64;
    (ms <= MAX_TIME_MS).then_some(ms)
}

fn parse_time(s: &str) -> Option<i64> {
    if s.starts_with('#') {
        return None;
    }
    if !s.contains(':') {
        // Plain seconds may have an exponent in the wild; the clock reader doesn't take that.
        return secs_to_ms(s.parse::<f64>().ok()?);
    }
    secs_to_ms(parse_clock(s)?)
}

fn clean_label(s: &str) -> String {
    crate::sidecars::clean::clip_chars(s.trim(), 80)
}

/// A word naming a range: intro, recap, credits (or a chapter name that says so), commercial.
fn range_kind(s: &str) -> Option<Kind> {
    let s = s.trim().to_lowercase();
    match s.as_str() {
        "" => None,
        "intro" | "opening" | "op" => Some(Kind::Intro),
        "recap" | "previously" => Some(Kind::Recap),
        "credits" | "outro" | "ending" | "ed" | "end" => Some(Kind::Credits),
        "commercial" | "commercials" | "ad" | "ads" | "advert" | "adverts" | "advertisement" | "break" | "cut" => {
            Some(Kind::Commercial)
        }
        _ => chapter_kind(&s),
    }
}

/// Reads an edit decision list in the MPlayer and Kodi form: one range a line, "start end type", in seconds or as
/// [hh:]mm:ss[.fff]. Type 3 is an advert break and type 0 a cut, which are both listed as commercials; 1 (mute) and 2
/// (scene marker) are left out. The type may also be a word (intro, recap, credits, commercial), and anything after the
/// type names the range, so "0 85.5 3 intro" marks the intro. Kodi's frame numbers (#1234) can't be read without the
/// frame rate, so those lines are skipped, as are comments (lines starting with "#", "//" or ";") and anything else
/// unreadable.
pub fn parse_edl(data: &[u8]) -> Vec<Marker> {
    let text = String::from_utf8_lossy(&data[..data.len().min(MAX_SIDECAR)]);
    let (mut intro, mut recap, mut credits) = (None, None, None);
    let mut commercials = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty()
            || line.starts_with("//")
            || line.starts_with(';')
            || line.starts_with('#')
            || line.len() > 4096
        {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 2 {
            continue;
        }
        let (Some(start), Some(end)) = (parse_time(f[0]), parse_time(f[1])) else { continue };
        if end <= start {
            continue;
        }
        let typ = f.get(2).map_or_else(|| "3".to_owned(), |t| t.to_lowercase());
        let label = if f.len() >= 4 { f[3..].join(" ") } else { String::new() };
        let mut kind = match typ.as_str() {
            "0" | "3" | "cut" | "commercial" | "ad" | "ads" | "advert" => Some(Kind::Commercial),
            "1" | "2" => None,
            other => range_kind(other),
        };
        if let Some(k) = range_kind(&label) {
            kind = Some(k);
        }
        let Some(kind) = kind else { continue };
        let mut m = Marker::new(kind, start, end, Source::Edl);
        m.label = clean_label(&label);
        match kind {
            Kind::Intro if intro.is_none() => intro = Some(m),
            Kind::Recap if recap.is_none() => recap = Some(m),
            Kind::Credits => credits = Some(m), // the last one: see from_chapters
            Kind::Commercial if commercials.len() < MAX_RANGES => commercials.push(m),
            _ => {}
        }
    }
    let mut out: Vec<Marker> = [recap, intro, credits].into_iter().flatten().chain(commercials).collect();
    out.sort_by_key(|m| m.start_ms);
    out
}

// ------------------------------------------------------------------ skip.json

/// One range of a [`SkipFile`]: "start" and "end", or "startSec" and "endSec", in seconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipRange {
    /// Start, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    /// End, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// Start, in seconds, the other way to say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_sec: Option<f64>,
    /// End, in seconds, the other way to say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_sec: Option<f64>,
    /// A label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// The form of `<file>.skip.json`, and of an administrator's edit:
///
/// `{"intro": {"start": 62, "end": 151.5}, "recap": {"start": 0, "end": 60}, "credits": {"start": 1290},
///   "commercials": [{"start": 600, "end": 780}]}`
///
/// A credits range without an end runs to the end.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkipFile {
    /// The intro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro: Option<SkipRange>,
    /// The recap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recap: Option<SkipRange>,
    /// The credits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<SkipRange>,
    /// The adverts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commercials: Vec<SkipRange>,
}

/// Why a skip file was refused.
#[derive(Debug, thiserror::Error)]
pub enum SkipError {
    /// A range doesn't start at 0 or later and end after it starts.
    #[error("a range has to start at 0 or later and end after it starts")]
    BadRange,
    /// More adverts than a video has.
    #[error("too many commercial breaks")]
    TooMany,
    /// Not the right JSON.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// Bigger than a skip file is.
    #[error("the file is too big")]
    TooBig,
}

impl SkipRange {
    /// The range in milliseconds. `open_end`: the end may be left out, and is then `duration_ms`, or 0 ("to the end") when
    /// that isn't known.
    fn to_marker(&self, kind: Kind, source: Source, open_end: bool, duration_ms: i64) -> Result<Marker, SkipError> {
        let start = self.start.or(self.start_sec).unwrap_or(0.0);
        let end = self.end.or(self.end_sec);
        let start_ms = secs_to_ms(start).ok_or(SkipError::BadRange)?;
        let end_ms = match end {
            Some(e) => secs_to_ms(e).ok_or(SkipError::BadRange)?,
            None if open_end => duration_ms.max(0),
            None => 0,
        };
        let open = end.is_none() && open_end && duration_ms <= 0;
        if !open && end_ms <= start_ms {
            return Err(SkipError::BadRange);
        }
        let mut m = Marker::new(kind, start_ms, end_ms, source);
        m.label = clean_label(&self.label);
        Ok(m)
    }
}

impl SkipFile {
    /// Turns the file into markers, refusing any range that doesn't make sense.
    pub fn markers(&self, source: Source, duration_ms: i64) -> Result<Vec<Marker>, SkipError> {
        let mut out = Vec::new();
        if let Some(r) = &self.recap {
            out.push(r.to_marker(Kind::Recap, source, false, duration_ms)?);
        }
        if let Some(r) = &self.intro {
            out.push(r.to_marker(Kind::Intro, source, false, duration_ms)?);
        }
        if let Some(r) = &self.credits {
            out.push(r.to_marker(Kind::Credits, source, true, duration_ms)?);
        }
        if self.commercials.len() > MAX_RANGES {
            return Err(SkipError::TooMany);
        }
        for r in &self.commercials {
            out.push(r.to_marker(Kind::Commercial, source, false, duration_ms)?);
        }
        out.sort_by_key(|m| m.start_ms);
        Ok(out)
    }

    /// The other way: markers as they are stored and edited. Only the kinds a skip file has are kept.
    pub fn from_markers(ms: &[Marker]) -> SkipFile {
        let conv = |m: &Marker| {
            let mut r =
                SkipRange { start: Some(m.start_ms as f64 / 1000.0), label: m.label.clone(), ..SkipRange::default() };
            if m.end_ms > 0 {
                r.end = Some(m.end_ms as f64 / 1000.0);
            }
            r
        };
        let mut f = SkipFile::default();
        for m in ms {
            match m.kind {
                Kind::Intro if f.intro.is_none() => f.intro = Some(conv(m)),
                Kind::Recap if f.recap.is_none() => f.recap = Some(conv(m)),
                Kind::Credits => f.credits = Some(conv(m)),
                Kind::Commercial => f.commercials.push(conv(m)),
                _ => {}
            }
        }
        f
    }
}

/// Reads a `<file>.skip.json`. A file that can't be read, or holds a range that doesn't make sense, gives nothing: it's
/// a sidecar anyone could have left.
pub fn parse_skip_json(data: &[u8], duration_ms: i64) -> Result<Vec<Marker>, SkipError> {
    if data.len() > MAX_SIDECAR {
        return Err(SkipError::TooBig);
    }
    let f: SkipFile = serde_json::from_slice(data)?;
    f.markers(Source::SkipJson, duration_ms)
}

// ------------------------------------------------------------------ wittyinfo

/// The markers a `.wittyinfo` holds, and the kinds it says the video has none of.
pub fn from_wittyinfo(info: &wittyinfo::Info, source: Source) -> (Vec<Marker>, Vec<Kind>) {
    let mut out = Vec::new();
    for s in &info.segments {
        let Some(kind) = Kind::parse(&s.kind) else { continue };
        let start_ms = secs_to_ms(s.start.0);
        let end_ms = s.end.map_or(Some(0), |e| secs_to_ms(e.0));
        let (Some(start_ms), Some(end_ms)) = (start_ms, end_ms) else { continue };
        if end_ms != 0 && end_ms <= start_ms {
            continue;
        }
        let mut m = Marker::new(kind, start_ms, end_ms, source);
        m.label = clean_label(&s.label);
        m.action = Action::parse(&s.action);
        out.push(m);
    }
    out.sort_by_key(|m| m.start_ms);
    let absent = info.absent.iter().filter_map(|k| Kind::parse(k)).collect();
    (out, absent)
}

// ------------------------------------------------------------------ merging

/// One source of markers, for [`merge`].
#[derive(Debug, Clone)]
pub struct Layer {
    /// Where these came from.
    pub source: Source,
    /// What it has.
    pub markers: Vec<Marker>,
    /// Kinds this source says the video has none of. Nothing less trusted gives one.
    pub absent: Vec<Kind>,
}

impl Layer {
    /// A layer of markers, with no kind ruled out.
    pub fn new(source: Source, markers: Vec<Marker>) -> Layer {
        Layer { source, markers, absent: Vec::new() }
    }
}

/// Every marker of a video, in time order, and where the most trusted of them came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Merged {
    /// Every range as one list in time order, with its source.
    pub segments: Vec<Marker>,
    /// Kinds this video is known to have none of; less trusted sources are not asked about them.
    pub absent: Vec<Kind>,
    /// The most trusted source anything came from; none for nothing.
    pub source: Option<Source>,
}

impl Merged {
    /// The one marker of a kind, or none.
    pub fn one(&self, k: Kind) -> Option<&Marker> {
        self.segments.iter().find(|m| m.kind == k)
    }
    /// Every marker of a kind.
    pub fn all(&self, k: Kind) -> Vec<&Marker> {
        self.segments.iter().filter(|m| m.kind == k).collect()
    }
    /// Whether nothing is marked.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty() && self.absent.is_empty()
    }
}

/// Takes each marker from the most trusted layer that has it: give the layers most trusted first. Lists (commercials,
/// custom) come whole from one layer, never mixed. A layer that says a kind is absent settles it: nothing less trusted
/// gives one.
pub fn merge(layers: &[Layer]) -> Merged {
    let mut out = Merged::default();
    let mut settled: BTreeSet<Kind> = BTreeSet::new();
    for l in layers {
        let kinds: BTreeSet<Kind> = l.markers.iter().map(|m| m.kind).collect();
        for k in kinds {
            if settled.contains(&k) {
                continue;
            }
            settled.insert(k);
            let mut mine: Vec<Marker> = l.markers.iter().filter(|m| m.kind == k).cloned().collect();
            mine.sort_by_key(|m| m.start_ms);
            if k.single() {
                // The first, except credits, where the last counts (see from_chapters).
                let pick = if k == Kind::Credits { mine.pop() } else { mine.into_iter().next() };
                out.segments.extend(pick.map(|mut m| {
                    m.source = l.source;
                    m
                }));
            } else {
                out.segments.extend(mine.into_iter().take(MAX_RANGES).map(|mut m| {
                    m.source = l.source;
                    m
                }));
            }
        }
        for &k in &l.absent {
            if settled.insert(k) {
                out.absent.push(k);
            }
        }
    }
    out.segments.sort_by_key(|m| m.start_ms);
    out.source = layers.iter().map(|l| l.source).find(|s| {
        out.segments.iter().any(|m| m.source == *s)
            || (out.absent.iter().any(|k| layers.iter().any(|l| l.source == *s && l.absent.contains(k))))
    });
    out
}

/// Gives a range that runs "to the end" (an end of 0) the video's length.
pub fn fill_ends(m: &mut Merged, duration_ms: i64) {
    if duration_ms <= 0 {
        return;
    }
    for s in &mut m.segments {
        if s.end_ms <= 0
            && duration_ms > s.start_ms
            && matches!(s.kind, Kind::Credits | Kind::Preview | Kind::PostCredits | Kind::Custom)
        {
            s.end_ms = duration_ms;
        }
    }
}

// ------------------------------------------------------------------ what is kept

/// An item's kept markers: what the scan read, what someone set, and what listening found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stored {
    /// What the last scan read from the file; each scan rewrites it.
    pub scanned: Vec<Marker>,
    /// What an administrator set; no scan touches it.
    pub manual: Vec<Marker>,
    /// What comparing the season's episodes by ear found.
    pub detected: Vec<Marker>,
    /// When it was listened for (seconds); 0 never.
    pub detected_at: i64,
}

impl Stored {
    /// Keeps what a scan read, replacing what an earlier scan read. What an administrator set is left as it is.
    pub fn rewrite_scanned(&mut self, scanned: Vec<Marker>) {
        self.scanned = scanned;
    }
    /// Keeps what comparing episodes found, replacing what an earlier comparison found; empty forgets it. What a scan
    /// read and what someone set are left as they are.
    pub fn rewrite_detected(&mut self, found: Vec<Marker>, now: i64) {
        self.detected = found;
        self.detected_at = now;
    }
    /// Sets an administrator's markers; empty forgets them, and the file's own come back.
    pub fn set_manual(&mut self, manual: Vec<Marker>) {
        self.manual = manual
            .into_iter()
            .map(|mut m| {
                m.source = Source::Manual;
                m
            })
            .collect();
    }
    /// The layers to merge, most trusted first, with what the file and the folders gave.
    pub fn layers(&self, file: Vec<Layer>) -> Vec<Layer> {
        let mut out = Vec::new();
        let (own, rest): (Vec<_>, Vec<_>) = file.into_iter().partition(|l| l.source == Source::Wittyinfo);
        out.extend(own);
        out.push(Layer::new(Source::Manual, self.manual.clone()));
        let (early, late): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|l| matches!(l.source, Source::SkipJson | Source::Edl | Source::SeasonInfo | Source::ShowInfo));
        let mut early = early;
        early.sort_by_key(|l| l.source);
        out.extend(early);
        out.push(Layer::new(Source::Chapters, self.scanned.clone()));
        out.push(Layer::new(Source::Detected, self.detected.clone()));
        out.extend(late);
        out
    }
}

/// The text a kept set is stored as: the skip file form, which is also what is edited. Nothing is stored for none.
pub fn encode_stored(ms: &[Marker]) -> Result<String, serde_json::Error> {
    if ms.is_empty() {
        return Ok(String::new());
    }
    serde_json::to_string(&SkipFile::from_markers(ms))
}

/// Reads what [`encode_stored`] made. Anything that can't be read is nothing.
pub fn decode_stored(s: &str, source: Source) -> Vec<Marker> {
    if s.is_empty() {
        return Vec::new();
    }
    serde_json::from_str::<SkipFile>(s).ok().and_then(|f| f.markers(source, 0).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(start: i64, end: i64, title: &str) -> Chapter {
        Chapter { start_ms: start, end_ms: end, title: Some(title.into()) }
    }

    #[test]
    fn chapter_names_give_markers() {
        let m = from_chapters(&[
            ch(0, 40_000, "Previously on"),
            ch(40_000, 100_000, "Opening"),
            ch(100_000, 1_300_000, "Act One"),
            ch(1_300_000, 1_380_000, "Ending"),
        ]);
        assert_eq!(m.len(), 3);
        assert_eq!((m[0].kind, m[0].end_ms), (Kind::Recap, 40_000));
        assert_eq!((m[1].kind, m[1].start_ms), (Kind::Intro, 40_000));
        assert_eq!((m[2].kind, m[2].start_ms), (Kind::Credits, 1_300_000));
        assert!(m.iter().all(|x| x.source == Source::Chapters));
        for (title, want) in [
            ("Intro", true),
            ("Opening Credits", true),
            ("OP", true),
            ("Outro", false),
            ("Ending Theme", false),
            ("Previously on", false),
            ("Vorspann", true),
            ("Générique", true),
            ("Introducción", true),
            ("オープニング", true),
        ] {
            assert_eq!(is_intro_chapter(title), want, "{title}");
        }
        for (title, want) in [
            ("Rückblick", Some(Kind::Recap)),
            ("ED", Some(Kind::Credits)),
            ("Générique de fin", Some(Kind::Credits)),
            ("Créditos finales", Some(Kind::Credits)),
            ("Staff Roll", Some(Kind::Credits)),
            ("Chapter 3", None),
            ("  ", None),
            ("Resumen", Some(Kind::Recap)),
            ("前回", Some(Kind::Recap)),
            ("Ending", Some(Kind::Credits)),
            ("Red", None),
        ] {
            assert_eq!(chapter_kind(title), want, "{title}");
        }
    }

    #[test]
    fn chapter_markers_have_limits() {
        // A twenty-minute "Intro" is something else; credits may be longer; the last credits chapter counts.
        let m = from_chapters(&[
            ch(0, 1_200_000, "Intro"),
            ch(10, 20, "Credits"),
            ch(2_000_000, 2_500_000, "Credits"),
            ch(5, 5, "Opening"),
            ch(-5, 100, "Opening"),
            ch(1_000, 2_000, "Opening"),
            ch(3_000, 4_000, "Opening"),
        ]);
        assert_eq!(m.iter().filter(|x| x.kind == Kind::Intro).count(), 1);
        assert_eq!(m.iter().find(|x| x.kind == Kind::Intro).map(|x| x.start_ms), Some(1_000));
        assert_eq!(m.iter().find(|x| x.kind == Kind::Credits).map(|x| x.start_ms), Some(2_000_000));
        let long = from_chapters(&[ch(0, 800_000, "Credits")]);
        assert_eq!(long.len(), 1);
        assert!(from_chapters(&[ch(0, 950_000, "Credits")]).is_empty());
        assert!(from_chapters(&[Chapter { start_ms: 0, end_ms: 50, title: None }]).is_empty());
        let info = MediaInfo { chapters: vec![ch(0, 50_000, "Intro")], ..MediaInfo::default() };
        assert_eq!(from_media(&info).len(), 1);
    }

    #[test]
    fn edl_reads_ranges() {
        let edl = b"\xef\xbb\xbf# a comment\n// another\n; and another\n0 85.5 3 intro\n600 780\n1:30:00 1:31:00.5 0\n10 20 1\n10 20 2\n#1234 #2345 0\n5 3 0\nnonsense\n0:05 0:10 recap Previously\n1290 1380 7 Credits\n9 12 cut\n";
        let m = parse_edl(edl);
        let kinds: Vec<_> = m.iter().map(|x| (x.kind, x.start_ms, x.end_ms)).collect();
        assert!(kinds.contains(&(Kind::Intro, 0, 85_500)), "{kinds:?}");
        assert!(kinds.contains(&(Kind::Commercial, 600_000, 780_000)));
        assert!(kinds.contains(&(Kind::Commercial, 5_400_000, 5_460_500)));
        assert!(kinds.contains(&(Kind::Recap, 5_000, 10_000)));
        assert!(kinds.contains(&(Kind::Credits, 1_290_000, 1_380_000)));
        assert!(kinds.contains(&(Kind::Commercial, 9_000, 12_000)));
        assert_eq!(m.iter().filter(|x| x.kind == Kind::Commercial).count(), 3);
        assert!(m.iter().all(|x| x.source == Source::Edl));
        assert_eq!(m.iter().find(|x| x.kind == Kind::Recap).unwrap().label, "Previously");
        assert!(parse_edl(b"1 2 3 4 5 6").len() <= 1);
        let many: String = (0..300).map(|i| format!("{} {} 3\n", i * 10, i * 10 + 5)).collect();
        assert_eq!(parse_edl(many.as_bytes()).len(), MAX_RANGES);
    }

    #[test]
    fn skip_json_reads_and_refuses() {
        let m = parse_skip_json(br#"{"intro": {"start": 62, "end": 151.5}, "recap": {"startSec": 0, "endSec": 60}, "credits": {"start": 1290}, "commercials": [{"start": 600, "end": 780, "label": "Break"}]}"#, 0).unwrap();
        assert_eq!(m.len(), 4);
        assert_eq!(m[0].kind, Kind::Recap);
        let c = m.iter().find(|x| x.kind == Kind::Credits).unwrap();
        assert_eq!((c.start_ms, c.end_ms), (1_290_000, 0), "credits with no end run to the end");
        let m = parse_skip_json(br#"{"credits": {"start": 1290}}"#, 1_400_000).unwrap();
        assert_eq!(m[0].end_ms, 1_400_000);
        for bad in [
            &br#"{"intro": {"start": 10, "end": 5}}"#[..],
            br#"{"intro": {"start": -1, "end": 5}}"#,
            br#"{"intro": {"start": 5}}"#,
            b"not json",
            br#"{"intro": {"start": 1, "end": 1e12}}"#,
        ] {
            assert!(parse_skip_json(bad, 0).is_err(), "{}", String::from_utf8_lossy(bad));
        }
        let many = format!(
            "{{\"commercials\": [{}]}}",
            (0..201).map(|i| format!("{{\"start\": {i}, \"end\": {}}}", i + 1)).collect::<Vec<_>>().join(",")
        );
        assert!(matches!(parse_skip_json(many.as_bytes(), 0), Err(SkipError::TooMany)));
        assert!(matches!(parse_skip_json(&vec![b' '; MAX_SIDECAR + 1], 0), Err(SkipError::TooBig)));
    }

    #[test]
    fn wittyinfo_segments_become_markers() {
        let info = wittyinfo::parse(br#"{"format": "wittyinfo", "version": 1, "scope": "item", "segments": [{"type": "intro", "start": "0:10", "end": 40}, {"type": "postcredits", "start": 3000}, {"type": "credits", "start": 2900, "end": 2990, "action": "auto"}], "absent": ["recap"]}"#).unwrap();
        let (m, absent) = from_wittyinfo(&info, Source::Wittyinfo);
        assert_eq!(m.len(), 3, "{m:?}");
        assert_eq!(m[0], Marker::new(Kind::Intro, 10_000, 40_000, Source::Wittyinfo));
        // A kind this doesn't know, and a range backwards, are left out rather than believed.
        let odd = wittyinfo::Info {
            segments: vec![
                wittyinfo::Segment {
                    kind: "mystery".into(),
                    start: wittyinfo::Seconds(1.0),
                    end: Some(wittyinfo::Seconds(2.0)),
                    label: String::new(),
                    action: String::new(),
                },
                wittyinfo::Segment {
                    kind: "recap".into(),
                    start: wittyinfo::Seconds(9.0),
                    end: Some(wittyinfo::Seconds(3.0)),
                    label: String::new(),
                    action: String::new(),
                },
            ],
            absent: vec!["weird".into()],
            ..info.clone()
        };
        assert_eq!(from_wittyinfo(&odd, Source::Wittyinfo), (Vec::new(), Vec::new()));
        let post = m.iter().find(|x| x.kind == Kind::PostCredits).unwrap();
        assert_eq!((post.end_ms, post.effective_action()), (0, Action::Mark));
        assert_eq!(m.iter().find(|x| x.kind == Kind::Credits).unwrap().effective_action(), Action::Auto);
        assert_eq!(m[0].effective_action(), Action::Button);
        assert_eq!(absent, vec![Kind::Recap]);
    }

    fn mk(kind: Kind, a: i64, b: i64) -> Marker {
        Marker::new(kind, a, b, Source::Chapters)
    }

    #[test]
    fn the_most_trusted_layer_wins_each_kind() {
        let layers = vec![
            Layer::new(Source::Wittyinfo, vec![mk(Kind::Intro, 1000, 2000)]),
            Layer {
                source: Source::Manual,
                markers: vec![mk(Kind::Commercial, 5000, 6000), mk(Kind::Intro, 9, 99)],
                absent: vec![Kind::Recap],
            },
            Layer::new(
                Source::SkipJson,
                vec![mk(Kind::Commercial, 7000, 8000), mk(Kind::Credits, 100_000, 0), mk(Kind::Recap, 0, 500)],
            ),
            Layer::new(Source::Detected, vec![mk(Kind::Credits, 1, 2), mk(Kind::Preview, 50, 60)]),
        ];
        let m = merge(&layers);
        assert_eq!(m.one(Kind::Intro).unwrap().source, Source::Wittyinfo);
        assert_eq!(m.one(Kind::Intro).unwrap().start_ms, 1000);
        // Lists come whole from one layer.
        let c = m.all(Kind::Commercial);
        assert_eq!((c.len(), c[0].source, c[0].start_ms), (1, Source::Manual, 5000));
        // A layer that says a kind is absent settles it.
        assert!(m.one(Kind::Recap).is_none());
        assert_eq!(m.absent, vec![Kind::Recap]);
        assert_eq!(m.one(Kind::Credits).unwrap().source, Source::SkipJson);
        assert_eq!(m.one(Kind::Preview).unwrap().source, Source::Detected);
        assert_eq!(m.source, Some(Source::Wittyinfo));
        let starts: Vec<_> = m.segments.iter().map(|s| s.start_ms).collect();
        assert!(starts.windows(2).all(|w| w[0] <= w[1]));
        let mut m = m;
        fill_ends(&mut m, 3_000_000);
        assert_eq!(m.one(Kind::Credits).unwrap().end_ms, 3_000_000);
        assert_eq!(m.one(Kind::Intro).unwrap().end_ms, 2000);
        assert!(merge(&[]).is_empty() && merge(&[]).source.is_none());
        assert_eq!(
            merge(&[Layer::new(Source::Manual, vec![]), Layer::new(Source::Edl, vec![mk(Kind::Intro, 1, 2)])]).source,
            Some(Source::Edl)
        );
    }

    #[test]
    fn a_scan_rewrites_only_its_own() {
        let mut s = Stored::default();
        s.rewrite_scanned(vec![mk(Kind::Credits, 100_000, 200_000)]);
        s.set_manual(vec![mk(Kind::Intro, 1000, 9000)]);
        s.rewrite_detected(vec![mk(Kind::Credits, 7, 8)], 123);
        // A scan after the chapters were taken out.
        s.rewrite_scanned(Vec::new());
        assert!(s.scanned.is_empty());
        assert_eq!((s.manual.len(), s.manual[0].source, s.manual[0].end_ms), (1, Source::Manual, 9000));
        assert_eq!((s.detected.len(), s.detected_at), (1, 123));
        let layers = s.layers(vec![
            Layer::new(Source::Edl, vec![mk(Kind::Intro, 1, 2)]),
            Layer::new(Source::Wittyinfo, vec![]),
            Layer::new(Source::Show, vec![mk(Kind::Preview, 1, 2)]),
        ]);
        let order: Vec<_> = layers.iter().map(|l| l.source).collect();
        assert_eq!(
            order,
            [Source::Wittyinfo, Source::Manual, Source::Edl, Source::Chapters, Source::Detected, Source::Show]
        );
        assert_eq!(merge(&layers).one(Kind::Intro).unwrap().source, Source::Manual);
        s.set_manual(Vec::new());
        assert!(s.manual.is_empty());
    }

    #[test]
    fn kept_markers_round_trip() {
        assert_eq!(encode_stored(&[]).unwrap(), "");
        let ms = vec![
            mk(Kind::Intro, 62_000, 151_500),
            mk(Kind::Credits, 1_290_000, 0),
            mk(Kind::Commercial, 600_000, 780_000),
        ];
        let text = encode_stored(&ms).unwrap();
        let back = decode_stored(&text, Source::Manual);
        assert_eq!(back.len(), 3);
        assert_eq!(back.iter().find(|m| m.kind == Kind::Credits).unwrap().end_ms, 0);
        assert!(back.iter().all(|m| m.source == Source::Manual));
        assert!(decode_stored("garbage", Source::Manual).is_empty() && decode_stored("", Source::Manual).is_empty());
        for k in
            [Kind::Intro, Kind::Recap, Kind::Credits, Kind::Commercial, Kind::Preview, Kind::PostCredits, Kind::Custom]
        {
            assert_eq!(Kind::parse(k.as_str()), Some(k));
        }
        assert_eq!(serde_json::to_string(&Source::SkipJson).unwrap(), "\"skip.json\"");
        assert_eq!(Source::SeasonInfo.as_str(), "wittyinfo-season");
    }
}
