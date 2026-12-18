// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Choosing an encoder for a file kept on disk (LIB2-103, LIB2-104). Live playback has its own choices (`hls`): it wants
//! speed now, and this wants small files that look right.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use wms_media::hw::{Devices, hardware_family, library_encoder, video_toolbox_quality};

use super::policy::{Policy, Speed};
use super::source::VideoStream;
use crate::hls::HdrRange;

/// What this machine offers, right now.
#[derive(Clone)]
pub struct Env {
    /// The encoders this FFmpeg has.
    pub encoders: BTreeSet<String>,
    /// Whether this FFmpeg has a filter.
    pub has_filter: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// Hardware encoders the owner allows and a test encode has shown to work, in the owner's order.
    pub hardware: Vec<String>,
    /// Files may be written beside the video (Save next to media).
    pub sidecars: bool,
    /// Threads for an encoder. 0 lets FFmpeg decide.
    pub threads: u32,
    /// The filter chain that makes this kind of HDR ordinary; None when this FFmpeg can't.
    pub tone_map: Option<fn(HdrRange) -> String>,
    /// The render nodes the hardware encoders are given.
    pub devices: Devices,
    /// VideoToolbox takes a quality setting on this chip (an Intel Mac's takes a bitrate).
    pub video_toolbox_quality: bool,
}

impl fmt::Debug for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Env")
            .field("encoders", &self.encoders.len())
            .field("hardware", &self.hardware)
            .field("threads", &self.threads)
            .finish()
    }
}

impl Env {
    /// An environment for FFmpeg with these encoders and filters: no hardware, nothing beside the video, no threads set.
    pub fn new(encoders: BTreeSet<String>, filters: BTreeSet<String>) -> Env {
        Env {
            encoders,
            has_filter: Arc::new(move |name| filters.contains(name)),
            hardware: Vec::new(),
            sidecars: true,
            threads: 0,
            tone_map: None,
            devices: Devices::default(),
            video_toolbox_quality: video_toolbox_quality(),
        }
    }

    pub(crate) fn filter(&self, name: &str) -> bool {
        (self.has_filter)(name)
    }

    pub(crate) fn tone_map_for(&self, range: wms_media::PictureRange) -> Option<String> {
        let f = self.tone_map?;
        let r = HdrRange::from_picture(range)?;
        let chain = f(r);
        (!chain.is_empty()).then_some(chain)
    }

    pub(crate) fn has_encoder(&self, name: &str) -> bool {
        self.encoders.contains(name)
    }
}

/// An encoder chosen for one picture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EncoderChoice {
    /// FFmpeg's encoder name; empty when there is none.
    pub name: String,
    /// The codec it makes (`h264`, `hevc`, `av1`).
    pub codec: String,
    /// Options after `-c:v`.
    pub args: Vec<String>,
    /// Filters to add after the picture's own.
    pub filters: Vec<String>,
    /// Options before the first input.
    pub input_args: Vec<String>,
}

fn software_for(codec: &str) -> &'static [&'static str] {
    match codec {
        "h264" => &["libx264"],
        "hevc" => &["libx265"],
        "av1" => &["libsvtav1"],
        _ => &[],
    }
}

/// Picks what to use. Hardware goes first only for an ordinary 8-bit picture: what hardware encoders do with HDR's
/// information and with 10 bits differs too much from one driver to another to trust with a file that replaces the
/// original. AV1 falls back to HEVC, then HEVC to H.264 (not for HDR, which H.264 can't carry), each with a note.
pub(crate) fn choose_encoder(
    target: &str,
    depth: u32,
    hdr: bool,
    p: &Policy,
    env: &Env,
    v: &VideoStream,
) -> (EncoderChoice, Option<&'static str>) {
    let mut codec = target;
    let mut note = None;
    if codec == "av1" && !has_encoder_for(codec, env, depth, hdr) {
        codec = "hevc";
        note = Some("This server's FFmpeg can't encode AV1, so H.265 is used instead.");
    }
    if codec == "hevc" && !has_encoder_for(codec, env, depth, hdr) && !hdr {
        codec = "h264";
        note = Some(
            "This server's FFmpeg can't encode H.265, so H.264 at a stronger setting is used instead. It saves less.",
        );
    }
    let mut q = i64::from(p.video.quality);
    if codec == "h264" && target != "h264" {
        q += 3;
    }
    if depth == 8 && !hdr {
        for family in hardware_order(&env.hardware) {
            let name = format!("{codec}_{family}");
            if env.has_encoder(&name) && env.hardware.contains(&name) {
                let height = output_height(v.height, p.video.max_height);
                let e = library_encoder(
                    codec,
                    family,
                    q,
                    p.video.speed.word(),
                    height,
                    env.video_toolbox_quality,
                    &env.devices,
                );
                let mut args = e.args;
                if env.threads > 0 {
                    args.extend(["-threads".to_string(), env.threads.to_string()]);
                }
                return (
                    EncoderChoice {
                        name,
                        codec: codec.to_string(),
                        args,
                        filters: e.filters,
                        input_args: e.input_args,
                    },
                    note,
                );
            }
        }
    }
    for name in software_for(codec) {
        if env.has_encoder(name) {
            return (software_encoder(name, codec, q, depth, hdr, p.video.speed, v, env.threads), note);
        }
    }
    (EncoderChoice::default(), note)
}

