// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `hardware --test`: encodes a film and a channel with each encoder that works here and with the processor, and
//! says how long each took to start and what came out: whether sound and picture start together, whether the
//! picture stands still at the start, and how long the segment is. What it prints is meant to be pasted whole
//! into an issue. The pictures come from FFmpeg's own test sources, so nothing needs to be installed.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::devices::GpuDevice;
use super::encoders::{HW_ENCODERS, HwEncoder, HwStatus, render_nodes};
use crate::machine::exec;

/// The total of the still-picture durations FFmpeg's `freezedetect` reports; it may report more than one.
pub fn freeze_total(log: &str) -> f64 {
    let Ok(re) = regex_lite::Regex::new(r"freeze_duration: ?([0-9.]+)") else { return 0.0 };
    re.captures_iter(log).filter_map(|c| c.get(1)?.as_str().parse::<f64>().ok()).sum()
}

/// Reads `ffprobe -show_entries packet=pts_time,duration_time -of csv=p=0` into the first picture time and the end
/// of the last packet.
pub fn parse_packet_times(csv: &str) -> Option<(f64, f64)> {
    let (mut first, mut last): (Option<f64>, f64) = (None, 0.0);
    for line in csv.lines() {
        let (pts, dur) = line.trim().split_once(',').unwrap_or((line.trim(), ""));
        let Ok(p) = pts.parse::<f64>() else { continue };
        let d = dur.trim_end_matches(',').parse::<f64>().unwrap_or(0.0);
        first = Some(first.map_or(p, |f| f.min(p)));
        last = last.max(p + d);
    }
    first.map(|f| (f, last))
}

/// The ffprobe that goes with an ffmpeg: its neighbour, or the one on the search path.
pub fn ffprobe_for(ffmpeg: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };
    ffmpeg.parent().map(|p| p.join(name)).filter(|p| p.exists()).or_else(|| exec::find_on_path("ffprobe"))
}

