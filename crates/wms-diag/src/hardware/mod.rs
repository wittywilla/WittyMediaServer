// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `wittymediaserver hardware [--json] [--test]`: which graphics devices the server can use and which hardware
//! encoders work, with what to change when one cannot be used (for containers: `docker exec`). It asks FFmpeg to
//! test-encode a few frames with each encoder, so it needs no server running.
//!
//! `--test` also times a film and a channel with each encoder that works and with the processor (see [`check`]).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::Serialize;

pub mod check;
pub mod devices;
pub mod encoders;
pub mod graphics;
pub mod vainfo;

pub use devices::{GpuDevice, Identity, find_gpus};
pub use encoders::{HwStatus, Setting};
pub use graphics::{Graphics, GraphicsCheck};
pub use vainfo::VaInfo;

use crate::machine::exec;

/// Options of the `hardware` command.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct HardwareArgs {
    /// Print the answer as JSON, for machines.
    #[arg(long)]
    pub json: bool,
    /// Also time a film and a channel with each encoder that works and with the processor.
    #[arg(long)]
    pub test: bool,
    /// A folder to make the test clips in (the system's temporary folder when left out).
    #[arg(long, value_name = "FOLDER")]
    pub work_dir: Option<PathBuf>,
}

/// Why the hardware could not be looked at.
#[derive(Debug, thiserror::Error)]
pub enum HardwareError {
    /// FFmpeg was not given and is not on the search path.
    #[error("FFmpeg was not found: install it or give its path")]
    NoFfmpeg,
    /// FFmpeg could not list its encoders.
    #[error("FFmpeg could not list its encoders: {0}")]
    Encoders(#[from] exec::ExecError),
}

/// Everything the command found.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// The FFmpeg that was asked.
    pub ffmpeg: String,
    /// Running in a container.
    pub container: bool,
    /// Who the server runs as.
    pub user: i64,
    /// The groups it is in.
    pub groups: Vec<i64>,
    /// Graphics devices found.
    pub gpus: Vec<GpuDevice>,
    /// Hardware encoders, each tested where it could work.
    pub encoders: Vec<HwStatus>,
    /// What the chip is used for.
    pub graphics: Graphics,
    /// What `vainfo` said, when it was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vainfo: Option<VaInfo>,
    /// `LIBVA_DRIVER_NAME` as set.
    #[serde(rename = "libvaDriverName", skip_serializing_if = "String::is_empty")]
    pub libva_driver_name: String,
}

impl Report {
    /// True when at least one hardware encoder works.
    pub fn any_working(&self) -> bool {
        self.encoders.iter().any(|e| e.working)
    }
}

/// Finds FFmpeg: the path given, or the one on the search path.
pub fn locate_ffmpeg(given: Option<PathBuf>) -> Result<PathBuf, HardwareError> {
    given.filter(|p| !p.as_os_str().is_empty()).or_else(|| exec::find_on_path("ffmpeg")).ok_or(HardwareError::NoFfmpeg)
}

/// Looks at the graphics devices, then test-encodes a few frames with every compiled hardware encoder that could
/// work with them.
pub fn probe(ffmpeg: &Path) -> Result<Report, HardwareError> {
    let compiled = encoders::compiled_encoders(ffmpeg)?;
    let gpus = find_gpus();
    let who = Identity::current();
    let container = devices::in_container();
    let setting =
        Setting { gpus: &gpus, container, unix_gpu: encoders::devices_are_files(), mac: cfg!(target_os = "macos") };
    // A test takes a second or two, but starting FFmpeg on a busy machine can take far longer: tried again with
    // longer limits, as a test that runs out of time says nothing about the chip.
    let limits = [Duration::from_secs(20), Duration::from_secs(60), Duration::from_secs(180)];
    let list = encoders::probe_encoders(ffmpeg, &compiled, &setting, &limits);
    let vainfo = devices::pick_render(&gpus, "")
        .filter(|d| setting.unix_gpu && (d.vendor == "intel" || d.vendor == "amd"))
        .map(|d| vainfo::read_vainfo(&d.path));
    let graphics = graphics::graphics_status(&gpus, &list, container, setting.unix_gpu, cfg!(target_os = "linux"));
    Ok(Report {
        ffmpeg: ffmpeg.display().to_string(),
        container,
        user: who.uid,
        groups: who.groups,
        gpus,
        encoders: list,
        graphics,
        vainfo,
        libva_driver_name: std::env::var("LIBVA_DRIVER_NAME").unwrap_or_default(),
    })
}

fn dash(s: &str) -> &str {
    if s.is_empty() { "-" } else { s }
}

