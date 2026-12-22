// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a viewer of live television sees and hears, measured. Broadcasts are made here with FFmpeg as broadcasters make
//! them, a stand-in module hands them to the server as a tuner would, and the stream is fetched over HTTP as a player
//! fetches it. Then every picture and every sample of it is decoded and held to what a person notices:
//!
//! - a picture that stands still while the sound plays, at tune-in or after;
//! - sound out of step with the picture: the middle of the picture flashes and a tone beeps at the same instant;
//! - a hole in the picture or the sound, sound that jumps back, a black picture, silence where there was a tone.
//!
//! Nothing is ever played: FFmpeg decodes into numbers. The tests return early where there is no FFmpeg.

#![allow(clippy::unwrap_used)]

mod support;

use std::{
    collections::VecDeque,
    f64::consts::TAU,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};
use support::Server;
use wms_http::{Backoff, LiveOptions, LiveSource, ModuleBody, ModuleReader, PlayoutItem, ReadError};

/// A picture may stand still this long, in seconds, before a viewer sees it.
const STILL: f64 = 0.2;
/// The sound may be this much ahead of the picture, and behind it, before a viewer notices (EBU R37).
const AHEAD: f64 = 0.045;
const BEHIND: f64 = 0.125;
/// What may be missing, in seconds, before it is a fault.
struct Allowed {
    /// The picture, or its movement.
    picture: f64,
    /// The sound.
    sound: f64,
}
/// A file is there whole.
const FILE: Allowed = Allowed { picture: 0.02, sound: 0.05 };
/// A tuner's pictures and sound have times of their own, which are not all on one grid.
const TUNER: Allowed = Allowed { picture: 0.05, sound: 0.05 };
/// Samples a second of the sound that is measured.
const RATE: usize = 48_000;
/// The length of a transport packet.
const PACKET: usize = 188;
/// The PIDs FFmpeg gives the picture and the sound of a transport stream it makes.
const PICTURE: u16 = 0x100;
const SOUND: u16 = 0x101;

// ---- making broadcasts ----

/// FFmpeg's programs, and a folder for what they make.
struct Studio {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    folder: tempfile::TempDir,
}

/// A part of a broadcast: a moving test card whose middle flashes white for two pictures while a 1 kHz tone beeps.
struct Part<'a> {
    size: &'a str,
    /// Pictures a second, as a fraction.
    rate: (u32, u32),
    /// Pictures from one flash to the next: about 1.2 s, never a whole second, so that being out by a whole period can't
    /// look like being in step.
    period: u32,
    secs: u32,
    channels: &'a str,
    /// What encodes and wraps it.
    make: &'a [&'a str],
}

