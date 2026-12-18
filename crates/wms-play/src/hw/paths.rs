// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The other ways of using the graphics chip besides its encoder (LIB2-074): decoding and resizing on the chip (the pipelines),
//! and mapping HDR on it. Each is found by giving it a tiny real job (a few frames) rather than by trusting what the driver or
//! FFmpeg's lists claim, once, at the start; a path that isn't found working isn't used, and says why.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use wms_media::hw::decoders::NameList;
use wms_media::hw::devices;
use wms_media::hw::encoders::{Profile, plan_for};
use wms_media::hw::probe::{
    Probe, TEST_LIMITS, TestRun, last_lines, run_test, software_vulkan_device, vulkan_selected,
};
use wms_media::proc::{self, RunOptions};

use crate::hls::filters::{VULKAN_DEVICE, placebo_chain};
use crate::hls::{GpuPipe, HdrRange, PipeHints};

/// What a way of using the chip is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    /// Decode and resize on the chip, feeding an encoder.
    Pipeline,
    /// HDR to an ordinary picture.
    ToneMap,
}

/// One way of using the graphics chip besides its encoder, and what its test found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuPath {
    /// `pipeline:cuda`, `tonemap:libplacebo`.
    pub id: &'static str,
    /// For people.
    pub label: &'static str,
    /// What it is.
    pub kind: PathKind,
    /// The hardware encoder a pipeline feeds; the pipeline is only tested, and only used, when that encoder works.
    pub encoder: Option<&'static str>,
    /// A test was run (or the reason it couldn't be).
    pub tested: bool,
    /// The test passed.
    pub working: bool,
    /// The owner turned it off in Settings, whatever the test said.
    pub off: bool,
    /// The chip it ran on, when FFmpeg says.
    pub device: String,
    /// Why it can't be used, for people.
    pub reason: String,
    /// FFmpeg's last words, when it failed.
    pub error: String,
}

/// The id of the tone map path.
pub const TONEMAP_ID: &str = "tonemap:libplacebo";

const fn path(id: &'static str, label: &'static str, kind: PathKind, encoder: Option<&'static str>) -> GpuPath {
    GpuPath {
        id,
        label,
        kind,
        encoder,
        tested: false,
        working: false,
        off: false,
        device: String::new(),
        reason: String::new(),
        error: String::new(),
    }
}

/// Every path known, in the order Settings shows them, untested.
pub fn path_list() -> Vec<GpuPath> {
    vec![
        path("pipeline:cuda", "NVIDIA: decode and resize on the chip (CUDA)", PathKind::Pipeline, Some("h264_nvenc")),
        path("pipeline:qsv", "Intel: decode and resize on the chip (Quick Sync)", PathKind::Pipeline, Some("h264_qsv")),
        path(
            "pipeline:vaapi",
            "Intel and AMD on Linux: decode and resize on the chip (VA-API)",
            PathKind::Pipeline,
            Some("h264_vaapi"),
        ),
        path(
            "pipeline:videotoolbox",
            "Apple: decode on the chip (VideoToolbox)",
            PathKind::Pipeline,
            Some("h264_videotoolbox"),
        ),
        path(TONEMAP_ID, "HDR to an ordinary picture on the chip (Vulkan)", PathKind::ToneMap, None),
    ]
}

fn strings<I: IntoIterator<Item = String>>(it: I) -> Vec<OsString> {
    proc::args(it)
}

/// The job that tests a pipeline: the sample decoded, resized and encoded on the chip.
pub fn pipeline_test_args(p: &GpuPath, sample: &Path, probe: &Probe) -> Vec<OsString> {
    let encoder = p.encoder.unwrap_or_default();
    let plan = plan_for(encoder, &Profile::default(), &probe.devices);
    let pipe = GpuPipe::for_encoder(encoder, "h264", "yuv420p", &PipeHints::default());
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "verbose", "-nostdin"].map(String::from).to_vec();
    args.extend(plan.input_args.iter().cloned());
    let mut vf = format!("scale=320:-2,format={}", plan.pix_fmt);
    if let Some(pipe) = pipe {
        args.extend(pipe.input.iter().cloned());
        if pipe.on_chip() {
            vf = format!("{},setsar=1", pipe.scale(240, "nv12").0);
        }
    }
    args.extend([
        "-i".to_string(),
        sample.to_string_lossy().into_owned(),
        "-vf".to_string(),
        vf,
        "-c:v".to_string(),
        plan.name,
    ]);
    args.extend(plan.args);
    args.extend(["-f", "null", "-"].map(String::from));
    strings(args)
}

