// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The encoders and their settings (LIB2-063 to 073): which hardware encoders there are and in what order they are
//! tried, the options each is given for a constant quality or a bitrate cap, the options an owner may set by hand, and
//! the limits on a bitrate.

use super::devices::Devices;

/// A hardware encoder WittyMediaServer can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HwEncoder {
    /// FFmpeg's encoder name.
    pub name: &'static str,
    /// What it is called to a person.
    pub label: &'static str,
    /// `nvidia`, `intel`, `apple`, `amd` or `vaapi`.
    pub vendor: &'static str,
}

/// The hardware H.264 encoders in the order they are preferred (LIB2-063).
pub const HW_ENCODERS: [HwEncoder; 5] = [
    HwEncoder { name: "h264_nvenc", label: "NVIDIA NVENC", vendor: "nvidia" },
    HwEncoder { name: "h264_qsv", label: "Intel Quick Sync", vendor: "intel" },
    HwEncoder { name: "h264_videotoolbox", label: "Apple VideoToolbox", vendor: "apple" },
    HwEncoder { name: "h264_amf", label: "AMD AMF (VCE/VCN)", vendor: "amd" },
    HwEncoder { name: "h264_vaapi", label: "VAAPI (Linux: Intel/AMD)", vendor: "vaapi" },
];

/// The hardware encoder with this name, if it is one of the H.264 encoders above.
pub fn hw_encoder(name: &str) -> Option<&'static HwEncoder> {
    HW_ENCODERS.iter().find(|e| e.name == name)
}

/// The most jobs each hardware encoder runs at once (LIB2-055). NVIDIA's ordinary cards open a limited number of encoding
/// sessions (eight with current drivers, fewer with older ones); a job past that would fail to start, so it is given the
/// next encoder, or the processor.
pub fn encoder_cap(name: &str) -> Option<usize> {
    (name == "h264_nvenc").then_some(8)
}

/// Whether VideoToolbox takes a constant quality (`-q:v`). FFmpeg allows that on Apple silicon only: an Intel Mac's
/// FFmpeg refuses to open the encoder with it, so there it is given a bitrate. The server and its FFmpeg are built for
/// the same chip.
pub const fn video_toolbox_quality() -> bool {
    cfg!(target_arch = "aarch64")
}

/// The part of the owner's quality profile an encoder's options are made from.
#[derive(Debug, Clone, Copy)]
pub struct Profile<'a> {
    /// The libx264 preset; empty for the default.
    pub preset: &'a str,
    /// Constant quality (lower is better); 0 means 21. Mapped onto each hardware encoder's own scale.
    pub crf: u32,
    /// A hard limit on the video bitrate such as `3808k`. Every encoder is told in the way it really obeys, and the expert
    /// options can't lift it.
    pub cap_rate: Option<&'a str>,
    /// Expert mode: replaces the encoder's options entirely.
    pub video_args: &'a [String],
    /// VideoToolbox takes `-q:v` (see [`video_toolbox_quality`]); a field so tests can try both chips.
    pub video_toolbox_quality: bool,
}

impl Default for Profile<'_> {
    fn default() -> Self {
        Profile { preset: "", crf: 0, cap_rate: None, video_args: &[], video_toolbox_quality: video_toolbox_quality() }
    }
}

/// Everything needed to run one encoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderPlan {
    /// FFmpeg's encoder name.
    pub name: String,
    /// The options after `-c:v`.
    pub args: Vec<String>,
    /// The pixel format fed to the encoder.
    pub pix_fmt: String,
    /// Options placed before the first `-i` (device setup).
    pub input_args: Vec<String>,
    /// A filter appended after `format=` (VAAPI's `hwupload`).
    pub upload: Option<String>,
}

fn strs(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_string()).collect()
}

