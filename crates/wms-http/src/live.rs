// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How a live stream is converted: the command line, and the rules that decide it. Kept apart from the running of it so
//! each rule can be tested on its own (the rows LIB2-084 to LIB2-091 of the parity list).

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

/// How many seconds of a programme file the first run of a live stream reads at once, ahead of real time (LIB2-084).
pub const START_BURST_SEC: u32 = 12;
/// The same when the picture is copied.
pub const COPY_BURST_SEC: u32 = 24;
/// How far ahead of real time a stream starts out, which what feeds it may keep to.
pub const HEAD_START_SEC: u32 = START_BURST_SEC;
/// When nothing has asked for a piece for this long the stream ends (LIB2-085).
pub const IDLE_STOP: Duration = Duration::from_secs(45);
/// A player is held back from the live edge by this many target durations (LIB2-085).
pub const HOLD_BACK_PIECES: u32 = 3;
/// What a small machine uses (LIB2-086): short pieces so tuning in is quick, the fastest preset, at most this height.
pub const SMALL_SEGMENT_SEC: u32 = 2;
/// The preset of a small machine.
pub const SMALL_PRESET: &str = "ultrafast";
/// The highest picture of a small machine.
pub const SMALL_HEIGHT: u32 = 720;
/// How many times in a row a stream may fail before the session ends (LIB2-088).
pub const MAX_RETRIES: u32 = 5;
/// A run that lasted this long did not fail, however it ended.
pub const RAN_WELL: Duration = Duration::from_secs(2);
/// The sound of every live stream (LIB2-090).
pub const AUDIO_RATE: &str = "160k";

/// What a run of FFmpeg is made from.
#[derive(Debug, Clone)]
pub struct LiveSpec {
    /// Length of a piece, seconds.
    pub segment_sec: u32,
    /// How far back a player can go, seconds.
    pub window_sec: u32,
    /// The whole programme stays, so a viewer can start it over.
    pub start_over: bool,
    /// The tallest picture, lines.
    pub max_height: Option<u32>,
    /// A server with little processing power.
    pub small: bool,
    /// Whether there is a picture.
    pub has_video: bool,
    /// The picture is high dynamic range.
    pub hdr: bool,
    /// The stream comes on its own clock (a tuner), not from files read as fast as needed.
    pub feed: bool,
}

impl LiveSpec {
    /// The length of a piece the machine makes.
    pub fn segment(&self) -> u32 {
        if self.small { SMALL_SEGMENT_SEC } else { self.segment_sec.max(1) }
    }

    /// The tallest picture the machine makes.
    pub fn height(&self) -> Option<u32> {
        match (self.max_height, self.small) {
            (Some(h), true) => Some(h.min(SMALL_HEIGHT)),
            (None, true) => Some(SMALL_HEIGHT),
            (h, false) => h,
        }
    }

    /// How many pieces the playlist holds; 0 means all of them.
    pub fn pieces(&self) -> u32 {
        if self.start_over { 0 } else { self.window_sec.div_ceil(self.segment()).max(2) }
    }

