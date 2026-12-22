// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a disc module sends the host ([`Media`]), and what the host makes of it once it has checked it
//! ([`Resolved`]).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use wms_guard::{Container, ExtentError, ExtentPlan, Refused};

/// The highest picture height a request may ask for.
const MAX_HEIGHT: i64 = 4320;
/// The highest camera angle.
const MAX_ANGLE: i64 = 9;
/// The most segments a title may have.
const MAX_SEGMENTS: usize = 100_000;
/// The longest a title may run, seconds.
const MAX_SECONDS: f64 = 7.0 * 24.0 * 3600.0;

/// Why a disc request was refused or failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiscError {
    /// The request is not valid; the text says which part, for the module's developer.
    #[error("invalid disc request: {0}")]
    Invalid(String),
    /// A byte range lies outside the item's files, or names none.
    #[error(transparent)]
    Extent(#[from] ExtentError),
    /// The title is encrypted. Shown to a person as the fixed sentence ([`Refused::message`]).
    #[error(transparent)]
    Refused(#[from] Refused),
    /// FFmpeg could not be started or failed.
    #[error("{0}")]
    Ffmpeg(String),
}

impl DiscError {
    fn invalid(why: impl Into<String>) -> Self {
        DiscError::Invalid(why.into())
    }
}

/// One stretch of the stream with its place on the timeline. Each may restart the disc's clock.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Segment {
    /// Its length in bytes.
    pub bytes: i64,
    /// Where it starts on the timeline, seconds.
    pub start_sec: f64,
    /// Its length in seconds.
    pub duration_sec: f64,
    /// Its first timestamp on a 90 kHz clock, -1 when it isn't known until the stream is read.
    pub base_pts: i64,
}

/// The picture and sound of one presentation, as a disc module sends it (the shape of the module contract's `Media`,
/// with the stream choices and options of the request alongside).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Media {
    /// `clip` or `none`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Names the stream: the same token means the same bytes.
    pub token: String,
    /// `mpeg` (a program stream, DVD) or `mpegts` (a transport stream, Blu-ray).
    pub container: String,
    /// The item's files the extents name, exactly as the host lists them.
    pub files: Vec<String>,
    /// The stream as byte ranges: `[file index, offset, length]`; offset -1 is that many zero bytes.
    pub extents: Vec<[i64; 3]>,
    /// The stretches of the stream, in order; their bytes add up to the extents'.
    pub segments: Vec<Segment>,
    /// Stream id (program stream) or PID (transport stream) of the picture; 0 is none.
    pub video: i64,
    /// Stream id or PID of the sound; 0 is none unless `audio_first`.
    pub audio: i64,
    /// Stream id or PID of the subtitles to draw into the picture; 0 is none.
    pub subtitle: i64,
    /// The camera angle, 0 for the only one. The module chooses the extents of an angle; the host checks the number.
    pub angle: i64,
    /// Plays whichever sound stream shows up first (DVD menus).
    pub audio_first: bool,
    /// Plays only the front channels: a karaoke stream without vocals.
    pub front_only: bool,
    /// Plays again from the start when it ends. The caller starts it again; the host only passes it on.
    pub r#loop: bool,
    /// Length in seconds.
    pub duration_sec: f64,
    /// How long to hold the last picture after the clip; negative holds it until the viewer acts (ten minutes).
    pub still_sec: f64,
    /// Show interlaced video without combing.
    pub deinterlace: bool,
    /// `4:3` or `16:9`, or empty to keep the stream's own.
    pub aspect: String,
    /// The tallest picture wanted, in lines; 0 keeps the source's.
    pub max_height: i64,
    /// A small machine: cheaper deinterlacing and encoder settings.
    pub low_power: bool,
    /// Make one picture (a JPEG) at this many seconds instead of a stream, for a menu or a chapter.
    pub still: Option<f64>,
    /// Where to begin, seconds.
    pub start_sec: f64,
    /// The byte offset of the sync point at or before `start_sec`.
    pub start_offset: i64,
    /// That sync point's time.
    pub start_at: f64,
    /// Its raw timestamp on a 90 kHz clock, -1 when unknown.
    pub start_pts: i64,
    /// The picture is high dynamic range. Only believed when the stream itself doesn't say.
    pub hdr: bool,
    /// The picture's height in lines, 0 when unknown. Only used when the stream itself doesn't say.
    pub picture_height: i64,
}

/// A file of the item, as the host lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedFile {
    /// The name the module uses for it.
    pub name: String,
    /// Where it is on disk.
    pub path: PathBuf,
}