/// What a hardware encoder's state is, in words.
pub fn state_words(h: &HwStatus) -> String {
    if !h.compiled {
        "not in this FFmpeg".into()
    } else if h.working {
        "works".into()
    } else if !h.reason.is_empty() {
        format!("not used: {}", h.reason)
    } else if h.tested {
        format!("failed: {}", h.error)
    } else {
        "not for this system".into()
    }
}

/// Writes the report as text for a person.
pub fn write_text(out: &mut dyn Write, r: &Report) -> std::io::Result<()> {
    writeln!(out, "FFmpeg: {}", r.ffmpeg)?;
    let groups: Vec<String> = r.groups.iter().map(ToString::to_string).collect();
    write!(out, "Running as user {}, groups [{}]", r.user, groups.join(" "))?;
    if r.container {
        write!(out, ", in a container")?;
    }
    writeln!(out)?;
    writeln!(out, "\nGraphics devices:")?;
    if r.gpus.is_empty() {
        writeln!(out, "  none found")?;
    }
    for d in &r.gpus {
        writeln!(
            out,
            "  {}  vendor {}, driver {}, group {}, mode {}",
            d.path,
            dash(&d.vendor),
            dash(&d.driver),
            d.group,
            dash(&d.mode)
        )?;
        if d.usable {
            writeln!(out, "    can be used")?;
        } else {
            writeln!(out, "    can't be used: {}", d.problem)?;
            if !d.fix.is_empty() {
                writeln!(out, "    fix: {}", d.fix)?;
            }
        }
    }
    if let Some(va) = r.vainfo.as_ref().filter(|v| !v.device.is_empty()) {
        writeln!(out, "\nVA-API driver on {} (vainfo):", va.device)?;
        if !va.decode.is_empty() {
            let join = |s: &std::collections::BTreeSet<String>| s.iter().cloned().collect::<Vec<_>>().join(" ");
            writeln!(out, "  {}\n  decodes: {}\n  encodes: {}", dash(&va.driver), join(&va.decode), join(&va.encode))?;
            if va.low_power_only {
                writeln!(
                    out,
                    "  H.264 is encoded in low-power mode only: a bitrate limit needs the HuC firmware (i915.enable_guc=2 on the host)"
                )?;
            }
        } else if !va.error.is_empty() {
            writeln!(out, "  vainfo failed: {}", va.error)?;
        } else {
            writeln!(out, "  vainfo isn't installed")?;
        }
        if !r.libva_driver_name.is_empty() {
            writeln!(
                out,
                "  LIBVA_DRIVER_NAME is set to {} (unset it to let VA-API choose iHD or i965 by itself)",
                r.libva_driver_name
            )?;
        }
    }
    writeln!(out, "\nHardware encoders:")?;
    for h in &r.encoders {
        let dev = if h.device.is_empty() { String::new() } else { format!(" ({})", h.device) };
        writeln!(out, "  {:<18} {}{dev}", h.name, state_words(h))?;
        if h.no_cap {
            writeln!(out, "  {:<18} with a bitrate limit: not used. {}", "", h.cap_reason)?;
        }
    }
    writeln!(out, "\nWhat the graphics chip is used for:")?;
    for (name, c) in [
        ("Video encoding", &r.graphics.vaapi),
        ("Games, OpenGL (EGL)", &r.graphics.egl),
        ("Games, Vulkan", &r.graphics.vulkan),
    ] {
        writeln!(out, "  {name:<20} {}: {}", if c.ok { "yes" } else { "no" }, c.detail)?;
    }
    if !r.any_working() {
        writeln!(out, "\nNo hardware encoder works here, so every stream is converted on the processor.")?;
        if r.container {
            writeln!(out, "In a container, run this again as: docker exec <container> wittymediaserver hardware")?;
        }
    }
    Ok(())
}

/// Runs the `hardware` command and gives the exit code: 0 when a hardware encoder works, 1 when none does, 2
/// when FFmpeg could not be found or asked. `ffmpeg` is the path from the configuration, if any.
pub fn run(args: HardwareArgs, ffmpeg: Option<PathBuf>) -> ExitCode {
    let stdout = std::io::stdout();
    let stderr = std::io::stderr();
    run_to(&args, ffmpeg, &mut stdout.lock(), &mut stderr.lock())
}

