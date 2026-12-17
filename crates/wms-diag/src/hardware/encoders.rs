// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which hardware video encoders work here, found by asking FFmpeg to encode a few black frames with each.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::Serialize;

use super::devices::{GpuDevice, explain_encoder_error, pick_render, why_no_render};
use super::vainfo::last_chars;
use crate::machine::exec;

/// A hardware H.264 encoder the server can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HwEncoder {
    /// FFmpeg's name for it.
    pub name: &'static str,
    /// What a person calls it.
    pub label: &'static str,
    /// `nvidia`, `intel`, `apple`, `amd` or `vaapi`.
    pub vendor: &'static str,
}

/// Every hardware encoder, in the order they are preferred.
pub const HW_ENCODERS: [HwEncoder; 5] = [
    HwEncoder { name: "h264_nvenc", label: "NVIDIA NVENC", vendor: "nvidia" },
    HwEncoder { name: "h264_qsv", label: "Intel Quick Sync", vendor: "intel" },
    HwEncoder { name: "h264_videotoolbox", label: "Apple VideoToolbox", vendor: "apple" },
    HwEncoder { name: "h264_amf", label: "AMD AMF (VCE/VCN)", vendor: "amd" },
    HwEncoder { name: "h264_vaapi", label: "VAAPI (Linux: Intel/AMD)", vendor: "vaapi" },
];

/// The render node VA-API uses until the devices have been looked at.
pub const DEFAULT_VAAPI_DEVICE: &str = "/dev/dri/renderD128";

/// Whether an encoder is in FFmpeg and actually works on this machine. FFmpeg lists encoders it was built with
/// even when the chip or driver is missing, so each one is test-encoded.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HwStatus {
    /// FFmpeg's name for it.
    pub name: String,
    /// What a person calls it.
    pub label: String,
    /// `nvidia`, `intel`, `apple`, `amd` or `vaapi`.
    pub vendor: String,
    /// FFmpeg was built with it.
    pub compiled: bool,
    /// A test encode was run.
    pub tested: bool,
    /// The test encode worked.
    pub working: bool,
    /// The end of FFmpeg's message.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// Why it cannot be used, in plain words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// The device it uses or was tried on.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device: String,
    /// It works at a constant quality but failed its test with a bitrate limit.
    #[serde(rename = "noCap", skip_serializing_if = "std::ops::Not::not")]
    pub no_cap: bool,
    /// Why it cannot keep to a bitrate limit.
    #[serde(rename = "capReason", skip_serializing_if = "String::is_empty")]
    pub cap_reason: String,
}

impl HwStatus {
    /// An encoder not yet looked at.
    pub fn new(e: &HwEncoder, compiled: bool) -> Self {
        Self {
            name: e.name.into(),
            label: e.label.into(),
            vendor: e.vendor.into(),
            compiled,
            tested: false,
            working: false,
            error: String::new(),
            reason: String::new(),
            device: String::new(),
            no_cap: false,
            cap_reason: String::new(),
        }
    }
}

/// Reads the names of the video encoders from `ffmpeg -encoders`.
pub fn parse_encoders(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let flags = f.next()?;
            (flags.len() == 6 && flags.starts_with('V'))
                .then(|| f.next().filter(|n| *n != "=").map(str::to_string))
                .flatten()
        })
        .collect()
}

/// The names of the encoders this FFmpeg was built with.
pub fn compiled_encoders(ffmpeg: &Path) -> Result<Vec<String>, exec::ExecError> {
    let o = exec::run(&ffmpeg.to_string_lossy(), &["-hide_banner", "-encoders"], Duration::from_secs(30))?;
    Ok(parse_encoders(&o.stdout))
}

/// Where this machine's graphics devices are files in `/dev` that can be looked at before a test encode.
pub fn devices_are_files() -> bool {
    cfg!(target_os = "linux") || cfg!(target_os = "freebsd")
}

/// What lets an encoder be tried: the devices found and where it is running.
#[derive(Debug, Clone)]
pub struct Setting<'a> {
    /// Graphics devices found.
    pub gpus: &'a [GpuDevice],
    /// In a container.
    pub container: bool,
    /// This is Linux or FreeBSD, where devices are files.
    pub unix_gpu: bool,
    /// This is macOS.
    pub mac: bool,
}