/// Where in the stream to begin to play from a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Start {
    /// The byte the stream is read from: the start of a segment.
    pub byte: u64,
    /// Which segment that is.
    pub segment: usize,
    /// How far into that segment the time lies: what FFmpeg skips after its first timestamp.
    pub skip_sec: f64,
    /// The segment's first timestamp (90 kHz), -1 when not known.
    pub base_pts: i64,
}

/// A request that was checked: the byte ranges against the files, and everything else for sense.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub(crate) media: Media,
    plan: ExtentPlan,
    segments: Vec<Segment>,
}

fn finite(v: f64) -> bool {
    v.is_finite() && (0.0..=MAX_SECONDS).contains(&v)
}

impl Media {
    /// Checks the request against the item's files. Every range must lie inside the real size of its file; ids,
    /// heights and times must make sense. Nothing is read.
    ///
    /// # Errors
    /// [`DiscError::Invalid`] for a request that makes no sense, [`DiscError::Extent`] for a range outside its file.
    pub fn resolve(&self, listed: &[ListedFile]) -> Result<Resolved, DiscError> {
        if self.kind != "clip" {
            return Err(DiscError::invalid("type must be clip"));
        }
        let container = match self.container.as_str() {
            "mpeg" => Container::Mpeg,
            "mpegts" => Container::MpegTs,
            _ => return Err(DiscError::invalid("container must be mpeg or mpegts")),
        };
        let id_max = if container == Container::Mpeg { 0x1FF } else { 0x1FFF };
        for (name, v) in [("video", self.video), ("audio", self.audio), ("subtitle", self.subtitle)] {
            if !(0..=id_max).contains(&v) {
                return Err(DiscError::invalid(format!("{name} is not a stream id of this container")));
            }
        }
        if !(0..=MAX_ANGLE).contains(&self.angle) {
            return Err(DiscError::invalid("angle must be 0 to 9"));
        }
        if !(0..=MAX_HEIGHT).contains(&self.max_height) || !(0..=MAX_HEIGHT).contains(&self.picture_height) {
            return Err(DiscError::invalid("a height is out of range"));
        }
        if !matches!(self.aspect.as_str(), "" | "4:3" | "16:9") {
            return Err(DiscError::invalid("aspect must be 4:3 or 16:9"));
        }
        if !finite(self.duration_sec) || !finite(self.start_sec) || !finite(self.start_at) {
            return Err(DiscError::invalid("a time is out of range"));
        }
        if !self.still_sec.is_finite() || self.still_sec > MAX_SECONDS {
            return Err(DiscError::invalid("still_sec is out of range"));
        }
        if self.still.is_some_and(|s| !finite(s)) {
            return Err(DiscError::invalid("still is out of range"));
        }
        if self.extents.is_empty() {
            return Err(DiscError::invalid("there are no extents"));
        }
        // Each file the module names must be one the host lists, by its exact name.
        let mut paths = Vec::with_capacity(self.files.len());
        for name in &self.files {
            let Some(f) = listed.iter().find(|l| &l.name == name) else {
                return Err(DiscError::invalid(format!("{name:?} is not one of the item's files")));
            };
            paths.push(f.path.clone());
        }
        let plan = ExtentPlan::new(container, paths, &self.extents)?;
        let segments = self.checked_segments(plan.total())?;
        Ok(Resolved { media: self.clone(), plan, segments })
    }

    fn checked_segments(&self, total: u64) -> Result<Vec<Segment>, DiscError> {
        if self.segments.len() > MAX_SEGMENTS {
            return Err(DiscError::invalid("too many segments"));
        }
        if self.segments.is_empty() {
            // The whole stream is one stretch.
            let bytes = i64::try_from(total).map_err(|_| DiscError::invalid("the stream is too long"))?;
            return Ok(vec![Segment { bytes, start_sec: 0.0, duration_sec: self.duration_sec, base_pts: -1 }]);
        }
        let mut sum = 0u64;
        let mut last = 0.0;
        for s in &self.segments {
            let bytes = u64::try_from(s.bytes).map_err(|_| DiscError::invalid("a segment has negative bytes"))?;
            if !finite(s.start_sec) || !finite(s.duration_sec) || s.start_sec < last {
                return Err(DiscError::invalid("segments are not in order"));
            }
            if s.base_pts < -1 {
                return Err(DiscError::invalid("a segment's basePts is below -1"));
            }
            last = s.start_sec;
            sum = sum.checked_add(bytes).ok_or_else(|| DiscError::invalid("segments are too long"))?;
        }
        if sum != total {
            return Err(DiscError::invalid("the segments' bytes are not the extents' bytes"));
        }
        Ok(self.segments.clone())
    }
}

impl Resolved {
    /// The request.
    #[must_use]
    pub fn media(&self) -> &Media {
        &self.media
    }

    /// The checked byte ranges.
    #[must_use]
    pub fn plan(&self) -> &ExtentPlan {
        &self.plan
    }

