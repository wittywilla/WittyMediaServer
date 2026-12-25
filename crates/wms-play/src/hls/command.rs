// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg's command line for one run of a conversion (LIB2-040 to 044, 053, 060): a pure function of the [`Spec`], the
//! segment to start at and what the encoder choice says, so nearly all of it is tested without FFmpeg.

use super::mix::SecondPicture;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::encoder::{HwChoice, Level, stream_threads};
use super::filters::{
    HOLE_SLACK, VULKAN_DEVICE, hole_exprs, holes_passed, placebo_chain, text_subtitle_file_filter,
    text_subtitle_filter, tone_map_to,
};
use super::spec::Spec;

/// The segment files' extension: segments are fragmented MP4 (LIB2-040).
pub const SEGMENT_EXT: &str = ".m4s";

/// The name FFmpeg writes a growing stream's playlist to.
pub const GROWING_NAME: &str = "ffmpeg-0.m3u8";

/// The least target duration a growing playlist announces.
pub const GROWING_TARGET: u32 = 10;

/// The init segment's name, in the stream's folder.
pub const INIT_NAME: &str = "init.mp4";

/// What the command line needs besides the spec.
#[derive(Debug, Clone)]
pub struct CommandParams<'a> {
    /// The session's folder (absolute), where segments and playlists go.
    pub dir: &'a Path,
    /// What the encoder and the chip do.
    pub hw: &'a HwChoice,
    /// The player's playback rate; 1 when not said.
    pub rate: f64,
    /// This FFmpeg knows `-readrate_initial_burst`.
    pub readrate_burst: bool,
    /// Processors this process may use.
    pub cpus: u32,
    /// Processors the machine has (what FFmpeg counts by itself).
    pub host_cpus: u32,
}

/// A command line and what makes its picture.
#[derive(Debug, Clone)]
pub struct CommandLine {
    /// The arguments, after the program.
    pub args: Vec<OsString>,
    /// What makes the picture: the encoder's name, or `copy`.
    pub encoder: String,
}

/// The path of segment `n` in a folder.
pub fn segment_path(dir: &Path, n: u32) -> PathBuf {
    dir.join(format!("seg{n:05}{SEGMENT_EXT}"))
}

#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn s(&mut self, a: impl AsRef<OsStr>) {
        self.0.push(a.as_ref().to_owned());
    }
    fn all<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(&mut self, items: I) {
        for i in items {
            self.s(i);
        }
    }
}

/// Whether the expert options set the threads themselves.
fn own_threads(spec: &Spec) -> bool {
    spec.quality.video_args.iter().chain(&spec.quality.output_args).any(|a| a == "-threads")
}

fn ten_bit(pix_fmt: &str) -> bool {
    pix_fmt.contains("10") || pix_fmt.contains("12")
}