impl Studio {
    async fn open() -> Option<(Studio, Server)> {
        let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await;
        // Where one was named, as CI does, it has to be there: a check that leaves itself out proves nothing.
        assert!(tools.is_ok() || std::env::var_os("WMS_FFMPEG").is_none(), "the FFmpeg that was named isn't there");
        let (tools, server) = (tools.ok()?, Server::start_media().await?);
        let folder = tempfile::tempdir().unwrap();
        Some((Studio { ffmpeg: tools.ffmpeg, ffprobe: tools.ffprobe, folder }, server))
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn run(&self, args: &[&str]) {
        let mut command = Command::new(&self.ffmpeg);
        command.args(["-v", "error", "-y"]).args(args);
        let out = support::run_timed(command, 60);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// Makes a file from a picture and a sound source of FFmpeg's.
    fn make(&self, name: &str, picture: &str, sound: Option<&str>, secs: f64, make: &[&str]) -> PathBuf {
        let (to, secs) = (self.at(name), secs.to_string());
        let mut args = vec!["-f", "lavfi", "-i", picture];
        if let Some(sound) = sound {
            args.extend(["-f", "lavfi", "-i", sound]);
        }
        args.extend(["-t", &secs]);
        args.extend(make);
        args.push(to.to_str().unwrap());
        self.run(&args);
        to
    }

    /// Makes a part of a broadcast, as a transport stream.
    fn part(&self, name: &str, part: &Part<'_>) -> Vec<u8> {
        let (num, den) = part.rate;
        // The first flash comes half a period in, so none is lost where two parts meet.
        let (period, half) = (part.period, part.period / 2);
        let picture = format!(
            "testsrc2=size={}:rate={num}/{den},\
             drawbox=x=iw/3:y=ih*0.28:w=iw/3:h=ih*0.44:color=black:t=fill,\
             drawbox=x=iw/3:y=ih*0.28:w=iw/3:h=ih*0.44:color=white:t=fill:enable='lt(mod(n+{half},{period}),2)'",
            part.size
        );
        let every = format!("{period}*{den}/{num}");
        let sound = format!(
            "aevalsrc='if(lt(mod(t+{every}/2,{every}),0.06),0.8*sin(2*PI*1000*t),0)':s=48000:c={}",
            part.channels
        );
        let mut make = part.make.to_vec();
        // As little sound to a packet as FFmpeg will put in one.
        make.extend(["-pes_payload_size", "0", "-f", "mpegts"]);
        std::fs::read(self.make(&format!("{name}.ts"), &picture, Some(&sound), part.secs.into(), &make)).unwrap()
    }
}

const H264: [&str; 8] = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-sc_threshold", "0"];

/// H.264 with a keyframe every so many pictures, and these other options.
fn h264<'a>(keyframes: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    [&H264[..], &["-g", keyframes, "-keyint_min", keyframes], more].concat()
}

/// A packet's PID, and the time (90 kHz) of the picture or the sound that starts in it.
fn packet(p: &[u8]) -> (u16, Option<i64>) {
    let pid = u16::from(p[1] & 0x1f) << 8 | u16::from(p[2]);
    let at = if p[3] & 0x20 == 0 { 4 } else { 5 + usize::from(p[4]) };
    let time = (p[1] & 0x40 != 0).then(|| p.get(at..at + 14)).flatten().filter(|b| b[..3] == [0, 0, 1]).map(|b| {
        i64::from(b[9] >> 1 & 7) << 30
            | i64::from(b[10]) << 22
            | i64::from(b[11] >> 1) << 15
            | i64::from(b[12]) << 7
            | i64::from(b[13] >> 1)
    });
    (pid, time)
}

/// Sends each picture `lead` seconds before its sound, as a broadcaster's multiplex does. Only the order of the packets
/// changes.
fn picture_ahead(stream: &[u8], lead: f64) -> Vec<u8> {
    let mut order = Vec::new();
    let (mut picture, mut sound, mut before) = (0, 0, 0);
    for p in stream.chunks_exact(PACKET) {
        before = match packet(p) {
            (PICTURE, time) => {
                // Pictures are sent in the order they are decoded in, which the latest time so far keeps.
                picture = time.map_or(picture, |t| picture.max(t - (lead * 90_000.0) as i64));
                picture
            }
            (SOUND, time) => {
                sound = time.unwrap_or(sound);
                sound
            }
            _ => before,
        };
        order.push((before, p));
    }
    order.sort_by_key(|(time, _)| *time);
    order.into_iter().flat_map(|(_, p)| p).copied().collect()
}

/// The stream from where its picture reaches `secs`, which is where a tuner joins it.
fn joined_at(stream: &[u8], secs: f64) -> Vec<u8> {
    let mut first = None;
    let at = stream.chunks_exact(PACKET).position(|p| match packet(p) {
        (PICTURE, Some(time)) => time - *first.get_or_insert(time) >= (secs * 90_000.0) as i64,
        _ => false,
    });
    stream[at.unwrap() * PACKET..].to_vec()
}

/// A tuner's module: each opening of its stream gives the next of these broadcasts, and then there are no more.
#[derive(Debug, Clone, Default)]
struct Tuner(Arc<Mutex<(VecDeque<Vec<u8>>, bool)>>);

impl ModuleReader for Tuner {
    fn read_feature<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a wms_core::Viewer>,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<ModuleBody, ReadError>> + Send + 'a>> {
        let mut left = self.0.lock().unwrap();
        let next = left.0.pop_front();
        // It is asked again only once everything of the one before was converted.
        left.1 = next.is_none();
        let body = next.map(|bytes| Box::new(std::io::Cursor::new(bytes)) as ModuleBody);
        Box::pin(async move { body.ok_or(ReadError::NotFound) })
    }
}

// ---- watching ----

/// Pieces of two seconds that all stay, so that what is measured is the whole stream.
fn options() -> LiveOptions {
    LiveOptions {
        segment_sec: 2,
        start_over: true,
        preset: "ultrafast".into(),
        retry: Backoff { first: Duration::from_millis(50), max: Duration::from_millis(200) },
        ..LiveOptions::default()
    }
}

/// Fetches a playlist and its pieces as a player does. Gives the pieces between one break mark and the next, in order.
async fn fetch(server: &Server, base: &str) -> Vec<Vec<Piece>> {
    let (status, _, list) = server.send("GET", &format!("{base}playlist.m3u8"), &[]).await;
    assert_eq!(status, 200, "{list}");
    let mut runs = vec![Vec::new()];
    let mut secs = 0.0;
    for line in list.lines() {
        if line == "#EXT-X-DISCONTINUITY" {
            assert!(!runs[0].is_empty(), "a break before anything was shown: {list}");
            runs.push(Vec::new());
        } else if let Some(length) = line.strip_prefix("#EXTINF:") {
            secs = length.trim_end_matches(',').parse().unwrap();
        } else if line.starts_with("segments/") {
            let (status, _, bytes) = server.send_bytes("GET", &format!("{base}{line}"), &[]).await;
            assert_eq!(status, 200, "{line}");
            runs.last_mut().unwrap().push(Piece { secs, bytes: bytes.to_vec() });
        }
    }
    runs
}