/// Says why an encoder has no device to work with here; empty when it may have one (or the system cannot tell
/// before trying).
pub fn missing_device(vendor: &str, s: &Setting<'_>) -> String {
    if !s.unix_gpu {
        return String::new();
    }
    match vendor {
        "vaapi" if pick_render(s.gpus, "").is_none() => why_no_render(s.gpus, "", "", s.container),
        "intel" if pick_render(s.gpus, "intel").is_none() => why_no_render(s.gpus, "intel", "Intel", s.container),
        "nvidia" => {
            // Under WSL, and Docker Desktop on Windows, NVIDIA's driver is reached through /dev/dxg.
            if s.gpus.iter().any(|d| d.path == "/dev/dxg" && d.usable) {
                return String::new();
            }
            if let Some(d) = s.gpus.iter().find(|d| d.path.starts_with("/dev/nvidia")) {
                return if d.usable { String::new() } else { format!("{} {}", d.problem, d.fix).trim().to_string() };
            }
            if s.container {
                "No NVIDIA device is in the container: run it with the NVIDIA Container Toolkit (gpus: all).".into()
            } else {
                "No NVIDIA device (/dev/nvidia0) was found.".into()
            }
        }
        // AMF on Linux needs AMD's own driver; on an AMD chip, VA-API is the usual way.
        "amd" if pick_render(s.gpus, "amd").is_none() => why_no_render(s.gpus, "amd", "AMD", s.container),
        _ => String::new(),
    }
}

/// The render nodes FFmpeg is told to use: for VA-API and for Quick Sync.
pub fn render_nodes(gpus: &[GpuDevice]) -> (String, String) {
    let vaapi = pick_render(gpus, "").map_or_else(|| DEFAULT_VAAPI_DEVICE.to_string(), |d| d.path.clone());
    let qsv = pick_render(gpus, "intel").map(|d| d.path.clone()).unwrap_or_default();
    (vaapi, qsv)
}

/// The FFmpeg options for a test encode of a few black frames, thrown away; `cap` adds a bitrate limit.
pub fn test_args(encoder: &HwEncoder, vaapi: &str, qsv: &str, cap: Option<&str>, unix_gpu: bool) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin"].map(String::from).to_vec();
    let mut filter = "format=nv12".to_string();
    match encoder.vendor {
        "vaapi" => {
            a.extend(["-vaapi_device".to_string(), vaapi.to_string()]);
            filter.push_str(",hwupload");
        }
        "intel" if unix_gpu && !qsv.is_empty() && qsv != DEFAULT_VAAPI_DEVICE => {
            a.extend(["-init_hw_device".to_string(), format!("qsv=qs:hw,child_device={qsv}")]);
        }
        _ => {}
    }
    a.extend(["-f", "lavfi", "-i", "color=c=black:s=320x240:r=25:d=0.4"].map(String::from));
    a.extend(["-vf".to_string(), filter, "-c:v".to_string(), encoder.name.to_string()]);
    if let Some(rate) = cap {
        a.extend([
            "-b:v".to_string(),
            rate.to_string(),
            "-maxrate".to_string(),
            rate.to_string(),
            "-bufsize".to_string(),
            "4M".to_string(),
        ]);
    }
    a.extend(["-f", "null", "-"].map(String::from));
    a
}

/// The bitrate limit the second test tries.
pub const CAP_TEST_RATE: &str = "2M";

/// The device an encoder is tried on, for the report.
fn device_for(e: &HwEncoder, vaapi: &str, qsv: &str) -> String {
    match e.vendor {
        "vaapi" => vaapi.to_string(),
        "intel" => qsv.to_string(),
        _ => String::new(),
    }
}

