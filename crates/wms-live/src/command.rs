// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg's command line for one run of a live stream: a pure function, tested without FFmpeg.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

use wms_media::{H264Picture, MediaInfo, PictureRange, StreamKind, picture_range};
use wms_play::hls::{HdrRange, HwChoice, Input, filters::tone_map_to};

/// The tallest live picture, unless less is asked for: what H.264 at level 4.1, which every player shows, holds.
const TALLEST: u32 = 1080;
/// The same on a small computer, of a picture taller than that: it can't convert a 4K one any larger in time.
const TALLEST_SMALL: u32 = 720;
/// The most a copied picture may need, kbit/s: more than a home network carries well is converted.
const COPY_KBPS: i64 = 20_000;
/// How many pictures a second a still has.
const STILL_RATE: &str = "5";
/// How many segments FFmpeg's own list names. They are picked up every half second.
const LISTED: &str = "40";

/// How the picture is to come out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shape {
    /// The most lines; None is 1080.
    pub max_height: Option<u32>,
    /// The most video, kbit/s.
    pub max_kbps: Option<u32>,
    /// Convert the picture even when a player could show it as it is.
    pub convert: bool,
}

impl Shape {
    fn height(self) -> u32 {
        self.max_height.unwrap_or(TALLEST).clamp(144, TALLEST)
    }
}

/// What one run reads.
#[derive(Debug, Clone)]
pub enum Work<'a> {
    /// A stretch of a file or a disc.
    File {
        /// The input.
        input: &'a Input,
        /// Where the stretch starts.
        start: f64,
        /// What the probe found, when it could.
        facts: Facts,
        /// It is interlaced, whatever its header says.
        deinterlace: bool,
    },
    /// A picture.
    Still(&'a Path),
    /// A dark frame.
    Nothing,
    /// A transport stream on standard input.
    Transport {
        /// The picture, when it is H.264 and could be read.
        picture: Option<H264Picture>,
        /// What the probe of an HEVC picture found: how tall it is, and whether it is HDR.
        facts: Facts,
    },
    /// An HLS playlist: the options that open it.
    Playlist {
        /// The options, ending in `-i` and the gate's address.
        input: &'a [String],
        /// What the probe found.
        facts: Facts,
    },
}

/// What matters of an input here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// The picture's index among the picture streams; None when there is no picture.
    video: Option<u32>,
    /// It has sound.
    audio: bool,
    interlaced: bool,
    range: Option<HdrRange>,
    height: u32,
    /// Every player shows it as it is.
    plain: bool,
}

impl Default for Facts {
    /// An input nothing is known of: it is taken to have a picture and sound.
    fn default() -> Facts {
        Facts { video: Some(0), audio: true, interlaced: false, range: None, height: 0, plain: false }
    }
}

impl Facts {
    /// The picture's index among the picture streams, when every player shows it as it is and it may be passed through
    /// unchanged.
    pub fn copyable(&self) -> Option<u32> {
        self.video.filter(|_| self.plain && self.range.is_none())
    }

    /// The lines of the picture; 0 when that isn't known.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Whether there is sound.
    pub fn has_audio(&self) -> bool {
        self.audio
    }

    /// What the start of a transport stream tells. Sound may only come later in it, so it is taken to have some.
    pub(crate) fn of_head(info: &MediaInfo) -> Facts {
        let f = Facts::from(info);
        Facts { range: f.range, height: f.height, ..Facts::default() }
    }
}