/// The options and settings for one encoder at this quality (LIB2-064 to 069, 071, 073).
///
/// NVENC: presets p1 to p7 from the x264 preset, constant quality crf plus 2. Quick Sync: presets veryfast to slow, global
/// quality crf plus 2. VideoToolbox: `-q:v` 102 minus twice crf on Apple silicon, otherwise 6 Mb/s. AMF: quality speed,
/// balanced or quality, qp_i crf plus 1 and qp_p crf plus 3. VAAPI: nv12 uploaded to the chip, `-qp` crf plus 2.
/// libx264: preset `veryfast` unless told, crf 21, High profile, level 4.1, no open GOP.
pub fn plan_for(name: &str, p: &Profile<'_>, devices: &Devices) -> EncoderPlan {
    let crf = if p.crf == 0 { 21 } else { p.crf };
    let c = crf.to_string();
    let mut plan = EncoderPlan {
        name: name.to_string(),
        args: Vec::new(),
        pix_fmt: "yuv420p".into(),
        input_args: Vec::new(),
        upload: None,
    };
    match name {
        "h264_nvenc" => {
            plan.args = strs(&[
                "-preset",
                nvenc_preset(p.preset),
                "-tune",
                "ll",
                "-rc",
                "vbr",
                "-cq",
                &(crf + 2).min(51).to_string(),
                "-b:v",
                "0",
            ]);
        }
        "h264_qsv" => {
            plan.pix_fmt = "nv12".into();
            plan.input_args = devices.device_args("qsv");
            plan.args = strs(&["-preset", qsv_preset(p.preset), "-global_quality", &(crf + 2).min(51).to_string()]);
        }
        "h264_videotoolbox" => {
            if p.video_toolbox_quality {
                let vq = (102 - 2 * i64::from(crf)).max(1);
                plan.args = strs(&["-q:v", &vq.to_string(), "-realtime", "1"]);
            } else {
                // As libopenh264's, for want of a quality setting.
                plan.args = strs(&["-b:v", "6M", "-realtime", "1"]);
            }
        }
        "h264_amf" => {
            plan.args = strs(&[
                "-quality",
                amf_quality(p.preset),
                "-rc",
                "cqp",
                "-qp_i",
                &(crf + 1).min(51).to_string(),
                "-qp_p",
                &(crf + 3).min(51).to_string(),
            ]);
        }
        "h264_vaapi" => {
            plan.pix_fmt = "nv12".into();
            plan.input_args = devices.device_args("vaapi");
            plan.upload = Some("hwupload".into());
            plan.args = strs(&["-qp", &(crf + 2).min(51).to_string()]);
        }
        "libx264" => {
            let preset = if p.preset.is_empty() { "veryfast" } else { p.preset };
            plan.args = strs(&[
                "-preset",
                preset,
                "-crf",
                &c,
                "-profile:v",
                "high",
                "-level",
                "4.1",
                "-pix_fmt",
                "yuv420p",
                "-x264-params",
                "scenecut=0:open_gop=0",
            ]);
        }
        "libopenh264" => {
            plan.args = strs(&["-b:v", "6M", "-pix_fmt", "yuv420p", "-profile:v", "high"]);
        }
        "mpeg4" => {
            plan.args = strs(&["-q:v", "4"]);
        }
        _ => {}
    }
    // The last-resort encoder takes none of the processor's expert options.
    if !p.video_args.is_empty() && name != "mpeg4" {
        plan.args = p.video_args.to_vec();
    }
    if p.cap_rate.is_some() {
        plan.args = cap_args(name, &plan.args, p);
    }
    let idr = forced_idr(name, &plan.args);
    plan.args.extend(idr);
    plan
}

/// Makes a keyframe the stream asks for (`-force_key_frames`, at every segment's start) a real one (LIB2-073). Quick Sync
/// and NVENC make an ordinary I-frame of it unless told, and FFmpeg's HLS muxer cuts segments only at real keyframes:
/// segments meant to be 4 s came out at the encoder's own interval, so seeking landed in the wrong place. VA-API makes an
/// IDR frame of it by itself. Not added when the expert options say so themselves.
pub fn forced_idr(name: &str, args: &[String]) -> Vec<String> {
    let opt = match name {
        "h264_qsv" | "hevc_qsv" => "-forced_idr",
        "h264_nvenc" | "hevc_nvenc" => "-forced-idr",
        _ => return Vec::new(),
    };
    if args.iter().any(|a| a == opt) {
        return Vec::new();
    }
    vec![opt.to_string(), "1".to_string()]
}

