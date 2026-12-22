// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Testing each hardware encoder with a tiny real job before it is used (LIB2-070).
//!
//! FFmpeg lists encoders it was built with even when the graphics chip or its driver is missing, so each one is test-encoded:
//! a few black frames, thrown away. The tests run once, at the start, one after another, at low priority, and the result is
//! kept: nothing polls afterwards. A test that runs out of time says nothing about the chip (starting FFmpeg on a busy
//! machine, or waking a laptop's graphics card, can take far longer than the encode), so it is tried again with a longer limit
//! (20 s, 1 min, 3 min).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::devices::{self, Devices, GpuDevice};
use super::encoders::{EncoderPlan, HW_ENCODERS, HwEncoder, Profile, plan_for};
use super::vainfo::{self, VaInfo};
use crate::error::MediaError;
use crate::proc::{self, RunOptions};

/// How long a test is given each time it runs out of time.
pub const TEST_LIMITS: [Duration; 3] = [Duration::from_secs(20), Duration::from_secs(60), Duration::from_secs(180)];

/// The bitrate limit the cap test tries.
pub const CAP_TEST_RATE: &str = "2M";

/// The result of testing one hardware encoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwStatus {
    /// The encoder.
    pub encoder: HwEncoder,
    /// FFmpeg lists it.
    pub compiled: bool,
    /// A test encode was run.
    pub tested: bool,
    /// The test passed.
    pub working: bool,
    /// The end of FFmpeg's message.
    pub error: String,
    /// Why it can't be used, in plain words.
    pub reason: String,
    /// The device it uses or was tried on.
    pub device: String,
    /// It works at a constant quality but failed its test with a bitrate limit, which streams away from home and the player's
    /// quality choices use.
    pub no_cap: bool,
    /// Why it can't keep to a limit.
    pub cap_reason: String,
}

impl HwStatus {
    /// A status before any test.
    pub fn new(encoder: HwEncoder, compiled: bool) -> HwStatus {
        HwStatus {
            encoder,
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

/// What the start-up test found.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    /// The graphics devices.
    pub gpus: Vec<GpuDevice>,
    /// The nodes the encoders are given.
    pub devices: Devices,
    /// What `vainfo` said, when it was run.
    pub vainfo: Option<VaInfo>,
    /// One entry per hardware encoder.
    pub status: Vec<HwStatus>,
    /// The server runs in a container.
    pub container: bool,
}

impl Probe {
    /// The test result of an encoder.
    pub fn status_of(&self, name: &str) -> Option<&HwStatus> {
        self.status.iter().find(|s| s.encoder.name == name)
    }
}

/// What the test is given and what it may assume of the machine.
#[derive(Debug, Clone)]
pub struct ProbeOptions {
    /// The graphics devices; None looks at `/dev` and `/sys`.
    pub gpus: Option<Vec<GpuDevice>>,
    /// The server runs in a container; None looks.
    pub container: Option<bool>,
    /// The `vainfo` program; None looks on the `PATH`.
    pub vainfo: Option<PathBuf>,
    /// This is a Mac (VideoToolbox is tried only there).
    pub apple: bool,
    /// The devices are files in `/dev` (VA-API is tried only where they are).
    pub unix_gpu: bool,
    /// How long each try is given.
    pub limits: Vec<Duration>,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        ProbeOptions {
            gpus: None,
            container: None,
            vainfo: None,
            apple: cfg!(target_os = "macos"),
            unix_gpu: cfg!(any(target_os = "linux", target_os = "freebsd")),
            limits: TEST_LIMITS.to_vec(),
        }
    }
}

/// A test encode with a plan: a few black frames, thrown away.
pub fn test_args(plan: &EncoderPlan) -> Vec<OsString> {
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin"].map(String::from).to_vec();
    args.extend(plan.input_args.iter().cloned());
    args.extend(["-f", "lavfi", "-i", "color=c=black:s=320x240:r=25:d=0.4"].map(String::from));
    let mut vf = format!("format={}", plan.pix_fmt);
    if let Some(up) = &plan.upload {
        vf.push(',');
        vf.push_str(up);
    }
    args.extend(["-vf".to_string(), vf, "-c:v".to_string(), plan.name.clone()]);
    args.extend(plan.args.iter().cloned());
    args.extend(["-f", "null", "-"].map(String::from));
    proc::args(args)
}

/// What a test run came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestRun {
    /// It ended well.
    pub ok: bool,
    /// Every limit ran out: the machine was too busy to say.
    pub timed_out: bool,
    /// What FFmpeg said, the start and the end of it.
    pub said: String,
}

