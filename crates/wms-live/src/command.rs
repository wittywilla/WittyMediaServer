// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg's command line for one run of a live stream: a pure function, tested without FFmpeg.

use crate::{source::Over, tracks::Picks};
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
/// How long a squeezed picture takes to shrink, seconds.
const SHRINKS: f64 = 1.5;
/// How much of the frame's width and height a squeezed picture gives up.
const GIVES_UP: f64 = 0.4;
/// Where it comes to stand from the left, of the frame's width.
const FROM_LEFT: f64 = 0.035;
/// The frame of a squeezed picture nothing is known of, lines.
const USUAL: u32 = 720;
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
    /// Sound alone: no picture is read, made or sent.
    pub sound: bool,
}

impl Shape {
    fn height(self) -> u32 {
        self.max_height.unwrap_or(TALLEST).clamp(144, TALLEST)
    }
}

/// What says what comes next: the picture shrinks to the left, over a card that says it; or, as a strip, a small card
/// lies over the picture, which stays.
#[derive(Debug, Clone, Copy)]
pub struct Shrink<'a> {
    /// The card, a picture of 16:9 drawn beforehand. The picture ends up over its left 63.5%, in the middle of its
    /// height, so the card's words belong right of that.
    pub card: &'a Path,
    /// How long ago the picture began to shrink, seconds: a run that goes on with a piece doesn't begin again.
    pub since: f64,
    /// The card is laid over the picture instead.
    pub strip: bool,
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
        /// The picture's shape, whatever its header says.
        aspect: Option<(u32, u32)>,
        /// The picture makes room for a card.
        squeeze: Option<Shrink<'a>>,
        /// What is drawn and mixed over it.
        over: &'a Over,
        /// How many seconds into the piece this run starts.
        into: f64,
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

impl Work<'_> {
    /// The source's lines (0 when nothing told them) and whether it is HDR: how much converting it takes.
    pub(crate) fn size(&self) -> (u32, bool) {
        let facts = match self {
            Work::File { facts, .. } | Work::Transport { facts, .. } | Work::Playlist { facts, .. } => facts,
            Work::Still(_) | Work::Nothing => return (0, false),
        };
        let lines = match self {
            Work::Transport { picture: Some(p), .. } => p.height,
            _ => facts.height,
        };
        (lines, facts.range.is_some())
    }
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
    width: u32,
    height: u32,
    /// Every player shows it as it is.
    plain: bool,
    /// Its bitrate, kbit/s, when the probe could tell.
    kbps: Option<i64>,
}

impl Default for Facts {
    /// An input nothing is known of: it is taken to have a picture and sound.
    fn default() -> Facts {
        Facts {
            video: Some(0),
            audio: true,
            interlaced: false,
            range: None,
            width: 0,
            height: 0,
            plain: false,
            kbps: None,
        }
    }
}

impl Facts {
    /// The picture's index among the picture streams, when every player shows it as it is and it may be passed through
    /// unchanged.
    pub fn copyable(&self) -> Option<u32> {
        self.video.filter(|_| self.plain && self.range.is_none())
    }

    /// The picture's high dynamic range, which a conversion here maps away.
    pub fn range(&self) -> Option<HdrRange> {
        self.range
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
        Facts {
            video: u32::try_from(i).ok(),
            audio,
            interlaced: v.interlaced,
            range,
            width: v.width,
            height: v.height,
            plain,
            kbps: s.bitrate.or(info.bitrate).map(|b| b / 1000),
        }
    }
}

