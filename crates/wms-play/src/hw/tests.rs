// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Ports of the Go tests of the hardware choice: TestPlanFallsBackToSoftware, TestPlanSkipsEncoderThatCantCap, TestGPUPipeline,
//! TestGPUFallsBack, TestEncoderCap, TestWhyNotTheGraphicsChip and TestGPUPipeFollowsVAInfo.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use wms_media::hw::{HW_ENCODERS, HwStatus, Probe, parse_va_info};

use super::HardwareSelector;
use super::paths::path_list;
use crate::hls::{Burn, HdrRange};
use crate::hls::{
    ChoiceRequest, CommandParams, EncoderSelector, Hole, HwChoice, HwSource, Input, Level, Quality, Spec, command_line,
    step_down, why_processor,
};

const ALL_PATHS: [&str; 5] =
    ["pipeline:cuda", "pipeline:qsv", "pipeline:vaapi", "pipeline:videotoolbox", "tonemap:libplacebo"];

/// A selector for an FFmpeg with these encoders, whose tests found these encoders and paths working.
fn selector(compiled: &[&str], working: &[&str], paths: &[&str]) -> HardwareSelector {
    let sel = HardwareSelector::new(compiled.iter().map(|s| (*s).to_string()).collect());
    let status = HW_ENCODERS
        .iter()
        .map(|e| {
            let mut s = HwStatus::new(*e, compiled.contains(&e.name));
            s.tested = true;
            s.working = working.contains(&e.name);
            s
        })
        .collect();
    let mut list = path_list();
    for p in &mut list {
        p.tested = true;
        p.working = paths.contains(&p.id);
    }
    sel.set_results(Probe { status, ..Probe::default() }, list);
    sel
}

fn gpu_selector() -> HardwareSelector {
    selector(
        &["libx264", "h264_nvenc", "h264_qsv", "h264_vaapi"],
        &["h264_nvenc", "h264_qsv", "h264_vaapi"],
        &ALL_PATHS,
    )
}

fn input() -> Input {
    // Only a Checked input can be made, and only the guard makes one.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("in.mkv");
    std::fs::write(&p, b"not really a film").unwrap();
    Input::file(wms_guard::check(&p, None).unwrap())
}

fn base_spec() -> Spec {
    let mut s = Spec::new("v-a", input(), 60.0);
    s.segment_sec = 4.0;
    s.video_codec = "h264".into();
    s.pix_fmt = "yuv420p".into();
    s.max_height = Some(720);
    s
}

fn source_of(s: &Spec) -> HwSource {
    HwSource {
        codec: s.video_codec.clone(),
        pix_fmt: s.pix_fmt.clone(),
        video_filter: s.video_filter.clone(),
        tone_map: s.tone_map,
        subs: s.burn.is_some(),
        cpu_only: s.copy_video
            || s.no_video
            || s.hold_last_frame
            || !s.holes.is_empty()
            || !s.quality.video_args.is_empty(),
        target_codec: s.target_codec.clone(),
        cap_rate: s.cap_rate(),
    }
}

fn choose_at(sel: &HardwareSelector, s: &Spec, level: Level) -> HwChoice {
    sel.choose(&ChoiceRequest { level, preset: s.preset.as_deref(), quality: &s.quality, source: source_of(s) })
}

/// The command line a new stream of `s` gets with encoder `enc` allowed, and what it uses of the chip.
fn line(sel: &HardwareSelector, enc: &str, mut s: Spec) -> (String, HwChoice) {
    s.quality.hw = vec![enc.to_string()];
    let hc = choose_at(sel, &s, Level::Gpu);
    let p =
        CommandParams { dir: Path::new("/t/v-a-r1"), hw: &hc, rate: 1.0, readrate_burst: false, cpus: 4, host_cpus: 4 };
    let text =
        command_line(&s, 0, &p).args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
    (text, hc)
}