fn has_encoder_for(codec: &str, env: &Env, depth: u32, hdr: bool) -> bool {
    if software_for(codec).iter().any(|n| env.has_encoder(n)) {
        return true;
    }
    depth == 8 && !hdr && env.hardware.iter().any(|h| h.starts_with(&format!("{codec}_")) && env.has_encoder(h))
}

/// Each family once, in the order of the owner's list.
fn hardware_order(list: &[String]) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for n in list {
        let f = hardware_family(n);
        if !f.is_empty() && !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn software_encoder(
    name: &str,
    codec: &str,
    q: i64,
    depth: u32,
    hdr: bool,
    speed: Speed,
    v: &VideoStream,
    threads: u32,
) -> EncoderChoice {
    let pix = if depth > 8 { "yuv420p10le" } else { "yuv420p" };
    let s = |x: &str| x.to_string();
    let mut args: Vec<String> = Vec::new();
    match name {
        "libx264" => {
            let preset = match speed {
                Speed::Faster => "veryfast",
                Speed::Balanced => "fast",
                Speed::Slower => "slow",
            };
            args.extend([s("-preset"), s(preset), s("-crf"), q.clamp(0, 51).to_string(), s("-pix_fmt"), s(pix)]);
            if depth == 8 {
                args.extend([s("-profile:v"), s("high")]);
            }
            if threads > 0 {
                args.extend([s("-threads"), threads.to_string()]);
            }
        }
        "libx265" => {
            let preset = match speed {
                Speed::Faster => "superfast",
                Speed::Balanced => "faster",
                Speed::Slower => "medium",
            };
            // The same picture needs a higher number on this scale.
            args.extend([s("-preset"), s(preset), s("-crf"), (q + 4).clamp(0, 51).to_string(), s("-pix_fmt"), s(pix)]);
            let mut params = vec![s("log-level=error")];
            if threads > 0 {
                params.push(format!("pools={threads}"));
                params.push(format!("frame-threads={}", (threads / 2).clamp(1, 4)));
            }
            if hdr {
                params.extend(x265_hdr(v));
            }
            args.extend([s("-x265-params"), params.join(":")]);
        }
        "libsvtav1" => {
            let preset = match speed {
                Speed::Faster => "10",
                Speed::Balanced => "8",
                Speed::Slower => "6",
            };
            args.extend([s("-preset"), s(preset), s("-crf"), (q + 8).clamp(0, 63).to_string(), s("-pix_fmt"), s(pix)]);
            if threads > 0 {
                args.extend([s("-svtav1-params"), format!("lp={threads}")]);
            }
        }
        _ => {}
    }
    EncoderChoice { name: name.to_string(), codec: codec.to_string(), args, ..EncoderChoice::default() }
}

/// Writes the HDR description into the stream itself, which is where players read it. The numbers come from the file,
/// read as numbers, so nothing from the file reaches the command line as text.
fn x265_hdr(v: &VideoStream) -> Vec<String> {
    let hlg = v.range == wms_media::PictureRange::Hlg;
    let trc = if hlg { "arib-std-b67" } else { "smpte2084" };
    let mut out = vec![
        "colorprim=bt2020".to_string(),
        format!("transfer={trc}"),
        "colormatrix=bt2020nc".into(),
        "repeat-headers=1".into(),
    ];
    if !hlg {
        out.push("hdr10=1".into());
        out.push("hdr10-opt=1".into());
        if !v.mastering.is_empty() {
            out.push(format!("master-display={}", v.mastering));
        }
        if !v.content_light.is_empty() {
            out.push(format!("max-cll={}", v.content_light));
        }
    }
    out
}

/// How high the converted picture comes out.
pub(crate) fn output_height(height: u32, max_height: u32) -> u32 {
    if max_height > 0 && height > max_height { max_height } else { height }
}

/// The encoder a plan's options belong to, read back from its name (for estimates).
pub(crate) fn encoder_codec(name: &str) -> &'static str {
    if name == "libx265" || name.starts_with("hevc_") {
        "hevc"
    } else if name == "libsvtav1" || name.starts_with("av1_") {
        "av1"
    } else {
        "h264"
    }
}

/// Whether an encoder is a hardware one.
pub(crate) fn is_hardware(name: &str) -> bool {
    !hardware_family(name).is_empty() && !name.starts_with("lib")
}

impl HdrRange {
    /// The tone mapped range of a picture's class (LIB2-075); None for an ordinary picture, and for Dolby Vision profile 5,
    /// which has no layer to map from.
    pub fn from_picture(r: wms_media::PictureRange) -> Option<HdrRange> {
        match r {
            wms_media::PictureRange::Hdr10 => Some(HdrRange::Pq),
            wms_media::PictureRange::Hlg => Some(HdrRange::Hlg),
            wms_media::PictureRange::Sdr | wms_media::PictureRange::Dv5 => None,
        }
    }
}
