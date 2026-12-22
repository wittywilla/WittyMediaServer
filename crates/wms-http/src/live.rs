// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How a live stream is converted: the command line, and the rules that decide it. Kept apart from the running of it so
//! each rule can be tested on its own (the rows LIB2-084 to LIB2-091 of the parity list).

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use wms_media::MediaInfo;

use crate::host_media::Backoff;

/// What the host does when a module starts a live stream: the extension point of a module that makes live television
/// or radio. Every value that decides how the stream is made or kept is here, and the defaults are the ones of the Go
/// server. A module changes any of them by giving its own `LiveOptions`; the host has no other policy for live streams.
#[derive(Debug, Clone)]
pub struct LiveOptions {
    /// How a stream of a module that was cut is opened again.
    pub retry: Backoff,
    /// How many times in a row a stream may fail before the session ends (LIB2-088).
    pub max_retries: u32,
    /// The wait before the next try is this long times the number of failures in a row.
    pub retry_step: Duration,
    /// A run that lasted this long did not fail, however it ended.
    pub ran_well: Duration,
    /// The length of each piece, seconds.
    pub segment_sec: u32,
    /// How far back a player can go, seconds.
    pub window_sec: u32,
    /// The whole programme stays, so a viewer can start it over.
    pub start_over: bool,
    /// The tallest picture, lines. It can be changed on a running stream.
    pub max_height: Option<u32>,
    /// A picture shown, at the stream's frame rate, while the source is away.
    pub slate: Option<PathBuf>,
    /// How many seconds of a file the first run reads at once, ahead of real time (LIB2-084).
    pub start_burst_sec: u32,
    /// The same when the picture is copied, not converted.
    pub copy_burst_sec: u32,
    /// How far ahead of real time the stream starts out, which a feed may keep to.
    pub head_start_sec: u32,
    /// A player is told to start this many pieces from the end (LIB2-085).
    pub hold_back_pieces: u32,
    /// The stream ends when nothing has asked for it for this long (LIB2-085).
    pub idle_stop: Duration,
    /// The settings of a server with little processing power; none on a larger one (LIB2-086).
    pub small_machine: Option<SmallMachine>,
    /// The preset of the picture's encoder on a machine that isn't small.
    pub preset: String,
    /// The sound of the stream (LIB2-090).
    pub audio: Audio,
    /// What is done about a high dynamic range picture (LIB2-087).
    pub tone_map: ToneMapPolicy,
}

impl Default for LiveOptions {
    fn default() -> Self {
        LiveOptions {
            retry: Backoff::default(),
            max_retries: 5,
            retry_step: Duration::from_secs(1),
            ran_well: Duration::from_secs(2),
            segment_sec: 4,
            window_sec: 24,
            start_over: false,
            max_height: None,
            slate: None,
            start_burst_sec: 12,
            copy_burst_sec: 24,
            head_start_sec: 12,
            hold_back_pieces: 3,
            idle_stop: Duration::from_secs(45),
            small_machine: None,
            preset: "veryfast".into(),
            audio: Audio::default(),
            tone_map: ToneMapPolicy::Auto,
        }
    }
}

/// What a small machine makes: short pieces so tuning in is quick, the fastest preset, and a lower picture.
#[derive(Debug, Clone)]
pub struct SmallMachine {
    /// The length of a piece.
    pub segment_sec: u32,
    /// The preset of the encoder.
    pub preset: String,
    /// The tallest picture.
    pub max_height: u32,
}

impl Default for SmallMachine {
    fn default() -> Self {
        SmallMachine { segment_sec: 2, preset: "ultrafast".into(), max_height: 720 }
    }
}

/// The sound of a stream, the same throughout so that it stays playable across programmes.
#[derive(Debug, Clone)]
pub struct Audio {
    /// FFmpeg's name of the encoder.
    pub codec: String,
    /// The rate, as FFmpeg writes it.
    pub bitrate: String,
    /// The number of channels.
    pub channels: u32,
    /// Samples a second.
    pub sample_rate: u32,
}

impl Default for Audio {
    fn default() -> Self {
        Audio { codec: "aac".into(), bitrate: "160k".into(), channels: 2, sample_rate: 48000 }
    }
}