fn ffmpeg_run(ffmpeg: &Path, args: &[String], limit: Duration) -> Result<exec::Output, String> {
    match exec::run_command(Command::new(ffmpeg).args(args), "FFmpeg", limit) {
        Ok(o) if o.success => Ok(o),
        Ok(o) => Err(o.stderr.trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

fn strings(a: &[&str]) -> Vec<String> {
    a.iter().map(ToString::to_string).collect()
}

/// Makes the film and the channel's recording the check plays: a moving picture and a beep every second, so a
/// picture standing still and sound out of step both show.
pub fn make_clips(ffmpeg: &Path, dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let (film, live) = (dir.join("film.mkv"), dir.join("channel.ts"));
    let limit = Duration::from_secs(300);
    let mut a = strings(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=1920x1080:r=25:d=20",
        "-f",
        "lavfi",
        "-i",
        "sine=f=1000:b=4:d=20:r=48000",
    ]);
    a.extend(strings(&[
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-g",
        "50",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
    ]));
    a.push(film.to_string_lossy().into_owned());
    ffmpeg_run(ffmpeg, &a, limit).map_err(|e| format!("the movie: {e}"))?;
    // A broadcast's: interlaced (fields from 50 a second), a keyframe every 4 s, MPEG audio.
    let mut b = strings(&[
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=1920x1080:r=50:d=20,tinterlace=mode=interleave_top,setfield=tff",
        "-f",
        "lavfi",
        "-i",
        "sine=f=1000:b=4:d=20:r=48000",
    ]);
    b.extend(strings(&[
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-flags",
        "+ildct+ilme",
        "-x264-params",
        "tff=1",
        "-g",
        "100",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "mp2",
        "-b:a",
        "192k",
        "-f",
        "mpegts",
    ]));
    b.push(live.to_string_lossy().into_owned());
    ffmpeg_run(ffmpeg, &b, limit).map_err(|e| format!("the channel: {e}"))?;
    Ok((film, live))
}

/// The FFmpeg options for the first four seconds of `clip` brought to 720 lines with this encoder (`None` is the
/// processor). `interlaced` adds the deinterlacer a channel needs; `seek` joins the recording that many seconds in.
pub fn convert_args(
    clip: &Path,
    out: &Path,
    enc: Option<&HwEncoder>,
    vaapi: &str,
    qsv: &str,
    interlaced: bool,
    seek: f64,
) -> Vec<String> {
    let mut a = strings(&["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    let mut vf: Vec<String> = Vec::new();
    if interlaced {
        vf.push("bwdif=mode=send_frame:parity=auto:deint=interlaced".into());
    }
    vf.push("scale=-2:720".into());
    let mut codec: Vec<String> = Vec::new();
    match enc.map(|e| e.vendor) {
        None => codec.extend(strings(&["-c:v", "libx264", "-preset", "veryfast", "-crf", "21", "-pix_fmt", "yuv420p"])),
        Some("vaapi") => {
            a.extend(["-vaapi_device".to_string(), vaapi.to_string()]);
            vf.push("format=nv12".into());
            vf.push("hwupload".into());
            codec.extend(strings(&["-c:v", "h264_vaapi", "-qp", "23"]));
        }
        Some(v) => {
            if v == "intel" && !qsv.is_empty() && qsv != super::encoders::DEFAULT_VAAPI_DEVICE {
                a.extend(["-init_hw_device".to_string(), format!("qsv=qs:hw,child_device={qsv}")]);
            }
            vf.push("format=nv12".into());
            match v {
                "nvidia" => codec.extend(strings(&["-c:v", "h264_nvenc", "-cq", "23"])),
                "intel" => codec.extend(strings(&["-c:v", "h264_qsv", "-global_quality", "23"])),
                "amd" => codec.extend(strings(&["-c:v", "h264_amf", "-quality", "balanced"])),
                _ => codec.extend(strings(&["-c:v", "h264_videotoolbox", "-q:v", "60"])),
            }
        }
    }
    if seek > 0.0 {
        a.extend(["-ss".to_string(), format!("{seek}")]);
    }
    a.extend(["-i".to_string(), clip.to_string_lossy().into_owned(), "-t".to_string(), "4".to_string()]);
    a.extend(strings(&["-map", "0:v:0", "-map", "0:a:0", "-vf"]));
    a.push(vf.join(","));
    a.extend(codec);
    a.extend(strings(&["-c:a", "aac", "-b:a", "128k", "-f", "mpegts"]));
    a.push(out.to_string_lossy().into_owned());
    a
}

/// Reads a segment: where its picture starts against its sound, how long its picture stands still, and how long
/// it is.
pub fn segment_facts(ffmpeg: &Path, ffprobe: Option<&Path>, seg: &Path) -> String {
    let times = |sel: &str| -> Option<(f64, f64)> {
        let p = ffprobe?;
        let o = exec::run(
            &p.to_string_lossy(),
            &[
                "-v",
                "error",
                "-select_streams",
                sel,
                "-show_entries",
                "packet=pts_time,duration_time",
                "-of",
                "csv=p=0",
                &seg.to_string_lossy(),
            ],
            Duration::from_secs(60),
        )
        .ok()?;
        parse_packet_times(&o.stdout)
    };
    let v = times("v:0");
    let a = times("a:0");
    let mut facts = Vec::new();
    if let (Some((v0, _)), Some((a0, _))) = (v, a) {
        facts.push(format!("A/V {:+.3}s", v0 - a0));
    }
    let still = exec::run(
        &ffmpeg.to_string_lossy(),
        &[
            "-hide_banner",
            "-nostdin",
            "-loglevel",
            "info",
            "-i",
            &seg.to_string_lossy(),
            "-map",
            "0:v:0",
            "-vf",
            "freezedetect=n=0.001:d=0.3",
            "-f",
            "null",
            "-",
        ],
        Duration::from_secs(60),
    )
    .map_or(0.0, |o| freeze_total(&o.stderr));
    facts.push(format!("still {still:.2}s"));
    if let Some((v0, v1)) = v {
        facts.push(format!("seg {:.2}s", v1 - v0));
    }
    facts.join("  ")
}

/// One timed conversion: how long the first segment took, and what came out.
#[allow(clippy::too_many_arguments)]
fn timed(
    ffmpeg: &Path,
    ffprobe: Option<&Path>,
    dir: &Path,
    clip: &Path,
    enc: Option<&HwEncoder>,
    vaapi: &str,
    qsv: &str,
    interlaced: bool,
    seek: f64,
    tag: &str,
) -> String {
    let out = dir.join(format!("{tag}.ts"));
    let args = convert_args(clip, &out, enc, vaapi, qsv, interlaced, seek);
    let start = Instant::now();
    match ffmpeg_run(ffmpeg, &args, Duration::from_secs(120)) {
        Err(e) => format!("failed: {}", super::vainfo::last_chars(&e, 200)),
        Ok(_) => {
            let first = start.elapsed().as_secs_f64();
            let made = enc.map_or("the processor", |e| e.name);
            format!("first {first:5.2}s  {}  made by {made}", segment_facts(ffmpeg, ffprobe, &out))
        }
    }
}

/// Writes the whole `--test` report.
pub fn run_check(
    out: &mut dyn Write,
    ffmpeg: &Path,
    work_dir: Option<&Path>,
    gpus: &[GpuDevice],
    encoders: &[HwStatus],
) -> std::io::Result<()> {
    writeln!(out, "\nThis machine:")?;
    if let Ok(v) = std::fs::read_to_string("/proc/version") {
        writeln!(out, "  kernel: {}", v.trim())?;
    }
    for module in ["i915", "xe"] {
        match std::fs::read_to_string(format!("/sys/module/{module}/parameters/enable_guc")) {
            Ok(v) => writeln!(
                out,
                "  {module} enable_guc: {} (2 or 3 loads the HuC firmware Intel's low-power encoders need for a bitrate limit; -1 is the kernel's own choice)",
                v.trim()
            )?,
            Err(_) if Path::new(&format!("/sys/module/{module}")).exists() => {
                writeln!(out, "  {module} driver loaded")?
            }
            Err(_) => {}
        }
    }
    if let Ok(d) = std::env::var("LIBVA_DRIVER_NAME")
        && !d.is_empty()
    {
        writeln!(out, "  LIBVA_DRIVER_NAME: {d}")?;
    }
    let base = work_dir.map_or_else(std::env::temp_dir, Path::to_path_buf);
    let dir = base.join(format!("wittymediaserver-hardware-check-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return writeln!(out, "  no room to work in {}: {e}", base.display());
    }
    let result = run_check_in(out, ffmpeg, &dir, gpus, encoders);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn run_check_in(
    out: &mut dyn Write,
    ffmpeg: &Path,
    dir: &Path,
    gpus: &[GpuDevice],
    encoders: &[HwStatus],
) -> std::io::Result<()> {
    disk_check(out, dir)?;
    let ffprobe = ffprobe_for(ffmpeg);
    writeln!(out, "\nMaking the test clips (the processor, about half a minute on a small machine)...")?;
    out.flush()?;
    let (film, live) = match make_clips(ffmpeg, dir) {
        Ok(c) => c,
        Err(e) => return writeln!(out, "  couldn't make them: {e}"),
    };
    let (vaapi, qsv) = render_nodes(gpus);
    writeln!(
        out,
        "\nA movie (H.264 1080p, 20 s) brought to 720 lines, and a channel (H.264 1080i in MPEG-TS, keyframes 4 s apart)"
    )?;
    writeln!(out, "  joined at a keyframe and 1.5 s after one, as a tuner joins a broadcast.")?;
    writeln!(
        out,
        "  'first' is how long the first segment took; 'A/V' is where the picture starts against the sound in it"
    )?;
    writeln!(
        out,
        "  (+ = picture later); 'still' is how long the picture stood still in it; 'seg' is its length (4.0 wanted)."
    )?;
    let mut runs: Vec<Option<&HwEncoder>> =
        HW_ENCODERS.iter().filter(|e| encoders.iter().any(|s| s.name == e.name && s.working)).map(Some).collect();
    runs.push(None);
    for enc in runs {
        let label = enc.map_or("processor", |e| e.name);
        let t = |clip: &Path, il: bool, seek: f64, tag: &str| {
            timed(ffmpeg, ffprobe.as_deref(), dir, clip, enc, &vaapi, &qsv, il, seek, &format!("{label}-{tag}"))
        };
        writeln!(out, "  {label:<10} movie:                          {}", t(&film, false, 0.0, "film"))?;
        writeln!(out, "  {label:<10} channel, joined at a keyframe: {}", t(&live, true, 0.0, "key"))?;
        writeln!(out, "  {label:<10} channel, joined mid-GOP:       {}", t(&live, true, 1.5, "mid"))?;
        out.flush()?;
    }
    Ok(())
}

/// Writes a segment's worth to the work folder a few times, flushed to the disk, as a slow or sleeping disk is what
/// makes a stream start with its sound alone.
fn disk_check(out: &mut dyn Write, dir: &Path) -> std::io::Result<()> {
    let kind = crate::machine::fs_info(dir)
        .map(|f| format!("{:?} {}", f.kind, f.fs_type).to_lowercase())
        .unwrap_or_else(|_| "unknown".into());
    let buf = vec![0u8; 4 << 20];
    let mut worst = Duration::ZERO;
    for i in 0..3 {
        let start = Instant::now();
        let wrote = std::fs::File::create(dir.join(format!("disk-{i}")))
            .and_then(|mut f| f.write_all(&buf).and_then(|()| f.sync_all()));
        if let Err(e) = wrote {
            return writeln!(out, "  work folder: {} can't be written: {e}", dir.display());
        }
        worst = worst.max(start.elapsed());
    }
    writeln!(
        out,
        "  work folder: {} ({}): a 4 MB segment written and flushed in {} ms at worst",
        dir.display(),
        kind.trim(),
        worst.as_millis()
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    #[test]
    fn freeze_lines() {
        // The still picture is read from FFmpeg's freezedetect lines, which may come more than once.
        let log = "[freezedetect @ 0x1] lavfi.freezedetect.freeze_start: 0.04\n[freezedetect @ 0x1] lavfi.freezedetect.freeze_duration: 2.56\n[freezedetect @ 0x1] lavfi.freezedetect.freeze_end: 2.6\n[freezedetect @ 0x1] lavfi.freezedetect.freeze_duration: 0.4\n";
        let total = freeze_total(log);
        assert!((2.95..=2.97).contains(&total), "still: {total}, want 2.96");
        assert_eq!(freeze_total("nothing froze"), 0.0);
    }

    #[test]
    fn packet_times() {
        assert_eq!(parse_packet_times("0.040000,0.040000\n0.080000,0.040000,\nN/A,\n"), Some((0.04, 0.12)));
        assert_eq!(parse_packet_times(""), None);
    }

    #[test]
    fn conversions_use_the_encoder_asked_for() {
        let (clip, out) = (Path::new("c.mkv"), Path::new("o.ts"));
        let cpu = convert_args(clip, out, None, "", "", false, 0.0).join(" ");
        assert!(
            cpu.contains("libx264") && cpu.contains("scale=-2:720") && !cpu.contains("bwdif") && !cpu.contains("-ss")
        );
        let va = convert_args(clip, out, Some(&HW_ENCODERS[4]), "/dev/dri/renderD129", "", true, 1.5).join(" ");
        assert!(
            va.contains("-vaapi_device /dev/dri/renderD129")
                && va.contains("hwupload")
                && va.contains("bwdif")
                && va.contains("-ss 1.5")
                && va.contains("h264_vaapi")
        );
        let nv = convert_args(clip, out, Some(&HW_ENCODERS[0]), "", "", false, 0.0).join(" ");
        assert!(nv.contains("h264_nvenc") && nv.contains("format=nv12") && !nv.contains("hwupload"));
    }

    #[cfg(unix)]
    #[test]
    fn the_report_runs_end_to_end_with_a_stand_in_ffmpeg() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let ff = d.path().join("ffmpeg");
        // Writes its last argument as an empty file, as FFmpeg writes its output, and says nothing.
        std::fs::write(
            &ff,
            "#!/bin/sh\nfor last; do :; done\ncase \"$last\" in -) ;; *) : > \"$last\";; esac\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&ff, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut buf = Vec::new();
        run_check(&mut buf, &ff, Some(d.path()), &[], &[]).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(
            text.contains("This machine:")
                && text.contains("work folder:")
                && text.contains("processor  film:")
                && text.contains("joined mid-GOP"),
            "{text}"
        );
        assert!(text.contains("made by the processor"));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1, "the work folder is cleaned up");
    }
}