/// FFmpeg's command for this stream from segment `from_seg` on.
pub fn command_line(spec: &Spec, from_seg: u32, p: &CommandParams<'_>) -> CommandLine {
    let seg_sec = spec.segment_len();
    let start = f64::from(from_seg) * seg_sec;
    let hc = p.hw;
    let enc = &hc.encoder;
    // Where the stream's own start lies on the input's clock.
    let off = spec.stretch.unwrap_or(0.0).max(0.0);
    let mut a = Args::default();
    // Damaged discs and rips often carry runs of broken audio frames; FFmpeg would abort once 2/3 of the frames failed
    // to decode and leave the stream unfinished, so decode errors never end a conversion.
    a.all(["-hide_banner", "-loglevel", "warning", "-nostdin", "-y", "-max_error_rate", "1"]);
    if hc.placebo {
        a.all(VULKAN_DEVICE);
    }
    let (dec_threads, mut enc_threads) = stream_threads(spec.out_height(), p.cpus, p.host_cpus);
    if own_threads(spec) {
        enc_threads = 0; // the expert options say, and FFmpeg would warn about two
    }
    let converting = !spec.copy_video && !spec.no_video;
    if converting {
        a.all(&enc.input_args);
        if let Some(pipe) = &hc.pipe {
            a.all(&pipe.input);
        } else if enc.codec == "h264_nvenc" && hc.level == Level::Gpu {
            a.all(["-hwaccel", "auto"]);
        }
        if dec_threads > 0 && !hc.on_gpu() {
            a.all(["-threads".to_string(), dec_threads.to_string()]); // the first input's decoder: the picture's
        }
    }
    if spec.growing {
        if spec.start_sec + off > 0.0 {
            a.all(["-ss".to_string(), format!("{:.3}", spec.start_sec + off)]);
            // A copied picture starts at the keyframe before the place, while sound that is converted would start at the
            // place itself: the first seconds would be picture alone, and a player that sets up its buffers from the
            // first segment has no room for the sound when it comes. Both start at the keyframe (and the sound filter
            // below keeps what comes before the place).
            if spec.copy_video && !spec.no_video {
                a.s("-noaccurate_seek");
            }
        }
        // A copy runs as fast as the disk reads; a few times real time leaves plenty ahead of the viewer without filling
        // the disk for nothing. A player faster than 2x would catch up with 4x: twice its rate.
        let rate = 4.0_f64.max((2.0 * p.rate).ceil());
        a.all(["-readrate".to_string(), format!("{}", rate as u64)]);
        if p.readrate_burst {
            a.all(["-readrate_initial_burst", "30"]);
        }
    }
    let audio_input = spec.audio.as_ref().map_or(0, |au| au.input);
    let mut read = start;
    if start > 0.0 && audio_input > 0 {
        for (i, inp) in spec.inputs.iter().enumerate() {
            let at = if i == 0 { start + holes_passed(&spec.holes, start) } else { start } + off;
            a.all(["-ss".to_string(), format!("{at:.3}")]);
            a.all(inp.args());
        }
    } else {
        // Burning in lines up with the input's own clock; a copy starts at a keyframe.
        let exact =
            spec.burn.is_some() || spec.copy_video || spec.second.sound.is_some() || spec.second.picture.is_some();
        let margin = if exact { 0.0 } else { spec.seek_margin };
        read = (start - margin).max(0.0);
        if read + off > 0.0 {
            a.all(["-ss".to_string(), format!("{:.6}", read + holes_passed(&spec.holes, read) + off)]);
        }
        for inp in &spec.inputs {
            a.all(inp.args());
        }
        let mut cut = start - read;
        if cut > 0.0 {
            if !spec.holes.is_empty() {
                cut = (cut - HOLE_SLACK).max(0.0);
            }
            a.all(["-ss".to_string(), format!("{cut:.3}")]);
        }
    }
    let bitmap_file = spec.burn.as_ref().is_some_and(|b| b.file.is_some() && !b.text);
    if bitmap_file {
        // Pictures in a file of their own: another input, read from the same place.
        if read + off > 0.0 {
            a.all(["-ss".to_string(), format!("{:.3}", read + off)]);
        }
        if let Some(f) = spec.burn.as_ref().and_then(|b| b.file.as_deref()) {
            a.all(wms_media::file_input(f));
        }
    }
    // The second streams' inputs come after all the others.
    let mut next = spec.inputs.len() + usize::from(bitmap_file);
    let sound = spec.second.sound.as_ref().filter(|_| spec.audio.is_some());
    if let Some(s) = sound {
        a.all(s.timed.args(start));
    }
    let sound_at = next;
    next += usize::from(sound.is_some());
    let picture = spec.second.picture.as_ref().filter(|_| !spec.no_video && !spec.copy_video);
    if let Some(p) = picture {
        a.all(p.timed.args(start));
    }
    if !spec.no_video {
        a.all(["-map".to_string(), format!("0:v:{}", spec.video_index)]);
    }
    if let Some(au) = spec.audio.as_ref().filter(|_| sound.is_none()) {
        a.all(["-map".to_string(), format!("{}:a:{}?", au.input, au.index)]);
    }
    a.all(["-map_metadata", "-1", "-map_chapters", "-1"]);

    // The picture.
    if spec.no_video {
        a.s("-vn");
    } else if spec.copy_video {
        a.all(["-c:v", "copy"]);
        if let Some(t) = &spec.video_tag {
            a.all(["-tag:v", t]);
        }
    } else {
        video(spec, hc, start, read, enc_threads, picture.map(|p| (p, next)), &mut a);
    }

    // The sound.
    match &spec.audio {
        Some(au) if au.copy && spec.copy_video => {
            a.all(["-c:a", "copy"]);
            if au.aac {
                // A broadcast's AAC has a header on every frame, which MP4 doesn't take. FFmpeg removes them by itself
                // only when the very first frame has one, and a recording may start in the middle of a frame.
                a.all(["-bsf:a", "aac_adtstoasc"]);
            }
        }
        Some(au) => {
            let ch = au.channels.min(6);
            a.all(["-c:a", "aac"]);
            // A gap or overlap of 10 ms or more in the sound's timestamps is filled with silence or cut there and then, as
            // a player would place the sound. FFmpeg's usual 100 ms would leave a join that loses one sound frame to be
            // stretched back at one sample a second: out of step with the picture for minutes.
            let mut af = if spec.growing && spec.start_sec > 0.0 && spec.copy_video && !spec.no_video {
                // Read from the keyframe before the place, the sound comes with the copied picture from there:
                // first_pts=0 would cut it back to the place, and the first segment would again be picture alone.
                "aresample=async=1:min_hard_comp=0.01".to_string()
            } else {
                "aresample=async=1:min_hard_comp=0.01:first_pts=0".to_string()
            };
            if let Some(f) = &au.filter {
                af = format!("{f},{af}");
            }
            if let (Some((keep, shift)), 0) = (hole_exprs(&spec.holes, read), au.input) {
                // Not aselect: in FFmpeg 8.0 it lets every frame through, so what was read past an item's end would play
                // over the start of the next one. Marking the frames to keep and selecting those works in every version.
                af = format!(
                    "ametadata=mode=add:key=wms.keep:value=1:enable='{keep}',ametadata=mode=select:key=wms.keep,asetpts='{shift}',{af}"
                );
            }
            if spec.hold_last_frame {
                af.push_str(",apad");
            }
            if ch == 2 || ch == 0 || spec.quality.capped {
                // A stream held to a rate has stereo sound: the rate's budget for sound is a stereo rate.
                a.all(["-ac", "2", "-b:a", spec.quality.audio_rate.as_deref().unwrap_or("192k")]);
            } else {
                a.all(["-ac".to_string(), ch.to_string(), "-b:a".to_string(), "384k".to_string()]);
            }
            match sound {
                Some(s) => {
                    let graph = s.graph(&format!("{}:a:{}", au.input, au.index), sound_at, start, &af);
                    a.all(["-filter_complex", &graph, "-map", "[aout]"]);
                }
                None => a.all(["-af".to_string(), af]),
            }
        }
        None => a.s("-an"),
    }
    if (spec.hold_last_frame || audio_input > 0 || spec.stretch.is_some()) && spec.duration > start {
        a.all(["-t".to_string(), format!("{:.3}", spec.duration - start)]);
    }
    a.all(&spec.quality.output_args);
    a.all([
        "-sn".to_string(),
        "-output_ts_offset".to_string(),
        format!("{start:.3}"),
        "-f".to_string(),
        "hls".to_string(),
        "-hls_time".to_string(),
        format!("{seg_sec:.3}"),
    ]);
    // Fragmented MP4 segments. FFmpeg writes the init segment into the playlist's folder.
    a.all(["-hls_segment_type", "fmp4", "-hls_fmp4_init_filename", INIT_NAME]);
    if spec.growing {
        a.all(["-hls_playlist_type", "event"]);
    } else {
        // Each piece says its own place in the title, and the init segment holds no offset: a run started part way makes
        // pieces and an init segment that go with those of any other run.
        a.all(["-hls_segment_options", "movflags=+frag_discont"]);
    }
    a.all(["-hls_list_size", "0", "-hls_flags", "temp_file+independent_segments", "-start_number"]);
    a.s(from_seg.to_string());
    a.s("-hls_segment_filename");
    a.s(p.dir.join(format!("seg%05d{SEGMENT_EXT}")));
    a.s(playlist_file(p.dir, &format!("ffmpeg-{from_seg}.m3u8")));
    let encoder = if spec.copy_video { "copy".to_string() } else { enc.codec.clone() };
    CommandLine { args: a.0, encoder }
}