/// What is done about a high dynamic range picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToneMapPolicy {
    /// The processor maps it on a machine that is not small, and a small one leaves it as it is.
    Auto,
    /// Always map it.
    Map,
    /// Always leave it as it is.
    Leave,
}

/// What a run of FFmpeg is made from: the options, and what is known of the stream.
#[derive(Debug, Clone)]
pub struct LiveSpec {
    /// The options the stream was started with.
    pub options: LiveOptions,
    /// The tallest picture now.
    pub max_height: Option<u32>,
    /// Whether there is a picture.
    pub has_video: bool,
    /// Whether there is sound. Where there is none, silence is made, so that every run has both.
    pub has_sound: bool,
    /// The picture is high dynamic range.
    pub hdr: bool,
    /// Each picture is two halves of different instants.
    pub interlaced: bool,
    /// The stream comes on its own clock (a tuner), not from files read as fast as needed.
    pub feed: bool,
}

impl LiveSpec {
    /// Files whose streams are not known yet: a picture and sound.
    pub fn new(options: LiveOptions) -> LiveSpec {
        LiveSpec {
            max_height: options.max_height,
            options,
            has_video: true,
            has_sound: true,
            hdr: false,
            interlaced: false,
            feed: false,
        }
    }

    /// Takes in what a probe shows of the source. One that couldn't be probed is taken to have a picture and sound.
    pub fn look(&mut self, info: Option<&MediaInfo>) {
        let picture = info.and_then(|i| i.video()?.video.as_ref());
        self.has_video = info.is_none_or(|i| i.video().is_some());
        self.has_sound = info.is_none_or(|i| i.audio().next().is_some());
        self.hdr = picture.is_some_and(|p| !p.hdr.is_empty());
        self.interlaced = picture.is_some_and(|p| p.interlaced);
    }

    fn small(&self) -> Option<&SmallMachine> {
        self.options.small_machine.as_ref()
    }

    /// The length of a piece the machine makes.
    pub fn segment(&self) -> u32 {
        self.small().map_or(self.options.segment_sec, |s| s.segment_sec).max(1)
    }

    /// The tallest picture the machine makes.
    pub fn height(&self) -> Option<u32> {
        match (self.max_height, self.small()) {
            (Some(h), Some(s)) => Some(h.min(s.max_height)),
            (None, Some(s)) => Some(s.max_height),
            (h, None) => h,
        }
    }

    /// How many pieces the playlist holds; 0 means all of them.
    pub fn pieces(&self) -> u32 {
        if self.options.start_over { 0 } else { self.options.window_sec.div_ceil(self.segment()).max(2) }
    }

    /// How far from the end a player is told to start, seconds.
    pub fn hold_back_sec(&self) -> u32 {
        self.options.hold_back_pieces * self.segment()
    }

    /// How a high dynamic range picture is dealt with.
    pub fn tone_map(&self) -> ToneMap {
        if !self.hdr {
            return ToneMap::None;
        }
        match self.options.tone_map {
            ToneMapPolicy::Map => ToneMap::Processor,
            ToneMapPolicy::Leave => ToneMap::Left,
            ToneMapPolicy::Auto if self.small().is_some() => ToneMap::Left,
            ToneMapPolicy::Auto => ToneMap::Processor,
        }
    }
}

/// What is done about a high dynamic range picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToneMap {
    /// It is not one.
    None,
    /// The processor maps it.
    Processor,
    /// It is left as it is, and the log says so.
    Left,
}

fn put<I: IntoIterator<Item = S>, S: Into<OsString>>(a: &mut Vec<OsString>, items: I) {
    a.extend(items.into_iter().map(Into::into));
}

