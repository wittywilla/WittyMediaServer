// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The encoder a conversion uses and how much of the graphics chip it takes: the plug-in point for the hardware work.
//!
//! The session asks an [`EncoderSelector`] for an [`HwChoice`] at every start of FFmpeg. The built-in
//! [`SoftwareSelector`] answers with libx264 (libx265 for HEVC) on the processor; the hardware worker supplies one that
//! knows which chips work. What a failed run says about the next one ([`step_down`], [`out_of_room`]), what is told to
//! the player ([`Work`], LIB2-058) and what the log says about the processor being used ([`why_processor`], LIB2-057) are
//! here, because they follow the session.

use std::fmt::Write as _;

use super::spec::Quality;

/// An encoder and what it needs on the command line: the codec name plus extra arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderChoice {
    /// FFmpeg's encoder name (`libx264`, `h264_nvenc`).
    pub codec: String,
    /// Options after `-c:v`.
    pub args: Vec<String>,
    /// Options placed before the first `-i` (device setup).
    pub input_args: Vec<String>,
    /// The pixel format fed to the encoder after the filters.
    pub pix_fmt: String,
    /// A filter appended after `format=` (VAAPI's `hwupload`).
    pub upload: Option<String>,
}

impl EncoderChoice {
    /// The software encoder (LIB2-069): libx264 with preset `veryfast` unless told, crf 21, High profile, level 4.1 and
    /// no open GOP; `libx265` for HEVC, at ten bits when `ten_bit`. The expert options replace the arguments entirely.
    pub fn software(target_codec: &str, quality: &Quality, preset: Option<&str>, ten_bit: bool) -> EncoderChoice {
        let crf = if quality.crf == 0 { 21 } else { quality.crf };
        let preset = preset.or(quality.preset.as_deref()).filter(|p| !p.is_empty()).unwrap_or("veryfast").to_string();
        let (codec, pix_fmt, mut args) = if target_codec == "hevc" {
            let pix = if ten_bit { "yuv420p10le" } else { "yuv420p" };
            let args = [
                "-preset",
                &preset,
                "-crf",
                &(crf + 2).min(51).to_string(),
                "-pix_fmt",
                pix,
                "-tag:v",
                "hvc1",
                "-x265-params",
                "scenecut=0:open-gop=0",
            ]
            .map(String::from)
            .to_vec();
            ("libx265", pix, args)
        } else {
            let args = [
                "-preset",
                &preset,
                "-crf",
                &crf.to_string(),
                "-profile:v",
                "high",
                "-level",
                "4.1",
                "-pix_fmt",
                "yuv420p",
                "-x264-params",
                "scenecut=0:open_gop=0",
            ]
            .map(String::from)
            .to_vec();
            ("libx264", "yuv420p", args)
        };
        if !quality.video_args.is_empty() {
            args.clone_from(&quality.video_args);
        }
        EncoderChoice {
            codec: codec.to_string(),
            args,
            input_args: Vec::new(),
            pix_fmt: pix_fmt.to_string(),
            upload: None,
        }
    }

    /// Whether this is an encoder on the graphics chip.
    pub fn is_hardware(&self) -> bool {
        is_hardware(&self.codec)
    }
}

/// The hardware encoders, in order of preference (LIB2-063).
pub const HARDWARE_ENCODERS: [&str; 5] = ["h264_nvenc", "h264_qsv", "h264_videotoolbox", "h264_amf", "h264_vaapi"];

/// Whether an encoder is on the graphics chip rather than the processor.
pub fn is_hardware(codec: &str) -> bool {
    HARDWARE_ENCODERS.contains(&codec)
}

/// How much of the graphics chip a stream uses. A job that fails takes its stream a step down for its later jobs, and the
/// viewer's request is answered by the next job without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Level {
    /// Decoded, resized and HDR-mapped on the chip where it can be; encoded by the hardware encoder.
    #[default]
    Gpu,
    /// Decoded and filtered by the processor, encoded by the hardware encoder.
    CpuDecode,
    /// All on the processor.
    Software,
}

/// The chip family of a [`GpuPipe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeFamily {
    /// NVIDIA.
    Cuda,
    /// Intel Quick Sync.
    Qsv,
    /// VAAPI (Linux, Intel or AMD).
    Vaapi,
    /// Apple: decodes only; FFmpeg brings each frame back itself.
    VideoToolbox,
}