/// Gives an encoder a hard bitrate limit (LIB2-071). libx264 and NVENC keep their constant quality and only stop at the
/// limit; the others ignore a limit in their constant quality modes, so they switch to a target bitrate (4/5 of the limit)
/// below it. Expert options get the limit last, so it wins.
pub fn cap_args(name: &str, args: &[String], p: &Profile<'_>) -> Vec<String> {
    let bits = p.cap_rate.map_or(0, parse_rate);
    if bits <= 0 {
        return args.to_vec();
    }
    let limit = ["-maxrate".to_string(), rate_arg(bits), "-bufsize".to_string(), rate_arg(2 * bits)];
    let target = rate_arg(bits * 4 / 5);
    let with = |mut first: Vec<String>| {
        first.extend(limit.iter().cloned());
        first
    };
    if !p.video_args.is_empty() {
        return with(args.to_vec());
    }
    match name {
        "libx264" | "h264_nvenc" | "libx265" | "hevc_nvenc" => with(args.to_vec()),
        "h264_qsv" => with(strs(&["-preset", qsv_preset(p.preset), "-b:v", &target])),
        "h264_videotoolbox" => with(strs(&["-b:v", &target, "-realtime", "1"])),
        "h264_amf" => with(strs(&["-quality", amf_quality(p.preset), "-rc", "vbr_peak", "-b:v", &target])),
        "h264_vaapi" => with(strs(&["-rc_mode", "VBR", "-b:v", &target])),
        "libopenh264" => with(strs(&["-b:v", &target, "-pix_fmt", "yuv420p", "-profile:v", "high"])),
        _ => with(strs(&["-b:v", &target])),
    }
}

/// Reads a bitrate such as `8M`, `1500k` or `2000000` as bits per second (0 when it isn't a rate).
pub fn parse_rate(s: &str) -> i64 {
    let s = s.trim();
    let (digits, mul) = match s.chars().last() {
        Some('k' | 'K') => (&s[..s.len() - 1], 1e3),
        Some('m' | 'M') => (&s[..s.len() - 1], 1e6),
        _ => (s, 1.0),
    };
    match digits.parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 && v <= 1e12 => (v * mul) as i64,
        _ => 0,
    }
}

/// A bitrate as FFmpeg is told it: whole kilobits.
pub fn rate_arg(bits: i64) -> String {
    format!("{}k", bits / 1000)
}

/// What a total bitrate limit leaves each part (LIB2-071).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capped {
    /// The picture's hard limit, such as `3808k`.
    pub cap_rate: String,
    /// The sound's bitrate.
    pub audio_rate: String,
}

/// Applies a total bitrate limit (picture and sound together, such as `4M`): sound stays within it (192k, or 128k at 2 Mb/s
/// or less), the picture gets the rest and at least 200k, and a lower limit chosen in Settings (`max_rate`) still counts.
/// None when `total` isn't a rate.
pub fn with_cap(total: &str, audio_rate: &str, max_rate: &str) -> Option<Capped> {
    let bits = parse_rate(total);
    if bits <= 0 {
        return None;
    }
    let mut audio = parse_rate(audio_rate);
    let mut audio_name = audio_rate.to_string();
    if audio <= 0 || audio > 192_000 {
        audio = 192_000;
        audio_name = "192k".into();
    }
    if bits <= 2_000_000 {
        audio = audio.min(128_000);
        audio_name = "128k".into();
    }
    let mut video = (bits - audio).max(200_000);
    let own = parse_rate(max_rate);
    if own > 0 && own < video {
        video = own;
    }
    Some(Capped { cap_rate: rate_arg(video), audio_rate: audio_name })
}

/// NVENC's preset for an x264 preset: p1 (fastest) to p7 (best).
pub fn nvenc_preset(x264: &str) -> &'static str {
    match x264 {
        "ultrafast" | "superfast" => "p1",
        "veryfast" => "p3",
        "faster" | "fast" => "p4",
        "medium" => "p5",
        "slow" | "slower" | "veryslow" => "p6",
        _ => "p4",
    }
}

/// Quick Sync's preset for an x264 preset.
pub fn qsv_preset(x264: &str) -> &'static str {
    match x264 {
        "ultrafast" | "superfast" | "veryfast" => "veryfast",
        "faster" | "fast" => "faster",
        "medium" => "medium",
        "slow" | "slower" | "veryslow" => "slow",
        _ => "veryfast",
    }
}

/// AMF's quality for an x264 preset.
pub fn amf_quality(x264: &str) -> &'static str {
    match x264 {
        "medium" | "slow" | "slower" | "veryslow" => "quality",
        "fast" | "faster" => "balanced",
        _ => "speed",
    }
}