/// A playlist's path as FFmpeg must be given it. FFmpeg finds the folder for the init segment by the path's last `/`, on
/// Windows too: with none in the path, the init segment lands in the folder the server runs in. A path that starts with
/// `\\?\` takes no `/`, so it is written the ordinary way; FFmpeg handles long paths itself.
fn playlist_file(dir: &Path, name: &str) -> OsString {
    if !cfg!(windows) {
        return dir.join(name).into_os_string();
    }
    let dir = dir.to_string_lossy();
    let dir = match (dir.strip_prefix(r"\\?\UNC\"), dir.strip_prefix(r"\\?\")) {
        (Some(share), _) => format!(r"\\{share}"),
        (None, Some(plain)) => plain.to_owned(),
        (None, None) => dir.into_owned(),
    };
    format!("{}/{name}", dir.trim_end_matches(['\\', '/'])).into()
}

/// The picture's filters and encoder.
fn video(
    spec: &Spec,
    hc: &HwChoice,
    start: f64,
    read: f64,
    enc_threads: u32,
    over: Option<(&SecondPicture, usize)>,
    a: &mut Args,
) {
    let enc = &hc.encoder;
    let max_h = spec.max_height.unwrap_or(0);
    let burn = spec.burn.as_ref();
    // Something is drawn into the picture, which only the processor does.
    let burning = burn.is_some() || over.is_some();
    let bitmap_burn = burn.is_some_and(|b| !b.text);
    // Laid over in the computer's memory, so an upload to the chip comes after it.
    let overlaid = bitmap_burn || over.is_some();
    let on_chip = hc.pipe.as_ref().filter(|p| hc.on_gpu() && p.on_chip());
    let tone = |h: u32| -> String {
        match spec.tone_map {
            Some(r) if hc.placebo => placebo_chain(r, h),
            Some(r) => tone_map_to(r, h),
            None => String::new(),
        }
    };
    let mut vf: Vec<String> = Vec::new();
    // Pictures left out come out first, so nothing is done to them; it takes a picture on the chip as well.
    let fewer = spec.keep_rate.map(|(n, d)| format!("fps={n}/{d}"));
    if let Some(pipe) = on_chip {
        vf.extend(fewer);
        // Deinterlaced and brought to size on the chip, which is where the picture stays unless the processor has work to
        // do on it.
        if let Some(d) = spec.video_filter.as_deref().and_then(|f| pipe.deinterlace(f)) {
            vf.push(d);
        }
        let pf = if spec.tone_map.is_some() && ten_bit(&spec.pix_fmt) { "p010le" } else { "nv12" };
        let (scale, download) = pipe.scale(max_h, pf);
        vf.push(scale);
        if spec.tone_map.is_some() || burning {
            vf.push(download);
        }
        if spec.tone_map.is_some() {
            vf.push(tone(0));
        }
    } else {
        if let Some((keep, shift)) = hole_exprs(&spec.holes, read) {
            vf.push(format!("select='{keep}',setpts='{shift}'"));
        }
        vf.extend(fewer);
        if let Some(f) = &spec.video_filter {
            vf.push(f.clone());
        }
        vf.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2".to_string()); // H.264 refuses an odd width, and widescreen NTSC comes to 853
        if spec.tone_map.is_some() {
            vf.push(tone(max_h)); // which also brings it down to size
        } else if max_h > 0 {
            vf.push(format!("scale=-2:'min(ih,{max_h})'"));
        }
    }
    if spec.hold_last_frame {
        vf.push(format!("tpad=stop_mode=clone:stop_duration={:.3}", spec.duration));
    }
    if let Some(b) = burn.filter(|b| b.text) {
        vf.push(match &b.file {
            Some(f) => text_subtitle_file_filter(f, start),
            None => text_subtitle_filter(spec.source(), b.index, start),
        });
    }
    if on_chip.is_some() && spec.tone_map.is_none() && !burning {
        vf.push("setsar=1".to_string()); // still on the chip, in the encoder's own format
    } else {
        vf.push("setsar=1".to_string());
        vf.push(format!("format={}", enc.pix_fmt));
        if let (Some(up), false) = (&enc.upload, overlaid) {
            vf.push(up.clone());
        }
    }
    if overlaid {
        // Bitmap subtitles are burned in via a filter graph. The overlay takes pictures in the computer's memory, so
        // VAAPI's upload to the chip comes after it: before it, FFmpeg refused the graph and the stream went on with the
        // processor.
        let after = enc.upload.as_ref().map(|up| format!(",format={},{up}", enc.pix_fmt)).unwrap_or_default();
        let mut graph = format!("[0:v:{}]{}", spec.video_index, vf.join(","));
        if let Some(b) = burn.filter(|b| !b.text) {
            let pics =
                if b.file.is_some() { format!("[{}:s:0]", spec.inputs.len()) } else { format!("[0:s:{}]", b.index) };
            graph = format!("{graph}[v0];{pics}scale=iw:ih[s0];[v0][s0]overlay=shortest=0:eof_action=pass");
        }
        if let Some((p, n)) = over {
            graph = format!("{graph}[v1];{}", p.graph("v1", n, start));
        }
        let graph = format!("{graph}{after}[vout]");
        a.all([
            "-filter_complex".to_string(),
            graph,
            "-map".to_string(),
            format!("-0:v:{}", spec.video_index),
            "-map".to_string(),
            "[vout]".to_string(),
        ]);
    } else {
        a.all(["-vf".to_string(), vf.join(",")]);
    }
    a.all(["-c:v", &enc.codec]);
    if spec.inline_headers {
        a.all(["-bsf:v", "dump_extra=freq=keyframe"]);
    }
    if enc.codec == "libx264" && enc_threads > 0 {
        a.all(["-threads".to_string(), enc_threads.to_string()]); // before the expert options, which may set their own
    }
    a.all(&enc.args);
    let rate = spec.video_bitrate.as_deref().or(spec.quality.max_rate.as_deref()).filter(|r| !r.is_empty());
    if let Some(r) = rate.filter(|_| spec.quality.video_args.is_empty() && !spec.quality.capped) {
        a.all(["-maxrate", r, "-bufsize", r]);
    }
    if spec.low_latency && enc.codec == "libx264" {
        a.all(["-tune", "zerolatency"]);
    }
    let seg_sec = spec.segment_len();
    a.all([
        "-force_key_frames".to_string(),
        format!("expr:gte(t,n_forced*{seg_sec})"),
        "-g".to_string(),
        ((seg_sec * 30.0) as u32).to_string(),
        "-sc_threshold".to_string(),
        "0".to_string(),
    ]);
    // Keep each picture's own time when the graphics chip decodes it. At the constant frame rate FFmpeg otherwise uses
    // for HLS, a picture decoded on the chip started 40 frames late on FFmpeg's grid, and FFmpeg filled the gap with the
    // first picture over and over: the picture stood still for about 1.7 seconds while the sound played.
    if hc.on_gpu() {
        a.all(["-fps_mode:v", "vfr"]);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::hls::encoder::{EncoderChoice, GpuPipe, PipeHints};
    use crate::hls::filters::tone_map_chain;
    use crate::hls::spec::{AudioSpec, Burn, HdrRange, Hole, Input, Quality};

    fn input() -> Input {
        // Only a Checked input can be made, and only the guard makes one.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("in.mkv");
        std::fs::write(&p, b"not really a film").unwrap();
        let c = wms_guard::check(&p, None).unwrap();
        Input::file(c)
    }

    fn spec() -> Spec {
        let mut s = Spec::new("v-a", input(), 60.0);
        s.segment_sec = 4.0;
        s
    }

    fn sw(spec: &Spec) -> HwChoice {
        let mut h = HwChoice::software(EncoderChoice::software(
            &spec.target_codec,
            &spec.quality,
            spec.preset.as_deref(),
            false,
        ));
        h.level = Level::Gpu;
        h
    }

    fn line_with(spec: &Spec, hc: &HwChoice, from: u32, cpus: u32) -> String {
        let p = CommandParams {
            dir: Path::new("/t/v-a-r1"),
            hw: hc,
            rate: 1.0,
            readrate_burst: false,
            cpus,
            host_cpus: cpus,
        };
        command_line(spec, from, &p).args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    fn line(spec: &Spec) -> String {
        line_with(spec, &sw(spec), 0, 4)
    }

    fn vf_of(l: &str) -> String {
        let i = l.find(" -vf ").unwrap() + 5;
        let rest = &l[i..];
        rest[..rest.find(" -c:v").unwrap()].to_string()
    }

    #[test]
    fn the_basic_line() {
        // Folders are joined with the system's separator; FFmpeg takes either on Windows.
        let l = line(&spec()).replace('\\', "/");
        assert!(
            l.starts_with("-hide_banner -loglevel warning -nostdin -y -max_error_rate 1 -format_whitelist "),
            "{l}"
        );
        for want in [
            "-map 0:v:0 -map 0:a:0? -map_metadata -1 -map_chapters -1",
            "-c:v libx264 -preset veryfast -crf 21 -profile:v high -level 4.1 -pix_fmt yuv420p -x264-params scenecut=0:open_gop=0",
            "-force_key_frames expr:gte(t,n_forced*4) -g 120 -sc_threshold 0",
            "-c:a aac -ac 2 -b:a 192k -af aresample=async=1:min_hard_comp=0.01:first_pts=0",
            "-sn -output_ts_offset 0.000 -f hls -hls_time 4.000 -hls_segment_type fmp4 -hls_fmp4_init_filename init.mp4 -hls_segment_options movflags=+frag_discont -hls_list_size 0",
            "-hls_flags temp_file+independent_segments -start_number 0 -hls_segment_filename /t/v-a-r1/seg%05d.m4s /t/v-a-r1/ffmpeg-0.m3u8",
            "scale=trunc(iw*sar/2)*2:trunc(ih/2)*2,setsar=1,format=yuv420p",
        ] {
            assert!(l.contains(want), "no {want:?} in\n{l}");
        }
        assert!(!l.contains("-maxrate") && !l.contains("-tune") && !l.contains("-hls_segment_type mpegts"));
    }

    #[cfg(windows)]
    #[test]
    fn a_playlists_folder_ends_with_a_slash_on_windows() {
        let file = |dir: &str| playlist_file(Path::new(dir), "ffmpeg-0.m3u8").into_string().unwrap();
        assert_eq!(file(r"C:\data\t"), r"C:\data\t/ffmpeg-0.m3u8");
        assert_eq!(file(r"\\?\C:\data\t"), r"C:\data\t/ffmpeg-0.m3u8");
        assert_eq!(file(r"\\?\UNC\nas\media\t"), r"\\nas\media\t/ffmpeg-0.m3u8");
    }

    /// A stretch of a longer input: every read starts that far into it, the stream's own clock still starts at 0, and
    /// FFmpeg stops at the stretch's length.
    #[test]
    fn a_stretch_starts_into_the_input_and_stops_at_its_length() {
        let mut s = spec();
        s.duration = 30.0;
        s.stretch = Some(120.0);
        let l = line(&s);
        assert!(l.contains("-ss 120.000000 -format_whitelist") && l.contains("-t 30.000"), "{l}");
        assert!(l.contains("-output_ts_offset 0.000"), "{l}");
        let l = line_with(&s, &sw(&s), 5, 4);
        assert!(l.contains("-ss 140.000000 -format_whitelist") && l.contains("-t 10.000"), "{l}");
        assert!(l.contains("-output_ts_offset 20.000"), "{l}");
        assert!(!line(&spec()).contains("-t "), "a whole input runs to its end");
    }

    /// Restarts: the offset, the start number and the file names follow the segment asked for.
    #[test]
    fn a_restart_is_at_the_segment_asked_for() {
        let s = spec();
        let l = line_with(&s, &sw(&s), 25, 4);
        assert!(
            l.contains("-output_ts_offset 100.000") && l.contains("-start_number 25") && l.contains("ffmpeg-25.m3u8"),
            "{l}"
        );
        assert!(l.contains("-ss 100.000000 -format_whitelist"), "{l}");
        // A seek margin starts reading earlier and cuts to the exact frame.
        let mut m = spec();
        m.seek_margin = 2.5;
        let l = line_with(&m, &sw(&m), 25, 4);
        assert!(l.contains("-ss 97.500000 ") && l.contains("-ss 2.500 -map"), "{l}");
        // Burning in lines up with the input's own clock: no margin.
        m.burn = Some(Burn { index: 0, text: true, file: None });
        assert!(!line_with(&m, &sw(&m), 25, 4).contains("-ss 97.5"));
    }

    #[test]
    fn rates_and_audio() {
        let mut s = spec();
        s.video_bitrate = Some("3808k".into());
        let l = line(&s);
        assert!(l.contains("-maxrate 3808k -bufsize 3808k"), "{l}");
        s.video_bitrate = None;
        s.low_latency = true;
        assert!(line(&s).contains("-tune zerolatency"));
        // Surround stays 5.1 uncapped; folds to stereo under a cap; MP3 is always stereo.
        let mut s = spec();
        s.audio = Some(AudioSpec { channels: 6, ..AudioSpec::new(0) });
        assert!(line(&s).contains("-ac 6 -b:a 384k"));
        s.quality.capped = true;
        s.quality.audio_rate = Some("128k".into());
        assert!(line(&s).contains("-ac 2 -b:a 128k"));
        s.quality.capped = false;
        s.quality.audio_rate = None;
        // Copied AAC loses a broadcast's frame headers; nothing else goes through that filter.
        s.copy_video = true;
        s.audio = Some(AudioSpec { copy: true, aac: true, ..AudioSpec::new(0) });
        assert!(line(&s).contains("-c:a copy -bsf:a aac_adtstoasc"));
        s.audio = Some(AudioSpec { copy: true, ..AudioSpec::new(0) });
        assert!(!line(&s).contains("-bsf:a"));
        s.audio = None;
        assert!(line(&s).contains(" -an "));
    }

    /// Port of TestToneMapAtTheFinalSize.
    #[test]
    fn tone_map_at_the_final_size() {
        let mut s = spec();
        s.burn = Some(Burn { index: 0, text: true, file: None });
        s.video_filter = Some("bwdif=mode=send_frame".into());
        s.tone_map = Some(HdrRange::Pq);
        s.max_height = Some(1080);
        let vf = vf_of(&line(&s));
        let mapped =
            vf.find(&tone_map_to(HdrRange::Pq, 1080)).unwrap_or_else(|| panic!("not mapped at 1080 lines:\n{vf}"));
        let (d, sar) = (vf.find("bwdif").unwrap(), vf.find("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2").unwrap());
        assert!(d < sar && sar < mapped, "deinterlacing and square pixels come first:\n{vf}");
        assert!(vf.find("subtitles=").unwrap() > mapped, "subtitles are drawn on the mapped picture:\n{vf}");
        assert!(!vf.contains("scale=-2:'min(ih,1080)'"), "brought down to size twice:\n{vf}");
        s.max_height = None;
        assert!(vf_of(&line(&s)).contains(&tone_map_chain(HdrRange::Pq)));
        s.tone_map = None;
        s.max_height = Some(720);
        let vf = vf_of(&line(&s));
        assert!(vf.contains("scale=-2:'min(ih,720)'") && !vf.contains("zscale"), "{vf}");
    }

    /// Port of TestStreamThreads.
    #[test]
    fn threads_are_set_where_ffmpeg_applies_them() {
        let s = spec();
        let l = line_with(&s, &sw(&s), 0, 4);
        assert!(!l.contains("-threads"), "a small machine is left to FFmpeg's choice:\n{l}");
        let l = line_with(&s, &sw(&s), 0, 20);
        assert!(l.contains("-threads 8 -format_whitelist") && l.contains("-c:v libx264 -threads 8 -preset"), "{l}");
        let mut big = spec();
        big.height = Some(2160);
        assert!(line_with(&big, &sw(&big), 0, 20).contains("-c:v libx264 -threads 16 "));
        big.max_height = Some(720); // what comes out is small, whatever went in
        assert!(line_with(&big, &sw(&big), 0, 20).contains("-c:v libx264 -threads 8 "));
        let mut expert = spec();
        expert.quality = Quality {
            video_args: vec!["-preset".into(), "fast".into(), "-threads".into(), "3".into()],
            ..Quality::default()
        };
        let l = line_with(&expert, &sw(&expert), 0, 20);
        assert!(l.matches("-threads").count() == 2 && l.contains("-c:v libx264 -preset fast -threads 3"), "{l}");
        let mut copy = spec();
        copy.copy_video = true;
        copy.growing = true;
        assert!(!line_with(&copy, &sw(&copy), 0, 20).contains("-threads"), "a copy decodes no picture");
        // A copy picked up later starts its sound at the keyframe too (before the input); from the start nothing lines up.
        assert!(!line(&copy).contains("-noaccurate_seek"));
        copy.start_sec = 120.0;
        let l = line(&copy);
        assert!(l.contains("-ss 120.000 -noaccurate_seek") && l.find("-noaccurate_seek") < l.find("-i "), "{l}");
        assert!(!l.contains("first_pts=0"), "the sound read from the keyframe isn't cut back: {l}");
        copy.copy_video = false;
        let l = line(&copy);
        assert!(!l.contains("-noaccurate_seek") && l.contains("first_pts=0"), "{l}");
    }

    /// Port of TestRemuxReadsAheadOfAFastPlayer.
    #[test]
    fn a_remux_reads_ahead_of_a_fast_player() {
        let mut s = spec();
        s.copy_video = true;
        s.growing = true;
        s.video_tag = Some("hvc1".into());
        let hc = sw(&s);
        let mut p =
            CommandParams { dir: Path::new("/t/d"), hw: &hc, rate: 1.0, readrate_burst: false, cpus: 4, host_cpus: 4 };
        let text = |p: &CommandParams<'_>| {
            command_line(&s, 0, p).args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
        };
        assert!(
            text(&p).contains("-readrate 4 ")
                && text(&p).contains("-c:v copy -tag:v hvc1")
                && text(&p).contains("-hls_playlist_type event")
        );
        p.rate = 3.0;
        assert!(text(&p).contains("-readrate 6 "));
        p.readrate_burst = true;
        assert!(text(&p).contains("-readrate_initial_burst 30"));
        assert_eq!(command_line(&s, 0, &p).encoder, "copy");
    }

    #[test]
    fn holes_and_held_frames() {
        let mut s = spec();
        s.holes = vec![Hole { at: 10.0, length: 4.0 }];
        s.hold_last_frame = true;
        let l = line(&s);
        assert!(
            l.contains("select='not(between(t,10.000000,14.000000))',setpts='PTS-(gte(T,14.000000)*4.000000)/TB'"),
            "{l}"
        );
        assert!(l.contains("tpad=stop_mode=clone:stop_duration=60.000"), "{l}");
        assert!(
            l.contains("ametadata=mode=add:key=wms.keep:value=1:enable='not(between") && l.contains(",apad "),
            "{l}"
        );
        assert!(l.contains("-t 60.000"), "{l}");
    }

    fn chip(enc: &str, codec: &str, pix: &str) -> HwChoice {
        let mut e = EncoderChoice::software("h264", &Quality::default(), None, false);
        e.codec = enc.to_string();
        e.pix_fmt = "nv12".into();
        e.args = vec!["-qp".into(), "23".into()];
        if enc == "h264_vaapi" {
            e.upload = Some("hwupload".into());
        }
        HwChoice {
            encoder: e,
            pipe: GpuPipe::for_encoder(enc, codec, pix, &PipeHints::default()),
            placebo: false,
            level: Level::Gpu,
            key: Some("k".into()),
        }
    }

    /// Port of TestGPUPipeline's command lines.
    #[test]
    fn the_picture_can_stay_on_the_chip() {
        let mut s = spec();
        s.video_codec = "h264".into();
        s.pix_fmt = "yuv420p".into();
        s.max_height = Some(720);
        let l = line_with(&s, &chip("h264_nvenc", "h264", "yuv420p"), 0, 4);
        assert!(l.contains("-hwaccel cuda -hwaccel_output_format cuda"), "{l}");
        assert!(
            l.contains(
                "scale_cuda=w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,720)/2)*2':format=nv12,setsar=1 -c:v h264_nvenc"
            ),
            "{l}"
        );
        assert!(!l.contains("hwdownload") && !l.contains("format=yuv420p") && !l.contains("-hwaccel auto"), "{l}");
        assert_eq!(l.matches("-fps_mode:v vfr").count(), 1, "a picture the chip decodes keeps its own times");
        // Interlaced: the chip's deinterlacer, before the picture is resized.
        s.video_filter = Some("bwdif=mode=send_frame:parity=auto:deint=interlaced".into());
        assert!(
            line_with(&s, &chip("h264_nvenc", "h264", "yuv420p"), 0, 4)
                .contains("bwdif_cuda=mode=send_frame:parity=auto:deint=interlaced,scale_cuda=")
        );
        // Subtitles are drawn by the processor, after the chip.
        s.video_filter = None;
        s.burn = Some(Burn { index: 0, text: true, file: None });
        assert!(
            line_with(&s, &chip("h264_nvenc", "h264", "yuv420p"), 0, 4)
                .contains("format=nv12,hwdownload,format=nv12,subtitles=")
        );
        // Decoded by the processor with a hardware encoder: as before, NVENC lets FFmpeg pick its decoder.
        let mut nodec = chip("h264_nvenc", "h264", "yuv420p");
        nodec.pipe = None;
        let l = line_with(&spec(), &nodec, 0, 4);
        assert!(l.contains("-hwaccel auto") && !l.contains("-fps_mode"), "{l}");
        nodec.level = Level::CpuDecode;
        assert!(!line_with(&spec(), &nodec, 0, 4).contains("-hwaccel"));
        // HDR: resized on the chip in ten bits, brought out and mapped by libplacebo.
        let mut hdr = spec();
        hdr.video_codec = "hevc".into();
        hdr.pix_fmt = "yuv420p10le".into();
        hdr.tone_map = Some(HdrRange::Pq);
        hdr.max_height = Some(1080);
        let mut hc = chip("h264_nvenc", "hevc", "yuv420p10le");
        hc.placebo = true;
        let l = line_with(&hdr, &hc, 0, 4);
        assert!(l.contains("-init_hw_device vulkan=vk -filter_hw_device vk"), "{l}");
        assert!(
            l.contains("format=p010le,hwdownload,format=p010le,setparams=")
                && l.contains("libplacebo=tonemapping=hable"),
            "{l}"
        );
        assert!(!l.contains("zscale") && !l.contains("libplacebo=w="), "already brought to size: {l}");
        // The processor decodes, the chip maps (software encoding).
        let mut soft = sw(&hdr);
        soft.placebo = true;
        let l = line_with(&hdr, &soft, 0, 4);
        assert!(
            l.contains("libplacebo=w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,1080)/2)*2':") && !l.contains("zscale"),
            "{l}"
        );
    }

    /// Port of TestVAAPIBitmapSubtitlesUploadAfterOverlay.
    #[test]
    fn bitmap_subtitles_upload_after_the_overlay() {
        let mut s = spec();
        s.video_codec = "h264".into();
        s.pix_fmt = "yuv420p".into();
        s.burn = Some(Burn { index: 0, text: false, file: None });
        for pipe in [true, false] {
            let mut hc = chip("h264_vaapi", "h264", "yuv420p");
            if !pipe {
                hc.pipe = None;
            }
            let l = line_with(&s, &hc, 0, 4);
            let g = &l[l.find("-filter_complex ").unwrap() + 16..];
            let g = &g[..g.find(' ').unwrap()];
            assert!(
                g.ends_with("overlay=shortest=0:eof_action=pass,format=nv12,hwupload[vout]")
                    && g.matches("hwupload").count() == 1,
                "pipe {pipe}: {g}"
            );
            assert!(l.contains("-map -0:v:0 -map [vout]"));
        }
        let l = line_with(&s, &chip("h264_qsv", "h264", "yuv420p"), 0, 4);
        assert!(!l.contains("hwupload") && l.contains("overlay=shortest=0:eof_action=pass[vout]"), "{l}");
        // A subtitle file of its own is another input.
        s.burn = Some(Burn { index: 0, text: false, file: Some(PathBuf::from("/m/film.sup")) });
        let l = line_with(&s, &sw(&s), 5, 4);
        assert!(l.contains("[1:s:0]scale=iw:ih[s0]") && l.contains("-ss 20.000 -format_whitelist"), "{l}");
    }

    #[test]
    fn tone_map_text_subtitles_use_the_files_own_clock() {
        let mut s = spec();
        s.burn = Some(Burn { index: 2, text: true, file: None });
        let l = line_with(&s, &sw(&s), 10, 4);
        assert!(l.contains("setpts=PTS+40.000/TB,subtitles=filename='"), "{l}");
        s.burn = Some(Burn { index: 0, text: true, file: Some(PathBuf::from("/m/a.srt")) });
        assert!(line_with(&s, &sw(&s), 0, 4).contains("subtitles='/m/a.srt'"));
    }
}