/// Port of TestPlanFallsBackToSoftware (LIB2-063, 069): NVENC is compiled in but was never found working, so libx264 is used.
#[test]
fn an_encoder_never_found_working_falls_back_to_software() {
    let mut s = base_spec();
    s.quality = Quality { hw: vec!["h264_nvenc".into()], preset: Some("medium".into()), crf: 19, ..Quality::default() };
    let sel = HardwareSelector::new(["libx264", "h264_nvenc"].map(String::from).into());
    let c = choose_at(&sel, &s, Level::Gpu);
    assert_eq!(c.encoder.codec, "libx264", "before the tests have finished");
    assert_eq!(&c.encoder.args[..4], ["-preset", "medium", "-crf", "19"]);
    let sel = selector(&["libx264", "h264_nvenc"], &[], &[]);
    assert_eq!(choose_at(&sel, &s, Level::Gpu).encoder.codec, "libx264", "tested and failed");
    let sel = selector(&["libx264", "h264_nvenc"], &["h264_nvenc"], &[]);
    let c = choose_at(&sel, &s, Level::Gpu);
    assert!(c.encoder.codec == "h264_nvenc" && c.encoder.args[1] == "p5", "{c:?}");
    assert!(c.encoder.args.join(" ").ends_with("-forced-idr 1"), "forced keyframes are IDR: {:?}", c.encoder.args);
    // Expert options replace the encoder options.
    s.quality = Quality { video_args: vec!["-crf".into(), "30".into()], ..Quality::default() };
    assert_eq!(choose_at(&sel, &s, Level::Gpu).encoder.args, ["-crf", "30"]);
    // An encoder this FFmpeg doesn't have is never chosen, however well the tests went.
    let sel = selector(&["libx264"], &["h264_nvenc"], &[]);
    s.quality = Quality { hw: vec!["h264_nvenc".into()], ..Quality::default() };
    assert_eq!(choose_at(&sel, &s, Level::Gpu).encoder.codec, "libx264");
}

/// Software encoders in order: libx264, libopenh264, mpeg4 as the last resort (LIB2-069).
#[test]
fn software_encoders_are_tried_in_order() {
    let s = base_spec();
    for (compiled, want) in [
        (&["libx264", "libopenh264"][..], "libx264"),
        (&["libopenh264"], "libopenh264"),
        (&["aac"], "mpeg4"),
        (&[], "libx264"),
    ] {
        let sel = HardwareSelector::new(compiled.iter().map(|s| (*s).to_string()).collect());
        assert_eq!(choose_at(&sel, &s, Level::Gpu).encoder.codec, want, "{compiled:?}");
    }
    let sel = HardwareSelector::new(["aac".to_string()].into());
    let c = choose_at(&sel, &s, Level::Gpu);
    assert_eq!((c.encoder.args.join(" "), c.encoder.pix_fmt), ("-q:v 4".to_string(), "yuv420p".to_string()));
    let mut capped = s.clone();
    capped.quality.capped = true;
    capped.video_bitrate = Some("2000k".into());
    assert!(
        choose_at(&sel, &capped, Level::Gpu).encoder.args.join(" ").contains("-maxrate 2000k"),
        "even the last resort keeps to a limit"
    );
    // The preset a job asks for is for libx264 only.
    let mut fast = s.clone();
    fast.preset = Some("ultrafast".into());
    assert_eq!(choose_at(&gpu_selector(), &fast, Level::Software).encoder.args[1], "ultrafast");
}