/// Runs a short FFmpeg job at low priority with the patience a busy machine needs: a try that runs out of time is made again
/// with the next, longer limit. A program that can't be started is a failed run with the reason as what it said.
pub async fn run_test(ffmpeg: &Path, args: &[OsString], limits: &[Duration]) -> TestRun {
    let mut run = TestRun { ok: false, timed_out: false, said: String::new() };
    for (i, limit) in limits.iter().enumerate() {
        let opts = RunOptions {
            low_priority: true,
            timeout: Some(*limit),
            stderr_head: 4 << 10,
            stderr_end: 4 << 10,
            stdout_limit: 1 << 20,
        };
        match proc::run(ffmpeg, args, &opts).await {
            Ok(out) => return TestRun { ok: out.success(), timed_out: false, said: out.stderr },
            Err(MediaError::TimedOut { .. }) => {
                run.timed_out = true;
                run.said = format!("the test took longer than {} s: the machine may be too busy", limit.as_secs());
                tracing::info!(target: "transcode", limit_s = limit.as_secs(), tries_left = limits.len() - i - 1, "hardware test ran out of time: trying again with longer");
            }
            Err(e) => return TestRun { ok: false, timed_out: false, said: e.to_string() },
        }
    }
    run
}

/// The end of FFmpeg's output that says what went wrong: its error lines, or failing that its last line, at most `max` bytes.
pub fn last_lines(said: &str, max: usize) -> String {
    let bad: Vec<&str> = said
        .lines()
        .filter(|l| {
            let lo = l.to_lowercase();
            lo.contains("error") || lo.contains("failed") || lo.contains("cannot")
        })
        .map(str::trim)
        .collect();
    let mut out = bad.join(" / ");
    if out.is_empty() {
        let t = said.trim();
        out = t.rsplit('\n').next().unwrap_or(t).to_string();
    }
    if out.len() > max {
        let mut cut = out.len() - max;
        while !out.is_char_boundary(cut) {
            cut += 1;
        }
        out = out[cut..].to_string();
    }
    out
}

fn first_chars(s: &str, n: usize) -> String {
    s.char_indices().nth(n).map_or_else(|| s.to_string(), |(i, _)| s[..i].to_string())
}

/// Encodes a few black frames with one encoder and records what happened in its status.
pub async fn test_encoder(
    ffmpeg: &Path,
    st: &mut HwStatus,
    devices: &Devices,
    gpus: &[GpuDevice],
    container: bool,
    limits: &[Duration],
) {
    let plan = plan_for(st.encoder.name, &Profile::default(), devices);
    st.device = devices::device_of(&plan.input_args).unwrap_or_default();
    let run = run_test(ffmpeg, &test_args(&plan), limits).await;
    st.tested = true;
    st.working = run.ok;
    if run.ok {
        tracing::info!(target: "transcode", encoder = st.encoder.name, device = %st.device, "hardware encoder works");
        return;
    }
    let msg = run.said.trim().to_string();
    st.reason = devices::explain_encoder_error(st.encoder.vendor, &msg, container);
    if st.reason.is_empty() && run.timed_out {
        st.reason = "The test encode took too long: the machine may have been too busy. It's tested again when the server restarts.".into();
    }
    if st.encoder.vendor == "vaapi" && !st.reason.is_empty() {
        // A driver "missing" for a chip that has none here, such as WSL's own device.
        for d in gpus {
            if d.path == st.device && !d.vendor.is_empty() && d.vendor != "intel" && d.vendor != "amd" {
                let driver = if d.driver.is_empty() { "unknown" } else { &d.driver };
                st.reason = format!(
                    "The graphics device {} isn't Intel's or AMD's (its driver is {driver}): VA-API here has drivers for those only.",
                    d.path
                );
            }
        }
    }
    let mut short = msg.clone();
    if short.len() > 300
        && let Some(i) = short.rfind('\n').filter(|i| *i > 0)
    {
        short = short[i + 1..].to_string();
    }
    st.error = first_chars(&short, 300);
    // FFmpeg lists encoders this machine has no hardware for, so most of these failing says nothing is wrong.
    tracing::info!(target: "transcode", encoder = st.encoder.name, device = %st.device, reason = %st.reason, err = %st.error, "hardware encoder can't be used");
}