/// Keeps a hardware encoder's picture on the graphics chip from decoding to encoding (LIB2-074): the chip decodes the
/// file, resizes the picture and hands it to its own encoder, with nothing copied through the computer's memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuPipe {
    /// Goes before the picture's `-i`: decode on the chip and keep the frames there.
    pub input: Vec<String>,
    /// The chip's family.
    pub family: PipeFamily,
    /// Its identifier, `pipeline:cuda` and so on.
    pub id: &'static str,
}

/// What the hardware work knows that decides a pipeline: the device Quick Sync and VAAPI are on, and what this chip's
/// driver decodes (None when it didn't say).
#[derive(Debug, Clone, Default)]
pub struct PipeHints {
    /// Quick Sync has a device of its own (named `qs`).
    pub qsv_device: bool,
    /// The VAAPI device, `/dev/dri/renderD128` for instance.
    pub vaapi_device: Option<String>,
    /// Whether the driver decodes this codec at this bit depth; None means not known.
    pub driver_decodes: Option<bool>,
}

impl GpuPipe {
    /// The pipeline for this encoder and source picture, if there is one (whether or not it works here is for the
    /// caller to know). Decode codecs by family; ten bits not for H.264, MPEG-2 or VC-1; only 4:2:0 pictures.
    pub fn for_encoder(encoder: &str, codec: &str, pix_fmt: &str, hints: &PipeHints) -> Option<GpuPipe> {
        let (family, decodes): (_, &[&str]) = match encoder {
            "h264_nvenc" => (PipeFamily::Cuda, &["h264", "hevc", "vp9", "av1", "mpeg2video", "vc1"]),
            "h264_qsv" => (PipeFamily::Qsv, &["h264", "hevc", "vp9", "av1", "mpeg2video"]),
            "h264_vaapi" => (PipeFamily::Vaapi, &["h264", "hevc", "vp9", "av1", "mpeg2video", "vc1"]),
            "h264_videotoolbox" => (PipeFamily::VideoToolbox, &["h264", "hevc", "vp9", "av1", "mpeg2video"]),
            _ => return None,
        };
        if !decodes.contains(&codec) {
            return None;
        }
        match pix_fmt {
            "yuv420p" | "yuvj420p" | "nv12" => {}
            "yuv420p10le" | "p010le" if !matches!(codec, "h264" | "mpeg2video" | "vc1") => {}
            _ => return None,
        }
        if matches!(family, PipeFamily::Qsv | PipeFamily::Vaapi) && hints.driver_decodes == Some(false) {
            return None;
        }
        let strs = |a: &[&str]| a.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        Some(match family {
            PipeFamily::Cuda => GpuPipe {
                input: strs(&["-hwaccel", "cuda", "-hwaccel_output_format", "cuda"]),
                family,
                id: "pipeline:cuda",
            },
            PipeFamily::Qsv => {
                let mut input = strs(&["-hwaccel", "qsv", "-hwaccel_output_format", "qsv"]);
                if hints.qsv_device {
                    input.extend(strs(&["-hwaccel_device", "qs"]));
                }
                GpuPipe { input, family, id: "pipeline:qsv" }
            }
            PipeFamily::Vaapi => {
                let mut input = strs(&["-hwaccel", "vaapi", "-hwaccel_output_format", "vaapi"]);
                if let Some(d) = &hints.vaapi_device {
                    input.extend(strs(&["-hwaccel_device", d]));
                }
                GpuPipe { input, family, id: "pipeline:vaapi" }
            }
            PipeFamily::VideoToolbox => {
                GpuPipe { input: strs(&["-hwaccel", "videotoolbox"]), family, id: "pipeline:videotoolbox" }
            }
        })
    }

    /// The frames stay on the chip, so the filters before the encoder are the chip's.
    pub fn on_chip(&self) -> bool {
        self.family != PipeFamily::VideoToolbox
    }