/// A place FFmpeg writes to, with forward slashes (it finds the folder of the playlist by them).
fn out(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The options of the input of a stream that comes from a module (a transport stream on a pipe).
pub fn feed_input() -> Vec<OsString> {
    ["-f", "mpegts", "-probesize", "500000", "-analyzeduration", "1000000"].map(Into::into).into()
}

/// The same for a stream that is watched. A broadcaster sends the picture up to a second and a half ahead of its sound,
/// so FFmpeg looks far enough to find both, and what arrives damaged is left out.
fn watched_input() -> Vec<OsString> {
    ["-fflags", "+genpts+discardcorrupt", "-f", "mpegts", "-probesize", "5M", "-analyzeduration", "3M"]
        .map(Into::into)
        .into()
}

/// The command line of one run: `input` ends in `-i` and its place. `restart` is a run that follows another, which goes
/// on with the same playlist and marks the break. A file is read `burst_sec` ahead of real time at first, then at it.
pub fn live_args(spec: &LiveSpec, input: Vec<OsString>, dir: &Path, restart: bool, burst_sec: u32) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-nostdin", "-hide_banner", "-loglevel", "error"].map(Into::into).into();
    if spec.feed {
        put(&mut a, watched_input());
    } else {
        put(&mut a, ["-readrate", "1"]);
        if burst_sec > 0 {
            put(&mut a, ["-readrate_initial_burst".to_owned(), burst_sec.to_string()]);
        }
    }
    a.extend(input);
    if !spec.has_sound {
        put(&mut a, ["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
    }
    if spec.has_video {
        let mut filters: Vec<String> = Vec::new();
        if spec.feed || spec.interlaced {
            // A tuner's stream may change between whole and interlaced pictures at a break: only those that say they are
            // interlaced are touched.
            filters.push("bwdif=mode=send_frame:parity=auto:deint=interlaced".into());
        }
        // Square pixels, and an even size: H.264 takes no other.
        filters.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2".into());
        if spec.tone_map() == ToneMap::Processor {
            filters.push(
                "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable,zscale=t=bt709:m=bt709:r=tv"
                    .into(),
            );
        }
        if let Some(h) = spec.height() {
            filters.push(format!("scale=-2:'min(ih,{h})'"));
        }
        filters.push("setsar=1,format=yuv420p".into());
        put(&mut a, ["-map", "0:v:0?", "-vf"]);
        a.push(filters.join(",").into());
        let preset = spec.small().map_or(spec.options.preset.as_str(), |s| s.preset.as_str());
        put(&mut a, ["-c:v", "libx264", "-preset", preset, "-tune", "zerolatency"]);
        a.push("-force_key_frames".into());
        a.push(format!("expr:gte(t,n_forced*{})", spec.segment()).into());
        put(&mut a, ["-g".to_owned(), (spec.segment() * 30).to_string(), "-sc_threshold".into(), "0".into()]);
        if spec.feed {
            // A tuner's picture changes frame rate at a break: each picture keeps its own time (LIB2-089).
            put(&mut a, ["-fps_mode:v", "vfr", "-enc_time_base:v", "1:90000"]);
        }
    } else {
        a.push("-vn".into());
    }
    // The same sound throughout, so a stream stays playable across breaks (LIB2-090, LIB2-091): a gap of 10 ms or more
    // is filled or cut where it is. A tuner's sound keeps its own times.
    let af = if spec.feed {
        "aresample=async=1:min_hard_comp=0.01"
    } else {
        "aresample=async=1:min_hard_comp=0.01:first_pts=0"
    };
    let audio = &spec.options.audio;
    put(
        &mut a,
        [
            "-map".to_owned(),
            if spec.has_sound { "0:a:0?" } else { "1:a:0" }.into(),
            "-c:a".into(),
            audio.codec.clone(),
            "-ac".into(),
            audio.channels.to_string(),
            "-ar".into(),
            audio.sample_rate.to_string(),
            "-b:a".into(),
            audio.bitrate.clone(),
            "-af".into(),
            af.into(),
        ],
    );
    if !spec.has_sound {
        // The silence has no end of its own.
        a.push("-shortest".into());
    }
    // The playlist is replaced whole, so nobody reads half of one.
    let mut flags = String::from("independent_segments+omit_endlist+temp_file");
    if !spec.options.start_over {
        flags.push_str("+delete_segments");
    }
    if restart {
        // The list goes on from where it was, with the break marked (LIB2-091).
        flags.push_str("+append_list");
    }
    put(
        &mut a,
        [
            "-f".to_owned(),
            "hls".into(),
            "-hls_time".into(),
            spec.segment().to_string(),
            "-hls_list_size".into(),
            spec.pieces().to_string(),
            "-hls_flags".into(),
            flags,
            "-hls_segment_filename".into(),
            out(&dir.join("seg%05d.ts")),
            out(&dir.join("live.m3u8")),
        ],
    );
    a
}

/// The command line of the stand-in picture that is shown while a stream is away: the slate, at the frame rate of the
/// stream, with silence.
pub fn slate_args(spec: &LiveSpec, slate: &Path, dir: &Path) -> Vec<OsString> {
    let input = ["-loop", "1", "-framerate", "25", "-i", &slate.to_string_lossy()].map(Into::into).into();
    let spec =
        LiveSpec { feed: false, has_video: true, has_sound: false, hdr: false, interlaced: false, ..spec.clone() };
    live_args(&spec, input, dir, true, 0)
}

/// How many pieces a playlist has named so far, whether or not they are still in it, and the length of those at its end
/// that are numbered `from` or later. Pieces that have left the list were `segment` seconds long: only the last one of a
/// run is shorter.
pub fn made_since(text: &str, from: u32, segment: u32) -> (u32, f64) {
    let (mut length, mut next, mut secs, mut listed) = (0.0, 0, 0.0, 0);
    for line in text.lines() {
        if let Some(l) = line.strip_prefix("#EXTINF:") {
            length = l.trim_end_matches(',').parse().unwrap_or(0.0);
        } else if let Some(n) = line.strip_prefix("seg").and_then(|l| l.strip_suffix(".ts")?.parse::<u32>().ok()) {
            next = n + 1;
            if n >= from {
                secs += length;
                listed += 1;
            }
        }
    }
    let gone = next.saturating_sub(from).saturating_sub(listed);
    (next, secs + f64::from(gone * segment))
}

/// How far ahead of real time a file is read at first, so that the stream is as far ahead as it should be (LIB2-084):
/// `made` seconds of it are there, `playing` seconds after it began.
pub fn burst(options: &LiveOptions, made: f64, playing: f64) -> u32 {
    let most = f64::from(options.start_burst_sec);
    (most + playing - made).clamp(0.0, most).ceil() as u32
}

/// What a player reads: the pieces under their own folder, and where to start, three target durations from the end
/// (LIB2-085). `breaks` are the first pieces of the runs that followed another: a break that has left the list is counted,
/// or a player that reads the list again would take the breaks after it for others.
pub fn player_playlist(text: &str, hold_back_sec: u32, breaks: &[u32]) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.ends_with(".ts") && !line.starts_with('#') {
            out.push(format!("segments/{line}"));
        } else {
            out.push(line.to_owned());
        }
        if line.starts_with("#EXT-X-VERSION") {
            out.push(format!("#EXT-X-START:TIME-OFFSET=-{hold_back_sec},PRECISE=NO"));
        }
        if let Some(first) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:").and_then(|n| n.parse::<u32>().ok()) {
            let gone = breaks.iter().filter(|n| **n < first).count();
            out.push(format!("#EXT-X-DISCONTINUITY-SEQUENCE:{gone}"));
        }
    }
    out.join("\n") + "\n"
}