impl From<&MediaInfo> for Facts {
    fn from(info: &MediaInfo) -> Facts {
        let mut pictures = info.streams.iter().filter(|s| s.kind == StreamKind::Video);
        let video = pictures.by_ref().enumerate().find(|(_, s)| !s.video.as_ref().is_some_and(|v| v.still));
        let audio = info.streams.iter().any(|s| s.kind == StreamKind::Audio);
        let Some((i, s)) = video else { return Facts { video: None, audio, ..Facts::default() } };
        let v = s.video.clone().unwrap_or_default();
        let range = match picture_range(s) {
            PictureRange::Hdr10 | PictureRange::Dv5 => Some(HdrRange::Pq),
            PictureRange::Hlg => Some(HdrRange::Hlg),
            PictureRange::Sdr => None,
        };
        let plain = s.codec == "h264"
            && v.pixel_format.as_deref() == Some("yuv420p")
            && s.level.is_some_and(|l| (1..=51).contains(&l))
            && v.rotation == 0
            && !v.interlaced
            && s.bitrate.or(info.bitrate).is_some_and(|b| b / 1000 <= COPY_KBPS);
        Facts { video: u32::try_from(i).ok(), audio, interlaced: v.interlaced, range, height: v.height, plain }
    }
}

impl Work<'_> {
    /// Whether the picture goes to the player as it is. A stretch of a file is copied only from the file's start: a
    /// copy can begin at a keyframe alone, which may be seconds before the place asked for.
    pub fn copies(&self, shape: Shape) -> bool {
        if shape.convert || shape.max_kbps.is_some() {
            return false;
        }
        match self {
            Work::File { start, facts, deinterlace, .. } => {
                facts.plain && !deinterlace && *start <= 0.0 && facts.height <= shape.height()
            }
            Work::Playlist { facts, .. } => facts.plain && facts.height <= shape.height(),
            // The coded picture of 1080 lines has 1088.
            Work::Transport { picture: Some(p), .. } => {
                p.progressive && p.plain && p.level <= 51 && p.height <= shape.height().next_multiple_of(16)
            }
            _ => false,
        }
    }
}

/// One run.
#[derive(Debug, Clone)]
pub struct Run<'a> {
    /// What it reads.
    pub work: Work<'a>,
    /// How long it lasts, seconds; None is until its input ends.
    pub length: Option<f64>,
    /// Where it starts on the stream's own clock, seconds.
    pub offset: f64,
    /// How many seconds to make at once before going at the clock's pace.
    pub burst: f64,
    /// The run's folder.
    pub dir: &'a Path,
    /// The encoder.
    pub hw: &'a HwChoice,
    /// How the picture comes out.
    pub shape: Shape,
    /// How long a segment is.
    pub segment: f64,
    /// This is a small computer.
    pub small: bool,
}

#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn add<S: AsRef<OsStr>>(&mut self, items: impl IntoIterator<Item = S>) {
        self.0.extend(items.into_iter().map(|i| i.as_ref().to_owned()));
    }
}