/// Test-encodes with one encoder, retrying a test that ran out of time with a longer limit: starting FFmpeg on a
/// machine busy with other work can take far longer than a second or two, and a test that runs out of time says
/// nothing about the chip.
pub fn test_encoder(
    ffmpeg: &Path,
    st: &mut HwStatus,
    e: &HwEncoder,
    vaapi: &str,
    qsv: &str,
    s: &Setting<'_>,
    limits: &[Duration],
) {
    st.device = device_for(e, vaapi, qsv);
    let args = test_args(e, vaapi, qsv, None, s.unix_gpu);
    let mut result: Result<exec::Output, exec::ExecError> = Err(exec::ExecError::TooSlow(String::new(), 0));
    for limit in limits {
        result = exec::run_command(Command::new(ffmpeg).args(&args), "FFmpeg", *limit);
        if !matches!(result, Err(exec::ExecError::TooSlow(..))) {
            break;
        }
    }
    st.tested = true;
    match result {
        Ok(o) if o.success => {
            st.working = true;
            if e.vendor == "intel" || e.vendor == "vaapi" {
                test_cap(ffmpeg, st, e, vaapi, qsv, s);
            }
        }
        Ok(o) => {
            let msg = o.stderr.trim().to_string();
            st.reason = explain_encoder_error(e.vendor, &msg, s.container);
            if e.vendor == "vaapi" && !st.reason.is_empty() {
                // A driver "missing" for a chip that has none here, such as WSL's own device.
                if let Some(d) = s
                    .gpus
                    .iter()
                    .find(|d| d.path == st.device && !d.vendor.is_empty() && d.vendor != "intel" && d.vendor != "amd")
                {
                    let driver = if d.driver.is_empty() { "unknown" } else { d.driver.as_str() };
                    st.reason = format!(
                        "The graphics device {} isn't Intel's or AMD's (its driver is {driver}): VA-API here has drivers for those only.",
                        d.path
                    );
                }
            }
            st.error = last_chars(&msg, 300);
        }
        Err(err) => {
            st.reason = match err {
                exec::ExecError::TooSlow(..) => {
                    "The test encode took too long: the machine may have been too busy. It's tested again next time."
                        .into()
                }
                other => other.to_string(),
            };
        }
    }
}

/// Tries a working Intel or VA-API encoder again with a bitrate limit, the options a stream away from home gets.
/// The chips that encode only in their low-power mode keep to a bitrate only with Intel's HuC firmware loaded.
fn test_cap(ffmpeg: &Path, st: &mut HwStatus, e: &HwEncoder, vaapi: &str, qsv: &str, s: &Setting<'_>) {
    let args = test_args(e, vaapi, qsv, Some(CAP_TEST_RATE), s.unix_gpu);
    let Ok(o) = exec::run_command(Command::new(ffmpeg).args(&args), "FFmpeg", Duration::from_secs(60)) else { return };
    if o.success {
        return;
    }
    st.no_cap = true;
    st.error = last_chars(o.stderr.trim(), 300);
    st.cap_reason = "It encodes at a constant quality but not within a bitrate limit here, so streams with a limit (away from home, or a quality chosen in the player) use the next encoder or the processor.".into();
    let on_intel = e.vendor == "intel" || s.gpus.iter().any(|d| d.path == st.device && d.vendor == "intel");
    if on_intel {
        st.cap_reason.push_str(" On Intel chips that encode only in low-power mode this needs the HuC firmware: on the host, add i915.enable_guc=2 to the kernel's options (or the NAS's own setting for it) and restart.");
    }
}