/// Port of TestPlanSkipsEncoderThatCantCap: an encoder that works at a constant quality but not within a bitrate limit (Intel's
/// low-power encoders without the HuC firmware) is passed over for streams with a limit, and only for them.
#[test]
fn an_encoder_that_cant_cap_is_passed_over_for_streams_with_a_limit() {
    let sel = HardwareSelector::new(["libx264", "h264_qsv", "h264_vaapi"].map(String::from).into());
    let status = HW_ENCODERS
        .iter()
        .map(|e| {
            let mut s = HwStatus::new(*e, ["h264_qsv", "h264_vaapi"].contains(&e.name));
            s.working = s.compiled;
            s.no_cap = e.name == "h264_qsv";
            s.cap_reason = "no limit".into();
            s
        })
        .collect();
    sel.set_results(Probe { status, ..Probe::default() }, path_list());
    let mut s = base_spec();
    s.quality.hw = vec!["h264_qsv".into(), "h264_vaapi".into()];
    assert_eq!(choose_at(&sel, &s, Level::Gpu).encoder.codec, "h264_qsv", "no limit");
    s.quality.capped = true;
    s.video_bitrate = Some("3808k".into());
    let c = choose_at(&sel, &s, Level::Gpu);
    assert_eq!(c.encoder.codec, "h264_vaapi", "with a limit: the next encoder");
    assert!(
        c.encoder.args.join(" ").contains("-rc_mode VBR -b:v 3046k -maxrate 3808k -bufsize 7616k"),
        "{:?}",
        c.encoder.args
    );
    s.quality.hw = vec!["h264_qsv".into()];
    assert_eq!(choose_at(&sel, &s, Level::Gpu).encoder.codec, "libx264", "with a limit and no other encoder");
    assert!(choose_at(&sel, &s, Level::Gpu).encoder.args.join(" ").ends_with("-maxrate 3808k -bufsize 7616k"));
    // The report says why.
    let r = sel.report().unwrap();
    let qsv = r.encoders.iter().find(|e| e.name == "h264_qsv").unwrap();
    assert!(r.done && qsv.working && qsv.no_cap && qsv.cap_reason == "no limit");
}