/// Tries a working Intel or VA-API encoder again with a bitrate limit, the options a stream away from home (or at a quality
/// chosen in the player) gets. The chips that encode only in their low-power mode (Celeron and Pentium N5105 and the like,
/// Arc, Core Ultra) keep to a bitrate only with Intel's HuC firmware loaded, which the host's kernel doesn't always do: there
/// the encoder passed its constant-quality test, every stream with a limit would fail on the chip at its start, and go on with
/// the processor. Found here instead, such streams go to the next encoder, or the processor, from the start, and Settings
/// says why. A test that runs out of time says nothing, and changes nothing.
pub async fn test_cap(ffmpeg: &Path, st: &mut HwStatus, devices: &Devices, gpus: &[GpuDevice]) {
    if st.encoder.vendor != "intel" && st.encoder.vendor != "vaapi" {
        return;
    }
    let plan = plan_for(st.encoder.name, &Profile { cap_rate: Some(CAP_TEST_RATE), ..Profile::default() }, devices);
    let run = run_test(ffmpeg, &test_args(&plan), &[Duration::from_secs(60)]).await;
    if run.ok || run.timed_out {
        return;
    }
    let msg = last_lines(&run.said, 300);
    st.no_cap = true;
    st.error = msg.clone();
    st.cap_reason = "It encodes at a constant quality but not within a bitrate limit here, so streams with a limit (away from home, or a quality chosen in the player) use the next encoder or the processor.".into();
    let on_intel = st.encoder.vendor == "intel" || gpus.iter().any(|d| d.path == st.device && d.vendor == "intel");
    if on_intel {
        st.cap_reason.push_str(" On Intel chips that encode only in low-power mode this needs the HuC firmware: on the host, add i915.enable_guc=2 to the kernel's options (or the NAS's own setting for it) and restart.");
    }
    tracing::info!(target: "transcode", encoder = st.encoder.name, device = %st.device, err = %msg, "hardware encoder can't keep to a bitrate limit");
}