impl Work<'_> {
    /// Whether there is sound alone: it was asked for, or a network stream is radio. A piece of a playout without a
    /// picture has a dark one instead, as the pieces around it have theirs.
    pub fn sound_alone(&self, shape: Shape) -> bool {
        shape.sound || matches!(self, Work::Playlist { facts, .. } if facts.video.is_none())
    }

    /// Whether it has no sound of its own.
    fn silent(&self) -> bool {
        match self {
            Work::File { facts, .. } | Work::Playlist { facts, .. } => !facts.audio,
            Work::Still(_) | Work::Nothing => true,
            Work::Transport { .. } => false,
        }
    }

    /// Whether the picture goes to the player as it is. A stretch of a file is copied only from the file's start: a
    /// copy can begin at a keyframe alone, which may be seconds before the place asked for.
    pub fn copies(&self, shape: Shape) -> bool {
        if shape.convert {
            return false;
        }
        // A limit is kept by copying only what is known to be under it.
        let under = |kbps: Option<i64>| shape.max_kbps.is_none_or(|most| kbps.is_some_and(|k| k <= i64::from(most)));
        match self {
            Work::File { start, facts, deinterlace, aspect, squeeze, over, .. } => {
                facts.plain
                    && !over.subtitle
                    && over.second.picture.is_none()
                    && !deinterlace
                    && aspect.is_none()
                    && squeeze.is_none()
                    && *start <= 0.0
                    && facts.height <= shape.height()
                    && under(facts.kbps)
            }
            Work::Playlist { facts, .. } => facts.plain && facts.height <= shape.height() && under(facts.kbps),
            // The coded picture of 1080 lines has 1088.
            Work::Transport { picture: Some(p), .. } => {
                shape.max_kbps.is_none()
                    && p.progressive
                    && p.plain
                    && p.level <= 51
                    && p.height <= shape.height().next_multiple_of(16)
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
    /// The tracks made beside it, when the stream offers a choice.
    pub(crate) extra: Option<&'a Picks>,
}

#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn add<S: AsRef<OsStr>>(&mut self, items: impl IntoIterator<Item = S>) {
        self.0.extend(items.into_iter().map(|i| i.as_ref().to_owned()));
    }
}

/// A path with `/` between its folders. FFmpeg puts a stream's init segment beside its playlist, and finds that folder
/// by the last `/` alone: with Windows' own `\\` it wrote it into the folder the server runs in.
fn slashed(path: std::path::PathBuf) -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(p) = path.to_str().filter(|p| !p.starts_with(r"\\")) {
        return p.replace('\\', "/").into();
    }
    path
}