/// [`run`] with the output places given, so a test can read what was written.
pub fn run_to(args: &HardwareArgs, ffmpeg: Option<PathBuf>, out: &mut dyn Write, err: &mut dyn Write) -> ExitCode {
    let ffmpeg = match locate_ffmpeg(ffmpeg) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "FFmpeg: {e}");
            return ExitCode::from(2);
        }
    };
    let report = match probe(&ffmpeg) {
        Ok(r) => r,
        Err(e) => {
            let _ = writeln!(err, "FFmpeg: {e}");
            return ExitCode::from(2);
        }
    };
    if args.json {
        match serde_json::to_string_pretty(&report) {
            Ok(t) => {
                let _ = writeln!(out, "{t}");
            }
            Err(e) => {
                let _ = writeln!(err, "{e}");
                return ExitCode::from(2);
            }
        }
    } else {
        let _ = write_text(out, &report);
        if args.test {
            let _ = check::run_check(out, &ffmpeg, args.work_dir.as_deref(), &report.gpus, &report.encoders);
        }
    }
    ExitCode::from(u8::from(!report.any_working()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    fn sample() -> Report {
        let mut nv = HwStatus::new(&encoders::HW_ENCODERS[0], true);
        nv.reason = "No NVIDIA device (/dev/nvidia0) was found.".into();
        let mut va = HwStatus::new(&encoders::HW_ENCODERS[4], true);
        va.tested = true;
        va.working = true;
        va.device = "/dev/dri/renderD128".into();
        va.no_cap = true;
        va.cap_reason = "No bitrate limit.".into();
        Report {
            ffmpeg: "/usr/bin/ffmpeg".into(),
            container: true,
            user: 1000,
            groups: vec![100, 44],
            gpus: vec![GpuDevice {
                path: "/dev/dri/renderD128".into(),
                vendor: "intel".into(),
                driver: "i915".into(),
                group: 44,
                mode: "0660".into(),
                usable: false,
                problem: "Not allowed.".into(),
                fix: "Add the group.".into(),
            }],
            encoders: vec![nv, HwStatus::new(&encoders::HW_ENCODERS[1], false), va],
            graphics: Graphics::default(),
            vainfo: Some(VaInfo { device: "/dev/dri/renderD128".into(), ..VaInfo::default() }),
            libva_driver_name: "iHD".into(),
        }
    }

    #[test]
    fn the_text_says_what_to_change() {
        let mut buf = Vec::new();
        write_text(&mut buf, &sample()).unwrap();
        let t = String::from_utf8(buf).unwrap();
        for want in [
            "Running as user 1000, groups [100 44], in a container",
            "can't be used: Not allowed.",
            "fix: Add the group.",
            "h264_nvenc         not used: No NVIDIA device",
            "h264_qsv           not in this FFmpeg",
            "h264_vaapi         works (/dev/dri/renderD128)",
            "with a bitrate limit: not used. No bitrate limit.",
            "vainfo isn't installed",
            "LIBVA_DRIVER_NAME is set to iHD",
        ] {
            assert!(t.contains(want), "missing {want:?} in:\n{t}");
        }
        assert!(!t.contains("docker exec"), "an encoder works, so nothing to change");
    }

    #[test]
    fn a_container_with_nothing_working_is_told_how_to_run_it() {
        let mut r = sample();
        r.encoders.retain(|e| !e.working);
        let mut buf = Vec::new();
        write_text(&mut buf, &r).unwrap();
        let t = String::from_utf8(buf).unwrap();
        assert!(t.contains("No hardware encoder works here") && t.contains("docker exec"));
        assert!(!r.any_working());
    }

    #[test]
    fn the_json_names_things_for_machines() {
        let v = serde_json::to_value(sample()).unwrap();
        assert_eq!(v["encoders"][2]["noCap"], true);
        assert_eq!(v["container"], true);
        assert_eq!(v["gpus"][0]["usable"], false);
    }

    #[test]
    fn no_ffmpeg_exits_with_two() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args = HardwareArgs::default();
        let missing = Some(PathBuf::from("/definitely/not/ffmpeg"));
        let code = run_to(&args, missing, &mut out, &mut err);
        assert_eq!(format!("{code:?}"), format!("{:?}", ExitCode::from(2)));
        assert!(String::from_utf8(err).unwrap().contains("FFmpeg"));
    }

    #[test]
    fn the_command_parses_its_options() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(flatten)]
            h: HardwareArgs,
        }
        let c = Cli::parse_from(["x", "--json", "--test"]);
        assert!(c.h.json && c.h.test && c.h.work_dir.is_none());
        let c = Cli::parse_from(["x"]);
        assert!(!c.h.json && !c.h.test);
    }

    #[cfg(unix)]
    #[test]
    fn a_stand_in_ffmpeg_gives_a_report_and_the_exit_code() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let ff = d.path().join("ffmpeg");
        std::fs::write(&ff, "#!/bin/sh\nif [ \"$2\" = \"-encoders\" ]; then echo ' V....D libx264 x'; fi\nexit 0\n")
            .unwrap();
        std::fs::set_permissions(&ff, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_to(&HardwareArgs { json: true, ..HardwareArgs::default() }, Some(ff), &mut out, &mut err);
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["encoders"].as_array().unwrap().len(), 5);
        assert_eq!(
            format!("{code:?}"),
            format!("{:?}", ExitCode::from(1)),
            "no hardware encoder works with only libx264"
        );
    }
}