/// Looks at the graphics devices, then test-encodes a few frames with every compiled hardware encoder that could work with
/// them. `compiled` is the set of encoders this FFmpeg has. Takes a minute or so on a busy machine; the server starts it in
/// the background once and keeps the answer.
pub async fn probe_hardware(ffmpeg: &Path, compiled: &BTreeSet<String>, o: &ProbeOptions) -> Probe {
    let gpus = o.gpus.clone().unwrap_or_else(devices::find_gpus);
    let container = o.container.unwrap_or_else(devices::in_container);
    for d in &gpus {
        if d.usable {
            tracing::info!(target: "transcode", device = %d.path, vendor = %d.vendor, driver = %d.driver, group = d.group, "graphics device found");
        } else {
            tracing::warn!(target: "transcode", device = %d.path, vendor = %d.vendor, group = d.group, mode = %d.mode, "graphics device can't be used: {} {}", d.problem, d.fix);
        }
    }
    let mut devs = Devices::from_found(&gpus);
    devs.unix_gpu = o.unix_gpu;
    let mut probe = Probe { gpus: gpus.clone(), devices: devs.clone(), container, ..Probe::default() };
    if let Some(d) =
        devices::pick_render(&gpus, "").filter(|d| o.unix_gpu && (d.vendor == "intel" || d.vendor == "amd"))
    {
        let found = o.vainfo.clone().or_else(vainfo::find_vainfo);
        let v = vainfo::read_va_info(found.as_deref(), &d.path).await;
        if !v.decode.is_empty() {
            tracing::info!(target: "transcode", device = %v.device, driver = %v.driver, decodes = v.decode.len(), low_power_only = v.low_power_only, "VA-API driver");
        }
        probe.vainfo = Some(v);
    }
    if o.unix_gpu && gpus.is_empty() {
        tracing::info!(target: "transcode", "no graphics device found: {}", devices::why_no_render(&[], "", "", container));
    }
    for e in HW_ENCODERS {
        let mut st = HwStatus::new(e, compiled.contains(e.name));
        let skip = !st.compiled || (e.vendor == "apple" && !o.apple) || (e.vendor == "vaapi" && !o.unix_gpu);
        if !skip {
            let reason = devices::missing_device(e.vendor, &gpus, container, o.unix_gpu);
            if reason.is_empty() {
                test_encoder(ffmpeg, &mut st, &devs, &gpus, container, &o.limits).await;
                if st.working {
                    test_cap(ffmpeg, &mut st, &devs, &gpus).await;
                }
            } else {
                tracing::info!(target: "transcode", encoder = e.name, reason = %reason, "hardware encoder can't be used");
                st.reason = reason;
            }
        }
        probe.status.push(st);
    }
    probe
}