/// FFmpeg's arguments for a run.
pub fn command_line(r: &Run<'_>) -> Vec<OsString> {
    let mut a = Args::default();
    let copy = r.work.copies(r.shape);
    let enc = &r.hw.encoder;
    a.add(["-hide_banner", "-loglevel", "error", "-y", "-max_error_rate", "1"]);
    if !matches!(r.work, Work::Transport { .. }) {
        a.add(["-nostdin"]);
    }
    if !copy {
        a.add(&enc.input_args);
    }
    // At the clock's pace: a channel that ran ahead would fill the disk and leave its schedule. A tuner has a pace of
    // its own.
    let pace =
        ["-readrate".to_owned(), "1".into(), "-readrate_initial_burst".into(), format!("{:.1}", r.burst.max(0.5))];
    const SILENCE: [&str; 4] = ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"];
    let dark = |a: &mut Args| {
        a.add(&pace);
        a.add(["-f", "lavfi", "-i", &format!("color=c=0x101012:s=1280x720:r={STILL_RATE}")]);
    };
    let mut audio = "0:a:0?".to_owned();
    let mut facts = Facts::default();
    let mut deinterlaces = false;
    match &r.work {
        Work::File { input, start, facts: f, deinterlace } => {
            facts = *f;
            deinterlaces = *deinterlace || f.interlaced;
            a.add(&pace);
            if *start > 0.0 {
                a.add(["-ss".to_owned(), format!("{start:.3}")]);
            }
            a.add(input.args());
        }
        Work::Still(p) => {
            a.add(&pace);
            a.add(["-loop", "1", "-framerate", STILL_RATE]);
            a.add(wms_media::file_input(p));
            facts.audio = false;
        }
        Work::Nothing => {
            dark(&mut a);
            facts.audio = false;
        }
        Work::Transport { facts: f, .. } => {
            facts = *f;
            // Joined at a keyframe by the reader, so little has to be looked at to know its streams.
            a.add(["-fflags", "+genpts+discardcorrupt", "-probesize", "4M", "-analyzeduration", "3M"]);
            a.add(["-f", "mpegts", "-i", "pipe:0"]);
            deinterlaces = true; // only the pictures marked so
        }
        Work::Playlist { input, facts: f } => {
            facts = *f;
            deinterlaces = f.interlaced;
            a.add(&pace);
            a.add(*input);
        }
    }
    let mut inputs = 1;
    // A stretch with no sound, or no picture, gets a silent or dark one: a player set up for both stops when one is
    // missing after a join.
    if !facts.audio {
        a.add(SILENCE);
        audio = format!("{inputs}:a:0");
        inputs += 1;
    }
    let video = match facts.video {
        Some(i) => format!("0:v:{i}"),
        None => {
            dark(&mut a);
            format!("{inputs}:v:0")
        }
    };
    a.add(["-map", &video, "-map", &audio, "-map_metadata", "-1", "-map_chapters", "-1", "-sn", "-dn"]);

    if copy {
        a.add(["-c:v", "copy"]);
    } else {
        a.add(["-vf".to_owned(), filters(r, &facts, deinterlaces)]);
        a.add(["-c:v", &enc.codec]);
        a.add(&enc.args);
        if let Some(k) = r.shape.max_kbps {
            a.add(["-maxrate".to_owned(), format!("{k}k"), "-bufsize".into(), format!("{}k", u64::from(k) * 2)]);
        }
        a.add([
            "-force_key_frames".to_owned(),
            format!("expr:gte(t,n_forced*{})", r.segment),
            "-g".into(),
            ((r.segment * 60.0) as u32).to_string(),
        ]);
        // A broadcast changes its rate from one programme to the next, and may miss pictures: each keeps its own time.
        // FFmpeg would otherwise make up a steady rate for HLS.
        if matches!(r.work, Work::Transport { .. } | Work::Playlist { .. }) {
            a.add(["-fps_mode", "vfr"]);
        }
    }
    // The same sound on every run, so a join never changes it.
    let mut af = "aresample=async=1:min_hard_comp=0.01:first_pts=0".to_owned();
    if r.length.is_some() && !copy {
        af.push_str(",apad");
    }
    a.add(["-c:a", "aac", "-ac", "2", "-ar", "48000", "-b:a", "160k", "-af", &af]);
    if let Some(l) = r.length {
        a.add(["-t".to_owned(), format!("{l:.3}")]);
    }
    a.add(["-output_ts_offset".to_owned(), format!("{:.3}", r.offset)]);
    a.add(["-f".to_owned(), "hls".into(), "-hls_time".into(), format!("{}", r.segment)]);
    a.add(["-hls_segment_type", "fmp4", "-hls_fmp4_init_filename", "init.mp4", "-hls_list_size", LISTED]);
    a.add(["-hls_flags", "temp_file+independent_segments", "-hls_segment_filename"]);
    a.add([r.dir.join("seg%05d.m4s"), r.dir.join("list.m3u8")]);
    a.0
}