    fn suffix(&self) -> &'static str {
        match self.family {
            PipeFamily::Cuda => "cuda",
            PipeFamily::Qsv => "qsv",
            PipeFamily::Vaapi => "vaapi",
            PipeFamily::VideoToolbox => "",
        }
    }

    /// The chip's version of the processor's `bwdif` with these options; None when the chip has none (only NVIDIA does).
    pub fn deinterlace(&self, cpu_filter: &str) -> Option<String> {
        let opts = cpu_filter.strip_prefix("bwdif=")?;
        (self.family == PipeFamily::Cuda).then(|| format!("bwdif_cuda={opts}"))
    }

    /// Brings the picture to at most `max_height` lines (0 for its own) on the chip with square pixels, in `pix_fmt`
    /// (`nv12`, or `p010le` to keep ten bits for HDR mapping). Also the filter that brings the frames into the
    /// computer's memory in that format, for what only the processor does (subtitles, HDR mapping).
    pub fn scale(&self, max_height: u32, pix_fmt: &str) -> (String, String) {
        let h = if max_height > 0 { format!("trunc(min(ih,{max_height})/2)*2") } else { "trunc(ih/2)*2".to_string() };
        let scale = format!("scale_{}=w='trunc(iw*sar*oh/ih/2)*2':h='{h}':format={pix_fmt}", self.suffix());
        (scale, format!("hwdownload,format={pix_fmt}"))
    }
}

/// What one start of FFmpeg uses of the chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwChoice {
    /// The encoder.
    pub encoder: EncoderChoice,
    /// The pipeline, when the chip decodes and resizes too.
    pub pipe: Option<GpuPipe>,
    /// HDR is mapped on the chip (libplacebo); the Vulkan device is asked for.
    pub placebo: bool,
    /// The stream's level when this was chosen.
    pub level: Level,
    /// The kind of job (encoder, codec, pixel format, tone map, subtitles), for [`EncoderSelector::forget`] when a
    /// pipeline or tone map was used; None when it used neither.
    pub key: Option<String>,
}

impl HwChoice {
    /// Everything on the processor with this encoder.
    pub fn software(encoder: EncoderChoice) -> HwChoice {
        HwChoice { encoder, pipe: None, placebo: false, level: Level::Software, key: None }
    }

    /// The picture is decoded by the chip.
    pub fn on_gpu(&self) -> bool {
        self.pipe.is_some()
    }

    /// What this choice uses, for the player (LIB2-058). `copy` when the picture isn't converted.
    pub fn work(&self, copy: bool) -> Work {
        if copy {
            return Work { encoder: "copy".to_string(), ..Work::default() };
        }
        Work {
            encoder: self.encoder.codec.clone(),
            gpu_encode: self.encoder.is_hardware(),
            gpu_decode: self.pipe.as_ref().is_some_and(GpuPipe::on_chip),
            gpu_tone_map: self.placebo,
            hdr_left: false,
            running: false,
        }
    }
}

/// What a stream's conversion is doing, for the player's stream information (LIB2-058). A stream steps down to the
/// processor when the chip fails it, so this is what its latest job uses, not what was hoped for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Work {
    /// FFmpeg's video encoder, or `copy` when the picture isn't converted.
    pub encoder: String,
    /// A hardware encoder.
    pub gpu_encode: bool,
    /// The chip also decodes and resizes the picture.
    pub gpu_decode: bool,
    /// HDR is mapped on the chip.
    pub gpu_tone_map: bool,
    /// HDR sent as it is, not mapped, because this machine can't do that in time (live TV sets it).
    pub hdr_left: bool,
    /// A job is converting now; otherwise this is what the next one would use.
    pub running: bool,
}

/// What the picture is, for choosing the encoder and the pipeline.
#[derive(Debug, Clone, Default)]
pub struct HwSource {
    /// The source codec; empty when not known.
    pub codec: String,
    /// The source pixel format.
    pub pix_fmt: String,
    /// The processor's filters before resizing (a deinterlacer).
    pub video_filter: Option<String>,
    /// HDR to map.
    pub tone_map: Option<super::spec::HdrRange>,
    /// Subtitles are drawn in.
    pub subs: bool,
    /// Something only the processor does comes before resizing (cut stretches, a held last frame, the owner's own
    /// encoder options, a copied picture).
    pub cpu_only: bool,
    /// The codec of the converted picture (`h264`, `hevc`).
    pub target_codec: String,
    /// A hard limit on the picture's bitrate (`3808k`) that the encoder is told in the way it really obeys; None when the
    /// engine adds an ordinary `-maxrate` itself or there is no limit.
    pub cap_rate: Option<String>,
}

/// What a selector is asked.
#[derive(Debug, Clone)]
pub struct ChoiceRequest<'a> {
    /// How much of the chip this stream may still use.
    pub level: Level,
    /// The libx264 preset for this job, when faster than the profile's.
    pub preset: Option<&'a str>,
    /// The owner's quality profile.
    pub quality: &'a Quality,
    /// The picture.
    pub source: HwSource,
}