/// The device FFmpeg chose among Vulkan's, read from its verbose output ("Device 0 selected: llvmpipe (LLVM 19.1.7, 256
/// bits) (software) (0x0)"): the name and the kind (`integrated`, `discrete`, `virtual`, `cpu`, `software`, `other`).
pub fn vulkan_selected(said: &str) -> Option<(String, String)> {
    const KINDS: [&str; 6] = ["integrated", "discrete", "virtual", "cpu", "software", "other"];
    for line in said.lines() {
        let Some(i) = line.find("Device ") else { continue };
        let rest = &line[i + 7..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Some(after) = rest[digits..].strip_prefix(" selected: ").filter(|_| digits > 0) else { continue };
        let mut from = 1;
        while let Some(at) = after[from.min(after.len())..].find(" (") {
            let pos = from.min(after.len()) + at;
            let tail = &after[pos + 2..];
            if let Some(kind) = tail.split_once(')').map(|(k, _)| k).filter(|k| KINDS.contains(k)) {
                return Some((after[..pos].to_string(), kind.to_string()));
            }
            from = pos + 1;
        }
    }
    None
}

/// Names the Vulkan device FFmpeg chose when it is a software one (Mesa's llvmpipe or lavapipe, SwiftShader); empty for a
/// real graphics chip, or no Vulkan at all (the test itself then fails).
pub fn software_vulkan_device(log: &str) -> String {
    for line in log.lines() {
        let Some(i) = line.find("selected:") else { continue };
        let dev = line[i + "selected:".len()..].trim();
        let low = dev.to_lowercase();
        if ["(software)", "llvmpipe", "lavapipe", "swiftshader"].iter().any(|w| low.contains(w)) {
            return dev.find(" (").filter(|j| *j > 0).map_or(dev, |j| &dev[..j]).to_string();
        }
        return String::new();
    }
    String::new()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn plan(name: &str) -> EncoderPlan {
        plan_for(name, &Profile::default(), &Devices::default())
    }

    #[test]
    fn the_test_encode_is_a_few_black_frames() {
        let a: Vec<String> = test_args(&plan("h264_vaapi")).iter().map(|s| s.to_string_lossy().into_owned()).collect();
        let line = a.join(" ");
        assert!(line.starts_with("-hide_banner -loglevel error -nostdin -vaapi_device /dev/dri/renderD128 -f lavfi -i color=c=black:s=320x240:r=25:d=0.4 -vf format=nv12,hwupload -c:v h264_vaapi -qp 23"), "{line}");
        assert!(line.ends_with("-f null -"));
        let line = test_args(&plan("h264_nvenc"))
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(line.contains("-vf format=yuv420p -c:v h264_nvenc -preset p4"), "{line}");
    }

    #[test]
    fn the_last_words_are_short() {
        assert_eq!(
            last_lines("a\n[h264_vaapi] Error x\nnoise\nIt failed here", 300),
            "[h264_vaapi] Error x / It failed here"
        );
        assert_eq!(last_lines("first\nlast line", 300), "last line");
        assert_eq!(last_lines(&format!("error {}", "z".repeat(400)), 20).len(), 20);
    }

    /// Port of TestSoftwareVulkanIsNoGraphicsChip.
    #[test]
    fn software_vulkan_is_no_graphics_chip() {
        for (log, want) in [
            (
                "[AVHWDeviceContext @ 0x1] GPU listing:\n[AVHWDeviceContext @ 0x1]     0: llvmpipe (LLVM 19.1.7, 256 bits) (software) (0x0)\n[AVHWDeviceContext @ 0x1] Device 0 selected: llvmpipe (LLVM 19.1.7, 256 bits) (software) (0x0)\n",
                "llvmpipe",
            ),
            (
                "[AVHWDeviceContext @ 0x1] Device 0 selected: SwiftShader Device (Subzero) (cpu) (0x0)\n",
                "SwiftShader Device",
            ),
            ("[AVHWDeviceContext @ 0x1] Device 0 selected: Intel(R) Graphics (ADL-N) (integrated) (0x46d1)\n", ""),
            ("[AVHWDeviceContext @ 0x1] Device 0 selected: NVIDIA GeForce RTX 3070 (discrete) (0x2484)\n", ""),
            ("Failed to set value 'vulkan=vk' for option 'init_hw_device'", ""),
        ] {
            assert_eq!(software_vulkan_device(log), want, "{log:?}");
        }
    }

    /// Port of TestVulkanSelectedKnowsSoftware: FFmpeg 7.1 calls llvmpipe "(software)", not "(cpu)".
    #[test]
    fn the_selected_vulkan_device_is_read() {
        let m = vulkan_selected(
            "[AVHWDeviceContext @ 0x1] Device 0 selected: llvmpipe (LLVM 19.1.7, 256 bits) (software) (0x0)",
        )
        .unwrap();
        assert_eq!(m, ("llvmpipe (LLVM 19.1.7, 256 bits)".to_string(), "software".to_string()));
        let m = vulkan_selected("x\nDevice 12 selected: Intel(R) Graphics (ADL-N) (integrated) (0x46d1)\n").unwrap();
        assert_eq!(m, ("Intel(R) Graphics (ADL-N)".to_string(), "integrated".to_string()));
        assert_eq!(vulkan_selected("Device 0 selected: nothing known"), None);
        assert_eq!(vulkan_selected("no device here"), None);
    }

    /// A stand-in FFmpeg for the tests: a shell script.
    #[cfg(unix)]
    pub(crate) fn fake_ffmpeg(dir: &Path, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        // Written under another name and renamed, then a short wait: a test forking in another thread can hold the
        // write handle for a moment, and running the script then fails with "text file busy" on Linux.
        let p = dir.join("ffmpeg");
        let part = dir.join("ffmpeg.part");
        std::fs::write(&part, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&part, &p).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        p
    }

    /// Port of TestCapTestFindsEncoderThatCantCap: the cap test runs the encoder with the options a stream with a bitrate limit
    /// gets, and marks it when that fails though the constant-quality test passed.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_cap_test_finds_an_encoder_that_cant_cap() {
        let dir = tempfile::tempdir().unwrap();
        let fake = fake_ffmpeg(
            dir.path(),
            "for a in \"$@\"; do [ \"$a\" = -maxrate ] && { echo 'Driver does not support VBR RC mode (supported modes: CQP).' >&2; exit 1; }; done\nexit 0",
        );
        let devs = Devices::default();
        let mut st = HwStatus::new(*super::super::encoders::hw_encoder("h264_vaapi").unwrap(), true);
        test_encoder(&fake, &mut st, &devs, &[], false, &TEST_LIMITS).await;
        assert!(st.working && st.tested, "constant quality should pass: {st:?}");
        test_cap(&fake, &mut st, &devs, &[]).await;
        assert!(
            st.no_cap && !st.cap_reason.is_empty() && st.error.contains("VBR"),
            "the limit's failure should be noted: {st:?}"
        );
        // Only Intel's and VA-API's encoders are tried again.
        let mut amf = HwStatus::new(*super::super::encoders::hw_encoder("h264_amf").unwrap(), true);
        amf.working = true;
        test_cap(&fake, &mut amf, &devs, &[]).await;
        assert!(!amf.no_cap, "AMF isn't tested with a limit");
    }

    /// A busy machine's test that runs out of time is made again with longer, and says nothing about the chip if it never
    /// finishes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_test_that_runs_out_of_time_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("first");
        let fake = fake_ffmpeg(
            dir.path(),
            &format!("if [ ! -e '{0}' ]; then : > '{0}'; sleep 5; fi\nexit 0", marker.display()),
        );
        let limits = [Duration::from_millis(400), Duration::from_secs(20)];
        let mut st = HwStatus::new(*super::super::encoders::hw_encoder("h264_nvenc").unwrap(), true);
        test_encoder(&fake, &mut st, &Devices::default(), &[], false, &limits).await;
        assert!(st.working, "the second, longer try passed: {st:?}");

        let slow = fake_ffmpeg(dir.path(), "sleep 5");
        let mut st = HwStatus::new(*super::super::encoders::hw_encoder("h264_nvenc").unwrap(), true);
        test_encoder(
            &slow,
            &mut st,
            &Devices::default(),
            &[],
            false,
            &[Duration::from_millis(200), Duration::from_millis(300)],
        )
        .await;
        assert!(!st.working && st.reason.contains("took too long"), "{st:?}");
    }

    /// The whole start-up test with a stand-in FFmpeg: encoders with no device aren't started at all, one that fails says why,
    /// one that passes is checked with a limit.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_start_up_test_tries_what_could_work() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("ran");
        let fake = fake_ffmpeg(
            dir.path(),
            &format!(
                "echo \"$@\" >> '{}'\ncase \"$*\" in *h264_nvenc*) echo 'Cannot load libcuda.so.1' >&2; exit 1;; esac\nexit 0",
                log.display()
            ),
        );
        let compiled: BTreeSet<String> =
            ["h264_nvenc", "h264_qsv", "h264_vaapi", "h264_amf", "h264_videotoolbox"].map(String::from).into();
        let intel = GpuDevice {
            path: "/dev/dri/renderD128".into(),
            vendor: "intel".into(),
            driver: "i915".into(),
            group: 105,
            usable: true,
            ..GpuDevice::default()
        };
        let o = ProbeOptions {
            gpus: Some(vec![intel]),
            container: Some(true),
            vainfo: None,
            apple: false,
            unix_gpu: true,
            limits: vec![Duration::from_secs(20)],
        };
        let p = probe_hardware(&fake, &compiled, &o).await;
        let st = |n: &str| p.status_of(n).unwrap().clone();
        assert!(
            !st("h264_nvenc").working && st("h264_nvenc").reason.contains("NVIDIA Container Toolkit"),
            "no NVIDIA device: not started: {:?}",
            st("h264_nvenc")
        );
        assert!(
            st("h264_qsv").working && !st("h264_qsv").no_cap && st("h264_vaapi").working,
            "{:?} {:?}",
            st("h264_qsv"),
            st("h264_vaapi")
        );
        assert!(!st("h264_amf").tested && st("h264_amf").reason.contains("No AMD"), "{:?}", st("h264_amf"));
        assert!(!st("h264_videotoolbox").tested, "VideoToolbox is for a Mac");
        let ran = std::fs::read_to_string(&log).unwrap();
        assert!(!ran.contains("nvenc") && !ran.contains("amf"), "nothing started for encoders with no device:\n{ran}");
        assert_eq!(ran.matches("-maxrate").count(), 2, "Quick Sync and VA-API are tried again with a limit:\n{ran}");
        assert_eq!(p.devices.vaapi, "/dev/dri/renderD128");
        assert_eq!(p.status.len(), 5);
    }

    /// VideoToolbox for real, on a Mac whose FFmpeg has it: the test encode passes, and a real stream with the options the
    /// server gives it makes segments. Skipped where the encoder isn't listed. Nothing is played.
    #[tokio::test]
    async fn video_toolbox_really_encodes() {
        let ffmpeg = Path::new("/opt/homebrew/bin/ffmpeg");
        if !cfg!(target_os = "macos") || !ffmpeg.is_file() {
            return;
        }
        let Ok(out) = proc::run(
            ffmpeg,
            &proc::args(["-hide_banner", "-encoders"]),
            &RunOptions { timeout: Some(Duration::from_secs(20)), ..RunOptions::default() },
        )
        .await
        else {
            return;
        };
        if !String::from_utf8_lossy(&out.stdout).contains("h264_videotoolbox") {
            return; // this FFmpeg has no VideoToolbox
        }
        let mut st = HwStatus::new(*super::super::encoders::hw_encoder("h264_videotoolbox").unwrap(), true);
        test_encoder(ffmpeg, &mut st, &Devices::default(), &[], false, &TEST_LIMITS).await;
        assert!(st.working, "the start-up test of VideoToolbox: {st:?}");
        let mut modes = vec![false];
        if cfg!(target_arch = "aarch64") {
            modes.push(true);
        }
        for quality in modes {
            for cap in [None, Some("2000k")] {
                let dir = tempfile::tempdir().unwrap();
                let plan = plan_for(
                    "h264_videotoolbox",
                    &Profile { crf: 21, cap_rate: cap, video_toolbox_quality: quality, ..Profile::default() },
                    &Devices::default(),
                );
                let mut args: Vec<String> = [
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-nostdin",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc=s=1280x720:r=30:d=2",
                    "-vf",
                ]
                .map(String::from)
                .to_vec();
                args.push(format!("setsar=1,format={}", plan.pix_fmt));
                args.extend(["-c:v".to_string(), plan.name.clone()]);
                args.extend(plan.args.iter().cloned());
                args.extend(
                    [
                        "-force_key_frames",
                        "expr:gte(t,n_forced*1)",
                        "-g",
                        "30",
                        "-f",
                        "hls",
                        "-hls_time",
                        "1",
                        "-hls_segment_type",
                        "fmp4",
                        "-hls_fmp4_init_filename",
                        "init.mp4",
                        "-hls_list_size",
                        "0",
                        "-hls_segment_filename",
                    ]
                    .map(String::from),
                );
                args.push(dir.path().join("seg%05d.m4s").to_string_lossy().into_owned());
                // FFmpeg puts the init segment in the folder before the last `/`, on Windows too.
                args.push(format!("{}/out.m3u8", dir.path().display()));
                let opts =
                    RunOptions { timeout: Some(Duration::from_secs(60)), low_priority: true, ..RunOptions::default() };
                let out = proc::run(ffmpeg, &proc::args(&args), &opts).await.unwrap();
                assert!(out.success(), "quality {quality}, cap {cap:?}: {}\n{:?}", out.stderr, plan.args);
                let segs = std::fs::read_dir(dir.path())
                    .unwrap()
                    .filter_map(Result::ok)
                    .filter(|e| e.file_name().to_string_lossy().starts_with("seg"))
                    .count();
                assert!(
                    segs >= 2 && dir.path().join("init.mp4").is_file() && dir.path().join("out.m3u8").is_file(),
                    "quality {quality}, cap {cap:?}: {segs} segments"
                );
            }
        }
    }
}