/// The job that tests HDR mapping: a few frames of an HDR test picture through libplacebo.
pub fn tonemap_test_args() -> Vec<OsString> {
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "verbose", "-nostdin"].map(String::from).to_vec();
    args.extend(VULKAN_DEVICE.map(String::from));
    args.extend(["-f", "lavfi", "-i", "testsrc2=s=320x240:r=25:d=0.2,format=yuv420p10le", "-vf"].map(String::from));
    args.extend([
        placebo_chain(HdrRange::Pq, 0),
        "-c:v".into(),
        "rawvideo".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]);
    strings(args)
}

/// Records what a test run said in the path's status. A Vulkan device that is a software one (llvmpipe) says the work would
/// be done on the processor after all, so it is a no.
pub fn record_test(st: &mut GpuPath, run: &TestRun) {
    if let Some((name, kind)) = vulkan_selected(&run.said) {
        st.device = name.trim().to_string();
        if kind.eq_ignore_ascii_case("cpu")
            || kind.eq_ignore_ascii_case("software")
            || name.to_lowercase().contains("llvmpipe")
        {
            st.tested = true;
            st.reason = format!(
                "The only Vulkan device here is a software one ({}), which would do the work on the processor.",
                st.device
            );
            tracing::info!(target: "transcode", path = st.id, reason = %st.reason, "graphics chip path can't be used");
            return;
        }
    }
    st.tested = true;
    st.working = run.ok;
    if run.ok {
        tracing::info!(target: "transcode", path = st.id, device = %st.device, "graphics chip path works");
        return;
    }
    let msg = last_lines(&run.said, 300);
    st.reason = if run.timed_out {
        "The test took too long: the machine may have been too busy. It's tested again when the server restarts.".into()
    } else {
        "It failed its test on this machine.".into()
    };
    st.error = msg.clone();
    tracing::info!(target: "transcode", path = st.id, reason = %st.reason, err = %msg, "graphics chip path can't be used");
}