/// The options the expert fields may set (LIB2-072): they tune encoding and nothing else. FFmpeg's options can also read
/// and write any file (`-i`, an output name, `-attach`, `-dump_attachment`, `-passlogfile`), run filters that open files
/// (`-vf`, `-filter_complex`) or reach the network, so anything not listed is refused: settings are not a way out onto the
/// machine.
const EXPERT_OPTIONS: &[&str] = &[
    "preset",
    "tune",
    "profile",
    "profile:v",
    "level",
    "level:v",
    "crf",
    "cq",
    "qp",
    "qmin",
    "qmax",
    "qp_i",
    "qp_p",
    "qp_b",
    "b:v",
    "minrate",
    "maxrate",
    "bufsize",
    "rc",
    "multipass",
    "g",
    "bf",
    "refs",
    "keyint_min",
    "sc_threshold",
    "threads",
    "pix_fmt",
    "rc-lookahead",
    "look_ahead",
    "look_ahead_depth",
    "spatial-aq",
    "spatial_aq",
    "temporal-aq",
    "temporal_aq",
    "aq-strength",
    "forced_idr",
    "forced-idr",
    "b_ref_mode",
    "nonref_p",
    "global_quality",
    "async_depth",
    "quality",
    "realtime",
    "coder",
    "x264-params",
    "x265-params",
    "b:a",
    "ac",
    "ar",
    "max_muxing_queue_size",
    "movflags",
];

/// Why the expert options are refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExpertError {
    /// The options aren't pairs of an option and a value.
    #[error("expert options come in pairs: -option value")]
    NotPairs,
    /// An option that isn't on the list.
    #[error("the expert option {0:?} is not allowed")]
    OptionNotAllowed(String),
    /// A value that isn't plain (a path, a URL, another option).
    #[error("the value of {option} is not allowed: {value:?}")]
    ValueNotAllowed {
        /// The option.
        option: String,
        /// The value.
        value: String,
    },
    /// An encoder parameter that names a file.
    #[error("{option} may not name files: {value:?}")]
    NamesFile {
        /// The option.
        option: String,
        /// The value.
        value: String,
    },
}

fn plain_expert_value(v: &str) -> bool {
    if v.is_empty() {
        return false;
    }
    if v.chars().all(|c| c.is_ascii_alphanumeric() || "_.:=+,-".contains(c)) {
        return true;
    }
    // A fraction such as 30000/1001.
    matches!(v.split_once('/'), Some((a, b)) if !a.is_empty() && !b.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()))
}

/// An encoder parameter list (`a=1:b=2`) that sets one whose name says it is a file (stats, dump, csv, log, ...).
fn names_a_file(v: &str) -> bool {
    const WORDS: [&str; 9] = ["stats", "dump", "file", "csv", "analysis", "log", "recon", "zones", "lut"];
    v.split(':').any(|part| {
        let Some((key, _)) = part.split_once('=') else { return false };
        let key = key.to_ascii_lowercase();
        key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && WORDS.iter().any(|w| key.contains(w))
    })
}

/// Whether the expert fields' options are allowed: pairs of an option from the list and a plain value (LIB2-072).
pub fn check_expert_args(args: &[String]) -> Result<(), ExpertError> {
    if !args.len().is_multiple_of(2) {
        return Err(ExpertError::NotPairs);
    }
    for pair in args.chunks(2) {
        let name = pair[0].strip_prefix('-').filter(|n| EXPERT_OPTIONS.contains(n));
        let Some(name) = name else { return Err(ExpertError::OptionNotAllowed(pair[0].clone())) };
        let v = &pair[1];
        if !plain_expert_value(v) || (v.starts_with('-') && v.parse::<f64>().is_err()) {
            return Err(ExpertError::ValueNotAllowed { option: pair[0].clone(), value: v.clone() });
        }
        if (name == "x264-params" || name == "x265-params") && names_a_file(v) {
            return Err(ExpertError::NamesFile { option: pair[0].clone(), value: v.clone() });
        }
    }
    Ok(())
}

/// Whether `v` is a libx264 preset.
pub fn valid_preset(v: &str) -> bool {
    matches!(
        v,
        "ultrafast"
            | "superfast"
            | "veryfast"
            | "faster"
            | "fast"
            | "medium"
            | "slow"
            | "slower"
            | "veryslow"
            | "placebo"
    )
}

/// Whether `v` is empty or a bitrate like `8M` or `192k`.
pub fn valid_rate(v: &str) -> bool {
    if v.is_empty() {
        return true;
    }
    let body = v.strip_suffix(['k', 'K', 'm', 'M', 'g', 'G']).unwrap_or(v);
    let (whole, frac) = body.split_once('.').map_or((body, None), |(a, b)| (a, Some(b)));
    !whole.is_empty()
        && whole.bytes().all(|c| c.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|c| c.is_ascii_digit()))
}