    /// The stretches of the stream, with the whole stream as one when the request had none.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Where to read from to play from `sec`: the start of the segment that holds it, and how far into it to skip.
    /// A time past the end lands in the last segment. This is what keeps seeking and HLS segment numbers true across
    /// the joins between segments, where the disc's own clock starts over.
    #[must_use]
    pub fn locate(&self, sec: f64) -> Start {
        let sec = if sec.is_finite() { sec.max(0.0) } else { 0.0 };
        let mut at = 0usize;
        for (i, s) in self.segments.iter().enumerate() {
            if s.start_sec <= sec + 1e-9 {
                at = i;
            }
        }
        let byte: u64 = self.segments[..at].iter().map(|s| u64::try_from(s.bytes).unwrap_or(0)).sum();
        let seg = &self.segments[at];
        Start { byte, segment: at, skip_sec: (sec - seg.start_sec).max(0.0), base_pts: seg.base_pts }
    }

    /// The length of the stream in seconds: the request's, else the segments'.
    #[must_use]
    pub fn duration(&self) -> f64 {
        if self.media.duration_sec > 0.0 {
            return self.media.duration_sec;
        }
        self.segments.last().map_or(0.0, |s| s.start_sec + s.duration_sec)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn listed(dir: &tempfile::TempDir) -> Vec<ListedFile> {
        ["VTS_01_1.VOB", "VTS_01_2.VOB"]
            .iter()
            .map(|n| {
                let p = dir.path().join(n);
                std::fs::write(&p, vec![0u8; 8192]).unwrap();
                ListedFile { name: (*n).to_string(), path: p }
            })
            .collect()
    }

    fn media() -> Media {
        Media {
            kind: "clip".into(),
            container: "mpeg".into(),
            files: vec!["VTS_01_1.VOB".into(), "VTS_01_2.VOB".into()],
            extents: vec![[0, 2048, 4096], [1, 0, 2048], [0, -1, 2048]],
            segments: vec![
                Segment { bytes: 4096, start_sec: 0.0, duration_sec: 4.0, base_pts: 900_000 },
                Segment { bytes: 4096, start_sec: 4.0, duration_sec: 4.0, base_pts: -1 },
            ],
            video: 0xE0,
            audio: 0x80,
            duration_sec: 8.0,
            ..Media::default()
        }
    }

    /// The JSON the module sends, with camelCase names, is the type.
    #[test]
    fn the_wire_shape() {
        let m: Media = serde_json::from_str(
            r#"{"type":"clip","container":"mpegts","files":["a"],"extents":[[0,0,10],[0,-1,5]],
            "segments":[{"bytes":15,"startSec":0,"durationSec":1.5,"basePts":-1}],"video":4113,"audio":4352,
            "subtitle":4608,"angle":2,"audioFirst":true,"frontOnly":true,"loop":true,"durationSec":1.5,"stillSec":-1,
            "deinterlace":true,"aspect":"16:9","maxHeight":720,"lowPower":true,"still":2.5,"startSec":1,
            "startOffset":2,"startAt":3,"startPts":4,"hdr":true,"pictureHeight":1080,"token":"t"}"#,
        )
        .unwrap();
        assert_eq!((m.video, m.audio, m.subtitle, m.angle, m.max_height), (4113, 4352, 4608, 2, 720));
        assert!(m.audio_first && m.front_only && m.r#loop && m.deinterlace && m.low_power && m.hdr);
        assert_eq!((m.still, m.still_sec, m.picture_height, m.start_pts), (Some(2.5), -1.0, 1080, 4));
        assert_eq!(m.segments[0].duration_sec, 1.5);
        let back: Media = serde_json::from_value(serde_json::to_value(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        let bare: Media = serde_json::from_str(r#"{"type":"none"}"#).unwrap();
        assert_eq!(bare.still, None);
    }

    #[test]
    fn a_good_request_resolves() {
        let dir = tempfile::tempdir().unwrap();
        let r = media().resolve(&listed(&dir)).unwrap();
        assert_eq!(r.plan().total(), 8192);
        assert_eq!(r.duration(), 8.0);
        let mut m = media();
        m.segments.clear();
        let r = m.resolve(&listed(&dir)).unwrap();
        assert_eq!(r.segments().len(), 1);
        assert_eq!(r.segments()[0].bytes, 8192);
    }

    /// Every range is held to the real size of its file; every other part of the request is held to sense.
    #[test]
    fn bad_requests_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let l = listed(&dir);
        let bad = |f: &dyn Fn(&mut Media)| {
            let mut m = media();
            f(&mut m);
            m.resolve(&l).unwrap_err()
        };
        assert!(matches!(
            bad(&|m| m.extents[0] = [0, 6144, 4096]),
            DiscError::Extent(ExtentError::OutOfRange { index: 0 })
        ));
        assert!(matches!(bad(&|m| m.extents[1] = [2, 0, 1]), DiscError::Extent(ExtentError::NoSuchFile { .. })));
        assert!(matches!(bad(&|m| m.extents[1] = [1, 0, -5]), DiscError::Extent(ExtentError::OutOfRange { .. })));
        assert!(matches!(bad(&|m| m.files[0] = "../secret".into()), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.files[0] = "vts_01_1.vob".into()), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.kind = "none".into()), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.container = "mkv".into()), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.video = -1), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.video = 0x200), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.angle = 10), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.max_height = 100_000), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.aspect = "21:9".into()), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.duration_sec = f64::NAN), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.extents.clear()), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.segments[1].bytes = 1), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.segments[1].start_sec = -3.0), DiscError::Invalid(_)));
        assert!(matches!(bad(&|m| m.segments[0].base_pts = -7), DiscError::Invalid(_)));
    }

    /// A time is found in the segment that holds it, whatever the disc's own clock does at the joins.
    #[test]
    fn seeking_across_segments() {
        let dir = tempfile::tempdir().unwrap();
        let r = media().resolve(&listed(&dir)).unwrap();
        let s = r.locate(1.5);
        assert_eq!((s.byte, s.segment, s.skip_sec, s.base_pts), (0, 0, 1.5, 900_000));
        let s = r.locate(4.0);
        assert_eq!((s.byte, s.segment, s.skip_sec, s.base_pts), (4096, 1, 0.0, -1));
        let s = r.locate(6.25);
        assert_eq!((s.byte, s.segment, s.skip_sec), (4096, 1, 2.25));
        assert_eq!(r.locate(99.0).segment, 1);
        assert_eq!(r.locate(-3.0).byte, 0);
        assert_eq!(r.locate(f64::NAN).byte, 0);
    }

    /// What WittyDisc's session type serializes (its field names, and what it leaves out when empty) is read as it is,
    /// for a DVD title (a program stream) and a Blu-ray title (a transport stream), and a segment keeps its numbers.
    #[test]
    fn a_disc_modules_plan_is_read_as_it_is() {
        let dvd = r#"{"type":"clip","token":"vts1-a","container":"mpeg","files":["VTS_01_1.VOB","VTS_01_2.VOB"],
            "extents":[[0,0,2048],[1,4096,2048]],
            "segments":[{"bytes":2048,"startSec":0,"durationSec":3.5,"basePts":-1},{"bytes":2048,"startSec":3.5,"durationSec":3.5,"basePts":900000}],
            "video":224,"audio":128,"loop":false,"durationSec":7,"stillSec":0,"deinterlace":true,"aspect":"16:9","startSec":1.5,"startOffset":2048,"startAt":1.4,"startPts":126000,"hdr":false,"pictureHeight":480}"#;
        let m: Media = serde_json::from_str(dvd).unwrap();
        assert_eq!((m.kind.as_str(), m.token.as_str(), m.container.as_str()), ("clip", "vts1-a", "mpeg"));
        assert_eq!((m.files.len(), m.extents.clone()), (2, vec![[0, 0, 2048], [1, 4096, 2048]]));
        assert_eq!((m.video, m.audio, m.deinterlace, m.aspect.as_str()), (0xE0, 0x80, true, "16:9"));
        assert_eq!((m.start_sec, m.start_offset, m.start_at, m.start_pts), (1.5, 2048, 1.4, 126_000));
        assert_eq!((m.picture_height, m.duration_sec), (480, 7.0));
        assert_eq!(m.segments[1], Segment { bytes: 2048, start_sec: 3.5, duration_sec: 3.5, base_pts: 900_000 });
        // A Blu-ray's plan leaves most of it out, and has the options the host adds.
        let bd = r#"{"type":"clip","container":"mpegts","files":["00001.m2ts"],"extents":[[0,0,192]],
            "video":4113,"audio":4352,"audioFirst":true,"frontOnly":true,"loop":true,"durationSec":10,"stillSec":-1,"hdr":true}"#;
        let m: Media = serde_json::from_str(bd).unwrap();
        assert_eq!((m.container.as_str(), m.video, m.audio), ("mpegts", 0x1011, 0x1100));
        assert!(m.audio_first && m.front_only && m.r#loop && m.hdr && m.token.is_empty() && m.segments.is_empty());
        assert_eq!(m.still_sec, -1.0);
        // And what the host reads it as, goes out in the same words.
        let back: serde_json::Value = serde_json::to_value(&m).unwrap();
        assert_eq!(back["durationSec"], 10.0);
        assert_eq!(back["audioFirst"], true);
        assert_eq!(back["type"], "clip");
    }
}