/// Makes the little file the pipelines decode: H.264 when this FFmpeg can make it, which is what most files are, else MPEG-2,
/// which every FFmpeg makes and every chip decodes.
async fn probe_sample(ffmpeg: &Path, dir: &Path, has_x264: bool) -> Result<std::path::PathBuf, String> {
    let out = dir.join("sample.mkv");
    let mut args: Vec<String> =
        ["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=0.4"]
            .map(String::from)
            .to_vec();
    if has_x264 {
        args.extend(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"].map(String::from));
    } else {
        args.extend(["-c:v", "mpeg2video"].map(String::from));
    }
    args.push(out.to_string_lossy().into_owned());
    let opts = RunOptions { low_priority: true, timeout: Some(Duration::from_secs(180)), ..RunOptions::default() };
    match proc::run(ffmpeg, &proc::args(args), &opts).await {
        Ok(o) if o.success() => Ok(out),
        Ok(o) => Err(o.stderr.trim().to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// Names the Vulkan device FFmpeg would use when it is a software one; empty for a real chip or no Vulkan at all.
async fn software_vulkan(ffmpeg: &Path) -> String {
    let args = proc::args([
        "-hide_banner",
        "-loglevel",
        "verbose",
        "-nostdin",
        "-init_hw_device",
        "vulkan=vk",
        "-f",
        "lavfi",
        "-i",
        "nullsrc=s=16x16:d=0.04",
        "-f",
        "null",
        "-",
    ]);
    let run = run_test(ffmpeg, &args, &[Duration::from_secs(30)]).await;
    software_vulkan_device(&run.said)
}

/// Tests every path whose encoder (if it has one) works: a pipeline is given a tiny file to decode, resize and encode, the
/// tone map a few frames of HDR test picture. `filters` is what this FFmpeg has; `x264` says libx264 can make the sample.
/// One path after another, at low priority, each with the patience of [`run_test`].
pub async fn probe_paths(
    ffmpeg: &Path,
    probe: &Probe,
    filters: &NameList,
    x264: bool,
    limits: &[Duration],
) -> Vec<GpuPath> {
    let limits = if limits.is_empty() { &TEST_LIMITS[..] } else { limits };
    let mut out = Vec::new();
    let mut sample: Option<Result<std::path::PathBuf, String>> = None;
    let dir = tempfile::Builder::new().prefix("wms-gpu-probe-").tempdir().ok();
    let mut software: Option<String> = None;
    for mut st in path_list() {
        let encoder_works = st.encoder.is_some_and(|e| probe.status_of(e).is_some_and(|s| s.working));
        match st.kind {
            PathKind::Pipeline if !encoder_works => st.reason = "Its encoder isn't working here.".into(),
            PathKind::Pipeline
                if st.id != "pipeline:videotoolbox"
                    && !filters.has(&format!("scale_{}", st.id.trim_start_matches("pipeline:"))) =>
            {
                st.reason = format!("This FFmpeg has no scale_{} filter.", st.id.trim_start_matches("pipeline:"));
            }
            PathKind::ToneMap if !filters.has("libplacebo") => {
                st.reason = "This FFmpeg has no libplacebo filter.".into()
            }
            PathKind::ToneMap => {
                if software.is_none() {
                    software = Some(software_vulkan(ffmpeg).await);
                }
                match software.as_deref().filter(|s| !s.is_empty()) {
                    // Mesa's lavapipe passes the test with the processor alone: HDR films were then mapped through Vulkan in
                    // software, several times slower than the processor's own tone mapping.
                    Some(dev) => {
                        st.reason = format!("Vulkan here is only the processor's ({dev}), not a graphics chip.")
                    }
                    None => {
                        let run = run_test(ffmpeg, &tonemap_test_args(), limits).await;
                        record_test(&mut st, &run);
                    }
                }
            }
            PathKind::Pipeline => {
                if sample.is_none() {
                    sample = Some(match &dir {
                        Some(d) => probe_sample(ffmpeg, d.path(), x264).await,
                        None => Err("no temporary folder".into()),
                    });
                }
                match sample.as_ref() {
                    Some(Ok(file)) => {
                        let run = run_test(ffmpeg, &pipeline_test_args(&st, file, probe), limits).await;
                        record_test(&mut st, &run);
                    }
                    Some(Err(e)) => {
                        st.reason = "The test picture couldn't be made.".into();
                        st.error.clone_from(e);
                    }
                    None => {}
                }
            }
        }
        out.push(st);
    }
    out
}

/// The hints a pipeline needs from what was found: the device Quick Sync and VAAPI are on, and what this chip's driver
/// decodes of a picture.
pub fn hints(probe: &Probe, codec: &str, pix_fmt: &str) -> PipeHints {
    let ten = matches!(pix_fmt, "yuv420p10le" | "p010le");
    PipeHints {
        qsv_device: !probe.devices.device_args("qsv").is_empty(),
        vaapi_device: devices::device_of(&probe.devices.device_args("vaapi")),
        driver_decodes: probe.vainfo.as_ref().and_then(|v| v.decodes(codec, ten)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use wms_media::hw::Devices;
    use wms_media::hw::probe::HwStatus;
    use wms_media::hw::{HW_ENCODERS, hw_encoder};

    fn text(a: &[OsString]) -> String {
        a.iter().map(|s| s.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    }

    fn working(names: &[&str]) -> Probe {
        let status = HW_ENCODERS
            .iter()
            .map(|e| {
                let mut s = HwStatus::new(*e, true);
                s.working = names.contains(&e.name);
                s
            })
            .collect();
        Probe { status, ..Probe::default() }
    }

    #[test]
    fn the_paths_are_listed_for_settings() {
        let ids: Vec<_> = path_list().iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            ["pipeline:cuda", "pipeline:qsv", "pipeline:vaapi", "pipeline:videotoolbox", "tonemap:libplacebo"]
        );
        assert!(path_list().iter().all(|p| !p.tested && !p.working && !p.off));
    }

    #[test]
    fn a_pipeline_test_decodes_resizes_and_encodes_on_the_chip() {
        let probe = working(&["h264_nvenc", "h264_vaapi", "h264_videotoolbox"]);
        let by = |id: &str| path_list().into_iter().find(|p| p.id == id).unwrap();
        let sample = Path::new("/tmp/sample.mkv");
        let nv = text(&pipeline_test_args(&by("pipeline:cuda"), sample, &probe));
        assert!(
            nv.contains("-hwaccel cuda -hwaccel_output_format cuda -i /tmp/sample.mkv -vf scale_cuda=w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,240)/2)*2':format=nv12,setsar=1 -c:v h264_nvenc"),
            "{nv}"
        );
        assert!(nv.ends_with("-f null -"));
        let va = text(&pipeline_test_args(&by("pipeline:vaapi"), sample, &probe));
        assert!(va.contains("-vaapi_device /dev/dri/renderD128 -hwaccel vaapi -hwaccel_output_format vaapi -i /tmp/sample.mkv -vf scale_vaapi="), "{va}");
        // VideoToolbox only decodes on the chip: the processor resizes.
        let vt = text(&pipeline_test_args(&by("pipeline:videotoolbox"), sample, &probe));
        assert!(
            vt.contains(
                "-hwaccel videotoolbox -i /tmp/sample.mkv -vf scale=320:-2,format=yuv420p -c:v h264_videotoolbox"
            ),
            "{vt}"
        );
        let tm = text(&tonemap_test_args());
        assert!(tm.contains("-init_hw_device vulkan=vk -filter_hw_device vk -f lavfi -i testsrc2=s=320x240:r=25:d=0.2,format=yuv420p10le -vf setparams=") && tm.contains("libplacebo=tonemapping=hable"), "{tm}");
    }

    #[test]
    fn a_software_vulkan_device_is_not_a_chip() {
        let mut st = path_list().pop().unwrap();
        let run = TestRun {
            ok: true,
            timed_out: false,
            said: "Device 0 selected: llvmpipe (LLVM 19.1.7, 256 bits) (software) (0x0)".into(),
        };
        record_test(&mut st, &run);
        assert!(st.tested && !st.working && st.reason.contains("software one (llvmpipe"), "{st:?}");
        let mut st = path_list().remove(0);
        record_test(
            &mut st,
            &TestRun {
                ok: true,
                timed_out: false,
                said: "Device 0 selected: NVIDIA GeForce RTX 3070 (discrete) (0x2484)".into(),
            },
        );
        assert!(st.working && st.device == "NVIDIA GeForce RTX 3070", "{st:?}");
        let mut st = path_list().remove(0);
        record_test(
            &mut st,
            &TestRun { ok: false, timed_out: false, said: "x\n[Parsed_scale_cuda] Error while filtering".into() },
        );
        assert!(
            st.tested
                && !st.working
                && st.reason == "It failed its test on this machine."
                && st.error.contains("Error while filtering")
        );
        let mut st = path_list().remove(0);
        record_test(&mut st, &TestRun { ok: false, timed_out: true, said: "the test took longer".into() });
        assert!(st.reason.contains("took too long"));
    }

    #[test]
    fn the_hints_follow_what_was_found() {
        let mut probe = working(&[]);
        probe.devices =
            Devices { vaapi: "/dev/dri/renderD129".into(), qsv: "/dev/dri/renderD129".into(), unix_gpu: true };
        let h = hints(&probe, "av1", "yuv420p");
        assert_eq!(
            (h.qsv_device, h.vaapi_device.as_deref(), h.driver_decodes),
            (true, Some("/dev/dri/renderD129"), None)
        );
        assert!(hw_encoder("h264_vaapi").is_some());
    }

    /// Every path says why when its encoder doesn't work or its filter is missing, with a stand-in FFmpeg that is never asked to
    /// do anything.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_path_that_cant_be_tested_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("ffmpeg");
        std::fs::write(&fake, "#!/bin/sh\nexit 0\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let filters = wms_media::hw::parse_filters(" ... scale_cuda V->V x\n");
        let paths =
            probe_paths(&fake, &working(&["h264_nvenc", "h264_qsv"]), &filters, true, &[Duration::from_secs(20)]).await;
        let by = |id: &str| paths.iter().find(|p| p.id == id).unwrap();
        assert!(by("pipeline:cuda").working, "{:?}", by("pipeline:cuda"));
        assert_eq!(by("pipeline:qsv").reason, "This FFmpeg has no scale_qsv filter.");
        assert_eq!(by("pipeline:vaapi").reason, "Its encoder isn't working here.");
        assert_eq!(by("tonemap:libplacebo").reason, "This FFmpeg has no libplacebo filter.");
        assert!(paths.iter().all(|p| p.working || !p.reason.is_empty()), "nothing fails without saying why");
        assert!(paths.iter().all(|p| !p.working || p.tested), "nothing works without a test");
    }
}