/// Port of TestGPUPipeline: with a hardware encoder and a picture its chip decodes, the picture stays on the chip.
#[test]
fn the_picture_stays_on_the_chip() {
    let sel = gpu_selector();
    let base = base_spec();
    let (got, hc) = line(&sel, "h264_nvenc", base.clone());
    for want in [
        "-hwaccel cuda -hwaccel_output_format cuda",
        "scale_cuda=w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,720)/2)*2':format=nv12,setsar=1 -c:v h264_nvenc",
    ] {
        assert!(got.contains(want), "NVENC: want {want:?} in\n{got}");
    }
    assert!(
        hc.on_gpu() && !got.contains("hwdownload") && !got.contains("format=yuv420p") && !got.contains("-hwaccel auto"),
        "NVENC: the picture should stay on the chip:\n{got}"
    );
    let (got, _) = line(&sel, "h264_qsv", base.clone());
    assert!(
        got.contains("-hwaccel qsv -hwaccel_output_format qsv") && got.contains("scale_qsv="),
        "Quick Sync:\n{got}"
    );
    let (got, _) = line(&sel, "h264_vaapi", base.clone());
    assert!(
        got.contains("-hwaccel vaapi -hwaccel_output_format vaapi")
            && got.contains("scale_vaapi=")
            && !got.contains("hwupload"),
        "VA-API: decoded, scaled and encoded on the chip, with nothing to upload:\n{got}"
    );
    assert!(got.contains("-vaapi_device /dev/dri/renderD128") && got.contains("-hwaccel_device /dev/dri/renderD128"));

    // Interlaced: the chip's own deinterlacer, before the picture is resized.
    let mut inter = base.clone();
    inter.video_filter = Some("bwdif=mode=send_frame:parity=auto:deint=interlaced".into());
    assert!(
        line(&sel, "h264_nvenc", inter.clone())
            .0
            .contains("bwdif_cuda=mode=send_frame:parity=auto:deint=interlaced,scale_cuda=")
    );
    let (got, hc) = line(&sel, "h264_qsv", inter);
    assert!(
        !hc.on_gpu() && got.contains("bwdif="),
        "Quick Sync has no bwdif of its own here, so the processor does it all:\n{got}"
    );

    // HDR: resized on the chip in ten bits, brought out and mapped on the chip by libplacebo.
    let mut hdr = base.clone();
    (hdr.video_codec, hdr.pix_fmt, hdr.tone_map, hdr.max_height) =
        ("hevc".into(), "yuv420p10le".into(), Some(HdrRange::Pq), Some(1080));
    let (got, hc) = line(&sel, "h264_nvenc", hdr.clone());
    assert!(
        hc.placebo
            && got.contains("-init_hw_device vulkan=vk -filter_hw_device vk")
            && got.contains("format=p010le,hwdownload,format=p010le,setparams=")
            && got.contains("libplacebo=tonemapping=hable"),
        "HDR: scaled on the chip, mapped by libplacebo:\n{got}"
    );
    assert!(
        !got.contains("zscale") && !got.contains("libplacebo=w="),
        "HDR: already brought to size, and not by the processor:\n{got}"
    );
    // libx264 still has its HDR mapped on the chip, resizing on the way.
    let (got, hc) = line(&sel, "libx264", hdr.clone());
    assert!(
        hc.placebo
            && !hc.on_gpu()
            && got.contains("libplacebo=w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,1080)/2)*2':")
            && !got.contains("zscale"),
        "software encoding maps HDR on the chip:\n{got}"
    );
    // VA-API: libplacebo's device is not VA-API's.
    assert!(
        !choose_at(
            &gpu_selector(),
            &{
                let mut s = hdr.clone();
                s.quality.hw = vec!["h264_vaapi".into()];
                s
            },
            Level::Gpu
        )
        .placebo
    );
    // Without a working Vulkan device: the processor's chain.
    let no_vulkan = selector(&["libx264", "h264_nvenc"], &["h264_nvenc"], &["pipeline:cuda"]);
    let (got, hc) = line(&no_vulkan, "h264_nvenc", hdr.clone());
    assert!(
        !hc.placebo && got.contains("zscale=t=linear") && !got.contains("vulkan"),
        "no libplacebo: the processor maps:\n{got}"
    );

    let mut subs = base.clone();
    subs.burn = Some(Burn { index: 0, text: true, file: None });
    assert!(
        line(&sel, "h264_nvenc", subs).0.contains("format=nv12,hwdownload,format=nv12,subtitles="),
        "subtitles are drawn by the processor, after the chip"
    );

    // What the chip doesn't decode, or nothing known about the picture: as before.
    let with = |f: &dyn Fn(&mut Spec)| {
        let mut s = base.clone();
        f(&mut s);
        s
    };
    for (name, sp) in [
        ("10-bit H.264", with(&|s| s.pix_fmt = "yuv420p10le".into())),
        ("4:2:2", with(&|s| s.pix_fmt = "yuv422p".into())),
        ("MPEG-4 part 2", with(&|s| s.video_codec = "mpeg4".into())),
        ("not known", with(&|s| s.video_codec = String::new())),
        ("cut stretches", with(&|s| s.holes = vec![Hole { at: 1.0, length: 2.0 }])),
        ("held last frame", with(&|s| s.hold_last_frame = true)),
    ] {
        let (got, hc) = line(&sel, "h264_nvenc", sp);
        assert!(!hc.on_gpu() && got.contains("-hwaccel auto"), "{name}: decoded as before:\n{got}");
    }
    let (got, hc) = line(&sel, "libx264", base.clone());
    assert!(!hc.on_gpu() && !got.contains("-hwaccel"), "software encoding is unchanged:\n{got}");
    // A path that wasn't found working, or that the owner turned off, isn't used.
    let untested = selector(&["libx264", "h264_nvenc"], &["h264_nvenc"], &[]);
    assert!(!line(&untested, "h264_nvenc", base.clone()).1.on_gpu(), "an untested pipeline is used");
    sel.set_paths_off(["pipeline:cuda"]);
    assert!(!line(&sel, "h264_nvenc", base.clone()).1.on_gpu(), "a pipeline the owner turned off is used");
    assert!(sel.gpu_paths().iter().any(|p| p.id == "pipeline:cuda" && p.off));
    sel.set_paths_off(Vec::<String>::new());
    assert!(line(&sel, "h264_nvenc", base).1.on_gpu());
}