/// How long to wait before the next try after `retries` failures in a row (LIB2-088), or none: the session ends.
pub fn retry_wait(options: &LiveOptions, retries: u32) -> Option<Duration> {
    (retries <= options.max_retries).then(|| options.retry_step * retries)
}

/// The path of the playlist FFmpeg writes.
pub fn playlist_path(dir: &Path) -> PathBuf {
    dir.join("live.m3u8")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> LiveSpec {
        LiveSpec::new(LiveOptions::default())
    }

    fn with(f: impl FnOnce(&mut LiveOptions)) -> LiveSpec {
        let mut s = spec();
        f(&mut s.options);
        s
    }

    fn small() -> LiveSpec {
        with(|o| o.small_machine = Some(SmallMachine::default()))
    }

    fn line(a: &[OsString]) -> String {
        a.iter().map(|x| x.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    fn run(spec: &LiveSpec, restart: bool) -> String {
        line(&live_args(
            spec,
            vec!["-i".into(), "in.mkv".into()],
            Path::new("/w"),
            restart,
            burst(&spec.options, 0.0, 0.0),
        ))
    }

    #[test]
    fn lib2_084_files_are_read_ahead_at_first_and_the_head_start_is_the_burst() {
        let o = LiveOptions::default();
        assert_eq!((o.start_burst_sec, o.copy_burst_sec, o.head_start_sec), (12, 24, 12));
        assert!(run(&spec(), false).contains("-readrate 1 -readrate_initial_burst 12"));
        assert!(run(&with(|o| o.start_burst_sec = 5), false).contains("-readrate_initial_burst 5"));
        // Later titles make up what was lost, and no more.
        assert_eq!((burst(&o, 30.0, 18.0), burst(&o, 30.0, 20.0), burst(&o, 10.0, 0.5)), (0, 2, 3));
        assert_eq!(burst(&o, 0.0, 500.0), 12);
        assert!(!line(&live_args(&spec(), Vec::new(), Path::new("/w"), true, 0)).contains("initial_burst"));
    }

    #[test]
    fn lib2_091_breaks_that_have_left_the_list_are_counted() {
        let text =
            "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-DISCONTINUITY\n#EXTINF:4.0,\nseg00007.ts\n";
        let counted = |breaks: &[u32]| {
            let list = player_playlist(text, 12, breaks);
            list.lines().find_map(|l| l.strip_prefix("#EXT-X-DISCONTINUITY-SEQUENCE:")?.parse::<u32>().ok())
        };
        assert_eq!((counted(&[]), counted(&[7]), counted(&[3, 5, 7, 9])), (Some(0), Some(0), Some(2)));
    }

    #[test]
    fn what_was_made_counts_pieces_that_have_left_the_list() {
        let list = "#EXTM3U\n#EXT-X-VERSION:6\n";
        assert_eq!(made_since(list, 0, 4), (0, 0.0));
        let list = "#EXTINF:4.000000,\nseg00007.ts\n#EXTINF:4.000000,\nseg00008.ts\n#EXTINF:1.500000,\nseg00009.ts\n";
        assert_eq!(made_since(list, 0, 4), (10, 37.5));
        assert_eq!(made_since(list, 8, 4), (10, 5.5));
        assert_eq!(made_since(list, 10, 4), (10, 0.0));
    }

    #[test]
    fn lib2_085_a_player_is_held_three_pieces_back_and_the_stream_ends_after_45_seconds_unasked() {
        let o = LiveOptions::default();
        assert_eq!((o.hold_back_pieces, o.idle_stop), (3, Duration::from_secs(45)));
        let text = "#EXTM3U\n#EXT-X-VERSION:6\n#EXTINF:4.0,\nseg00001.ts\n";
        let got = player_playlist(text, spec().hold_back_sec(), &[]);
        assert!(got.contains("#EXT-X-START:TIME-OFFSET=-12,PRECISE=NO"), "{got}");
        assert!(got.contains("segments/seg00001.ts"));
        assert_eq!(with(|o| o.hold_back_pieces = 2).hold_back_sec(), 8);
    }

    #[test]
    fn lib2_086_a_small_machine_makes_short_pieces_with_the_fastest_preset_and_at_most_720_lines() {
        let mut s = small();
        s.max_height = Some(1080);
        let args = run(&s, false);
        assert!(args.contains("-hls_time 2"), "{args}");
        assert!(args.contains("-preset ultrafast"), "{args}");
        assert!(args.contains("min(ih,720)"), "{args}");
        assert_eq!(small().height(), Some(720));
        let mut big = spec();
        big.max_height = Some(480);
        assert_eq!(big.height(), Some(480));
        // A module that wants other small-machine settings gives them.
        let own = with(|o| {
            o.small_machine = Some(SmallMachine { segment_sec: 3, preset: "superfast".into(), max_height: 480 })
        });
        let args = run(&own, false);
        assert!(
            args.contains("-hls_time 3") && args.contains("-preset superfast") && args.contains("min(ih,480)"),
            "{args}"
        );
    }

    #[test]
    fn lib2_087_hdr_is_mapped_by_the_processor_on_a_machine_that_can_and_left_on_a_small_one() {
        let mut hdr = spec();
        hdr.hdr = true;
        assert_eq!(hdr.tone_map(), ToneMap::Processor);
        assert!(run(&hdr, false).contains("tonemap=hable"));
        let mut on_small = small();
        on_small.hdr = true;
        assert_eq!(on_small.tone_map(), ToneMap::Left);
        assert!(!run(&on_small, false).contains("tonemap"));
        assert_eq!(spec().tone_map(), ToneMap::None);
        // The module's own choice wins.
        let mut chosen = with(|o| o.tone_map = ToneMapPolicy::Leave);
        chosen.hdr = true;
        assert_eq!(chosen.tone_map(), ToneMap::Left);
        let mut forced = with(|o| {
            o.tone_map = ToneMapPolicy::Map;
            o.small_machine = Some(SmallMachine::default());
        });
        forced.hdr = true;
        assert_eq!(forced.tone_map(), ToneMap::Processor);
    }

    #[test]
    fn lib2_088_five_tries_in_a_row_with_growing_waits_then_the_session_ends() {
        let o = LiveOptions::default();
        let waits: Vec<_> = (1..=6).map(|n| retry_wait(&o, n)).collect();
        assert_eq!(waits[0], Some(Duration::from_secs(1)));
        assert_eq!(waits[4], Some(Duration::from_secs(5)));
        assert_eq!(waits[5], None);
        let own = LiveOptions { max_retries: 2, retry_step: Duration::from_secs(10), ..LiveOptions::default() };
        assert_eq!((retry_wait(&own, 2), retry_wait(&own, 3)), (Some(Duration::from_secs(20)), None));
    }

    #[test]
    fn lib2_089_a_feed_keeps_the_time_of_each_picture() {
        let mut feed = spec();
        feed.feed = true;
        let args = run(&feed, false);
        assert!(args.contains("-fps_mode:v vfr -enc_time_base:v 1:90000"), "{args}");
        assert!(args.contains("-f mpegts"), "a feed is a transport stream");
        assert!(!run(&spec(), false).contains("vfr"));
    }

    #[test]
    fn lib2_090_the_sound_is_aac_at_160k_stereo_48k() {
        let args = run(&spec(), false);
        assert!(args.contains("-c:a aac -ac 2 -ar 48000 -b:a 160k"), "{args}");
        let own = with(|o| {
            o.audio = Audio { codec: "libopus".into(), bitrate: "96k".into(), channels: 1, sample_rate: 44100 }
        });
        assert!(run(&own, false).contains("-c:a libopus -ac 1 -ar 44100 -b:a 96k"));
    }

    #[test]
    fn lib2_091_a_run_after_a_break_goes_on_with_the_list_and_the_sound_keeps_in_step() {
        let args = run(&spec(), true);
        assert!(args.contains("+append_list "), "{args}");
        assert!(!args.contains("discont_start"), "it marks the start of the list, where no break is: {args}");
        assert!(args.contains("aresample=async=1:min_hard_comp=0.01:first_pts=0"));
        // A tuner's sound keeps its own times.
        let mut feed = spec();
        feed.feed = true;
        assert!(!run(&feed, true).contains("first_pts"));
    }

    #[test]
    fn the_window_and_start_over_decide_how_many_pieces_stay() {
        assert_eq!(spec().pieces(), 6);
        assert!(run(&spec(), false).contains("delete_segments"));
        let all = with(|o| o.start_over = true);
        assert_eq!(all.pieces(), 0);
        assert!(!run(&all, false).contains("delete_segments"));
        assert_eq!(with(|o| o.preset = "medium".into()).options.preset, "medium");
        assert!(run(&with(|o| o.preset = "medium".into()), false).contains("-preset medium"));
    }

    #[test]
    fn the_slate_is_a_looped_picture_with_silence() {
        let args = line(&slate_args(&spec(), Path::new("/s/slate.png"), Path::new("/w")));
        assert!(args.contains("-loop 1 -framerate 25"), "{args}");
        assert!(args.contains("anullsrc=r=48000"), "{args}");
        assert!(args.contains("-map 1:a:0"), "{args}");
        assert!(args.contains("+append_list "));
    }
}