/// Looks at every known hardware encoder: not built in, not for this system, no device, or test-encoded.
pub fn probe_encoders(ffmpeg: &Path, compiled: &[String], s: &Setting<'_>, limits: &[Duration]) -> Vec<HwStatus> {
    let (vaapi, qsv) = render_nodes(s.gpus);
    HW_ENCODERS
        .iter()
        .map(|e| {
            let mut st = HwStatus::new(e, compiled.iter().any(|c| c == e.name));
            let skip = !st.compiled || (e.vendor == "apple" && !s.mac) || (e.vendor == "vaapi" && !s.unix_gpu);
            if !skip {
                // Where devices are files, an encoder with nothing to run on is not started at all: on a small
                // machine each test is a process that fails.
                let reason = missing_device(e.vendor, s);
                if reason.is_empty() {
                    test_encoder(ffmpeg, &mut st, e, &vaapi, &qsv, s, limits);
                } else {
                    st.reason = reason;
                }
            }
            st
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    #[test]
    fn encoders_are_listed_from_ffmpegs_text() {
        let text = "Encoders:\n V..... = Video\n ------\n V....D libx264              libx264 H.264\n V....D h264_nvenc           NVIDIA NVENC H.264 encoder\n A....D aac                  AAC\n V.S... h264_vaapi           H.264/AVC (VAAPI)\n";
        assert_eq!(parse_encoders(text), vec!["libx264", "h264_nvenc", "h264_vaapi"]);
    }

    fn gpu(path: &str, vendor: &str, usable: bool) -> GpuDevice {
        GpuDevice { path: path.into(), vendor: vendor.into(), usable, group: -1, ..GpuDevice::default() }
    }

    #[test]
    fn encoders_with_nothing_to_run_on_are_not_started() {
        let none: Vec<GpuDevice> = Vec::new();
        let s = Setting { gpus: &none, container: true, unix_gpu: true, mac: false };
        assert!(missing_device("vaapi", &s).contains("No graphics device was passed"));
        assert!(missing_device("nvidia", &s).contains("NVIDIA Container Toolkit"));
        assert!(missing_device("intel", &s).contains("graphics device"));
        assert_eq!(missing_device("apple", &s), "");
        let nv = [gpu("/dev/nvidia0", "nvidia", true)];
        assert_eq!(missing_device("nvidia", &Setting { gpus: &nv, ..s.clone() }), "");
        let wsl = [gpu("/dev/dxg", "other", true)];
        assert_eq!(missing_device("nvidia", &Setting { gpus: &wsl, ..s.clone() }), "");
        let elsewhere = Setting { unix_gpu: false, ..s };
        assert_eq!(missing_device("vaapi", &elsewhere), "");
    }

    #[test]
    fn test_encodes_are_told_the_device() {
        let vaapi = &HW_ENCODERS[4];
        let a = test_args(vaapi, "/dev/dri/renderD129", "", None, true).join(" ");
        assert!(
            a.contains("-vaapi_device /dev/dri/renderD129")
                && a.contains("format=nv12,hwupload")
                && a.contains("-c:v h264_vaapi")
                && a.ends_with("-f null -")
        );
        let qsv = &HW_ENCODERS[1];
        assert!(
            test_args(qsv, "", "/dev/dri/renderD129", None, true)
                .join(" ")
                .contains("child_device=/dev/dri/renderD129")
        );
        assert!(!test_args(qsv, "", "/dev/dri/renderD128", None, true).join(" ").contains("child_device"));
        assert!(test_args(qsv, "", "", Some("2M"), true).join(" ").contains("-maxrate 2M"));
    }

    #[test]
    fn render_nodes_default_when_none_found() {
        assert_eq!(render_nodes(&[]), (DEFAULT_VAAPI_DEVICE.to_string(), String::new()));
        let g = [gpu("/dev/dri/renderD129", "intel", true)];
        assert_eq!(render_nodes(&g), ("/dev/dri/renderD129".to_string(), "/dev/dri/renderD129".to_string()));
    }

    /// A stand-in for FFmpeg: lists two encoders and succeeds only for the one asked about in `$OK`.
    #[cfg(unix)]
    fn fake_ffmpeg(dir: &Path, ok: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("ffmpeg");
        let script = format!(
            "#!/bin/sh\nif [ \"$2\" = \"-encoders\" ]; then echo ' V....D h264_nvenc x'; echo ' V....D h264_amf x'; exit 0; fi\ncase \"$*\" in *{ok}*) exit 0;; esac\necho 'Cannot load libcuda.so.1' >&2\nexit 1\n"
        );
        std::fs::write(&p, script).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    #[test]
    fn probing_marks_what_works_and_explains_what_does_not() {
        let d = tempfile::tempdir().unwrap();
        let ff = fake_ffmpeg(d.path(), "h264_amf");
        let compiled = compiled_encoders(&ff).unwrap();
        assert_eq!(compiled, vec!["h264_nvenc", "h264_amf"]);
        let nv = [gpu("/dev/nvidia0", "nvidia", true), gpu("/dev/dri/renderD128", "amd", true)];
        let s = Setting { gpus: &nv, container: false, unix_gpu: true, mac: false };
        let list = probe_encoders(&ff, &compiled, &s, &[Duration::from_secs(20)]);
        let by = |n: &str| list.iter().find(|h| h.name == n).unwrap();
        assert!(by("h264_amf").working && by("h264_amf").tested);
        assert!(
            !by("h264_nvenc").working && by("h264_nvenc").reason.contains("NVIDIA's driver"),
            "{:?}",
            by("h264_nvenc")
        );
        assert!(!by("h264_qsv").compiled && !by("h264_qsv").tested);
        assert_eq!(list.len(), 5);
    }
}