/// Port of TestGPUFallsBack (LIB2-054, 056): a job that fails using the chip takes its stream a step down; a failure before
/// anything was made stops other streams of that kind trying the chip; running out of the chip's room doesn't.
#[test]
fn a_failure_takes_the_stream_a_step_down() {
    let sel = gpu_selector();
    let mut sp = base_spec();
    sp.video_codec = "hevc".into();
    sp.quality.hw = vec!["h264_nvenc".into()];
    let hc = choose_at(&sel, &sp, Level::Gpu);
    assert!(hc.on_gpu() && hc.key.is_some(), "expected the GPU pipeline");
    // The first failure: the processor decodes, NVENC still encodes.
    let (next, forget) = step_down(&hc, true, "exit status 1");
    assert_eq!((next, forget), (Level::CpuDecode, true));
    let hc2 = choose_at(&sel, &sp, next);
    let got = {
        let p = CommandParams {
            dir: Path::new("/t/v-a-r1"),
            hw: &hc2,
            rate: 1.0,
            readrate_burst: false,
            cpus: 4,
            host_cpus: 4,
        };
        command_line(&sp, 0, &p).args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
    };
    assert!(
        !hc2.on_gpu() && !got.contains("-hwaccel") && got.contains("-c:v h264_nvenc"),
        "after a failure the processor decodes, for NVENC:\n{got}"
    );
    sel.forget(hc.key.as_deref().unwrap());
    assert!(
        !line(&sel, "h264_nvenc", sp.clone()).1.on_gpu(),
        "another stream of the same kind doesn't try the failed pipeline again"
    );
    let mut diff = sp.clone();
    diff.video_codec = "h264".into();
    assert!(line(&sel, "h264_nvenc", diff.clone()).1.on_gpu(), "a different kind of picture still tries the chip");
    // The second failure: the processor does it all.
    let (next, _) = step_down(&hc2, false, "exit status 1");
    assert_eq!(next, Level::Software);
    assert_eq!(choose_at(&sel, &sp, next).encoder.codec, "libx264", "after the encoder failed too, libx264");

    // Out of the chip's room: this stream steps down, others still try.
    let sel2 = gpu_selector();
    let hc = choose_at(&sel2, &sp, Level::Gpu);
    let full = "[h264_nvenc] OpenEncodeSessionEx failed: incompatible client key (21)";
    let (next, forget) = step_down(&hc, true, full);
    assert_eq!((next, forget), (Level::CpuDecode, false), "the stream steps down, and nobody is told to forget");
    assert!(line(&sel2, "h264_nvenc", sp).1.on_gpu(), "a chip that was only full is still tried by other streams");
}

/// Port of TestEncoderCap (LIB2-055): NVENC's sessions are limited; past the limit a new job takes the next encoder allowed, or
/// the processor.
#[test]
fn nvenc_runs_eight_jobs_at_most() {
    let sel = gpu_selector();
    for _ in 0..8 {
        sel.started("h264_nvenc");
    }
    let mut sp = base_spec();
    sp.quality.hw = vec!["h264_nvenc".into(), "h264_qsv".into()];
    assert_eq!(choose_at(&sel, &sp, Level::Gpu).encoder.codec, "h264_qsv", "NVENC full: the next encoder");
    sp.quality.hw = vec!["h264_nvenc".into()];
    assert_eq!(
        choose_at(&sel, &sp, Level::Gpu).encoder.codec,
        "libx264",
        "NVENC full and nothing else allowed: the processor"
    );
    let r = sel.report().unwrap();
    assert!(
        r.encoders.iter().find(|e| e.name == "h264_nvenc").unwrap().at_cap
            && !r.encoders.iter().find(|e| e.name == "h264_qsv").unwrap().at_cap
    );
    sel.ended("h264_nvenc");
    assert_eq!(choose_at(&sel, &sp, Level::Gpu).encoder.codec, "h264_nvenc", "room again");
    // Software jobs aren't counted, and an end can't go below nothing.
    sel.started("libx264");
    assert_eq!(sel.running("libx264"), 0);
    for _ in 0..20 {
        sel.ended("h264_nvenc");
    }
    assert_eq!(sel.running("h264_nvenc"), 0);
}