/// Splits an option string like a shell would: spaces separate, single or double quotes group. Used for the expert FFmpeg
/// options.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut have = false;
    for r in s.chars() {
        match quote {
            Some(q) => {
                if r == q {
                    quote = None;
                } else {
                    cur.push(r);
                }
            }
            None if r == '"' || r == '\'' => {
                quote = Some(r);
                have = true;
            }
            None if matches!(r, ' ' | '\t' | '\n' | '\r') => {
                if have || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            None => cur.push(r),
        }
    }
    if have || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The options of a hardware encoder for a stored file kept on disk: small files that look right, where live playback wants
/// speed now. `family` is the part of the name after the codec (`nvenc`, `qsv`, `videotoolbox`, `amf`, `vaapi`), so the
/// same function covers `h264_nvenc` and `hevc_nvenc`. `speed` is `faster`, `balanced` or `slower` (anything else is
/// balanced); `q` is the quality number already adjusted for the codec; `height` is how high the picture comes out, 0
/// when that isn't known.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryEncoder {
    /// The options after `-c:v`.
    pub args: Vec<String>,
    /// Options before the first `-i`.
    pub input_args: Vec<String>,
    /// Filters after the picture's own, VAAPI's upload.
    pub filters: Vec<String>,
}

/// See [`LibraryEncoder`].
pub fn library_encoder(
    codec: &str,
    family: &str,
    q: i64,
    speed: &str,
    height: u32,
    video_toolbox_quality: bool,
    devices: &Devices,
) -> LibraryEncoder {
    let pick = |faster: &'static str, balanced: &'static str, slower: &'static str| match speed {
        "faster" => faster,
        "slower" => slower,
        _ => balanced,
    };
    let mut e = LibraryEncoder::default();
    match family {
        "nvenc" => {
            e.args = strs(&[
                "-preset",
                pick("p3", "p5", "p6"),
                "-tune",
                "hq",
                "-rc",
                "vbr",
                "-cq",
                &(q + 2).to_string(),
                "-b:v",
                "0",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        "qsv" => {
            e.input_args = devices.device_args("qsv");
            e.args = strs(&[
                "-preset",
                pick("faster", "medium", "slow"),
                "-global_quality",
                &(q + 2).to_string(),
                "-pix_fmt",
                "nv12",
            ]);
        }
        "videotoolbox" => {
            if video_toolbox_quality {
                e.args = strs(&["-q:v", &(102 - 2 * q).clamp(1, 100).to_string(), "-pix_fmt", "yuv420p"]);
            } else {
                e.args = video_toolbox_rate(codec, height);
            }
        }
        "amf" => {
            e.args = strs(&[
                "-quality",
                pick("speed", "balanced", "quality"),
                "-rc",
                "cqp",
                "-qp_i",
                &(q + 1).to_string(),
                "-qp_p",
                &(q + 3).to_string(),
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        "vaapi" => {
            e.input_args = devices.device_args("vaapi");
            e.filters = strs(&["format=nv12", "hwupload"]);
            e.args = strs(&["-qp", &(q + 2).to_string()]);
        }
        _ => {}
    }
    e
}

/// What VideoToolbox gets where it takes no quality setting (an Intel Mac): a bitrate for the picture's size, about what the
/// quality setting gives a film at 1080p, 6 Mb/s for H.264 and 4 for H.265, at least 500k.
pub fn video_toolbox_rate(codec: &str, height: u32) -> Vec<String> {
    let height = if height == 0 { 1080 } else { u64::from(height) };
    let base: u64 = if codec == "h264" { 6000 } else { 4000 };
    let kbps = (base * height * height / (1080 * 1080)).max(500);
    strs(&["-b:v", &format!("{kbps}k"), "-pix_fmt", "yuv420p"])
}

/// The hardware encoders for HEVC, in the same order as [`HW_ENCODERS`]. Stored files use them (for an ordinary 8-bit
/// picture only); live playback keeps HEVC on the processor.
pub const HEVC_HW_ENCODERS: [&str; 5] = ["hevc_nvenc", "hevc_qsv", "hevc_videotoolbox", "hevc_amf", "hevc_vaapi"];

/// The part of a hardware encoder's name that says whose it is (`nvenc` for `h264_nvenc`).
pub fn hardware_family(name: &str) -> &str {
    name.split_once('_').map_or("", |(_, f)| f)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn d() -> Devices {
        Devices::default()
    }

    fn has(args: &[String], want: &[&str]) -> bool {
        args.windows(want.len()).any(|w| w.iter().zip(want).all(|(a, b)| a == b))
    }

    /// Port of TestSplitArgs.
    #[test]
    fn split_args_groups_quotes() {
        let got = split_args(r#"-preset slow  -x264-params "aq-mode=3:psy-rd=1.0" -tune 'film grain' """#);
        assert_eq!(got, vec!["-preset", "slow", "-x264-params", "aq-mode=3:psy-rd=1.0", "-tune", "film grain", ""]);
    }

    /// Port of TestCheckExpertArgs.
    #[test]
    fn expert_options_are_checked() {
        for ok in [
            "",
            "-preset slow -crf 19 -tune film -x264-params aq-mode=3",
            "-preset p6 -tune hq -rc vbr -cq 21 -b:v 0 -spatial-aq 1 -temporal-aq 1",
            "-preset slower -global_quality 20 -look_ahead 1",
            "-qp 20 -quality 1",
            "-threads 4",
            r#"-x264-params "aq-mode=3:psy-rd=1.0""#,
            "-movflags +faststart",
            "-bf -1",
        ] {
            assert_eq!(check_expert_args(&split_args(ok)), Ok(()), "{ok:?} refused");
        }
        for bad in [
            "-y /etc/cron.d/x",
            "/tmp/out.mp4",
            "-i /etc/passwd",
            "-i http://169.254.169.254/ -c copy",
            "-filter_complex movie=/etc/passwd",
            "-vf drawtext=textfile=/etc/passwd",
            "-attach /etc/passwd",
            "-dump_attachment:t /tmp/x",
            "-passlogfile /tmp/x",
            "-f hls",
            "-hls_segment_filename /tmp/x",
            "-protocol_whitelist file,http",
            "-x264-params stats=/tmp/x",
            "-x264-params dump-yuv=x.yuv",
            "-x265-params csv=x.csv",
            "-x264-params aq-mode=3:stats=x",
            "-preset ../x",
            r"-preset C:\\x",
            "-crf -i",
            "-threads",
            "-tune -y",
        ] {
            assert!(check_expert_args(&split_args(bad)).is_err(), "{bad:?} was allowed");
        }
        assert!(check_expert_args(&split_args("-r 30000/1001")).is_err(), "-r isn't on the list");
        assert_eq!(check_expert_args(&split_args("-g 48 -ar 44100")), Ok(()));
    }

    /// Port of TestCapEveryEncoder.
    #[test]
    fn every_encoder_obeys_a_cap() {
        let p = Profile { cap_rate: Some("4000k"), preset: "veryfast", crf: 21, ..Profile::default() };
        let constant: [(&str, &[&str]); 4] = [
            ("h264_qsv", &["-global_quality"]),
            ("h264_amf", &["-qp_i", "cqp"]),
            ("h264_vaapi", &["-qp"]),
            ("h264_videotoolbox", &["-q:v"]),
        ];
        for name in ["libx264", "h264_nvenc", "h264_qsv", "h264_amf", "h264_vaapi", "h264_videotoolbox", "libopenh264"]
        {
            let args = plan_for(name, &p, &d()).args;
            assert!(
                has(&args, &["-maxrate", "4000k"]) && has(&args, &["-bufsize", "8000k"]),
                "{name} has no limit: {args:?}"
            );
            for (n, bad) in constant {
                if n == name {
                    for b in bad {
                        assert!(
                            !args.iter().any(|a| a == b),
                            "{name} stays in a constant quality mode that ignores the limit: {args:?}"
                        );
                    }
                }
            }
        }
        // Expert options can't lift it: the limit comes last.
        let expert = ["-preset".to_string(), "slow".into(), "-maxrate".into(), "50M".into()];
        let args = plan_for("libx264", &Profile { video_args: &expert, ..p }, &d()).args;
        assert_eq!(&args[args.len() - 4..args.len() - 2], ["-maxrate", "4000k"]);
        // The last-resort encoder.
        assert!(has(&plan_for("mpeg4", &p, &d()).args, &["-maxrate", "4000k"]));
        assert!(
            !plan_for("libx264", &Profile::default(), &d()).args.iter().any(|a| a == "-maxrate"),
            "no limit, no limit options"
        );
    }

    #[test]
    fn rates_are_read() {
        for (s, want) in [
            ("8M", 8_000_000),
            ("1500k", 1_500_000),
            ("2000000", 2_000_000),
            ("1.5m", 1_500_000),
            ("", 0),
            ("x", 0),
            ("-4M", 0),
            ("M", 0),
            ("inf", 0),
        ] {
            assert_eq!(parse_rate(s), want, "{s:?}");
        }
    }

    #[test]
    fn rates_and_presets_are_validated() {
        for (v, want) in [
            ("", true),
            ("8M", true),
            ("192k", true),
            ("1.5M", true),
            ("-y", false),
            ("8M /tmp/x", false),
            ("../x", false),
            ("M", false),
            ("1.", false),
        ] {
            assert_eq!(valid_rate(v), want, "{v:?}");
        }
        assert!(!valid_preset("-y") && valid_preset("veryfast"));
    }

    /// Port of TestWithCap (LIB2-071).
    #[test]
    fn a_total_limit_is_shared_between_sound_and_picture() {
        assert_eq!(
            with_cap("4M", "256k", ""),
            Some(Capped { cap_rate: "3808k".into(), audio_rate: "192k".into() }),
            "sound and picture must fit in the total"
        );
        assert_eq!(
            with_cap("1M", "", ""),
            Some(Capped { cap_rate: "872k".into(), audio_rate: "128k".into() }),
            "small limits give sound less"
        );
        assert_eq!(with_cap("8M", "", "2M").unwrap().cap_rate, "2000k", "a lower limit in Settings still counts");
        assert_eq!(with_cap("", "", ""), None);
        assert_eq!(with_cap("300k", "", "").unwrap().cap_rate, "200k", "the picture gets at least 200k");
        assert_eq!(with_cap("4M", "96k", "").unwrap().audio_rate, "96k", "a lower sound rate is kept");
    }

    /// Port of TestForcedKeyframesAreIDR.
    #[test]
    fn forced_keyframes_are_real_ones() {
        for (name, opt, cap) in [
            ("h264_qsv", "-forced_idr", None),
            ("h264_qsv", "-forced_idr", Some("4M")),
            ("h264_nvenc", "-forced-idr", None),
            ("h264_nvenc", "-forced-idr", Some("4M")),
        ] {
            let args = plan_for(name, &Profile { cap_rate: cap, ..Profile::default() }, &d()).args;
            let i = args.iter().position(|a| a == opt).unwrap_or_else(|| panic!("{name}: no {opt} in {args:?}"));
            assert_eq!(args[i + 1], "1");
        }
        let va = plan_for("h264_vaapi", &Profile::default(), &d()).args;
        assert!(!va.iter().any(|a| a.starts_with("-forced")), "VA-API needs no forced IDR option: {va:?}");
        let own = ["-forced_idr".to_string(), "0".to_string()];
        assert_eq!(plan_for("h264_qsv", &Profile { video_args: &own, ..Profile::default() }, &d()).args, own);
        assert_eq!(check_expert_args(&split_args("-forced_idr 1 -forced-idr 1")), Ok(()));
    }

    /// Port of TestVideoToolboxOptionsForEachChip (LIB2-066).
    #[test]
    fn video_toolbox_options_follow_the_chip() {
        let silicon = Profile { crf: 21, video_toolbox_quality: true, ..Profile::default() };
        assert_eq!(plan_for("h264_videotoolbox", &silicon, &d()).args, ["-q:v", "60", "-realtime", "1"]);
        let intel = Profile { crf: 21, video_toolbox_quality: false, ..Profile::default() };
        let args = plan_for("h264_videotoolbox", &intel, &d()).args;
        assert!(
            !args.iter().any(|a| a == "-q:v") && args.iter().any(|a| a == "-b:v"),
            "Intel: FFmpeg refuses -q:v there: {args:?}"
        );
        let capped = Profile { cap_rate: Some("4000k"), ..Profile::default() };
        assert_eq!(
            plan_for("h264_videotoolbox", &capped, &d()).args,
            ["-b:v", "3200k", "-realtime", "1", "-maxrate", "4000k", "-bufsize", "8000k"]
        );
        assert_eq!(
            plan_for("h264_videotoolbox", &Profile { crf: 60, ..silicon }, &d()).args[1],
            "1",
            "quality never goes below 1"
        );
    }

    /// Port of the settings rows 064, 065, 067 and 068 (TestCapEveryEncoder's constant-quality side).
    #[test]
    fn each_encoder_maps_the_quality_onto_its_scale() {
        let p = Profile { preset: "medium", crf: 19, ..Profile::default() };
        assert_eq!(
            plan_for("h264_nvenc", &p, &d()).args.join(" "),
            "-preset p5 -tune ll -rc vbr -cq 21 -b:v 0 -forced-idr 1"
        );
        let q = plan_for("h264_qsv", &p, &d());
        assert_eq!(
            (q.pix_fmt.as_str(), q.args.join(" ").as_str()),
            ("nv12", "-preset medium -global_quality 21 -forced_idr 1")
        );
        assert_eq!(plan_for("h264_amf", &p, &d()).args.join(" "), "-quality quality -rc cqp -qp_i 20 -qp_p 22");
        let v = plan_for("h264_vaapi", &p, &d());
        assert_eq!(
            (v.pix_fmt.as_str(), v.upload.as_deref(), v.args.join(" ").as_str()),
            ("nv12", Some("hwupload"), "-qp 21")
        );
        assert_eq!(v.input_args, ["-vaapi_device", "/dev/dri/renderD128"], "the default VA-API device");
        assert_eq!(plan_for("h264_nvenc", &Profile::default(), &d()).args[1], "p4", "no preset: p4");
        for (x264, nv, qsv, amf) in [
            ("ultrafast", "p1", "veryfast", "speed"),
            ("veryfast", "p3", "veryfast", "speed"),
            ("fast", "p4", "faster", "balanced"),
            ("medium", "p5", "medium", "quality"),
            ("veryslow", "p6", "slow", "quality"),
        ] {
            assert_eq!((nvenc_preset(x264), qsv_preset(x264), amf_quality(x264)), (nv, qsv, amf), "{x264}");
        }
        let soft = plan_for("libx264", &Profile { preset: "medium", crf: 19, ..Profile::default() }, &d());
        assert_eq!(&soft.args[..4], ["-preset", "medium", "-crf", "19"]);
        let expert = ["-crf".to_string(), "30".to_string()];
        assert_eq!(plan_for("libx264", &Profile { video_args: &expert, ..Profile::default() }, &d()).args, expert);
        assert_eq!(
            plan_for("libopenh264", &Profile::default(), &d()).args.join(" "),
            "-b:v 6M -pix_fmt yuv420p -profile:v high"
        );
        assert_eq!(plan_for("mpeg4", &Profile::default(), &d()).args.join(" "), "-q:v 4");
    }

    #[test]
    fn the_encoders_are_in_order_and_nvenc_has_a_cap() {
        let names: Vec<_> = HW_ENCODERS.iter().map(|e| e.name).collect();
        assert_eq!(names, ["h264_nvenc", "h264_qsv", "h264_videotoolbox", "h264_amf", "h264_vaapi"]);
        assert_eq!((encoder_cap("h264_nvenc"), encoder_cap("h264_qsv")), (Some(8), None));
        assert_eq!(hardware_family("hevc_nvenc"), "nvenc");
        assert_eq!(HEVC_HW_ENCODERS.map(hardware_family), ["nvenc", "qsv", "videotoolbox", "amf", "vaapi"]);
    }

    /// Hardware encoders for stored files, H.264 and HEVC alike.
    #[test]
    fn stored_files_get_hardware_options_for_both_codecs() {
        let dev = d();
        assert_eq!(
            library_encoder("hevc", "nvenc", 22, "balanced", 1080, true, &dev).args.join(" "),
            "-preset p5 -tune hq -rc vbr -cq 24 -b:v 0 -pix_fmt yuv420p"
        );
        assert_eq!(
            library_encoder("h264", "qsv", 20, "slower", 1080, true, &dev).args.join(" "),
            "-preset slow -global_quality 22 -pix_fmt nv12"
        );
        assert_eq!(
            library_encoder("h264", "amf", 20, "faster", 0, true, &dev).args.join(" "),
            "-quality speed -rc cqp -qp_i 21 -qp_p 23 -pix_fmt yuv420p"
        );
        let va = library_encoder("hevc", "vaapi", 20, "", 0, true, &dev);
        assert_eq!(
            (va.filters.join(","), va.args.join(" ")),
            ("format=nv12,hwupload".to_string(), "-qp 22".to_string())
        );
        assert_eq!(library_encoder("h264", "videotoolbox", 20, "", 0, true, &dev).args[..2], ["-q:v", "62"]);
        assert_eq!(
            library_encoder("h264", "videotoolbox", 20, "", 1080, false, &dev).args.join(" "),
            "-b:v 6000k -pix_fmt yuv420p"
        );
        assert_eq!(
            library_encoder("hevc", "videotoolbox", 20, "", 540, false, &dev).args[1],
            "1000k",
            "a quarter of the pixels, a quarter of the rate"
        );
        assert_eq!(
            library_encoder("hevc", "videotoolbox", 20, "", 100, false, &dev).args[1],
            "500k",
            "never below 500k"
        );
    }
}