/// The picture's filters.
fn filters(r: &Run<'_>, facts: &Facts, deinterlaces: bool) -> String {
    let enc = &r.hw.encoder;
    let mut h = r.shape.height();
    if r.small && facts.height > TALLEST.next_multiple_of(16) {
        h = h.min(TALLEST_SMALL);
    }
    let mut vf: Vec<String> = Vec::new();
    if deinterlaces {
        // The lighter one on a small computer.
        let name = if r.small { "yadif" } else { "bwdif" };
        let which = if matches!(r.work, Work::Transport { .. }) { ":deint=interlaced" } else { "" };
        vf.push(format!("{name}=mode=send_frame{which}"));
    }
    vf.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2".into());
    match facts.range {
        Some(range) => vf.push(tone_map_to(range, h)),
        None => vf.push(format!("scale=-2:'min(ih,{h})'")),
    }
    if r.length.is_some() {
        // A file shorter than its place in the schedule holds its last picture.
        vf.push("tpad=stop_mode=clone:stop=-1".into());
    }
    vf.push("setsar=1".into());
    vf.push(format!("format={}", enc.pix_fmt));
    vf.extend(enc.upload.clone());
    vf.join(",")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use wms_media::{StreamInfo, VideoFacts};
    use wms_play::hls::{EncoderChoice, Quality};

    fn info(codec: &str, height: u32, change: impl Fn(&mut VideoFacts)) -> MediaInfo {
        let mut v = VideoFacts { width: 16, height, pixel_format: Some("yuv420p".into()), ..Default::default() };
        change(&mut v);
        let s: StreamInfo = serde_like(codec, v);
        MediaInfo { bitrate: Some(6_000_000), streams: vec![s], ..Default::default() }
    }

    fn serde_like(codec: &str, v: VideoFacts) -> StreamInfo {
        StreamInfo {
            index: 0,
            kind: StreamKind::Video,
            codec: codec.into(),
            codec_tag: String::new(),
            profile: None,
            level: Some(41),
            bitrate: None,
            language: None,
            title: None,
            default: true,
            forced: false,
            accessibility: false,
            video: Some(v),
            audio: None,
            filename: None,
        }
    }

    fn input() -> Input {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mkv");
        std::fs::write(&p, b"nothing").unwrap();
        Input::file(wms_guard::check(&p, None).unwrap())
    }

    fn line(work: Work<'_>, shape: Shape, length: Option<f64>) -> String {
        line_on(work, shape, length, false)
    }

    fn line_on(work: Work<'_>, shape: Shape, length: Option<f64>, small: bool) -> String {
        let hw = HwChoice::software(EncoderChoice::software("h264", &Quality::default(), None, false));
        let r =
            Run { work, length, offset: 12.0, burst: 12.0, dir: Path::new("/t"), hw: &hw, shape, segment: 4.0, small };
        let l: Vec<String> = command_line(&r).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        l.join(" ")
    }

    #[test]
    fn a_plain_file_from_its_start_is_copied() {
        let i = input();
        let facts = Facts::from(&info("h264", 1080, |_| {}));
        let file = |start, facts, deinterlace| Work::File { input: &i, start, facts, deinterlace };
        let any = Shape::default();
        assert!(file(0.0, facts, false).copies(any));
        assert!(!file(9.0, facts, false).copies(any), "from the middle it starts on the frame asked for");
        assert!(!file(0.0, facts, true).copies(any));
        assert!(!file(0.0, facts, false).copies(Shape { max_height: Some(720), ..any }));
        assert!(!file(0.0, facts, false).copies(Shape { max_kbps: Some(3000), ..any }));
        assert!(!file(0.0, facts, false).copies(Shape { convert: true, ..any }), "told to convert it");
        for bad in [
            info("hevc", 1080, |_| {}),
            info("h264", 1080, |v| v.interlaced = true),
            info("h264", 1080, |v| v.pixel_format = Some("yuv420p10le".into())),
            info("h264", 1080, |v| v.rotation = 90),
        ] {
            assert!(!file(0.0, Facts::from(&bad), false).copies(any), "{bad:?}");
        }
        let l = line(file(0.0, facts, false), any, Some(20.0));
        assert!(l.contains("-c:v copy") && !l.contains("-vf") && !l.contains("-ss"), "{l}");
        assert!(l.contains("-readrate 1 -readrate_initial_burst 12.0") && l.contains("-t 20.000"), "{l}");
        assert!(l.contains("-f lavfi -i anullsrc") && l.contains("-map 0:v:0 -map 1:a:0"), "no sound of its own: {l}");
    }

    #[test]
    fn a_stretch_is_converted_and_holds_its_last_picture() {
        let i = input();
        let facts = Facts::from(&info("hevc", 2160, |v| v.color_transfer = Some("smpte2084".into())));
        let l = line(Work::File { input: &i, start: 30.5, facts, deinterlace: false }, Shape::default(), Some(8.0));
        assert!(l.contains("-ss 30.500 ") && l.contains("tpad=stop_mode=clone:stop=-1") && l.contains(",apad"), "{l}");
        assert!(l.contains("zscale") && l.contains("-c:v libx264") && l.contains("-output_ts_offset 12.000"), "{l}");
        assert!(l.contains("-hls_segment_type fmp4") && l.ends_with("list.m3u8"), "{l}");
        let l = line(Work::Nothing, Shape { max_height: Some(480), max_kbps: Some(900), convert: false }, Some(8.0));
        assert!(l.contains("color=c=0x101012") && l.contains("min(ih,480)") && l.contains("-maxrate 900k"), "{l}");
    }

    #[test]
    fn a_tuner_is_copied_only_when_every_player_shows_it() {
        let p = |progressive, height| Some(H264Picture { progressive, plain: true, height, level: 40 });
        let copies = |picture, shape| Work::Transport { picture, facts: Facts::default() }.copies(shape);
        assert!(copies(p(true, 1088), Shape::default()) && copies(p(true, 720), Shape::default()));
        assert!(!copies(p(false, 1088), Shape::default()) && !copies(None, Shape::default()));
        assert!(!copies(p(true, 1088), Shape { max_height: Some(720), ..Shape::default() }));
        assert!(!copies(p(true, 1088), Shape { convert: true, ..Shape::default() }), "told to convert it");
        let l = line(Work::Transport { picture: None, facts: Facts::default() }, Shape::default(), None);
        assert!(l.contains("-f mpegts -i pipe:0") && l.contains("bwdif=mode=send_frame:deint=interlaced"), "{l}");
        assert!(
            !l.contains("-nostdin") && !l.contains("-readrate") && !l.contains("tpad") && !l.contains("-t "),
            "{l}"
        );
        assert!(l.contains("-fps_mode vfr"), "a broadcast's rate changes: {l}");
        assert!(!l.contains("zscale"), "{l}");
        assert!(l.contains("-c:a aac -ac 2 -ar 48000 -b:a 160k"), "{l}");
        let hdr = Facts::of_head(&info("hevc", 2160, |v| v.color_transfer = Some("arib-std-b67".into())));
        let l = line(Work::Transport { picture: None, facts: hdr }, Shape::default(), None);
        assert!(l.contains("zscale=w=-2:h='min(ih,1080)'") && l.contains("arib-std-b67"), "{l}");
        assert!(!l.contains("anullsrc"), "its sound may come later: {l}");
    }

    #[test]
    fn a_small_computer_makes_a_4k_channel_720_lines() {
        let i = input();
        let tall = |height, shape| {
            let facts = Facts::from(&info("hevc", height, |_| {}));
            let work = Work::File { input: &i, start: 0.0, facts, deinterlace: false };
            line_on(work, shape, Some(8.0), true)
        };
        assert!(tall(2160, Shape::default()).contains("min(ih,720)"));
        assert!(tall(1080, Shape::default()).contains("min(ih,1080)"));
        assert!(tall(2160, Shape { max_height: Some(480), ..Shape::default() }).contains("min(ih,480)"));
    }
}