/// Port of TestWhyNotTheGraphicsChip (LIB2-057, with the selector's report): each encoder's reason.
#[test]
fn the_report_says_why_the_processor_is_used() {
    let sel = HardwareSelector::new(["libx264", "h264_qsv", "h264_vaapi"].map(String::from).into());
    let status = HW_ENCODERS
        .iter()
        .map(|e| {
            let mut s = HwStatus::new(*e, ["h264_qsv", "h264_vaapi"].contains(&e.name));
            s.tested = s.compiled;
            s.reason = match e.name {
                "h264_qsv" => "No graphics device was passed to the container".into(),
                "h264_vaapi" => "isn't in group 105, which owns /dev/dri/renderD128".into(),
                _ => String::new(),
            };
            s
        })
        .collect();
    let mut sp = base_spec();
    sp.quality.hw = vec!["h264_qsv".into(), "h264_vaapi".into()];
    let hc = choose_at(&sel, &sp, Level::Gpu);
    let why = why_processor(&sp, &hc, sel.report().as_ref()).unwrap();
    assert!(why.contains("still being tested"), "{why}");
    sel.set_results(Probe { status, ..Probe::default() }, path_list());
    let why = why_processor(&sp, &choose_at(&sel, &sp, Level::Gpu), sel.report().as_ref()).unwrap();
    assert!(
        why.contains("Intel Quick Sync: No graphics device") && why.contains("group 105"),
        "each encoder's reason: {why}"
    );
    assert!(
        why_processor(&base_spec(), &choose_at(&sel, &base_spec(), Level::Gpu), sel.report().as_ref())
            .unwrap()
            .contains("Settings"),
        "none turned on"
    );
    let working = selector(&["libx264", "h264_qsv"], &["h264_qsv"], &[]);
    assert_eq!(
        why_processor(&sp, &choose_at(&working, &sp, Level::Gpu), working.report().as_ref()),
        None,
        "Quick Sync works"
    );
}

/// Port of TestGPUPipeFollowsVAInfo (LIB2-078): the pipelines take only what the driver said it decodes, and everything as
/// before when it said nothing.
#[test]
fn the_pipelines_follow_what_the_driver_decodes() {
    const GEN9: &str = "vainfo: Driver version: Intel iHD driver for Intel(R) Gen Graphics - 25.2.3 ()
      VAProfileH264Main               :\tVAEntrypointVLD
      VAProfileH264High               :\tVAEntrypointVLD
      VAProfileHEVCMain               :\tVAEntrypointVLD
      VAProfileVP9Profile0            :\tVAEntrypointVLD
";
    let sel = gpu_selector();
    let status = HW_ENCODERS
        .iter()
        .map(|e| {
            let mut s = HwStatus::new(*e, true);
            s.working = true;
            s
        })
        .collect();
    let mut probe = Probe { status, vainfo: Some(parse_va_info("/dev/dri/renderD128", GEN9)), ..Probe::default() };
    let mut paths = path_list();
    paths.iter_mut().for_each(|p| p.working = true);
    sel.set_results(probe.clone(), paths.clone());
    let pipe = |enc: &str, codec: &str, pix: &str| {
        let mut s = base_spec();
        (s.video_codec, s.pix_fmt, s.quality.hw) = (codec.into(), pix.into(), vec![enc.into()]);
        choose_at(&sel, &s, Level::Gpu).on_gpu()
    };
    for enc in ["h264_qsv", "h264_vaapi"] {
        assert!(pipe(enc, "h264", "yuv420p"), "{enc}: H.264 decodes on this chip");
        assert!(!pipe(enc, "av1", "yuv420p"), "{enc}: AV1 doesn't decode on a 9th-generation chip");
        assert!(!pipe(enc, "hevc", "yuv420p10le"), "{enc}: 10-bit HEVC doesn't decode here");
    }
    assert!(pipe("h264_nvenc", "av1", "yuv420p"), "NVIDIA's pipeline doesn't follow VA-API's driver");
    probe.vainfo = None;
    sel.set_results(probe, paths);
    assert!(pipe("h264_vaapi", "av1", "yuv420p"), "without vainfo the chip is tried as before");
}