/// What the hardware encoders look like, for [`why_processor`].
#[derive(Debug, Clone, Default)]
pub struct HardwareReport {
    /// The tests have finished (a minute or so after the server starts).
    pub done: bool,
    /// One entry per encoder.
    pub encoders: Vec<EncoderStatus>,
}

/// One hardware encoder's test result.
#[derive(Debug, Clone, Default)]
pub struct EncoderStatus {
    /// FFmpeg's name.
    pub name: String,
    /// What it is called to a person.
    pub label: String,
    /// This FFmpeg has it.
    pub compiled: bool,
    /// It passed its test.
    pub working: bool,
    /// It can't hold a bitrate cap.
    pub no_cap: bool,
    /// Why it can't.
    pub cap_reason: String,
    /// Why it failed its test.
    pub reason: String,
    /// It runs as many jobs as it can.
    pub at_cap: bool,
}

/// Chooses the encoder and what the chip does for each start of FFmpeg. The hardware worker implements this; sessions
/// call [`EncoderSelector::choose`] with the stream's level, and report starts, ends and failures.
pub trait EncoderSelector: Send + Sync {
    /// Picks the encoder and pipeline for one job.
    fn choose(&self, req: &ChoiceRequest<'_>) -> HwChoice;

    /// A job with this encoder started (for per-encoder session limits such as NVENC's 8, LIB2-055).
    fn started(&self, _encoder: &str) {}

    /// A job with this encoder ended.
    fn ended(&self, _encoder: &str) {}

    /// A job of this kind (see [`HwChoice::key`]) failed before it made anything, and not for want of room: no stream
    /// should try it on the chip again.
    fn forget(&self, _key: &str) {}

    /// What the encoders' tests found, for words in the log; None when nothing is known.
    fn report(&self) -> Option<HardwareReport> {
        None
    }
}

/// The selector with no hardware: libx264 on the processor, libx265 for a picture kept in HEVC.
#[derive(Debug, Clone, Copy, Default)]
pub struct SoftwareSelector;

impl EncoderSelector for SoftwareSelector {
    fn choose(&self, req: &ChoiceRequest<'_>) -> HwChoice {
        let ten = req.source.pix_fmt.contains("10") || req.source.pix_fmt.contains("12");
        let target = if req.source.target_codec.is_empty() { "h264" } else { &req.source.target_codec };
        let mut enc = EncoderChoice::software(
            target,
            req.quality,
            req.preset,
            ten && target == "hevc" && req.source.tone_map.is_none(),
        );
        if let Some(rate) = req.source.cap_rate.as_deref() {
            let profile = wms_media::hw::Profile {
                cap_rate: Some(rate),
                video_args: &req.quality.video_args,
                ..wms_media::hw::Profile::default()
            };
            enc.args = wms_media::hw::encoders::cap_args("libx264", &enc.args, &profile);
        }
        HwChoice { encoder: enc, pipe: None, placebo: false, level: req.level, key: None }
    }
}

/// What a failed job says about its stream's next jobs (LIB2-054, 056): the level they should use (the same when nothing
/// of the chip's was used), and whether this kind of job shouldn't be tried on the chip again by any stream (it failed
/// before it made anything, and not for want of room on the chip).
pub fn step_down(c: &HwChoice, early: bool, said: &str) -> (Level, bool) {
    if c.key.is_some() {
        return (c.level.max(Level::CpuDecode), early && !out_of_room(said));
    }
    if c.encoder.is_hardware() {
        return (Level::Software, false);
    }
    (c.level, false)
}

/// FFmpeg failed for want of the chip's memory or encoding sessions, which says nothing about whether the chip can do the
/// job when it has room (LIB2-056).
pub fn out_of_room(said: &str) -> bool {
    let said = said.to_lowercase();
    [
        "openencodesessionex",
        "out of memory",
        "cuda_error_out_of_memory",
        "cannot allocate memory",
        "incompatible client key",
        "no free encoding sessions",
        "resource temporarily unavailable",
    ]
    .iter()
    .any(|w| said.contains(w))
}

/// Why a job converts on the processor rather than the graphics chip, in words for the log (LIB2-057): None when the chip
/// encodes or nothing is converted. An owner whose NAS has an Intel or AMD chip reads this to find what is missing (the
/// device, the render group, a driver, the setting). Said once per run, naming the reason.
pub fn why_processor(spec: &super::spec::Spec, hc: &HwChoice, report: Option<&HardwareReport>) -> Option<String> {
    if spec.copy_video || spec.no_video || hc.encoder.is_hardware() {
        return None;
    }
    if hc.level >= Level::Software {
        return Some("the graphics chip failed this stream earlier, so it goes on with the processor".to_string());
    }
    if !spec.quality.video_args.is_empty() {
        return Some("the expert encoder options in Settings are the processor's".to_string());
    }
    if spec.quality.hw.is_empty() {
        return Some("no hardware encoder is turned on in Settings".to_string());
    }
    let Some(report) = report.filter(|r| r.done) else {
        return Some(
            "the hardware encoders are still being tested (a minute or so after the server starts)".to_string(),
        );
    };
    let mut why = Vec::new();
    for st in report.encoders.iter().filter(|s| spec.quality.hw.contains(&s.name)) {
        let mut line = String::new();
        if !st.compiled {
            let _ = write!(line, "{}: not in this FFmpeg", st.label);
        } else if st.working && st.no_cap && spec.quality.capped {
            let _ = write!(line, "{}: {}", st.label, st.cap_reason);
        } else if st.working && st.at_cap {
            let _ = write!(line, "{}: running as many streams as it can", st.label);
        } else if !st.working && !st.reason.is_empty() {
            let _ = write!(line, "{}: {}", st.label, st.reason);
        } else if !st.working {
            let _ = write!(line, "{}: failed its test", st.label);
        }
        if !line.is_empty() {
            why.push(line);
        }
    }
    Some(if why.is_empty() { "no hardware encoder works here".to_string() } else { why.join("; ") })
}

/// Threads for the decoder and libx264 of a stream someone is watching, whose picture comes out `height` lines high
/// (0 when not known, taken as 1080 or less); 0 leaves it to FFmpeg (LIB2-053). FFmpeg starts a decoding thread for each
/// processor thread and libx264 one and a half, each holding pictures of its own: a 20-thread machine held twice the
/// memory for the same speed. At eight processor threads or fewer FFmpeg's own choice is about this anyway, and speed
/// matters more there; but a container held to fewer processors than the machine has is told its own count.
pub fn stream_threads(height: u32, cpus: u32, host_cpus: u32) -> (u32, u32) {
    const STREAM_THREADS: u32 = 8;
    if cpus <= STREAM_THREADS {
        if cpus < host_cpus {
            return (cpus, cpus);
        }
        return (0, 0);
    }
    let encode = if height > 1088 { (2 * STREAM_THREADS).min(cpus * 3 / 2) } else { STREAM_THREADS };
    (STREAM_THREADS, encode)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn software_defaults() {
        let q = Quality::default();
        let e = EncoderChoice::software("h264", &q, None, false);
        assert_eq!(e.codec, "libx264");
        assert_eq!(
            e.args.join(" "),
            "-preset veryfast -crf 21 -profile:v high -level 4.1 -pix_fmt yuv420p -x264-params scenecut=0:open_gop=0"
        );
        let fast = EncoderChoice::software("h264", &q, Some("ultrafast"), false);
        assert_eq!(fast.args[1], "ultrafast");
        let x265 = EncoderChoice::software("hevc", &q, None, true);
        assert_eq!((x265.codec.as_str(), x265.pix_fmt.as_str()), ("libx265", "yuv420p10le"));
        assert!(x265.args.join(" ").contains("-tag:v hvc1"));
        let expert = Quality { video_args: vec!["-preset".into(), "fast".into()], ..Quality::default() };
        assert_eq!(EncoderChoice::software("h264", &expert, None, false).args, vec!["-preset", "fast"]);
    }

    /// Port of TestStreamThreads' arithmetic: a small machine is left to FFmpeg, a big one capped, 4K gets more.
    #[test]
    fn thread_counts() {
        assert_eq!(stream_threads(1080, 4, 4), (0, 0));
        assert_eq!(stream_threads(1080, 8, 8), (0, 0));
        assert_eq!(stream_threads(1080, 2, 8), (2, 2), "a container held to fewer processors");
        assert_eq!(stream_threads(1080, 20, 20), (8, 8));
        assert_eq!(stream_threads(2160, 20, 20), (8, 16));
        assert_eq!(stream_threads(2160, 12, 12), (8, 16));
        assert_eq!(stream_threads(1088, 20, 20), (8, 8));
    }

    #[test]
    fn pipelines_follow_the_chip_and_picture() {
        let h = PipeHints::default();
        let p = GpuPipe::for_encoder("h264_nvenc", "h264", "yuv420p", &h).unwrap();
        assert_eq!(p.input.join(" "), "-hwaccel cuda -hwaccel_output_format cuda");
        assert_eq!(p.deinterlace("bwdif=mode=send_frame").as_deref(), Some("bwdif_cuda=mode=send_frame"));
        let (scale, down) = p.scale(720, "nv12");
        assert_eq!(scale, "scale_cuda=w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,720)/2)*2':format=nv12");
        assert_eq!(down, "hwdownload,format=nv12");
        assert!(
            GpuPipe::for_encoder("h264_qsv", "h264", "yuv420p", &h).is_some_and(|q| q.deinterlace("bwdif=x").is_none())
        );
        // What the chip doesn't decode: 10-bit H.264, 4:2:2, old codecs, unknown pictures, other encoders.
        assert!(GpuPipe::for_encoder("h264_nvenc", "h264", "yuv420p10le", &h).is_none());
        assert!(GpuPipe::for_encoder("h264_nvenc", "hevc", "yuv420p10le", &h).is_some());
        assert!(GpuPipe::for_encoder("h264_nvenc", "h264", "yuv422p", &h).is_none());
        assert!(GpuPipe::for_encoder("h264_nvenc", "mpeg4", "yuv420p", &h).is_none());
        assert!(GpuPipe::for_encoder("h264_nvenc", "", "yuv420p", &h).is_none());
        assert!(GpuPipe::for_encoder("libx264", "h264", "yuv420p", &h).is_none());
        assert!(GpuPipe::for_encoder("h264_qsv", "vc1", "yuv420p", &h).is_none());
        let no = PipeHints { driver_decodes: Some(false), ..PipeHints::default() };
        assert!(GpuPipe::for_encoder("h264_vaapi", "hevc", "yuv420p", &no).is_none());
        let va = PipeHints { vaapi_device: Some("/dev/dri/renderD128".into()), ..PipeHints::default() };
        assert!(
            GpuPipe::for_encoder("h264_vaapi", "h264", "nv12", &va)
                .is_some_and(|p| p.input.ends_with(&["-hwaccel_device".into(), "/dev/dri/renderD128".into()]))
        );
        let vt = GpuPipe::for_encoder("h264_videotoolbox", "h264", "yuv420p", &h).unwrap();
        assert!(!vt.on_chip());
    }

    fn chip_choice(key: bool, hw: bool, level: Level) -> HwChoice {
        let mut enc = EncoderChoice::software("h264", &Quality::default(), None, false);
        if hw {
            enc.codec = "h264_nvenc".to_string();
        }
        HwChoice { encoder: enc, pipe: None, placebo: false, level, key: key.then(|| "k".to_string()) }
    }

    /// Port of TestGPUFallsBack's steps.
    #[test]
    fn a_failure_steps_down() {
        assert_eq!(step_down(&chip_choice(true, true, Level::Gpu), true, "x"), (Level::CpuDecode, true));
        assert_eq!(step_down(&chip_choice(true, true, Level::CpuDecode), false, "x"), (Level::CpuDecode, false));
        assert_eq!(step_down(&chip_choice(false, true, Level::CpuDecode), false, "x"), (Level::Software, false));
        let full = "[h264_nvenc] OpenEncodeSessionEx failed: incompatible client key (21)";
        assert_eq!(
            step_down(&chip_choice(true, true, Level::Gpu), true, full),
            (Level::CpuDecode, false),
            "only full: others still try"
        );
        assert_eq!(step_down(&chip_choice(false, false, Level::Software), true, "x"), (Level::Software, false));
        assert!(
            out_of_room("CUDA_ERROR_OUT_OF_MEMORY")
                && out_of_room("Cannot allocate memory")
                && !out_of_room("Error while filtering")
        );
    }

    #[test]
    fn work_says_what_a_job_uses() {
        let mut c = chip_choice(true, true, Level::Gpu);
        c.pipe = GpuPipe::for_encoder("h264_nvenc", "hevc", "yuv420p", &PipeHints::default());
        c.placebo = true;
        let w = c.work(false);
        assert_eq!((w.encoder.as_str(), w.gpu_encode, w.gpu_decode, w.gpu_tone_map), ("h264_nvenc", true, true, true));
        assert_eq!(c.work(true), Work { encoder: "copy".into(), ..Work::default() });
        let w = chip_choice(false, false, Level::Software).work(false);
        assert_eq!((w.encoder.as_str(), w.gpu_encode, w.gpu_decode, w.gpu_tone_map), ("libx264", false, false, false));
    }
}