struct Piece {
    /// How long the playlist says it is.
    secs: f64,
    bytes: Vec<u8>,
}

/// How long the playlist says these pieces are.
fn length(pieces: &[Piece]) -> f64 {
    pieces.iter().map(|p| p.secs).sum()
}

/// Has the server play what a tuner gives, and fetches all of it.
async fn tune(server: &Server, broadcasts: Vec<Vec<u8>>, options: &LiveOptions) -> Vec<Vec<Piece>> {
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    let tuner = Tuner(Arc::new(Mutex::new((broadcasts.into(), false))));
    server.app.with_module_reader(Arc::new(tuner.clone()));
    let source = LiveSource::Feature { name: "tv.tuner".into(), route: "/stream/one".into() };
    let started = server.app.start_live(&viewer, source, options).await.unwrap();
    assert!(started.has_video);
    until(|| async { tuner.0.lock().unwrap().1 }).await;
    let base = started.url.unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let runs = fetch(server, &base).await;
    server.app.stop_stream(viewer.session, &started.id).await;
    runs
}

/// Waits for something, for a minute at most.
async fn until<F: Future<Output = bool>>(ready: impl Fn() -> F) {
    for _ in 0..600 {
        if ready().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("it never got there");
}

// ---- measuring ----

/// What a stretch of a stream holds, once decoded. Times are in seconds from its start.
#[derive(Debug, Default)]
struct Measured {
    /// Each picture: its time, and how bright its middle is (0 to 255).
    pictures: Vec<(f64, u32)>,
    /// Where a picture stands still, and for how long.
    stills: Vec<(f64, f64)>,
    /// Where a picture is black, and for how long.
    black: Vec<(f64, f64)>,
    /// The sound: one sample of each instant, silence where there is none.
    sound: Vec<f32>,
    /// Packets of the picture and of the sound as they come: their time and length.
    picture_packets: Vec<(f64, f64)>,
    sound_packets: Vec<(f64, f64)>,
}

/// The number after `name` in a line FFmpeg wrote.
fn number(line: &str, name: &str) -> Option<f64> {
    let rest = line.split_once(name)?.1.trim_start();
    rest.split(|c: char| c.is_whitespace() || c == ']').next()?.parse().ok()
}

impl Studio {
    /// Decodes a stretch of a stream into numbers.
    fn measure(&self, pieces: &[Piece]) -> Measured {
        let file = tempfile::Builder::new().suffix(".ts").tempfile_in(self.folder.path()).unwrap();
        let bytes: Vec<u8> = pieces.iter().flat_map(|p| p.bytes.iter().copied()).collect();
        std::fs::write(file.path(), bytes).unwrap();
        self.measure_file(file.path())
    }

    fn measure_file(&self, file: &Path) -> Measured {
        // What the filters find is written picture by picture. The log would not do: its lines run into one another.
        let filters = "freezedetect=n=0.001:d=0.1,blackdetect=d=0.1:pix_th=0.05,crop=iw/5:ih/4,\
                       scale=16:16:flags=area,format=gray,signalstats,metadata=mode=print:file=-";
        let samples = tempfile::NamedTempFile::new_in(self.folder.path()).unwrap();
        let mut command = Command::new(&self.ffmpeg);
        command.args(["-v", "error", "-y", "-i"]).arg(file);
        command.args(["-map", "0:v:0", "-fps_mode", "passthrough", "-vf", filters, "-f", "null", "-"]);
        // Both in one go, so that they have the same start.
        command.args(["-map", "0:a:0", "-ac", "1", "-af"]);
        command.arg(format!("aresample={RATE}:async=1:min_hard_comp=0.01:first_pts=0"));
        command.args(["-f", "f32le"]).arg(samples.path());
        let out = support::run_timed(command, 60);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut m = Measured::default();
        let mut now = 0.0;
        for line in String::from_utf8(out.stdout).unwrap().lines() {
            if let Some(time) = number(line, "pts_time:") {
                now = time;
            } else if let Some(bright) = number(line, "signalstats.YAVG=") {
                m.pictures.push((now, bright as u32));
            } else if let Some(start) = number(line, "freeze_start=") {
                m.stills.push((start, f64::INFINITY));
            } else if let Some(length) = number(line, "freeze_duration=") {
                m.stills.last_mut().unwrap().1 = length;
            } else if let Some(start) = number(line, "black_start=") {
                m.black.push((start, f64::INFINITY));
            } else if let Some(end) = number(line, "black_end=") {
                let last = m.black.last_mut().unwrap();
                last.1 = end - last.0;
            }
        }
        // What still goes on at the end lasts until there.
        let end = m.pictures.last().map_or(0.0, |p| p.0);
        for (start, length) in m.stills.iter_mut().chain(&mut m.black) {
            *length = length.min(end - *start);
        }
        let sound = std::fs::read(samples.path()).unwrap();
        m.sound = sound.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();

        let mut command = Command::new(&self.ffprobe);
        command.args(["-v", "error", "-show_entries", "packet=codec_type,pts_time,duration_time"]);
        command.args(["-of", "csv=p=0"]).arg(file);
        let out = support::run_timed(command, 60);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut fields = line.split(',');
            let of = fields.next();
            let mut next = || fields.next().and_then(|f| f.parse::<f64>().ok()).unwrap_or(0.0);
            let packet = (next(), next());
            match of {
                Some("video") => m.picture_packets.push(packet),
                Some("audio") => m.sound_packets.push(packet),
                _ => {}
            }
        }
        m.picture_packets.sort_by(|a, b| a.0.total_cmp(&b.0));
        m
    }
}