/// HEVC stays on the processor for live conversions (libx265, ten bits kept unless HDR is mapped), and a limit applies to it.
#[test]
fn hevc_is_kept_on_the_processor_with_its_limit() {
    let sel = gpu_selector();
    let mut s = base_spec();
    s.target_codec = "hevc".into();
    s.pix_fmt = "yuv420p10le".into();
    s.quality.hw = vec!["h264_nvenc".into()];
    let c = choose_at(&sel, &s, Level::Gpu);
    assert_eq!(
        (c.encoder.codec.as_str(), c.encoder.pix_fmt.as_str(), c.on_gpu(), c.key.is_none()),
        ("libx265", "yuv420p10le", false, true)
    );
    s.quality.capped = true;
    s.video_bitrate = Some("4000k".into());
    assert!(choose_at(&sel, &s, Level::Gpu).encoder.args.join(" ").ends_with("-maxrate 4000k -bufsize 8000k"));
}

/// The machine's class reaches the engine's configuration.
#[test]
fn the_engine_is_set_up_for_the_machine() {
    use wms_media::hw::{Class, Machine};
    let sel = gpu_selector();
    let mut cfg = crate::hls::Config::new("/usr/bin/ffmpeg".into(), "/tmp/t".into());
    let m = Machine { class: Class::Tiny, cores: 2, host_cores: 4, memory_mb: 1024 };
    // 0 says the computer decides, and what is shown as the limit afterwards is never 0.
    cfg.max_transcodes = 0;
    super::configure(&mut cfg, &sel, &m);
    assert!(cfg.max_transcodes > 0);
    assert!((cfg.small_machine)() && cfg.cpus == 2 && cfg.host_cpus == 4);
    let mut s = base_spec();
    s.quality.hw = vec!["h264_nvenc".into()];
    assert_eq!(
        cfg.selector
            .choose(&ChoiceRequest { level: Level::Gpu, preset: None, quality: &s.quality, source: source_of(&s) })
            .encoder
            .codec,
        "h264_nvenc"
    );
    super::configure(&mut cfg, &sel, &Machine { class: Class::Roomy, cores: 8, host_cores: 8, memory_mb: 16000 });
    assert!(!(cfg.small_machine)());
}

/// The tests run once and the answer is kept: a second start does nothing, and nothing runs afterwards.
#[cfg(unix)]
#[tokio::test]
async fn the_start_up_tests_run_once_and_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("ran");
    let fake = dir.path().join("ffmpeg");
    wms_media::proc::write_program(&fake, &format!("#!/bin/sh\necho \"$*\" >> '{}'\nexit 0\n", log.display())).unwrap();
    let sel = HardwareSelector::new(["libx264", "h264_nvenc", "h264_qsv"].map(String::from).into());
    assert!(!sel.hardware_status().1, "not done before the tests");
    let nvidia = wms_media::hw::GpuDevice {
        path: "/dev/nvidia0".into(),
        vendor: "nvidia".into(),
        driver: "nvidia".into(),
        usable: true,
        group: 0,
        ..Default::default()
    };
    let opts = wms_media::hw::ProbeOptions {
        gpus: Some(vec![nvidia]),
        container: Some(false),
        vainfo: None,
        apple: false,
        unix_gpu: true,
        limits: vec![std::time::Duration::from_secs(20)],
    };
    assert!(sel.start(fake.clone(), opts.clone()));
    assert!(!sel.start(fake, opts), "a second start does nothing");
    for _ in 0..200 {
        if sel.hardware_status().1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let (list, done) = sel.hardware_status();
    assert!(done);
    assert!(list.iter().find(|s| s.encoder.name == "h264_nvenc").unwrap().working, "{list:?}");
    assert!(!list.iter().find(|s| s.encoder.name == "h264_qsv").unwrap().working, "no Intel device: not started");
    let nv = sel.gpu_paths().into_iter().find(|p| p.id == "pipeline:cuda").unwrap();
    assert!(!nv.working && nv.reason.contains("no scale_cuda"), "this FFmpeg lists no filters: {nv:?}");
    let g = sel.graphics();
    assert!(g.line().contains("video encoding yes (NVIDIA NVENC)"), "{}", g.line());
    // Nothing runs after the tests: the count of runs doesn't change.
    let before = std::fs::read_to_string(&log).unwrap().lines().count();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let _ = choose_at(&sel, &base_spec(), Level::Gpu);
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), before);
}