/// FFmpeg's arguments for a run.
pub fn command_line(r: &Run<'_>) -> Vec<OsString> {
    let mut a = Args::default();
    let live = matches!(r.work, Work::Transport { .. } | Work::Playlist { .. });
    let sound = r.work.sound_alone(r.shape);
    let copy = !sound && r.work.copies(r.shape);
    // A tuner gives a second in a second, so shorter ones would only leave a player with nothing after the first.
    let quick = !sound && !copy && !matches!(r.work, Work::Transport { .. });
    let enc = &r.hw.encoder;
    a.add(["-hide_banner", "-loglevel", "error", "-y", "-max_error_rate", "1"]);
    if !matches!(r.work, Work::Transport { .. }) {
        a.add(["-nostdin"]);
    }
    if !copy && !sound {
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
        // Silence is all there is to hear, so nothing else is read.
        w if sound && w.silent() => {
            a.add(&pace);
            a.add(SILENCE);
            audio = "0:a:0".into();
        }
        Work::File { input, start, facts: f, deinterlace, .. } => {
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
        _ if sound => String::new(),
        Some(i) => format!("0:v:{i}"),
        None => {
            dark(&mut a);
            inputs += 1;
            format!("{}:v:0", inputs - 1)
        }
    };
    let squeeze = match &r.work {
        Work::File { squeeze, .. } if !sound => *squeeze,
        _ => None,
    };
    // A second sound and picture have inputs of their own, after all the others.
    let (mut subtitle, mut sound_over, mut picture_over, mut from) = (false, None, None, 0.0);
    if let Work::File { over, into, .. } = &r.work {
        from = *into;
        sound_over = over.second.sound.as_ref().filter(|_| !(sound && r.work.silent()));
        picture_over = over.second.picture.as_ref().filter(|_| !sound);
        subtitle = over.subtitle && !sound;
    }
    let sound_at = inputs;
    if let Some(s) = sound_over {
        a.add(s.timed.args(from));
        inputs += 1;
    }
    let picture_at = inputs;
    if let Some(p) = picture_over {
        a.add(p.timed.args(from));
        inputs += 1;
    }
    let drawn = subtitle || picture_over.is_some();
    let video = match squeeze {
        Some(s) => {
            // One picture, which stays for as long as it is needed.
            a.add(wms_media::file_input(s.card));
            let graph = if s.strip {
                stripped(r, &facts, deinterlaces, &video, inputs)
            } else {
                squeezed(r, &facts, deinterlaces, &video, inputs, s.since)
            };
            a.add(["-filter_complex".to_owned(), graph]);
            "[squeezed]".to_owned()
        }
        None => video,
    };
    if drawn {
        // Drawn on the picture as it comes in, so that the filters that bring it to size take it along.
        let mut graph = format!("[{video}]null");
        if subtitle {
            graph = format!("[{video}][0:s:0]overlay=eof_action=pass");
        }
        if let Some(p) = picture_over {
            graph = format!("{graph}[v1];{}", p.graph("v1", picture_at as usize, from));
        }
        let graph = format!("{graph},{}[drawn]", filters(r, &facts, deinterlaces));
        a.add(["-filter_complex", &graph]);
    }
    if sound {
        a.add(["-vn"]);
    } else {
        a.add(["-map", if drawn { "[drawn]" } else { &video }]);
    }
    // Where there is a choice of sound the picture is made alone: a player can't take one out of a muxed segment.
    let apart = !sound && sound_over.is_none() && r.extra.is_some_and(|e| !e.audio.is_empty());
    if sound_over.is_none() && !apart {
        a.add(["-map", &audio]);
    }
    a.add(["-map_metadata", "-1", "-map_chapters", "-1", "-sn", "-dn"]);

    if copy {
        a.add(["-c:v", "copy"]);
    } else if !sound {
        if squeeze.is_none() && !drawn {
            a.add(["-vf".to_owned(), filters(r, &facts, deinterlaces)]);
        }
        a.add(["-c:v", &enc.codec]);
        a.add(&enc.args);
        if let Some(k) = r.shape.max_kbps {
            a.add(["-maxrate".to_owned(), format!("{k}k"), "-bufsize".into(), format!("{}k", u64::from(k) * 2)]);
        }
        a.add([
            "-force_key_frames".to_owned(),
            // A second each at first, so that there is something to show at once, then as long as the others.
            if quick {
                let s = r.segment;
                format!("expr:gte(t,if(lt(n_forced,{s}),n_forced,(n_forced-{s}+1)*{s}))")
            } else {
                format!("expr:gte(t,n_forced*{})", r.segment)
            },
            "-g".into(),
            ((r.segment * 60.0) as u32).to_string(),
        ]);
        // A broadcast changes its rate from one programme to the next, and may miss pictures: each keeps its own time.
        // FFmpeg would otherwise make up a steady rate for HLS.
        // They are counted finely, or a rate that doesn't fit the first one's would land between its steps.
        if live {
            a.add(["-fps_mode", "vfr", "-enc_time_base:v", "1:90000"]);
        }
    }
    // The same sound on every run, so a join never changes it. A broadcast's keeps its own times: when its channels
    // change (5.1 in the film, stereo in the break) FFmpeg builds the filter again, and first_pts would start the
    // sound's clock over, behind the picture's.
    let mut af = "aresample=async=1:min_hard_comp=0.01".to_owned();
    if !live {
        af.push_str(":first_pts=0");
    }
    if r.length.is_some() && !copy {
        af.push_str(",apad");
    }
    const SOUND: [&str; 8] = ["-c:a", "aac", "-ac", "2", "-ar", "48000", "-b:a", "160k"];
    if !apart {
        a.add(SOUND);
    }
    match sound_over {
        Some(s) => {
            let graph = s.graph(audio.trim_end_matches('?'), sound_at as usize, from, &af);
            a.add(["-filter_complex", &graph, "-map", "[aout]"]);
        }
        None if !apart => a.add(["-af", &af]),
        None => {}
    }
    if let Some(l) = r.length {
        a.add(["-t".to_owned(), format!("{l:.3}")]);
    }
    let offset = ["-output_ts_offset".to_owned(), format!("{:.3}", r.offset)];
    // One ends at every keyframe that far on, and those are where they were asked for.
    let least = if quick { 1.0 } else { r.segment };
    let hls = |a: &mut Args, dir: &Path, long: f64| {
        a.add(["-f".to_owned(), "hls".into(), "-hls_time".into(), format!("{long}")]);
        a.add(["-hls_segment_type", "fmp4", "-hls_fmp4_init_filename", "init.mp4", "-hls_list_size", LISTED]);
        // The stream's own clock is written into the segments themselves. FFmpeg would otherwise start every run at 0
        // and put where it is into an edit list of the init segment, which a browser adds to what its player has
        // placed: the picture lands far past the playhead, and the channel stands still.
        a.add(["-hls_segment_options", "movflags=+frag_discont"]);
        a.add(["-hls_flags", "temp_file+independent_segments", "-hls_segment_filename"]);
        a.add([slashed(dir.join("seg%05d.m4s")), slashed(dir.join("list.m3u8"))]);
    };
    a.add(&offset);
    hls(&mut a, r.dir, least);
    // The tracks to choose from, each an output of its own of the same run.
    if let Some(extra) = r.extra {
        for (n, pick) in extra.audio.iter().enumerate() {
            // A source without it gives what it plays anyway, so the track never stops.
            let of = match pick {
                Some(at) if facts.audio => format!("0:a:{at}"),
                _ => audio.trim_end_matches('?').to_owned(),
            };
            a.add(["-map", &of, "-map_metadata", "-1", "-map_chapters", "-1", "-vn", "-sn", "-dn"]);
            a.add(SOUND);
            a.add(["-af", &af]);
            if let Some(l) = r.length {
                a.add(["-t".to_owned(), format!("{l:.3}")]);
            }
            a.add(&offset);
            if quick {
                // Sound can be cut anywhere, so its first ones are told to be as short as the picture's.
                a.add(["-hls_init_time", "1"]);
            }
            hls(&mut a, &sound_dir(r.dir, n), r.segment);
        }
        for (n, at) in extra.subtitles.iter().enumerate() {
            a.add(["-map".to_owned(), format!("0:s:{at}"), "-vn".into(), "-an".into(), "-dn".into()]);
            a.add(["-c:s", "webvtt"]);
            if let Some(l) = r.length {
                a.add(["-t".to_owned(), format!("{l:.3}")]);
            }
            a.add(&offset);
            a.add(["-flush_packets", "1", "-f", "webvtt"]);
            a.add([r.dir.join(format!("s{n}.vtt"))]);
        }
    }
    a.0
}

/// The folder of one run of a sound track that is offered beside the picture's run folder.
pub(crate) fn sound_dir(run: &Path, n: usize) -> std::path::PathBuf {
    run.with_file_name(format!("a{n}")).join(run.file_name().unwrap_or_default())
}

/// The filters every picture starts with: whole pictures, of square pixels.
fn whole(r: &Run<'_>, deinterlaces: bool) -> Vec<String> {
    let mut vf: Vec<String> = Vec::new();
    if deinterlaces {
        // The lighter one on a small computer.
        let name = if r.small { "yadif" } else { "bwdif" };
        let which = if matches!(r.work, Work::Transport { .. }) { ":deint=interlaced" } else { "" };
        vf.push(format!("{name}=mode=send_frame{which}"));
    }
    if let Work::File { aspect: Some((w, h)), .. } = r.work {
        vf.push(format!("setdar={w}/{h}"));
    }
    vf.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2".into());
    vf
}

/// The frame of a squeezed picture: 16:9 whatever the picture is, as the card is, and never larger than the picture
/// needs. A small computer lays one picture over another in time at 720 lines, not at 1080.
fn squeezed_frame(r: &Run<'_>, facts: &Facts) -> (u32, u32) {
    let most = if r.small { r.shape.height().min(TALLEST_SMALL) } else { r.shape.height() };
    let needs = match facts.height.max(facts.width.saturating_mul(9) / 16) {
        0 => USUAL,
        n => n.max(144),
    };
    let h = needs.min(most) / 2 * 2;
    (((h * 16).div_ceil(9)).next_multiple_of(2), h)
}

/// The film at the size of a card: the frame both graphs below are made in.
fn framed(r: &Run<'_>, facts: &Facts, deinterlaces: bool, w: u32, h: u32) -> String {
    let mut film = whole(r, deinterlaces);
    if let Some(range) = facts.range {
        film.push(tone_map_to(range, h));
    }
    film.push(format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2"));
    film.push(format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"));
    film.push("tpad=stop_mode=clone:stop=-1,setsar=1,format=yuv420p".into());
    film.join(",")
}

/// The filter graph of a picture with a strip over it.
fn stripped(r: &Run<'_>, facts: &Facts, deinterlaces: bool, video: &str, card: u32) -> String {
    let enc = &r.hw.encoder;
    let (w, h) = squeezed_frame(r, facts);
    let film = framed(r, facts, deinterlaces, w, h);
    let mut last = vec!["overlay=0:0".to_owned(), format!("format={}", enc.pix_fmt)];
    last.extend(enc.upload.clone());
    format!(
        "[{video}]{film}[film];[{card}:v:0]scale={w}:{h},setsar=1,format=rgba[card];[film][card]{}[squeezed]",
        last.join(",")
    )
}

/// The filter graph of a squeezed picture. The card is laid under every picture of the film, so the film's own rate
/// is kept, and the film goes over it, smaller from one picture to the next. All sizes are even, as H.264 asks.
fn squeezed(r: &Run<'_>, facts: &Facts, deinterlaces: bool, video: &str, card: u32, since: f64) -> String {
    let enc = &r.hw.encoder;
    let (w, h) = squeezed_frame(r, facts);
    let film = framed(r, facts, deinterlaces, w, h);
    // Slow at both ends of the way, so it neither jumps off nor stops dead.
    let way = format!("clip((if(isnan(t),0,t)+{:.3})/{SHRINKS},0,1)", since.max(0.0));
    let size = |full: u32| format!("'trunc({full}*(1-{GIVES_UP}*pow({way},2)*(3-2*{way}))/2)*2'");
    let how = if r.small { "bilinear" } else { "bicubic" };
    // By its size, not by the clock: where it stands always fits how large it is.
    let left = format!("{:.4}", FROM_LEFT / GIVES_UP);
    let mut last = vec![format!("overlay=x='(W-w)*{left}':y='(H-h)/2'"), format!("format={}", enc.pix_fmt)];
    last.extend(enc.upload.clone());
    format!(
        "[{video}]{film},split[under][over];\
         [{card}:v:0]scale={w}:{h},setsar=1,format=yuv420p[card];\
         [under][card]overlay[ground];\
         [over]scale=w={}:h={}:eval=frame:flags={how}[film];\
         [ground][film]{}[squeezed]",
        size(w),
        size(h),
        last.join(",")
    )
}

/// The picture's filters.
fn filters(r: &Run<'_>, facts: &Facts, deinterlaces: bool) -> String {
    let enc = &r.hw.encoder;
    let mut h = r.shape.height();
    if r.small && facts.height > TALLEST.next_multiple_of(16) {
        h = h.min(TALLEST_SMALL);
    }
    let mut vf = whole(r, deinterlaces);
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
            hearing_impaired: false,
            commentary: false,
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
        let r = Run {
            work,
            length,
            offset: 12.0,
            burst: 12.0,
            dir: Path::new("/t"),
            hw: &hw,
            shape,
            segment: 4.0,
            small,
            extra: None,
        };
        let l: Vec<String> = command_line(&r).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        l.join(" ")
    }

    #[test]
    fn a_subtitle_and_second_streams_are_laid_over_a_stretch() {
        use wms_play::hls::{Second, SecondPicture, SecondSound, Timed};
        let i = input();
        let timed = || Timed { input: input(), skip: 0.0, at: 5.0 };
        let sound = SecondSound { timed: timed(), gain: -3.0 };
        let moves = vec![wms_play::hls::Move { at: 9.0, x: 0.1, y: 0.2, width: 0.5 }];
        let picture = SecondPicture { timed: timed(), x: 0.5, y: 0.5, width: 0.25, moves, see_through: 51 };
        let second = Second { sound: Some(sound), picture: Some(picture) };
        let over = Over { subtitle: true, second, ..Over::default() };
        let facts = Facts::from(&info("h264", 1080, |_| {}));
        let work = Work::File {
            input: &i,
            start: 0.0,
            facts,
            deinterlace: false,
            aspect: None,
            squeeze: None,
            over: &over,
            into: 2.0,
        };
        assert!(!work.copies(Shape { max_height: None, sound: false, convert: false, max_kbps: None }));
        let l = line(work, Shape { max_height: None, sound: false, convert: false, max_kbps: None }, Some(4.0));
        assert!(l.contains("[0:v:0][0:s:0]overlay=eof_action=pass") && l.contains("-map [drawn]"), "{l}");
        assert!(l.contains("adelay=3000:all=1") && l.contains("-map [aout]") && !l.contains("-af "), "{l}");
        assert!(l.contains("overlay=x='W*(if(gte(t,7.000),0.1000,0.5000))'") && l.contains("aa=0.800"), "{l}");
    }

    #[test]
    fn a_plain_file_from_its_start_is_copied() {
        let i = input();
        let facts = Facts::from(&info("h264", 1080, |_| {}));
        let file = |start, facts, deinterlace| Work::File {
            input: &i,
            start,
            facts,
            deinterlace,
            aspect: None,
            over: Box::leak(Box::default()),
            into: 0.0,
            squeeze: None,
        };
        let any = Shape::default();
        assert!(file(0.0, facts, false).copies(any));
        assert!(!file(9.0, facts, false).copies(any), "from the middle it starts on the frame asked for");
        assert!(!file(0.0, facts, true).copies(any));
        assert!(!file(0.0, facts, false).copies(Shape { max_height: Some(720), ..any }));
        assert!(!file(0.0, facts, false).copies(Shape { max_kbps: Some(3000), ..any }));
        assert!(file(0.0, facts, false).copies(Shape { max_kbps: Some(8000), ..any }), "it is under the limit");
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
        let work = Work::File {
            input: &i,
            start: 30.5,
            facts,
            deinterlace: false,
            aspect: None,
            squeeze: None,
            over: Box::leak(Box::default()),
            into: 0.0,
        };
        let l = line(work, Shape::default(), Some(8.0));
        assert!(l.contains("-ss 30.500 ") && l.contains("tpad=stop_mode=clone:stop=-1") && l.contains(",apad"), "{l}");
        assert!(l.contains("zscale") && l.contains("-c:v libx264") && l.contains("-output_ts_offset 12.000"), "{l}");
        assert!(l.contains(":first_pts=0,apad") && !l.contains("vfr"), "{l}");
        assert!(l.contains("-hls_segment_type fmp4") && l.ends_with("list.m3u8"), "{l}");
        let l =
            line(Work::Nothing, Shape { max_height: Some(480), max_kbps: Some(900), ..Shape::default() }, Some(8.0));
        assert!(l.contains("color=c=0x101012") && l.contains("min(ih,480)") && l.contains("-maxrate 900k"), "{l}");
    }

    #[test]
    fn sound_alone_reads_and_makes_no_picture() {
        let i = input();
        let alone = Shape { sound: true, ..Shape::default() };
        let mut both = info("h264", 1080, |_| {});
        both.streams.push(StreamInfo { kind: StreamKind::Audio, video: None, ..both.streams[0].clone() });
        let file = |facts| Work::File {
            input: &i,
            start: 3.0,
            facts,
            deinterlace: true,
            aspect: None,
            squeeze: None,
            over: Box::leak(Box::default()),
            into: 0.0,
        };
        let bare = |l: &str| {
            assert!(l.contains(" -vn -map 0:a:0") && l.contains("-c:a aac"), "{l}");
            for not in ["-c:v", "-vf", "0:v", "color=", "-force_key_frames", "filter_complex"] {
                assert!(!l.contains(not), "{not}: {l}");
            }
        };
        let l = line(file(Facts::from(&both)), alone, Some(8.0));
        bare(&l);
        assert!(l.contains("-ss 3.000") && l.contains(",apad") && l.contains("-t 8.000"), "{l}");
        // A piece with nothing to hear is silence, at the clock's pace.
        for work in [file(Facts::from(&info("h264", 1080, |_| {}))), Work::Still(Path::new("/s.jpg")), Work::Nothing] {
            let l = line(work, alone, Some(8.0));
            bare(&l);
            assert!(l.contains("-readrate_initial_burst 12.0 -f lavfi -i anullsrc") && !l.contains("s.jpg"), "{l}");
            assert_eq!(l.matches(" -i ").count(), 1, "{l}");
        }
        let mut squeezed = credits(&i, Facts::from(&both), 0.0);
        bare(&line(squeezed.clone(), alone, Some(8.0)));
        squeezed = Work::Transport { picture: None, facts: Facts::default() };
        bare(&line(squeezed, alone, None));
        // Radio from the network has no dark picture made for it; a piece of a channel has.
        let radio = MediaInfo { streams: vec![both.streams[1].clone()], ..MediaInfo::default() };
        let opens = ["-i".to_owned(), "http://127.0.0.1:1/x.m3u8".to_owned()];
        let net = Work::Playlist { input: &opens, facts: Facts::from(&radio) };
        assert!(net.sound_alone(Shape::default()));
        bare(&line(net, Shape::default(), None));
        let song = file(Facts::from(&radio));
        assert!(!song.sound_alone(Shape::default()) && line(song, Shape::default(), Some(8.0)).contains("color="));
    }

    fn credits(input: &Input, facts: Facts, since: f64) -> Work<'_> {
        let squeeze = Some(Shrink { card: Path::new("/t/card.png"), since, strip: false });
        Work::File {
            input,
            start: since,
            facts,
            deinterlace: false,
            aspect: None,
            squeeze,
            over: Box::leak(Box::default()),
            into: 0.0,
        }
    }

    #[test]
    fn a_strip_lies_over_a_picture_that_does_not_shrink() {
        let i = input();
        let facts = Facts::from(&info("h264", 1080, |v| v.width = 1920));
        let mut work = credits(&i, facts, 0.0);
        if let Work::File { squeeze, .. } = &mut work {
            *squeeze = Some(Shrink { card: Path::new("/t/strip.png"), since: 0.0, strip: true });
        }
        let l = line(work, Shape::default(), Some(20.0));
        assert!(l.contains("strip.png -filter_complex") && l.contains("[film][card]overlay=0:0,"), "{l}");
        assert!(!l.contains("eval=frame"), "{l}");
    }

    #[test]
    fn squeezed_credits_are_converted_over_their_card_with_their_sound() {
        let i = input();
        let mut heard = info("h264", 1080, |v| v.width = 1920);
        heard.streams.push(StreamInfo { kind: StreamKind::Audio, video: None, ..heard.streams[0].clone() });
        let facts = Facts::from(&heard);
        assert!(!credits(&i, facts, 0.0).copies(Shape::default()), "a picture that could be copied");
        let l = line(credits(&i, facts, 0.0), Shape::default(), Some(30.0));
        assert!(l.contains("card.png -filter_complex [0:v:0]") && l.contains(";[1:v:0]scale=1920:1080,"), "{l}");
        assert!(l.contains("-map [squeezed] -map 0:a:0? ") && !l.contains("-vf") && l.contains("-c:v libx264"), "{l}");
        assert!(l.contains("scale=w='trunc(1920*(1-0.4*pow(clip((if(isnan(t),0,t)+0.000)/1.5,0,1),2)"), "{l}");
        assert!(l.contains("overlay=x='(W-w)*0.0875':y='(H-h)/2',format=yuv420p[squeezed]"), "{l}");
        assert!(l.contains("tpad=stop_mode=clone:stop=-1") && l.contains("-t 30.000"), "{l}");
        // Going on in the middle of a piece, the picture is small already.
        assert!(line(credits(&i, facts, 12.0), Shape::default(), Some(18.0)).contains("t)+12.000)/1.5"));
        // Without sound, the card is one input further.
        let silent = Facts::from(&info("h264", 1080, |_| {}));
        let l = line(credits(&i, silent, 0.0), Shape::default(), Some(30.0));
        assert!(l.contains("[2:v:0]scale=") && l.contains("-map [squeezed] -map 1:a:0 "), "{l}");
        // Without a picture either: the dark one is what shrinks.
        let nothing = Facts::from(&MediaInfo::default());
        let l = line(credits(&i, nothing, 0.0), Shape::default(), Some(30.0));
        assert!(l.contains("[2:v:0]scale=trunc") && l.contains(";[3:v:0]scale="), "{l}");
    }

    #[test]
    fn a_squeezed_frame_is_even_and_wide_at_every_height() {
        let i = input();
        let of = |width, height, most, small| {
            let facts = Facts::from(&info("hevc", height, |v| v.width = width));
            let shape = Shape { max_height: most, ..Shape::default() };
            let l = line_on(credits(&i, facts, 0.0), shape, Some(30.0), small);
            let (_, size) = l.split_once(";[2:v:0]scale=").unwrap();
            size.split(',').next().unwrap().to_owned()
        };
        assert_eq!(of(1920, 1080, None, false), "1920:1080");
        assert_eq!(of(1920, 800, None, false), "1920:1080", "a wide film keeps its width");
        assert_eq!(of(3840, 2160, None, false), "1920:1080");
        assert_eq!(of(1920, 1080, None, true), "1280:720", "a small computer");
        assert_eq!(of(720, 576, None, false), "1024:576", "never larger than it needs");
        assert_eq!(of(1920, 1080, Some(480), false), "854:480");
        assert_eq!(of(0, 0, None, false), "1280:720", "nothing is known of it");
        assert_eq!(of(u32::MAX, u32::MAX, None, false), "1920:1080");
        for most in 144..=1080 {
            let size = of(1920, 1080, Some(most), false);
            let (w, h) = size.split_once(':').unwrap();
            let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
            assert!(w % 2 == 0 && h % 2 == 0 && h <= most && (w * 9).abs_diff(h * 16) <= 18, "{size}");
        }
        let facts = Facts::from(&info("hevc", 2160, |v| {
            v.width = 3840;
            v.color_transfer = Some("smpte2084".into());
        }));
        let l = line(credits(&i, facts, 0.0), Shape::default(), Some(30.0));
        assert!(l.contains("zscale=w=-2:h='min(ih,1080)'") && l.contains("tonemap=hable"), "{l}");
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
        assert!(l.contains("-fps_mode vfr -enc_time_base:v 1:90000"), "a broadcast's rate changes: {l}");
        assert!(!l.contains("first_pts"), "and so do its channels: {l}");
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
            let work = Work::File {
                input: &i,
                start: 0.0,
                facts,
                deinterlace: false,
                aspect: None,
                squeeze: None,
                over: Box::leak(Box::default()),
                into: 0.0,
            };
            line_on(work, shape, Some(8.0), true)
        };
        assert!(tall(2160, Shape::default()).contains("min(ih,720)"));
        assert!(tall(1080, Shape::default()).contains("min(ih,1080)"));
        assert!(tall(2160, Shape { max_height: Some(480), ..Shape::default() }).contains("min(ih,480)"));
    }
}