/// The longest stretch with nothing between one packet and the next.
fn hole(packets: &[(f64, f64)]) -> f64 {
    packets.windows(2).map(|w| w[1].0 - (w[0].0 + w[0].1)).fold(0.0, f64::max)
}

impl Measured {
    /// When the middle of the picture lights up.
    fn flashes(&self) -> Vec<f64> {
        let lit = |p: &(f64, u32)| p.1 > 120;
        self.pictures.windows(2).filter(|w| !lit(&w[0]) && lit(&w[1])).map(|w| w[1].0).collect()
    }

    /// When a tone starts after a silence.
    fn beeps(&self) -> Vec<f64> {
        let mut found = Vec::new();
        let mut quiet = 0;
        for (n, sample) in self.sound.iter().enumerate() {
            if sample.abs() > 0.2 {
                if quiet > RATE / 10 {
                    found.push(n as f64 / RATE as f64);
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        found
    }

    /// How far the sound is behind the picture at each flash (less than 0: ahead of it).
    fn steps(&self) -> Vec<f64> {
        let beeps = self.beeps();
        let near = |flash: f64| beeps.iter().map(|b| b - flash).min_by(|a, b| a.abs().total_cmp(&b.abs()));
        // The very ends may hold a flash whose beep was cut off.
        let end = self.pictures.last().map_or(0.0, |p| p.0) - 0.2;
        self.flashes().into_iter().filter(|f| *f > 0.2 && *f < end).filter_map(near).collect()
    }

    /// How loud the sound is, from 0 to 1, over a stretch.
    fn loudness(&self, from: f64, to: f64) -> f64 {
        let part = self.stretch(from, to);
        (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len().max(1) as f64).sqrt()
    }

    fn stretch(&self, from: f64, to: f64) -> &[f32] {
        let at = |secs: f64| ((secs.max(0.0) * RATE as f64) as usize).min(self.sound.len());
        &self.sound[at(from)..at(to)]
    }

    /// Which of these tones is heard over a stretch, if one is: nearly all of the sound is it.
    fn tone(&self, from: f64, to: f64, of: &[u32]) -> Option<u32> {
        let part = self.stretch(from, to);
        let power = part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len().max(1) as f64;
        of.iter().copied().find(|hz| {
            let turn = TAU * f64::from(*hz) / RATE as f64;
            let sum = part.iter().enumerate().fold((0.0, 0.0), |(c, s), (n, x)| {
                let (sin, cos) = (turn * n as f64).sin_cos();
                (c + f64::from(*x) * cos, s + f64::from(*x) * sin)
            });
            let of_tone = 2.0 * (sum.0.powi(2) + sum.1.powi(2)) / (part.len().max(1) as f64).powi(2);
            power > 1e-5 && of_tone > 0.8 * power
        })
    }

    /// What a viewer would notice, in words; nothing when all is well.
    fn faults(&self, allowed: &Allowed) -> Vec<String> {
        let mut faults = Vec::new();
        let (Some(picture), Some(sound)) = (self.picture_packets.first(), self.sound_packets.first()) else {
            return vec!["no picture or no sound".into()];
        };
        let apart = sound.0 - picture.0;
        if apart.abs() > 0.1 {
            faults.push(format!("the sound starts {apart:.3} s after the picture"));
        }
        let end = |p: &[(f64, f64)]| p.iter().map(|p| p.0 + p.1).fold(0.0, f64::max);
        let short = end(&self.sound_packets) - end(&self.picture_packets);
        if !(-0.1..=0.3).contains(&short) {
            faults.push(format!("the sound ends {short:.3} s after the picture"));
        }
        for (start, length) in &self.stills {
            if *length > STILL.max(allowed.picture) {
                faults.push(format!("the picture stands still for {length:.2} s at {start:.2} s"));
            }
        }
        for (start, length) in self.black.iter().filter(|b| b.1 > 0.1) {
            faults.push(format!("the picture is black for {length:.2} s at {start:.2} s"));
        }
        let (no_picture, no_sound) = (hole(&self.picture_packets), hole(&self.sound_packets));
        if no_picture > allowed.picture {
            faults.push(format!("{no_picture:.3} s without a picture"));
        }
        if no_sound > allowed.sound {
            faults.push(format!("{no_sound:.3} s without sound"));
        }
        let back = self.sound_packets.windows(2).map(|w| w[0].0 - w[1].0).fold(0.0, f64::max);
        if back > 0.05 {
            faults.push(format!("the sound goes back {back:.3} s"));
        }
        faults
    }

    /// The same, for a broadcast whose picture flashes with its beeps: every flash has its beep, in step.
    fn faults_in_step(&self, allowed: &Allowed, flashes: usize) -> Vec<String> {
        let mut faults = self.faults(allowed);
        let steps = self.steps();
        if steps.len() < flashes {
            faults.push(format!("{} flashes with a beep, not {flashes}", steps.len()));
        }
        if steps.iter().any(|d| !(-AHEAD..=BEHIND).contains(d)) {
            faults.push(format!("the sound is out of step: {steps:.3?} s behind the picture"));
        }
        faults
    }
}

const NONE: [&str; 0] = [];

// ---- the checks ----

/// The measures notice what a viewer would, or the checks below prove nothing.
#[tokio::test]
async fn the_measures_notice_what_is_wrong() {
    let Some((studio, _server)) = Studio::open().await else { return };
    let make = h264("25", &["-c:a", "aac"]);
    let card = Part { size: "320x180", rate: (25, 1), period: 30, secs: 5, channels: "stereo", make: &make };
    studio.part("good", &card);
    let good = studio.at("good.ts");
    let measured = studio.measure_file(&good);
    assert_eq!(measured.faults_in_step(&FILE, 3), NONE);

    let bent = |name: &str, filters: &[&str]| {
        let to = studio.at(name);
        let mut args = vec!["-i", good.to_str().unwrap()];
        args.extend(filters);
        args.extend(["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", to.to_str().unwrap()]);
        studio.run(&args);
        studio.measure_file(&to).faults_in_step(&FILE, 3).join("; ")
    };
    for (name, filters, want) in [
        ("still.ts", &["-vf", "loop=loop=20:size=1:start=50,setpts=N/25/TB"][..], "stands still for 0."),
        ("late.ts", &["-af", "adelay=200:all=1"], "out of step: [0.1"),
        ("early.ts", &["-af", "atrim=start=0.1,asetpts=N/SR/TB"], "out of step: [-0.1"),
        ("black.ts", &["-vf", "drawbox=color=black:t=fill:enable='between(t,2,3)'"], "is black"),
        ("silent.ts", &["-af", "volume=0"], "0 flashes with a beep"),
        ("hole.ts", &["-af", "aselect='not(between(t,2,3))'"], "s without sound"),
        ("dropped.ts", &["-vf", "select='not(between(t,2,3))'", "-fps_mode", "vfr"], "s without a picture"),
    ] {
        let faults = bent(name, filters);
        assert!(faults.contains(want), "{name}: {want:?} isn't in {faults:?}");
    }
}

/// A tuner joins a broadcast part way through a group of pictures, and the picture is sent a second ahead of its sound,
/// so the first sound comes long before the first picture anything can decode. The stream starts with a moving picture
/// and its sound together.
#[tokio::test]
async fn a_tune_in_starts_with_a_moving_picture_in_step_with_its_sound() {
    let Some((studio, server)) = Studio::open().await else { return };
    let make = h264("50", &["-bf", "2", "-c:a", "mp2", "-b:a", "192k"]);
    let card = Part { size: "320x180", rate: (25, 1), period: 30, secs: 10, channels: "stereo", make: &make };
    let broadcast = picture_ahead(&studio.part("broadcast", &card), 1.0);
    // The next keyframe is 1.2 s after where it is joined, at 4 s.
    let runs = tune(&server, vec![joined_at(&broadcast, 2.8)], &options()).await;
    assert_eq!(runs.len(), 1);
    let measured = studio.measure(&runs[0]);
    assert_eq!(measured.faults_in_step(&TUNER, 4), NONE);
    assert!((5.5..=6.5).contains(&length(&runs[0])), "from 4 s to 10 s: {:.2} s", length(&runs[0]));
}

/// Interlaced MPEG-2 with 5.1 sound in AC-3, as many stations send it. The two halves of each picture are not of the same
/// instant; what comes out shows whole pictures, with sound in stereo.
#[tokio::test]
async fn an_interlaced_station_comes_out_as_whole_pictures() {
    let Some((studio, server)) = Studio::open().await else { return };
    let make = [
        "-vf",
        "interlace=scan=tff:lowpass=off",
        "-c:v",
        "mpeg2video",
        "-b:v",
        "4M",
        "-g",
        "30",
        "-bf",
        "2",
        "-flags",
        "+ildct+ilme",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "ac3",
    ];
    // Twice the pictures go in: each two become one.
    let card = Part { size: "704x480", rate: (60_000, 1001), period: 72, secs: 8, channels: "5.1", make: &make };
    let broadcast = picture_ahead(&studio.part("station", &card), 0.8);
    let runs = tune(&server, vec![joined_at(&broadcast, 0.5)], &options()).await;
    let measured = studio.measure(&runs[0]);
    assert_eq!(measured.faults_in_step(&TUNER, 5), NONE);
    // FFmpeg looks at every picture for the comb that two instants in one leave.
    let combed = |file: &Path| {
        let mut command = Command::new(&studio.ffmpeg);
        command.args(["-hide_banner", "-nostats", "-i"]).arg(file).args(["-map", "0:v:0", "-vf", "idet"]);
        command.args(["-f", "null", "-"]);
        let out = support::run_timed(command, 60);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        let line = said.lines().rfind(|l| l.contains("Multi frame detection:")).unwrap();
        let count = |name| number(line, name).unwrap();
        (count("TFF:") + count("BFF:"), count("Progressive:"))
    };
    let came = studio.at("came.ts");
    std::fs::write(&came, runs[0].iter().flat_map(|p| p.bytes.clone()).collect::<Vec<u8>>()).unwrap();
    let (before, after) = (combed(&studio.at("station.ts")), combed(&came));
    assert!(before.0 > before.1, "the station is interlaced: {before:?}");
    assert!(after.0 * 10.0 < after.1, "what comes out isn't: {after:?}");
}

/// A commercial break on the same streams, with the sound going from 5.1 to stereo and back. The sound goes on in step
/// with the picture: never back in time, never bunched up.
#[tokio::test]
async fn the_sound_keeps_in_step_when_a_break_changes_its_layout() {
    let Some((studio, server)) = Studio::open().await else { return };
    let part = |name, secs, channels, offset| {
        let make = h264("30", &["-c:a", "ac3", "-output_ts_offset", offset]);
        studio.part(name, &Part { size: "320x180", rate: (30_000, 1001), period: 36, secs, channels, make: &make })
    };
    let broadcast =
        [part("show", 5, "5.1", "0"), part("break", 4, "stereo", "5"), part("again", 5, "5.1", "9")].concat();
    let runs = tune(&server, vec![broadcast], &options()).await;
    let measured = studio.measure(&runs[0]);
    assert_eq!(measured.faults_in_step(&Allowed { picture: 0.1, ..TUNER }, 10), NONE);
    assert!((13.4..=14.4).contains(&length(&runs[0])), "{:.2} s of 14", length(&runs[0]));
    for (n, piece) in runs[0].iter().enumerate() {
        let sounds = studio.measure(std::slice::from_ref(piece)).sound_packets.len() as f64;
        // Sound in AAC comes in pieces of 1024 samples: 46.9 a second.
        let want = piece.secs * RATE as f64 / 1024.0;
        assert!((sounds - want).abs() < 8.0, "piece {n}: {sounds} sounds in {:.2} s, not {want:.0}", piece.secs);
    }
}

/// A commercial break from another feed: other streams, another service, a clock of its own, another picture size and
/// frame rate, joined part way through a group of pictures, and no sound for its first half second. It is shown, and the
/// programme comes back after it.
#[tokio::test]
async fn a_break_on_other_streams_is_shown_and_the_programme_comes_back() {
    let Some((studio, server)) = Studio::open().await else { return };
    let programme = |name, offset| {
        let make = h264("30", &["-c:a", "aac", "-output_ts_offset", offset]);
        let rate = (60_000, 1001);
        studio.part(name, &Part { size: "320x180", rate, period: 72, secs: 5, channels: "5.1", make: &make })
    };
    let other = ["-mpegts_service_id", "7", "-mpegts_pmt_start_pid", "0x400", "-mpegts_start_pid", "0x300"];
    let more = [&["-c:a", "aac", "-af", "atrim=start=0.5", "-output_ts_offset", "5000"][..], &other].concat();
    let make = h264("30", &more);
    let card = Part { size: "428x240", rate: (30_000, 1001), period: 36, secs: 5, channels: "stereo", make: &make };
    let broadcast = [programme("show", "0"), studio.part("break", &card), programme("again", "10")].concat();
    let runs = tune(&server, vec![broadcast], &options()).await;
    assert_eq!(runs.len(), 1);
    let measured = studio.measure(&runs[0]);
    // The break has no sound for its first half second; nothing else is missing.
    assert_eq!(measured.faults_in_step(&Allowed { picture: 0.1, sound: 0.55 }, 11), NONE);
    assert!((14.0..=15.5).contains(&length(&runs[0])), "{:.2} s of 15", length(&runs[0]));
    // Each at its own frame rate: 300 pictures, 150 and 300.
    let shown = measured.pictures.len();
    assert!((720..=760).contains(&shown), "{shown} pictures of 750");
}

/// The frame rate goes up from a 29.97 advert to a 59.94 programme on the same streams. Every picture is kept.
#[tokio::test]
async fn a_faster_programme_after_a_slow_advert_keeps_its_pictures() {
    let Some((studio, server)) = Studio::open().await else { return };
    let part = |name, rate, period, offset| {
        let make = h264("60", &["-c:a", "ac3", "-output_ts_offset", offset]);
        studio.part(name, &Part { size: "320x180", rate, period, secs: 5, channels: "stereo", make: &make })
    };
    let broadcast = [part("advert", (30_000, 1001), 36, "0"), part("show", (60_000, 1001), 72, "5")].concat();
    let runs = tune(&server, vec![broadcast], &options()).await;
    let measured = studio.measure(&runs[0]);
    assert_eq!(measured.faults_in_step(&Allowed { picture: 0.1, ..TUNER }, 7), NONE);
    let shown = measured.pictures.iter().filter(|p| p.0 > 5.5).count();
    assert!((255..=275).contains(&shown), "{shown} pictures in the programme's last 4.5 s, not 270");
}

/// A tuner's stream that is cut and opened again, part way through a group of pictures both times. The playlist marks the
/// break, and each side of it is whole.
#[tokio::test]
async fn both_sides_of_a_cut_are_whole() {
    let Some((studio, server)) = Studio::open().await else { return };
    // Sound starts at the first whole packet of it after the picture. FFmpeg puts a quarter of a second of near silence in
    // AAC into one, which no station does, and AC-3 is the same size loud or silent.
    let make = h264("50", &["-c:a", "ac3"]);
    let card = Part { size: "320x180", rate: (25, 1), period: 30, secs: 8, channels: "stereo", make: &make };
    let broadcast = studio.part("broadcast", &card);
    let runs = tune(&server, vec![joined_at(&broadcast, 0.7), joined_at(&broadcast, 2.7)], &options()).await;
    assert_eq!(runs.len(), 2, "one break");
    for run in &runs {
        assert_eq!(studio.measure(run).faults_in_step(&TUNER, 2), NONE);
    }
}

/// Plays library titles one after another, and gives what the server made when `ready` says so.
async fn play_out(
    server: &Server,
    items: Vec<PlayoutItem>,
    options: &LiveOptions,
    change_after: Option<f64>,
    total: f64,
) -> Vec<Vec<Piece>> {
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    let started = server.app.start_live(&viewer, LiveSource::Playout { items }, options).await.unwrap();
    let base = started.url.unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let list = format!("{base}playlist.m3u8");
    let made = |secs: f64| {
        let list = &list;
        async move {
            let (_, _, text) = server.send("GET", list, &[]).await;
            let lengths = text.lines().filter_map(|l| l.strip_prefix("#EXTINF:"));
            lengths.filter_map(|l| l.trim_end_matches(',').parse::<f64>().ok()).sum::<f64>() >= secs
        }
    };
    if let Some(secs) = change_after {
        until(|| made(secs)).await;
        assert!(server.app.change_live(viewer.session, &started.id, Some(90)));
    }
    until(|| made(total)).await;
    let runs = fetch(server, &base).await;
    server.app.stop_stream(viewer.session, &started.id).await;
    runs
}

/// A channel of library titles that are unlike each other: one joined part way through a group of pictures, one with
/// another codec, an odd size, another frame rate and sound in mono, one with no sound at all, and another joined at its
/// start. The playlist marks every join, and each title is whole: its picture moves, its own sound is heard, both start
/// and end together, and it is as long as it should be.
#[tokio::test]
async fn titles_unlike_each_other_follow_on_a_channel() {
    let Some((studio, server)) = Studio::open().await else { return };
    let make = h264("50", &["-c:a", "aac"]);
    let sine = |hz: u32, rate: u32| format!("sine=frequency={hz}:sample_rate={rate}");
    let card = "testsrc2=size=320x180:rate=25";
    let film = studio.make("film.mkv", card, Some(&sine(440, 48_000)), 8.0, &make);
    let old = ["-c:v", "mpeg4", "-q:v", "4", "-c:a", "mp3", "-ac", "1"];
    let short = studio.make("short.mkv", "testsrc2=size=214x120:rate=24000/1001", Some(&sine(880, 44_100)), 3.0, &old);
    let silent = studio.make("silent.mp4", "testsrc2=size=160x120:rate=30", None, 3.0, &H264);
    let last = studio.make("last.mkv", card, Some(&sine(660, 48_000)), 4.0, &make);
    let from = |path: &Path, start_sec| PlayoutItem { path: path.to_path_buf(), start_sec };
    let items = vec![from(&film, 3.3), from(&short, 0.0), from(&silent, 0.0), from(&last, 0.0)];
    let runs = play_out(&server, items, &options(), None, 14.5).await;
    assert_eq!(runs.len(), 4, "a break between every two titles");
    for (run, (secs, tone)) in runs.iter().zip([(4.7, Some(440)), (3.0, Some(880)), (3.0, None), (4.0, Some(660))]) {
        let measured = studio.measure(run);
        assert_eq!(measured.faults(&FILE), NONE, "the title of {tone:?}");
        assert!((length(run) - secs).abs() < 0.15, "{:.2} s of {secs}", length(run));
        for at in 0..2 {
            let (from, to) = (0.2 + f64::from(at), 1.2 + f64::from(at));
            assert_eq!(measured.tone(from, to, &[440, 660, 880]), tone, "from {from} s");
        }
        if tone.is_none() {
            assert!(measured.loudness(0.0, secs) < 0.001, "silence");
        }
    }
}

/// The height of the picture is changed while a channel plays. The title goes on from where it was: nothing of it is
/// shown again and nothing is missed.
#[tokio::test]
async fn a_change_of_height_goes_on_where_the_title_was() {
    let Some((studio, server)) = Studio::open().await else { return };
    // The tone changes every second, so that what is heard says where in the title it is.
    let tones = [400, 500, 600, 700, 800, 900, 1000, 1100];
    let sound = "aevalsrc='0.5*sin(2*PI*(400+100*floor(t))*t)':s=48000:c=stereo";
    let make = h264("25", &["-c:a", "aac"]);
    let film = studio.make("film.mkv", "testsrc2=size=320x180:rate=25", Some(sound), 8.0, &make);
    let options = LiveOptions { segment_sec: 1, start_burst_sec: 1, ..options() };
    let runs = play_out(&server, vec![PlayoutItem { path: film, start_sec: 0.0 }], &options, Some(3.0), 7.8).await;
    assert_eq!(runs.len(), 2, "one break");
    let mut heard = Vec::new();
    for run in &runs {
        let measured = studio.measure(run);
        assert_eq!(measured.faults(&FILE), NONE);
        heard.extend((0..length(run).round() as u32).map(|s| {
            let from = f64::from(s);
            measured.tone(from + 0.2, from + 0.8, &tones).unwrap_or(0)
        }));
    }
    assert_eq!(heard, tones);
}

/// A film that is converted as it plays, with two tracks of sound. The track that was asked for is the one that is heard,
/// in step with the picture, for as long as the film is.
#[tokio::test]
async fn a_converted_film_plays_the_chosen_track_in_step() {
    let Some((studio, server)) = Studio::open().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    // The first track is one long tone. The second beeps when the picture flashes.
    let make = h264("50", &["-c:a", "ac3"]);
    let card = Part { size: "320x180", rate: (25, 1), period: 30, secs: 6, channels: "stereo", make: &make };
    studio.part("beeps", &card);
    let (beeps, film) = (studio.at("beeps.ts"), studio.at("film.mkv"));
    let mut args =
        vec!["-i", beeps.to_str().unwrap(), "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=6"];
    args.extend(["-map", "0:v", "-map", "1:a", "-map", "0:a", "-c:v", "copy", "-c:a", "ac3", film.to_str().unwrap()]);
    studio.run(&args);
    let path = film.to_string_lossy().into_owned();
    let id = server.db.write(move |tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
             VALUES (1, 'movie', 'f', 'Made Film', 'made film', 6000, 0, 0)",
            [],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
            wms_db::rusqlite::params![id, path],
        )?;
        Ok::<_, wms_library::Error>(id)
    });
    let id = id.await.unwrap();
    let (_, _, profiles) = server.raw("GET", "/api/v2/playback/profiles", Some(token.expose()), None).await;
    let profiles: Value = serde_json::from_str(&profiles).unwrap();
    let web = profiles["profiles"].as_array().unwrap().iter().find(|p| p["id"] == "web").unwrap();
    for track in [0, 1] {
        let body = json!({ "device": web["device"], "forceTranscode": true, "audioTrack": track }).to_string();
        let to = format!("/api/v2/items/{id}/playback");
        let (status, _, played) =
            server.raw("POST", &to, Some(token.expose()), Some(("application/json", &body))).await;
        assert_eq!(status, 201, "{played}");
        let played: Value = serde_json::from_str(&played).unwrap();
        let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
        let (status, _, list) = server.send("GET", &format!("{base}playlist.m3u8"), &[]).await;
        assert_eq!(status, 200, "{list}");
        // What a player joins together: the head of the file, then every piece.
        let head = list.lines().find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\"")?.strip_suffix('"'));
        let mut bytes = Vec::new();
        for piece in head.into_iter().chain(list.lines().filter(|l| !l.starts_with('#') && !l.is_empty())) {
            let (status, _, part) = server.send_bytes("GET", &format!("{base}{piece}"), &[]).await;
            assert_eq!(status, 200, "{piece}");
            bytes.extend_from_slice(&part);
        }
        let came = studio.at("came.mp4");
        std::fs::write(&came, bytes).unwrap();
        let measured = studio.measure_file(&came);
        if track == 0 {
            assert_eq!(measured.faults(&FILE), NONE);
            assert_eq!(measured.tone(1.0, 5.0, &[440, 1000]), Some(440));
        } else {
            assert_eq!(measured.faults_in_step(&FILE, 4), NONE);
            let beep = measured.beeps()[1];
            assert_eq!(measured.tone(beep, beep + 0.05, &[440, 1000]), Some(1000));
        }
        let end = measured.pictures.last().unwrap().0;
        assert!((5.8..=6.1).contains(&end), "{end:.2} s of 6");
    }
}