    /// How a high dynamic range picture is dealt with: mapped to an ordinary one by the processor on a machine that can,
    /// left as it is on a small one, which could not keep up (LIB2-087).
    pub fn tone_map(&self) -> ToneMap {
        match (self.hdr, self.small) {
            (false, _) => ToneMap::None,
            (true, false) => ToneMap::Processor,
            (true, true) => ToneMap::Left,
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

/// The command line of one run: `input` ends in `-i` and its place. `restart` is a run that follows another, which goes
/// on with the same playlist and marks the break.
pub fn live_args(spec: &LiveSpec, input: Vec<OsString>, dir: &Path, restart: bool) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-nostdin", "-hide_banner", "-loglevel", "error"].map(Into::into).into();
    if spec.feed {
        put(&mut a, feed_input());
    } else if !restart {
        // Files are read ahead of real time at first, then at it (LIB2-084).
        put(
            &mut a,
            ["-readrate".to_owned(), "1".into(), "-readrate_initial_burst".into(), START_BURST_SEC.to_string()],
        );
    } else {
        put(&mut a, ["-readrate", "1"]);
    }
    a.extend(input);
    if spec.has_video {
        let mut filters: Vec<String> = Vec::new();
        if spec.tone_map() == ToneMap::Processor {
            filters.push(
                "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable,zscale=t=bt709:m=bt709:r=tv"
                    .into(),
            );
        }
        if let Some(h) = spec.height() {
            filters.push(format!("scale=-2:'min(ih,{h})'"));
        }
        filters.push("format=yuv420p".into());
        put(&mut a, ["-map", "0:v:0?", "-vf"]);
        a.push(filters.join(",").into());
        let preset = if spec.small { SMALL_PRESET } else { "veryfast" };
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
    put(&mut a, ["-map", "0:a:0?", "-c:a", "aac", "-ac", "2", "-ar", "48000", "-b:a", AUDIO_RATE, "-af", af]);
    let mut flags = String::from("independent_segments+omit_endlist");
    if !spec.start_over {
        flags.push_str("+delete_segments");
    }
    if restart {
        // The list goes on from where it was, and counts the break (LIB2-091).
        flags.push_str("+append_list+discont_start");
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
    let input: Vec<OsString> = [
        "-re",
        "-loop",
        "1",
        "-framerate",
        "25",
        "-i",
        &slate.to_string_lossy(),
        "-f",
        "lavfi",
        "-i",
        "anullsrc=r=48000:cl=stereo",
    ]
    .map(Into::into)
    .into();
    let mut spec = spec.clone();
    spec.feed = false;
    spec.has_video = true;
    spec.hdr = false;
    let mut a = live_args(&spec, input, dir, true);
    // The silence is the second input, and this run has no source of its own to read at its own rate.
    let at = a.iter().position(|x| x == "-readrate").unwrap_or(0);
    if at > 0 {
        a.drain(at..at + 2);
    }
    for (i, x) in a.iter().enumerate() {
        if x == "0:a:0?" {
            a[i] = "1:a:0".into();
            break;
        }
    }
    a
}

/// What a player reads: the pieces under their own folder, and where to start, three target durations from the end
/// (LIB2-085).
pub fn player_playlist(text: &str, segment_sec: u32) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.ends_with(".ts") && !line.starts_with('#') {
            out.push(format!("segments/{line}"));
        } else {
            out.push(line.to_owned());
        }
        if line.starts_with("#EXT-X-VERSION") {
            out.push(format!("#EXT-X-START:TIME-OFFSET=-{},PRECISE=NO", HOLD_BACK_PIECES * segment_sec));
        }
    }
    out.join("\n") + "\n"
}

/// How long to wait before the next try after `retries` failures in a row (LIB2-088), or none: the session ends.
pub fn retry_wait(retries: u32, step: Duration) -> Option<Duration> {
    (retries <= MAX_RETRIES).then(|| step * retries)
}

/// The path of the playlist FFmpeg writes.
pub fn playlist_path(dir: &Path) -> PathBuf {
    dir.join("live.m3u8")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> LiveSpec {
        LiveSpec {
            segment_sec: 4,
            window_sec: 24,
            start_over: false,
            max_height: None,
            small: false,
            has_video: true,
            hdr: false,
            feed: false,
        }
    }

    fn line(a: &[OsString]) -> String {
        a.iter().map(|x| x.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    fn run(spec: &LiveSpec, restart: bool) -> String {
        line(&live_args(spec, vec!["-i".into(), "in.mkv".into()], Path::new("/w"), restart))
    }

    #[test]
    fn lib2_084_files_are_read_ahead_at_first_and_the_head_start_is_the_burst() {
        assert_eq!((START_BURST_SEC, COPY_BURST_SEC, HEAD_START_SEC), (12, 24, 12));
        assert!(run(&spec(), false).contains("-readrate 1 -readrate_initial_burst 12"));
        assert!(!run(&spec(), true).contains("initial_burst"));
    }

    #[test]
    fn lib2_085_a_player_is_held_three_pieces_back_and_the_stream_ends_after_45_seconds_unasked() {
        let text = "#EXTM3U\n#EXT-X-VERSION:6\n#EXTINF:4.0,\nseg00001.ts\n";
        let got = player_playlist(text, 4);
        assert!(got.contains("#EXT-X-START:TIME-OFFSET=-12,PRECISE=NO"), "{got}");
        assert!(got.contains("segments/seg00001.ts"));
        assert_eq!(IDLE_STOP, Duration::from_secs(45));
    }

    #[test]
    fn lib2_086_a_small_machine_makes_short_pieces_with_the_fastest_preset_and_at_most_720_lines() {
        let small = LiveSpec { small: true, max_height: Some(1080), ..spec() };
        let args = run(&small, false);
        assert!(args.contains("-hls_time 2"), "{args}");
        assert!(args.contains("-preset ultrafast"), "{args}");
        assert!(args.contains("min(ih,720)"), "{args}");
        assert_eq!(LiveSpec { small: true, ..spec() }.height(), Some(720));
        assert_eq!(LiveSpec { small: false, max_height: Some(480), ..spec() }.height(), Some(480));
    }

    #[test]
    fn lib2_087_hdr_is_mapped_by_the_processor_on_a_machine_that_can_and_left_on_a_small_one() {
        let hdr = LiveSpec { hdr: true, ..spec() };
        assert_eq!(hdr.tone_map(), ToneMap::Processor);
        assert!(run(&hdr, false).contains("tonemap=hable"));
        let small = LiveSpec { small: true, ..hdr.clone() };
        assert_eq!(small.tone_map(), ToneMap::Left);
        assert!(!run(&small, false).contains("tonemap"));
        assert_eq!(spec().tone_map(), ToneMap::None);
    }

    #[test]
    fn lib2_088_five_tries_in_a_row_with_growing_waits_then_the_session_ends() {
        let step = Duration::from_secs(1);
        let waits: Vec<_> = (1..=6).map(|n| retry_wait(n, step)).collect();
        assert_eq!(waits[0], Some(Duration::from_secs(1)));
        assert_eq!(waits[4], Some(Duration::from_secs(5)));
        assert_eq!(waits[5], None);
    }

    #[test]
    fn lib2_089_a_feed_keeps_the_time_of_each_picture() {
        let feed = LiveSpec { feed: true, ..spec() };
        let args = run(&feed, false);
        assert!(args.contains("-fps_mode:v vfr -enc_time_base:v 1:90000"), "{args}");
        assert!(args.contains("-f mpegts"), "a feed is a transport stream");
        assert!(!run(&spec(), false).contains("vfr"));
    }

    #[test]
    fn lib2_090_the_sound_is_aac_at_160k_stereo_48k() {
        let args = run(&spec(), false);
        assert!(args.contains("-c:a aac -ac 2 -ar 48000 -b:a 160k"), "{args}");
    }

    #[test]
    fn lib2_091_a_run_after_a_break_goes_on_with_the_list_and_the_sound_keeps_in_step() {
        let args = run(&spec(), true);
        assert!(args.contains("append_list+discont_start"), "{args}");
        assert!(args.contains("aresample=async=1:min_hard_comp=0.01:first_pts=0"));
        // A tuner's sound keeps its own times.
        assert!(!run(&LiveSpec { feed: true, ..spec() }, true).contains("first_pts"));
    }

    #[test]
    fn the_window_and_start_over_decide_how_many_pieces_stay() {
        assert_eq!(spec().pieces(), 6);
        assert!(run(&spec(), false).contains("delete_segments"));
        let all = LiveSpec { start_over: true, ..spec() };
        assert_eq!(all.pieces(), 0);
        assert!(!run(&all, false).contains("delete_segments"));
    }

    #[test]
    fn the_slate_is_a_looped_picture_with_silence() {
        let args = line(&slate_args(&spec(), Path::new("/s/slate.png"), Path::new("/w")));
        assert!(args.contains("-loop 1 -framerate 25"), "{args}");
        assert!(args.contains("anullsrc=r=48000"), "{args}");
        assert!(args.contains("-map 1:a:0"), "{args}");
        assert!(args.contains("append_list+discont_start"));
    }
}
