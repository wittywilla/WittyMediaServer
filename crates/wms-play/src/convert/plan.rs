// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Deciding what happens to a file (LIB2-095 to LIB2-102, LIB2-097, LIB2-098). Plain logic that reads and runs
//! nothing: any rule can be tested on a hand-made [`Source`] without FFmpeg.

use serde::{Deserialize, Serialize};
use wms_media::{PictureRange, Stereo3d, flatten_filter};

use super::encoders::{Env, choose_encoder};
use super::parts::{SharedPicture, Together};
use super::policy::*;
use super::source::*;

/// What happens to a file as a whole (LIB2-095).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Something is encoded again.
    Convert,
    /// Only rewrapped or tidied: nothing can look or sound worse.
    Remux,
    /// Already matches, or nothing here for this recipe to do.
    Skip,
    /// Left alone on purpose, with a reason.
    Refuse,
}

/// What happens to one track.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Copied as it is.
    #[default]
    Keep,
    /// Encoded again.
    Convert,
    /// Left out.
    Drop,
    /// A new track made from another.
    Add,
    /// Drawn into the picture.
    Burn,
    /// Written to a file beside the video.
    Export,
    /// A file beside the video goes inside.
    Embed,
    /// A file beside the video stays.
    Leave,
}

/// What a step is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    /// A picture stream.
    #[default]
    Video,
    /// Cover art.
    Cover,
    /// A sound track.
    Audio,
    /// A subtitle track.
    Subtitle,
    /// A file carried inside the file.
    Attachment,
    /// A data stream.
    Data,
    /// A file beside the video.
    File,
}

/// The container of the new file (LIB2-096).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    /// Matroska.
    #[default]
    Mkv,
    /// MP4.
    Mp4,
}

/// What each container can hold (LIB2-096).
pub const MP4_VIDEO: [&str; 7] = ["h264", "hevc", "av1", "vp9", "mpeg4", "mpeg2video", "mjpeg"];
/// Sound an MP4 holds.
pub const MP4_AUDIO: [&str; 8] = ["aac", "mp3", "ac3", "eac3", "alac", "opus", "flac", "mp2"];
/// Subtitles an MKV holds.
pub const MKV_SUBS: [&str; 8] =
    ["subrip", "ass", "ssa", "webvtt", "hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "text"];

impl Container {
    /// Whether the container holds a picture codec.
    pub fn holds_video(self, codec: &str) -> bool {
        self != Container::Mp4 || MP4_VIDEO.contains(&codec)
    }

    /// Whether the container holds a sound codec.
    pub fn holds_audio(self, codec: &str) -> bool {
        self != Container::Mp4 || MP4_AUDIO.contains(&codec)
    }

    /// Whether the container holds a subtitle codec as a stream (an MP4 holds only its own text).
    pub fn holds_subtitle(self, codec: &str) -> bool {
        match self {
            Container::Mkv => MKV_SUBS.contains(&codec),
            Container::Mp4 => codec == "mov_text",
        }
    }
}

/// What happens to one track, in words for the preview, plus what the command needs. Steps of kept tracks are in the
/// order the new file will have them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// What it is about.
    pub kind: StepKind,
    /// What happens.
    pub action: Action,
    /// The track as it is.
    pub from: String,
    /// What it becomes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// Why.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(skip)]
    pub(crate) index: u32,
    #[serde(skip)]
    pub(crate) sub_number: u32,
    #[serde(skip)]
    pub(crate) encoder: String,
    #[serde(skip)]
    pub(crate) args: Vec<String>,
    #[serde(skip)]
    pub(crate) filters: Vec<String>,
    #[serde(skip)]
    pub(crate) input_args: Vec<String>,
    #[serde(skip)]
    pub(crate) channels: u32,
    #[serde(skip)]
    pub(crate) bitrate: String,
    #[serde(skip)]
    pub(crate) language: String,
    #[serde(skip)]
    pub(crate) title: String,
    #[serde(skip)]
    pub(crate) disposition: String,
    #[serde(skip)]
    pub(crate) cfr: f64,
    #[serde(skip)]
    pub(crate) tag: String,
    /// Export: a suffix for the file; embed: the file.
    #[serde(skip)]
    pub(crate) path: String,
    #[serde(skip)]
    pub(crate) text: bool,
    /// The language tag changes.
    #[serde(skip)]
    pub(crate) relabel: bool,
}

impl Step {
    fn new(kind: StepKind, action: Action, from: impl Into<String>) -> Step {
        Step { kind, action, from: from.into(), ..Step::default() }
    }

    fn with(mut self, f: impl FnOnce(&mut Step)) -> Step {
        f(&mut self);
        self
    }

    /// The encoder this step uses; empty when it copies.
    pub fn encoder(&self) -> &str {
        &self.encoder
    }

    /// The options the encoder is given.
    pub fn encoder_args(&self) -> &[String] {
        &self.args
    }

    /// The filters of the picture, in order.
    pub fn filters(&self) -> &[String] {
        &self.filters
    }
}

/// A decision about one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// What happens to the file.
    pub verdict: Verdict,
    /// Why, in a sentence.
    pub reason: String,
    /// The container of the new file.
    pub container: Container,
    /// The extension of the new file, without the dot.
    pub ext: String,
    /// What happens to each track.
    pub steps: Vec<Step>,
    /// What won't survive.
    pub warnings: Vec<String>,
    /// What a person may want to know.
    pub notes: Vec<String>,
    /// The picture encoder, when there is one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub encoder: String,
    /// Rough size of the new file (see `estimate`).
    pub est_bytes: i64,
    /// Rough seconds the work takes.
    pub est_sec: f64,
    #[serde(skip)]
    pub(crate) copy_video: bool,
    #[serde(skip)]
    pub(crate) exports: Vec<Step>,
    #[serde(skip)]
    pub(crate) embeds: Vec<Step>,
    #[serde(skip)]
    pub(crate) burn: Option<Step>,
    #[serde(skip)]
    pub(crate) min_saving: u32,
}

/// Changes how a file is decided on.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlanOptions {
    /// The file is one part of a split film: what it shares with the others.
    pub together: Option<Together>,
}

impl Plan {
    fn empty(verdict: Verdict) -> Plan {
        Plan {
            verdict,
            reason: String::new(),
            container: Container::Mkv,
            ext: String::new(),
            steps: vec![],
            warnings: vec![],
            notes: vec![],
            encoder: String::new(),
            est_bytes: 0,
            est_sec: 0.0,
            copy_video: false,
            exports: vec![],
            embeds: vec![],
            burn: None,
            min_saving: 0,
        }
    }

    /// A plan that leaves the file alone, with the reason.
    pub fn refuse(reason: impl Into<String>) -> Plan {
        Plan { reason: reason.into(), ..Plan::empty(Verdict::Refuse) }
    }

    /// The steps of a kind.
    pub fn steps_of(&self, kind: StepKind) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(move |s| s.kind == kind)
    }

    /// Whether anything is converted or remuxed (a verdict that does work).
    pub fn does_work(&self) -> bool {
        matches!(self.verdict, Verdict::Convert | Verdict::Remux)
    }

    /// The saving a new file must show, in percent; 0 when only tidying.
    pub fn min_saving(&self) -> u32 {
        self.min_saving
    }

    /// Subtitle files to write beside the video, one per exported track.
    pub fn export_suffixes(&self) -> Vec<&str> {
        self.exports.iter().map(|s| s.path.as_str()).collect()
    }

    /// Subtitle files beside the video that go inside the new file.
    pub fn embed_paths(&self) -> Vec<&str> {
        self.embeds.iter().map(|s| s.path.as_str()).collect()
    }
}

const NO_PICTURE: &str =
    "This file has no picture. Sound-only files are left as they are, because these recipes are about video.";
const STAYS: &str = "Stays as it is";

/// Makes the plan. It reads and runs nothing.
pub fn decide(src: &Source, p: &Policy, env: &Env, opt: PlanOptions) -> Plan {
    if src.video.is_empty() {
        return Plan { reason: NO_PICTURE.into(), ..Plan::empty(Verdict::Skip) };
    }
    let mut pl = Plan { min_saving: p.video.min_saving_percent, ..Plan::empty(Verdict::Skip) };
    pl.container = container_for(src, p);
    if opt.together.is_some_and(|t| t.mkv) {
        pl.container = Container::Mkv;
    }
    let mut subs = decide_subs(src, p, env, &mut pl);
    if subs.keep_in_mkv && pl.container == Container::Mp4 {
        pl.container = Container::Mkv;
        pl.notes.push("This file stays an MKV: it has subtitles stored as pictures, which an MP4 can't hold, and you chose to keep them.".into());
        let mut throwaway = Plan { container: Container::Mkv, ..Plan::empty(Verdict::Skip) };
        subs = decide_subs(src, p, env, &mut throwaway);
    }
    if subs.burn.is_some() && p.video.codec == VideoCodec::Keep {
        pl.notes.push(
            "A forced subtitle stays a track rather than being burned in, because burning means converting the picture and this recipe leaves the picture alone."
                .into(),
        );
        subs.add_back();
    }
    if !decide_video(src, p, env, &mut pl, subs.burn.as_ref(), opt) {
        return pl;
    }
    decide_covers(src, &mut pl);
    let audio = decide_audio(src, p, &mut pl);
    pl.steps.extend(audio);
    pl.steps.extend(subs.steps.iter().cloned());
    pl.burn = subs.burn.clone();
    pl.exports = subs.exports.clone();
    pl.embeds = subs.embeds.clone();
    if let Some(b) = &subs.burn {
        pl.steps.push(b.clone());
    }
    pl.steps.extend(subs.exports);
    pl.steps.extend(subs.embeds);
    pl.steps.extend(subs.leave);
    decide_rest(src, &mut pl);
    pl.ext = output_ext(src, pl.container);
    finish(src, p, &mut pl);
    super::estimate::estimate(src, &mut pl);
    pl
}

/// Applies the choice of container. It may still change for a reason given.
fn container_for(src: &Source, p: &Policy) -> Container {
    match p.container {
        ContainerChoice::Mp4 => Container::Mp4,
        ContainerChoice::Mkv => Container::Mkv,
        ContainerChoice::Keep => {
            if matches!(src.ext.as_str(), "mp4" | "m4v") {
                Container::Mp4
            } else {
                Container::Mkv
            }
        }
    }
}

fn output_ext(src: &Source, c: Container) -> String {
    match c {
        Container::Mp4 if src.ext == "m4v" => "m4v".into(),
        Container::Mp4 => "mp4".into(),
        Container::Mkv => "mkv".into(),
    }
}

// ------------------------------------------------------------------ picture

/// Returns false when the file as a whole is refused.
fn decide_video(src: &Source, p: &Policy, env: &Env, pl: &mut Plan, burn: Option<&Step>, opt: PlanOptions) -> bool {
    let Some(main) = src.main() else { return true };
    let mut order = vec![main];
    order.extend((0..src.video.len()).filter(|i| *i != main));
    let mut all_copied = true;
    for (rank, i) in order.into_iter().enumerate() {
        let v = &src.video[i];
        if rank > 0 && p.video.extra_video == KeepDrop::Drop {
            pl.steps.push(
                Step::new(StepKind::Video, Action::Drop, v.describe())
                    .with(|s| s.why = "Only the main picture stays. Most players only ever show that one.".into()),
            );
            continue;
        }
        let b = if rank == 0 { burn } else { None };
        // Another picture stream only has to be converted when the main one is.
        let shared = opt.together.and_then(|t| t.picture);
        let shared = if rank == 0 { shared } else { shared.map(|_| SharedPicture::default()) };
        match decide_one_video(src, v, p, env, b, shared, pl) {
            Err(reason) => {
                *pl = Plan::refuse(reason);
                return false;
            }
            Ok(mut st) => {
                if rank > 0 && st.action != Action::Drop && src.video.len() > 1 {
                    st.why = format!("Another picture stream of this file. {}", st.why).trim().to_string();
                }
                if !st.encoder.is_empty() {
                    all_copied = false;
                }
                pl.steps.push(st);
            }
        }
    }
    pl.copy_video = all_copied;
    true
}

fn join_reasons(r: &[String]) -> String {
    match r.len() {
        0 => String::new(),
        1 => r[0].clone(),
        n => format!("{} and {}", r[..n - 1].join(", "), r[n - 1]),
    }
}

fn hdr_name(v: &VideoStream) -> &'static str {
    if v.range == PictureRange::Hlg { "HLG" } else { "HDR10" }
}

fn hdr_trc(v: &VideoStream) -> &'static str {
    if v.range == PictureRange::Hlg { "arib-std-b67" } else { "smpte2084" }
}

/// Says what becomes of one picture stream; an Err means the whole file is left alone.
#[allow(clippy::too_many_lines)]
fn decide_one_video(
    src: &Source,
    v: &VideoStream,
    p: &Policy,
    env: &Env,
    burn: Option<&Step>,
    shared: Option<SharedPicture>,
    pl: &mut Plan,
) -> Result<Step, String> {
    let mut st = Step::new(StepKind::Video, Action::Keep, v.describe()).with(|s| {
        s.index = v.index;
        s.language = v.language.clone();
    });
    let is_hdr_source = v.range != PictureRange::Sdr || v.dv;
    if p.video.three_d == ThreeDChoice::Refuse && (v.stereo.is_some() || v.mvc) {
        return Err("This is a 3D file, and you chose to leave those alone.".into());
    }
    if p.video.hdr == HdrChoice::Refuse && is_hdr_source {
        return Err("This is an HDR file, and you chose to leave those alone.".into());
    }
    // What says the picture has to be converted.
    let mut needs: Vec<String> = Vec::new();
    if p.video.codec != VideoCodec::Keep {
        let target = p.video.codec.name();
        let accepted = v.codec == target || p.video.accept.contains(&v.codec);
        if !accepted {
            needs.push(format!("{} isn't the format you chose", codec_name(&v.codec)));
        }
        if !pl.container.holds_video(&v.codec) {
            needs.push(format!("an MP4 can't hold {}", codec_name(&v.codec)));
        }
        if p.video.max_height > 0 && v.height > p.video.max_height {
            needs.push(format!("it's taller than {}p", p.video.max_height));
        }
        if p.video.eight_bit && (v.depth > 8 || (!v.pix_fmt.contains("420") && !v.pix_fmt.is_empty())) {
            needs.push("plain players need 8-bit 4:2:0 pictures".into());
        }
        if p.video.hdr == HdrChoice::Tonemap && is_hdr_source {
            needs.push("it's HDR and you chose an ordinary picture".into());
        }
        if p.video.deinterlace && v.interlaced {
            needs.push("it's interlaced".into());
        }
        if p.video.constant_rate && v.variable {
            needs.push("its frame rate varies".into());
        }
        if p.video.three_d == ThreeDChoice::Flatten && v.stereo.is_some() {
            needs.push("it's 3D and you chose one eye".into());
        }
        if burn.is_some() {
            needs.push("a subtitle is being burned in".into());
        }
        if shared.is_some() {
            needs.push("the other parts of this split movie are being converted".into());
        }
        // Converting a small file again loses more than it saves.
        if needs.len() == 1 && !accepted && p.video.skip_below_kbps > 0 {
            let kbps = if v.kbps == 0 { src.kbps } else { v.kbps };
            let limit =
                f64::from(p.video.skip_below_kbps) * f64::from(v.width) * f64::from(v.height) / (1920.0 * 1080.0);
            if kbps > 0 && (kbps as f64) < limit {
                pl.notes.push("The picture is already small for its size, so converting it again would lose more than it saves. It's left as it is.".into());
                needs.clear();
            }
        }
    } else if !pl.container.holds_video(&v.codec) {
        pl.container = Container::Mkv;
        pl.notes.push(format!(
            "This file stays an MKV: an MP4 can't hold {} and this recipe doesn't convert the picture.",
            codec_name(&v.codec)
        ));
    }
    if needs.is_empty() {
        if pl.container == Container::Mp4 && v.codec == "hevc" {
            st.tag = "hvc1".into();
        }
        st.to = "Stays exactly as it is".into();
        if v.dv {
            st.why = "Dolby Vision is kept because the picture isn't touched.".into();
        } else if v.dynamic == "HDR10+" {
            st.why = "HDR10+ is kept because the picture isn't touched.".into();
        }
        return Ok(st);
    }
    // The picture has to be converted. Is that safe?
    if v.mvc && p.video.three_d != ThreeDChoice::Flatten {
        return Err("This 3D file stores its second eye in a way conversion would lose. Choose \"one eye\" for 3D to convert it, or leave it as it is.".into());
    }
    let want_tone = p.video.hdr == HdrChoice::Tonemap && is_hdr_source;
    if v.dv {
        if v.dv_profile == 5 {
            return Err("This Dolby Vision file (profile 5) has no ordinary HDR layer to convert from, so its colors would come out wrong. It's left as it is.".into());
        }
        if p.video.dolby_vision == DolbyChoice::Keep && !want_tone {
            return Err(
                "Dolby Vision doesn't survive conversion, and you chose to keep it, so this file is left as it is."
                    .into(),
            );
        }
    }
    // A Dolby Vision file whose base layer is an ordinary picture has nothing to map.
    let tone_chain = if want_tone {
        if v.range == PictureRange::Sdr { Some(String::new()) } else { env.tone_map_for(v.range) }
    } else {
        None
    };
    if want_tone && tone_chain.is_none() {
        return Err(
            "This HDR file can't be made an ordinary picture: this server's FFmpeg doesn't have the filters for it."
                .into(),
        );
    }
    let is_hdr = is_hdr_source && !want_tone;
    let target = p.video.codec.name();
    if is_hdr && target == "h264" {
        return Err(
            "H.264 can't carry HDR. Choose H.265 or AV1, or making it an ordinary picture, to convert this file."
                .into(),
        );
    }
    let deep = match shared.map_or(0, |s| s.bits) {
        0 => v.depth > 8 || is_hdr,
        bits => bits > 8,
    };
    let depth = if !p.video.eight_bit && !want_tone && deep { 10 } else { 8 };
    let size = shared.and_then(|s| s.size);
    // The encoder is told of the picture it gets.
    let sized = size.map(|(width, height)| VideoStream { width, height, ..v.clone() });
    let (enc, note) = choose_encoder(target, depth, is_hdr, p, env, sized.as_ref().unwrap_or(v));
    if enc.name.is_empty() {
        return Err(format!(
            "This server's FFmpeg has no encoder for {}, so this file can't be converted.",
            codec_name(target)
        ));
    }
    if is_hdr && enc.codec == "h264" {
        return Err("This server's FFmpeg has no H.265 or AV1 encoder, and H.264 can't carry HDR, so this file is left as it is.".into());
    }
    if let Some(n) = note {
        pl.notes.push(n.into());
    }
    st.action = Action::Convert;
    st.encoder = enc.name.clone();
    st.args = enc.args.clone();
    st.input_args = enc.input_args.clone();
    pl.encoder = enc.name.clone();
    // Filters, in the order they have to go.
    if v.interlaced && (p.video.deinterlace || want_tone) {
        st.filters.push("bwdif=mode=send_frame:parity=auto:deint=all".into());
    }
    if p.video.three_d == ThreeDChoice::Flatten
        && let Some(packing) = v.stereo
    {
        let mode = if packing == Packing::Sbs { Stereo3d::SideBySide } else { Stereo3d::TopBottom };
        if let Some(f) = flatten_filter(mode, v.width, v.height) {
            st.filters.push(f.into());
        }
    }
    if want_tone {
        if let Some(chain) = tone_chain.filter(|c| !c.is_empty()) {
            st.filters.push(chain);
        }
        st.args.extend(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709"].map(String::from));
    } else if is_hdr {
        st.args.extend(
            ["-color_primaries", "bt2020", "-color_trc", hdr_trc(v), "-colorspace", "bt2020nc"].map(String::from),
        );
        // Said to the frames too: not every encoder and FFmpeg takes it from options alone.
        st.filters.push(format!("setparams=color_primaries=bt2020:color_trc={}:colorspace=bt2020nc", hdr_trc(v)));
    }
    let mut h = v.height;
    if let Some(size) = size {
        // What flattened a 3D picture has left its pixels square.
        let square = st.filters.iter().any(|f| f.contains("setsar=1"));
        let shape = if square { 1.0 } else { v.pixel };
        // Cut out of a pair, it isn't the size the file says any more.
        let from = if v.stereo.is_some() { (0, 0) } else { (v.width, v.height) };
        st.filters.extend(super::parts::to_size(from, shape, size));
        h = size.1;
    } else if p.video.max_height > 0 && v.height > p.video.max_height {
        h = p.video.max_height;
        st.filters.push(format!("scale=-2:{h}:flags=bicubic"));
    }
    st.filters.extend(enc.filters.iter().cloned());
    if p.video.constant_rate && v.variable && v.fps > 0.0 {
        st.cfr = v.fps.min(120.0);
    }
    if let Some(rate) = shared.map(|s| s.rate).filter(|r| *r > 0.0) {
        st.cfr = rate;
    }
    if pl.container == Container::Mp4 && enc.codec == "hevc" {
        st.tag = "hvc1".into();
    }
    st.to = format!("{}, {h}p", codec_name(&enc.codec));
    if depth > 8 {
        st.to.push_str(", 10-bit");
    }
    if is_hdr {
        st.to.push_str(&format!(", {}", hdr_name(v)));
    } else if want_tone {
        st.to.push_str(", ordinary picture");
    }
    st.why = format!("Because {}.", join_reasons(&needs));
    // What won't survive, said before anything starts.
    if v.dv {
        pl.warnings.push("Dolby Vision won't survive: this converts from the layer other players show.".into());
    }
    if v.dynamic == "HDR10+" && is_hdr {
        pl.warnings.push("HDR10+ scene-by-scene brightness information won't survive. The picture stays HDR10.".into());
    }
    if want_tone {
        pl.notes.push(
            "HDR is converted to an ordinary picture. Colors and highlights won't match what an HDR screen shows."
                .into(),
        );
    }
    if v.stereo.is_some() && p.video.three_d == ThreeDChoice::Keep {
        pl.notes.push("This 3D picture stays stored the same way: both eyes in one frame.".into());
    }
    if v.captions {
        pl.notes.push("This picture carries closed captions inside it. They're passed on where the encoder can, but check them if you rely on them.".into());
    }
    if v.variable && !p.video.constant_rate {
        pl.notes.push("This file's frame rate varies, and it's kept that way so sound stays in step.".into());
    }
    Ok(st)
}

// ------------------------------------------------------------------ cover art

fn decide_covers(src: &Source, pl: &mut Plan) {
    for c in &src.covers {
        let mut st = Step::new(StepKind::Cover, Action::Keep, "Cover picture").with(|s| {
            s.to = STAYS.into();
            s.index = c.index;
            s.disposition = "attached_pic".into();
            s.title = c.name.clone();
            s.sub_number = c.number;
            s.tag = c.codec.clone();
        });
        if c.codec != "mjpeg" && c.codec != "png" {
            st.action = Action::Drop;
            st.to.clear();
            st.why = if pl.container == Container::Mp4 {
                "An MP4 only holds JPEG and PNG covers.".into()
            } else {
                "Only JPEG and PNG covers can be carried across.".into()
            };
        }
        pl.steps.push(st);
    }
}

// ------------------------------------------------------------------ sound

fn decide_audio(src: &Source, p: &Policy, pl: &mut Plan) -> Vec<Step> {
    if src.audio.is_empty() {
        return Vec::new();
    }
    let a = &p.audio;
    let orig = src.original_language();
    let orig_lang = orig.as_ref().map(|o| o.0.as_str()).unwrap_or("");
    let wanted = |t: &AudioStream| -> (bool, String) {
        if t.commentary && a.commentary == KeepDrop::Drop {
            (false, "You chose to remove commentary.".into())
        } else if t.description && a.description == KeepDrop::Drop {
            (false, "You chose to remove audio description.".into())
        } else if t.language.is_empty() && a.untagged == KeepDrop::Drop && a.untagged_as.is_empty() {
            (false, "This track doesn't say its language, and you chose to remove those.".into())
        } else if t.language.is_empty() || a.keep == TrackKeep::All || a.languages.contains(&t.language) {
            (true, String::new())
        } else if a.keep_original && t.language == orig_lang {
            (true, format!("The original language ({}).", orig.as_ref().map_or("", |o| o.1)))
        } else {
            (false, format!("{} isn't one of the languages you're keeping.", language_words(&t.language)))
        }
    };
    let mut keep: Vec<(&AudioStream, String)> = Vec::new();
    let mut dropped: Vec<Step> = Vec::new();
    for t in &src.audio {
        let (ok, why) = wanted(t);
        if ok {
            keep.push((t, why));
        } else {
            dropped.push(Step::new(StepKind::Audio, Action::Drop, t.describe()).with(|s| {
                s.why = why;
                s.index = t.index;
            }));
        }
    }
    // A film never ends up silent.
    if keep.is_empty() {
        let mut fallback = 0;
        for (i, t) in src.audio.iter().enumerate() {
            if !t.commentary && !t.description {
                fallback = i;
                if t.default {
                    break;
                }
            }
        }
        let t = &src.audio[fallback];
        keep.push((
            t,
            "Kept because a movie must keep at least one sound track, and no track matches your choices.".into(),
        ));
        dropped.retain(|s| s.index != t.index);
        pl.warnings.push(format!("No sound track matches your languages, so one is kept anyway: {}.", t.describe()));
    }
    if a.keep == TrackKeep::Languages && orig.is_none() && a.keep_original {
        pl.notes.push("Nothing says which language this movie was made in, so \"keep the original language\" had nothing to go on.".into());
    }

    // The order: the languages in the order asked for, the plain tracks of a language ahead of its commentary and
    // description, and otherwise as the file has them.
    let mut seen: Vec<&str> = Vec::new();
    for (t, _) in &keep {
        if !seen.contains(&t.language.as_str()) {
            seen.push(&t.language);
        }
    }
    let container = pl.container;
    let rank = |t: &AudioStream| -> i64 {
        if let Some(i) = a.languages.iter().position(|l| *l == t.language) {
            return i as i64;
        }
        if !a.default.is_empty() && t.language == a.default {
            return -1;
        }
        if a.languages.is_empty() && a.default.is_empty() {
            if a.stereo_first {
                // Each language's tracks stay together, with its stereo one first.
                return seen.iter().position(|l| *l == t.language).map_or(-1, |i| i as i64);
            }
            return 0;
        }
        a.languages.len() as i64 + 1
    };
    let stereo_first = |t: &AudioStream| -> i64 {
        if a.stereo_first
            && !t.commentary
            && !t.description
            && t.channels <= 2
            && (t.codec == "aac" || will_convert_to_aac(t, a, container))
        {
            0
        } else {
            1
        }
    };
    let extra = |t: &AudioStream| -> i64 { i64::from(t.commentary || t.description) };
    keep.sort_by_key(|(t, _)| (extra(t), rank(t), stereo_first(t)));

    // Which track is the one that plays first.
    let first_plain = |f: &dyn Fn(&AudioStream) -> bool| keep.iter().position(|(t, _)| f(t) && extra(t) == 0);
    let default_at = (!a.default.is_empty())
        .then(|| first_plain(&|t| t.language == a.default))
        .flatten()
        .or_else(|| first_plain(&|t| t.default))
        .or_else(|| first_plain(&|_| true))
        .unwrap_or(0);

    // Each track's form, and where a stereo track has to be added.
    let mut out: Vec<Step> = Vec::with_capacity(keep.len() + 2);
    let mut has_stereo: Vec<String> = Vec::new();
    for (t, _) in &keep {
        if extra(t) == 0
            && t.channels <= 2
            && (!a.stereo_first || t.codec == "aac" || t.codec == "mp3" || will_convert_to_aac(t, a, container))
            && !has_stereo.contains(&t.language)
        {
            has_stereo.push(t.language.clone());
        }
    }
    for (i, (t, why)) in keep.iter().enumerate() {
        let mut st = audio_step(t, why, a, pl);
        st.disposition = disposition_of(t, i == default_at);
        if !a.untagged_as.is_empty() && t.language.is_empty() {
            st.language = file_language(&a.untagged_as);
            st.relabel = true;
            st.to = format!("{} Labeled {}.", st.to, language_words(&a.untagged_as)).trim().to_string();
        }
        if a.add_stereo && extra(t) == 0 && t.channels > 2 && !has_stereo.contains(&t.language) {
            has_stereo.push(t.language.clone());
            let lang = if t.language.is_empty() { &a.untagged_as } else { &t.language };
            let mut add = Step::new(StepKind::Audio, Action::Add, format!("New track made from {}", t.describe()))
                .with(|s| {
                    s.to = format!("{}, AAC stereo", language_words(lang));
                    s.why = "So devices without surround sound have something to play.".into();
                    s.index = t.index;
                    s.encoder = "aac".into();
                    s.channels = 2;
                    s.bitrate = "192k".into();
                    s.title = "Stereo".into();
                    s.language = file_language(lang);
                });
            if a.stereo_first {
                if i == default_at {
                    add.disposition = "default".into();
                    st.disposition = disposition_of(t, false);
                } else {
                    add.disposition = "0".into();
                }
                out.push(add);
                out.push(st);
                continue;
            }
            add.disposition = "0".into();
            out.push(st);
            out.push(add);
            continue;
        }
        out.push(st);
    }
    out.extend(dropped);
    out
}

fn will_convert_to_aac(t: &AudioStream, a: &AudioPolicy, container: Container) -> bool {
    a.codec == AudioCodecChoice::Aac && audio_needs_converting(t, a, container).is_some()
}

fn disposition_of(t: &AudioStream, is_default: bool) -> String {
    let mut flags: Vec<&str> = Vec::new();
    if is_default {
        flags.push("default");
    }
    if t.commentary {
        flags.push("comment");
    }
    if t.description {
        flags.push("visual_impaired");
    }
    if t.original {
        flags.push("original");
    }
    if flags.is_empty() { "0".into() } else { flags.join("+") }
}

/// Why a kept track can't stay as it is; None when it can.
fn audio_needs_converting(t: &AudioStream, a: &AudioPolicy, container: Container) -> Option<String> {
    if !container.holds_audio(&t.codec) {
        return Some(format!("An MP4 can't hold {}.", codec_name(&t.codec)));
    }
    if a.max_channels > 0 && t.channels > a.max_channels {
        return Some(format!("You chose at most {}.", channel_words(a.max_channels)));
    }
    if t.objects {
        return (a.objects == KeepConvert::Convert).then(|| "You chose to convert object sound.".into());
    }
    if a.codec == AudioCodecChoice::Keep {
        return None;
    }
    if t.lossless {
        return (a.lossless == KeepConvert::Convert)
            .then(|| "You chose to convert lossless sound, which takes the most room.".into());
    }
    if a.stereo_first && t.channels <= 2 && t.codec != "aac" && t.codec != "mp3" {
        return Some("Every device plays AAC stereo.".into());
    }
    if !a.accept.is_empty() && !a.accept.contains(&t.codec) {
        return Some(format!("{} isn't one of the formats you're keeping.", codec_name(&t.codec)));
    }
    None
}

fn audio_step(t: &AudioStream, why: &str, a: &AudioPolicy, pl: &mut Plan) -> Step {
    let mut st = Step::new(StepKind::Audio, Action::Keep, t.describe()).with(|s| {
        s.to = STAYS.into();
        s.why = why.into();
        s.index = t.index;
    });
    let Some(reason) = audio_needs_converting(t, a, pl.container) else { return st };
    let mut codec = match a.codec {
        AudioCodecChoice::Keep | AudioCodecChoice::Aac => "aac",
        AudioCodecChoice::Ac3 => "ac3",
        AudioCodecChoice::Eac3 => "eac3",
        AudioCodecChoice::Opus => "opus",
    };
    if codec == "opus" && pl.container == Container::Mp4 {
        codec = "aac";
    }
    let mut ch = if t.channels == 0 { 2 } else { t.channels };
    if a.max_channels > 0 && ch > a.max_channels {
        ch = a.max_channels;
    }
    // Surround formats top out at 5.1 here, and stereo Dolby is an odd thing to make.
    if (codec == "ac3" || codec == "eac3") && ch > 6 {
        ch = 6;
    }
    if (codec == "ac3" || codec == "eac3") && ch <= 2 {
        codec = "aac";
    }
    st.action = Action::Convert;
    st.encoder = if codec == "opus" { "libopus".into() } else { codec.into() };
    st.channels = ch;
    st.bitrate = audio_rate(codec, ch).into();
    st.to = format!("{}, {}", codec_name(codec), channel_words(ch));
    st.why = reason;
    if t.objects {
        pl.warnings.push(format!("Object sound won't survive: {} becomes {}.", t.describe(), st.to));
    }
    st
}

/// The bitrate of converted sound (LIB2-099): AAC mono 96k, stereo 192k, up to 6 channels 384k, more 512k; Opus 128k,
/// 256k or 384k; AC-3 and E-AC-3 224k for stereo and 640k for surround.
pub fn audio_rate(codec: &str, ch: u32) -> &'static str {
    match codec {
        "aac" => match ch {
            0 | 1 => "96k",
            2 => "192k",
            3..=6 => "384k",
            _ => "512k",
        },
        "opus" => match ch {
            0..=2 => "128k",
            3..=6 => "256k",
            _ => "384k",
        },
        _ if ch <= 2 => "224k",
        _ => "640k",
    }
}

// ------------------------------------------------------------------ subtitles

#[derive(Default)]
struct SubPlan {
    steps: Vec<Step>,
    exports: Vec<Step>,
    embeds: Vec<Step>,
    leave: Vec<Step>,
    burn: Option<Step>,
    burn_from: Option<SubStream>,
    keep_in_mkv: bool,
}

impl SubPlan {
    /// Gives up on burning: the track stays a track.
    fn add_back(&mut self) {
        let (Some(_), Some(from)) = (self.burn.take(), self.burn_from.as_ref()) else { return };
        self.steps.push(Step::new(StepKind::Subtitle, Action::Keep, from.describe()).with(|s| {
            s.to = STAYS.into();
            s.index = from.index;
            s.language = from.language.clone();
            s.disposition = "forced".into();
        }));
    }
}

#[allow(clippy::too_many_lines)]
fn decide_subs(src: &Source, p: &Policy, env: &Env, pl: &mut Plan) -> SubPlan {
    let mut out = SubPlan::default();
    let sp = &p.subtitles;
    // The language being heard decides which forced track matters.
    let mut heard =
        src.audio.iter().find(|a| a.default && !a.commentary).map(|a| a.language.clone()).unwrap_or_default();
    if heard.is_empty() && !src.audio.is_empty() {
        heard = src.audio[0].language.clone();
    }
    if !p.audio.default.is_empty() && src.has_audio_language(&p.audio.default) {
        heard = p.audio.default.clone();
    }
    let wanted = |language: &str, forced: bool, sdh: bool| -> (bool, String) {
        if forced && sp.forced == ForcedChoice::Drop {
            (false, "You chose to remove forced subtitles.".into())
        } else if forced
            && (sp.keep != TrackKeep::None || sp.forced != ForcedChoice::Keep)
            && (language.is_empty()
                || language == heard
                || sp.keep == TrackKeep::All
                || sp.languages.iter().any(|l| l == language))
        {
            (true, String::new())
        } else if sp.keep == TrackKeep::None {
            (false, "You chose to remove subtitles.".into())
        } else if sdh && sp.sdh == KeepDrop::Drop {
            (false, "You chose to remove SDH subtitles.".into())
        } else if language.is_empty() && sp.untagged == KeepDrop::Drop {
            (false, "This track doesn't say its language, and you chose to remove those.".into())
        } else if language.is_empty() || sp.keep == TrackKeep::All || sp.languages.iter().any(|l| l == language) {
            (true, String::new())
        } else {
            (false, format!("{} isn't one of the subtitle languages you're keeping.", language_words(language)))
        }
    };
    let rank = |language: &str| sp.languages.iter().position(|l| l == language).unwrap_or(sp.languages.len());
    let mut keep: Vec<(&SubStream, usize)> = Vec::new();
    for (n, t) in src.subs.iter().enumerate() {
        let (ok, why) = wanted(&t.language, t.forced, t.sdh);
        if !ok {
            out.steps.push(Step::new(StepKind::Subtitle, Action::Drop, t.describe()).with(|s| {
                s.why = why;
                s.index = t.index;
            }));
            continue;
        }
        // Burned in, if this is the one to burn.
        let want_burn = (sp.forced == ForcedChoice::Burn && t.forced)
            || (sp.forced == ForcedChoice::BurnImages && t.forced && !t.text && pl.container == Container::Mp4);
        if want_burn
            && out.burn.is_none()
            && (t.language.is_empty() || t.language == heard || heard.is_empty())
            && can_burn(t, env)
        {
            out.burn = Some(Step::new(StepKind::Subtitle, Action::Burn, t.describe()).with(|s| {
                s.to = "Drawn into the picture".into();
                s.why = "A forced track carries dialogue the movie needs. Once drawn in it can't be turned off.".into();
                s.index = t.index;
                s.sub_number = n as u32;
                s.text = t.text;
            }));
            out.burn_from = Some(t.clone());
            continue;
        }
        keep.push((t, rank(&t.language)));
    }
    keep.sort_by_key(|(_, r)| *r);
    for (t, _) in keep {
        let mut st = Step::new(StepKind::Subtitle, Action::Keep, t.describe()).with(|s| {
            s.to = STAYS.into();
            s.index = t.index;
            s.language = t.language.clone();
            s.disposition = sub_disposition(t.default, t.forced, t.sdh);
        });
        let mut skip = false;
        if t.text {
            let target = text_target(&t.codec, sp.text, pl.container);
            if target != t.codec {
                st.action = Action::Convert;
                st.encoder = sub_encoder(target).into();
                st.to = codec_name(target);
                st.why = if pl.container == Container::Mp4 {
                    "An MP4 holds only its own kind of text subtitle.".into()
                } else {
                    "You chose plain text subtitles.".into()
                };
                if t.codec == "ass" || t.codec == "ssa" {
                    st.why.push_str(" Styling and positioning are lost.");
                }
            }
        } else if pl.container == Container::Mkv && MKV_SUBS.contains(&t.codec.as_str()) {
            if sp.images == ImageChoice::Drop {
                st.action = Action::Drop;
                st.to.clear();
                st.why = "You chose to remove subtitles stored as pictures. They can't become text without character recognition.".into();
            }
        } else if pl.container == Container::Mp4 {
            if sp.images == ImageChoice::Keep {
                out.keep_in_mkv = true;
            } else if sp.images == ImageChoice::Export && t.codec == "hdmv_pgs_subtitle" && env.sidecars {
                out.exports.push(Step::new(StepKind::Subtitle, Action::Export, t.describe()).with(|s| {
                    s.to = "A .sup file beside the video".into();
                    s.why = "An MP4 can't hold subtitles stored as pictures, and they can't become text.".into();
                    s.index = t.index;
                    s.language = t.language.clone();
                    s.path = sup_suffix(t);
                }));
                skip = true;
            } else {
                let why = if sp.images == ImageChoice::Drop {
                    "You chose to remove subtitles stored as pictures."
                } else {
                    "An MP4 can't hold subtitles stored as pictures, and they can't become text without character recognition."
                };
                st.action = Action::Drop;
                st.to.clear();
                st.why = why.into();
                if sp.images != ImageChoice::Drop {
                    pl.warnings.push(format!(
                        "This subtitle will be lost: {}. Keep the original, or choose MKV, if you need it.",
                        t.describe()
                    ));
                }
            }
        } else {
            st.action = Action::Drop;
            st.to.clear();
            st.why = format!("An MKV can't hold {} subtitles.", codec_name(&t.codec));
            pl.warnings.push(format!("This subtitle will be lost: {}.", t.describe()));
        }
        if !skip {
            out.steps.push(st);
        }
    }
    // Dropped ones go after the kept ones, whatever order they were found in.
    out.steps.sort_by_key(|s| s.action == Action::Drop);
    // Files beside the video.
    for f in &src.sidecars {
        let desc = format!("{}, {} file beside the video", language_words(&f.language), codec_name(&f.codec));
        let (ok, _) = wanted(&f.language, f.forced, f.sdh);
        let path = f.path.to_string_lossy().into_owned();
        if sp.sidecars == SidecarChoice::Embed && f.text && ok && embeddable(&f.codec) {
            let target = text_target(&f.codec, sp.text, pl.container);
            let enc = if target == f.codec { "copy" } else { sub_encoder(target) };
            out.embeds.push(Step::new(StepKind::File, Action::Embed, desc).with(|s| {
                s.to = "A track inside the new file".into();
                s.path = path;
                s.encoder = enc.into();
                s.language = f.language.clone();
                s.disposition = sub_disposition(false, f.forced, f.sdh);
            }));
        } else {
            out.leave.push(Step::new(StepKind::File, Action::Leave, desc).with(|s| {
                s.to = "Stays beside the video".into();
                s.path = path;
            }));
        }
    }
    out
}

fn embeddable(codec: &str) -> bool {
    matches!(codec, "subrip" | "ass" | "ssa" | "webvtt")
}

fn can_burn(t: &SubStream, env: &Env) -> bool {
    if t.text { env.filter("subtitles") } else { env.filter("overlay") }
}

fn sub_disposition(default: bool, forced: bool, sdh: bool) -> String {
    let mut flags: Vec<&str> = Vec::new();
    if default {
        flags.push("default");
    }
    if forced {
        flags.push("forced");
    }
    if sdh {
        flags.push("hearing_impaired");
    }
    if flags.is_empty() { "0".into() } else { flags.join("+") }
}

/// What goes between the video's name and `.sup`, in the form the server reads back.
fn sup_suffix(t: &SubStream) -> String {
    let mut s = if t.language.is_empty() { "und".to_string() } else { t.language.clone() };
    if t.forced {
        s.push_str(".forced");
    }
    if t.sdh {
        s.push_str(".sdh");
    }
    s
}

/// Which text format a subtitle ends up in, in this container (LIB2-101): `mov_text` in MP4, `subrip` in MKV unless the
/// format is one MKV holds as text.
fn text_target(codec: &str, choice: TextChoice, container: Container) -> &str {
    if container == Container::Mp4 {
        return "mov_text";
    }
    if choice == TextChoice::Srt {
        return "subrip";
    }
    match codec {
        "subrip" | "ass" | "ssa" | "webvtt" => codec,
        _ => "subrip",
    }
}

fn sub_encoder(target: &str) -> &str {
    if target == "subrip" { "srt" } else { target }
}

// ------------------------------------------------------------------ the rest

fn decide_rest(src: &Source, pl: &mut Plan) {
    for a in &src.attachments {
        let name = clean_title(&a.name);
        let named = if name.is_empty() { "with no name".to_string() } else { name };
        if pl.container == Container::Mkv {
            pl.steps.push(Step::new(StepKind::Attachment, Action::Keep, format!("Attached file {named}")).with(|s| {
                s.to = STAYS.into();
                s.index = a.index;
            }));
        } else {
            pl.steps.push(Step::new(StepKind::Attachment, Action::Drop, format!("Attached file {named}")).with(|s| {
                s.why = "An MP4 can't hold attached files. These are usually fonts for styled subtitles.".into()
            }));
        }
    }
    for o in &src.other {
        let kind = if o.kind.is_empty() { "data" } else { &o.kind };
        pl.steps.push(
            Step::new(StepKind::Data, Action::Drop, format!("A {kind} stream that isn't picture, sound or subtitles"))
                .with(|s| s.why = "Players don't use it, and it often can't move to another file.".into()),
        );
    }
}

/// Works out the verdict from what the steps come to.
fn finish(src: &Source, p: &Policy, pl: &mut Plan) {
    let same_container = pl.ext == src.ext
        || (pl.container == Container::Mp4 && matches!(src.ext.as_str(), "mp4" | "m4v"))
        || (pl.container == Container::Mkv && src.ext == "mkv");
    let (mut encoded, mut changed) = (false, !same_container);
    let (mut kept_audio, mut kept_subs): (Vec<u32>, Vec<u32>) = (vec![], vec![]);
    for st in &pl.steps {
        match st.action {
            Action::Convert | Action::Add | Action::Burn => {
                encoded = true;
                changed = true;
            }
            Action::Drop => {
                if st.kind != StepKind::Data {
                    changed = true;
                }
            }
            Action::Export | Action::Embed => changed = true,
            Action::Keep => match st.kind {
                StepKind::Audio => {
                    kept_audio.push(st.index);
                    if st.relabel {
                        changed = true;
                    }
                }
                StepKind::Subtitle => kept_subs.push(st.index),
                _ => {}
            },
            Action::Leave => {}
        }
    }
    // A new order is a change, and so is a new default when one was asked for.
    if !kept_audio.is_sorted() || !kept_subs.is_sorted() {
        changed = true;
    }
    if !p.audio.default.is_empty() && !changed {
        for st in &pl.steps {
            if st.kind == StepKind::Audio
                && st.action == Action::Keep
                && st.disposition.contains("default")
                && src.audio.iter().any(|a| a.index == st.index && !a.default)
            {
                changed = true;
            }
        }
    }
    // A saving is only asked of files that were encoded again. Tidying a file doesn't shrink it.
    if !encoded {
        pl.min_saving = 0;
    }
    if !changed {
        pl.verdict = Verdict::Skip;
        pl.reason =
            if pl.notes.is_empty() { "Already matches: nothing would change." } else { "Nothing would change." }.into();
    } else if encoded {
        pl.verdict = Verdict::Convert;
        pl.reason = convert_summary(pl).into();
    } else {
        pl.verdict = Verdict::Remux;
        pl.reason = "Only tidied: the picture and sound stay exactly as they are.".into();
    }
}

fn convert_summary(pl: &Plan) -> &'static str {
    let picture = pl.steps.iter().any(|s| s.action == Action::Convert && s.kind == StepKind::Video);
    let sound = pl.steps.iter().any(|s| matches!(s.action, Action::Convert | Action::Add) && s.kind == StepKind::Audio);
    match (picture, sound) {
        (true, true) => "The picture and some sound are converted.",
        (true, false) => "The picture is converted. The sound stays as it is.",
        (false, true) => "Some sound is converted. The picture stays exactly as it is.",
        (false, false) => "Subtitles are converted. The picture and sound stay as they are.",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::super::source::tests::{audio, h264, sub};
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    pub(crate) fn test_env() -> Env {
        let enc: BTreeSet<String> =
            ["libx264", "libx265", "libsvtav1", "aac", "ac3", "eac3", "libopus", "hevc_nvenc"].map(String::from).into();
        let mut e = Env::new(enc, BTreeSet::new());
        e.has_filter = std::sync::Arc::new(|_| true);
        e.tone_map = Some(|_| "tonemap-chain".to_string());
        e.video_toolbox_quality = true;
        e
    }

    pub(crate) fn src(name: &str, duration: f64, video: Vec<VideoStream>, audio: Vec<AudioStream>) -> Source {
        let path = PathBuf::from(format!("/m/{name}"));
        let ext = path.extension().unwrap().to_string_lossy().to_string();
        Source { path, ext, duration, video, audio, ..Source::default() }
    }

    fn steps_of(pl: &Plan, kind: StepKind) -> Vec<&Step> {
        pl.steps_of(kind).collect()
    }

    fn pol(id: PresetId) -> Policy {
        preset_policy(id).unwrap()
    }

    /// Port of TestAlreadyFittingFileIsSkipped.
    #[test]
    fn already_fitting_file_is_skipped() {
        let mut a = audio(1, "aac", 2, "en");
        a.default = true;
        let s = src("a.mp4", 60.0, vec![h264(1080)], vec![a]);
        let pl = decide(&s, &pol(PresetId::Compatible), &test_env(), PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Skip, "{}: {:?}", pl.reason, pl.steps);
    }

    /// LIB2-095: a file with no picture is skipped, and the other verdicts.
    #[test]
    fn verdicts() {
        let env = test_env();
        let none = src("a.mp3", 60.0, vec![], vec![audio(0, "mp3", 2, "en")]);
        assert_eq!(decide(&none, &pol(PresetId::Compatible), &env, PlanOptions::default()).verdict, Verdict::Skip);
        // Convert: a picture the recipe doesn't take.
        let mut v = h264(1080);
        v.codec = "mpeg2video".into();
        let s = src("a.mp4", 60.0, vec![v], vec![audio(1, "aac", 2, "en")]);
        let pl = decide(&s, &pol(PresetId::Compatible), &env, PlanOptions::default());
        assert_eq!(
            (pl.verdict, pl.reason.as_str()),
            (Verdict::Convert, "The picture is converted. The sound stays as it is.")
        );
        // Remux: only tidied.
        let s = src("a.mp4", 60.0, vec![h264(1080)], vec![audio(1, "aac", 2, "en")]);
        let pl = decide(&s, &pol(PresetId::BestQuality), &env, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Remux, "{}", pl.reason);
        assert_eq!(pl.ext, "mkv");
        // Refuse: HDR with Refuse.
        let mut v = h264(1080);
        v.range = PictureRange::Hdr10;
        let s = src("a.mkv", 60.0, vec![v], vec![]);
        let mut p = pol(PresetId::SaveSpace);
        p.video.hdr = HdrChoice::Refuse;
        assert_eq!(decide(&s, &p, &env, PlanOptions::default()).verdict, Verdict::Refuse);
    }

    /// Port of TestTheCanonicalFile.
    #[test]
    fn the_canonical_file() {
        let mut v = h264(2160);
        v.codec = "hevc".into();
        v.pix_fmt = "yuv420p10le".into();
        (v.width, v.depth, v.range, v.kbps) = (3840, 10, PictureRange::Hdr10, 30000);
        let mut truehd = audio(1, "truehd", 8, "en");
        (truehd.profile, truehd.default, truehd.lossless, truehd.objects) =
            ("Dolby TrueHD + Dolby Atmos".into(), true, true, true);
        let mut comm = audio(4, "ac3", 2, "en");
        (comm.commentary, comm.title) = (true, "Commentary".into());
        let mut s =
            src("a.mkv", 7200.0, vec![v], vec![truehd, audio(2, "ac3", 6, "en"), audio(3, "dts", 6, "fr"), comm]);
        s.size = 30 << 30;
        let mut forced = sub(6, "hdmv_pgs_subtitle", "en");
        forced.forced = true;
        s.subs = vec![sub(5, "hdmv_pgs_subtitle", "en"), forced, sub(7, "subrip", "fr")];
        let pl = decide(&s, &pol(PresetId::Compatible), &test_env(), PlanOptions::default());
        assert_eq!((pl.verdict, pl.container, pl.ext.as_str()), (Verdict::Convert, Container::Mp4, "mp4"), "{pl:?}");
        let v = steps_of(&pl, StepKind::Video)[0];
        assert!(
            v.encoder == "libx264"
                && v.filters.contains(&"tonemap-chain".to_string())
                && v.filters.contains(&"scale=-2:1080:flags=bicubic".to_string()),
            "{v:?}"
        );
        assert!(v.to.contains("1080p") && v.to.contains("ordinary"), "to: {}", v.to);
        let au = steps_of(&pl, StepKind::Audio);
        assert!(
            au[0].action == Action::Add && au[0].encoder == "aac" && au[0].disposition == "default",
            "the first track should be a new default stereo one: {:?}",
            au[0]
        );
        assert!(pl.warnings.iter().all(|w| !w.contains("subtitle")), "no subtitle is lost here: {:?}", pl.warnings);
        assert!(
            pl.exports.iter().any(|e| e.action == Action::Export && e.language == "en"),
            "the English picture subtitle should be exported: {:?}",
            pl.exports
        );
        assert!(
            pl.burn.as_ref().is_some_and(|b| b.from.contains("forced")),
            "the forced track should be burned: {:?}",
            pl.burn
        );
        assert!(
            pl.warnings.iter().any(|w| w.contains("Object sound won't survive")),
            "no warning about Atmos: {:?}",
            pl.warnings
        );
        // The French DTS surround and its text subtitles stay in an MP4 form.
        assert!(steps_of(&pl, StepKind::Subtitle).iter().any(|s| s.encoder == "mov_text"));
    }

    /// LIB2-097: HDR and Dolby Vision in conversions.
    #[test]
    fn hdr_and_dolby_vision() {
        let env = test_env();
        let hdr = |depth| {
            let mut v = h264(2160);
            (v.codec, v.pix_fmt, v.depth, v.range) =
                ("mpeg2video".into(), "yuv420p10le".into(), depth, PictureRange::Hdr10);
            v.mastering = "G(1,2)B(3,4)R(5,6)WP(7,8)L(9,1)".into();
            v.content_light = "1000,400".into();
            v
        };
        // Tone mapped when the target has no HDR.
        let s = src("a.mkv", 60.0, vec![hdr(10)], vec![]);
        let pl = decide(&s, &pol(PresetId::Compatible), &env, PlanOptions::default());
        let v = steps_of(&pl, StepKind::Video)[0];
        assert!(
            v.filters.contains(&"tonemap-chain".to_string()) && v.args.windows(2).any(|w| w == ["-color_trc", "bt709"]),
            "{v:?}"
        );
        assert!(pl.notes.iter().any(|n| n.contains("ordinary picture")));
        // Without the filters it can't be.
        let mut none = test_env();
        none.tone_map = None;
        let pl = decide(&s, &pol(PresetId::Compatible), &none, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Refuse);
        assert!(pl.reason.contains("doesn't have the filters"));
        // HDR is kept by HEVC with the colour parameters written, and H.264 can't carry it.
        let pl = decide(&s, &pol(PresetId::SaveSpace), &env, PlanOptions::default());
        let v = steps_of(&pl, StepKind::Video)[0];
        assert_eq!(v.encoder, "libx265", "{v:?}");
        assert!(v.args.windows(2).any(|w| w == ["-color_trc", "smpte2084"]));
        assert!(v.filters.iter().any(|f| f.starts_with("setparams=color_primaries=bt2020")));
        let params = &v.args[v.args.iter().position(|a| a == "-x265-params").unwrap() + 1];
        assert!(
            params.contains("master-display=G(1,2)")
                && params.contains("max-cll=1000,400")
                && params.contains("hdr10=1"),
            "{params}"
        );
        assert!(v.to.contains("10-bit") && v.to.contains("HDR10"), "{}", v.to);
        let mut p = pol(PresetId::SaveSpace);
        p.video.codec = VideoCodec::H264;
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Refuse);
        assert!(pl.reason.starts_with("H.264 can't carry HDR"), "{}", pl.reason);
        // HLG says so.
        let mut hlg = hdr(10);
        hlg.range = PictureRange::Hlg;
        let pl =
            decide(&src("a.mkv", 60.0, vec![hlg], vec![]), &pol(PresetId::SaveSpace), &env, PlanOptions::default());
        let v = steps_of(&pl, StepKind::Video)[0];
        assert!(v.args.windows(2).any(|w| w == ["-color_trc", "arib-std-b67"]) && v.to.contains("HLG"), "{v:?}");
        // Dolby Vision profile 5 is refused, others convert from the base layer with a warning, and keeping it means no
        // conversion.
        let mut dv = hdr(10);
        (dv.dv, dv.dv_profile, dv.dynamic) = (true, 5, "Dolby Vision profile 5.0".into());
        dv.range = PictureRange::Dv5;
        let pl = decide(
            &src("a.mkv", 60.0, vec![dv.clone()], vec![]),
            &pol(PresetId::Compatible),
            &env,
            PlanOptions::default(),
        );
        assert_eq!(pl.verdict, Verdict::Refuse);
        assert!(pl.reason.contains("profile 5"));
        (dv.dv_profile, dv.range, dv.dynamic) = (8, PictureRange::Hdr10, "Dolby Vision profile 8.1".into());
        let s8 = src("a.mkv", 60.0, vec![dv.clone()], vec![]);
        let pl = decide(&s8, &pol(PresetId::Compatible), &env, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Convert);
        assert!(pl.warnings.iter().any(|w| w.contains("Dolby Vision won't survive")));
        let pl = decide(&s8, &pol(PresetId::SaveSpace), &env, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Refuse, "keeping Dolby Vision means leaving it: {}", pl.reason);
        // A picture that is left untouched keeps both.
        dv.codec = "hevc".into();
        let pl = decide(&src("a.mkv", 60.0, vec![dv], vec![]), &pol(PresetId::SaveSpace), &env, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Skip);
        assert!(steps_of(&pl, StepKind::Video)[0].why.contains("Dolby Vision is kept"));
        // HDR10+ is lost when converted to HDR10 and said so.
        let mut plus = hdr(10);
        plus.dynamic = "HDR10+".into();
        let pl =
            decide(&src("a.mkv", 60.0, vec![plus], vec![]), &pol(PresetId::SaveSpace), &env, PlanOptions::default());
        assert!(pl.warnings.iter().any(|w| w.contains("HDR10+")));
    }

    /// LIB2-098: multi-view 3D is refused unless flattened to one eye.
    #[test]
    fn multi_view_3d() {
        let env = test_env();
        let mut v = h264(1080);
        v.codec = "mpeg2video".into();
        v.mvc = true;
        let s = src("a.mkv", 60.0, vec![v.clone()], vec![]);
        let pl = decide(&s, &pol(PresetId::Compatible), &env, PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Refuse);
        assert!(pl.reason.contains("second eye"), "{}", pl.reason);
        let mut p = pol(PresetId::Compatible);
        p.video.three_d = ThreeDChoice::Flatten;
        assert_eq!(decide(&s, &p, &env, PlanOptions::default()).verdict, Verdict::Convert);
        p.video.three_d = ThreeDChoice::Refuse;
        assert!(decide(&s, &p, &env, PlanOptions::default()).reason.contains("3D file"));
        // Side by side: flattened to the left eye, and kept as stored otherwise.
        let mut sbs = h264(1080);
        (sbs.width, sbs.stereo) = (3840, Some(Packing::Sbs));
        let s = src("a.mkv", 60.0, vec![sbs], vec![]);
        let mut p = pol(PresetId::Compatible);
        p.video.three_d = ThreeDChoice::Flatten;
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert!(steps_of(&pl, StepKind::Video)[0].filters.contains(&"crop=iw/2:ih:0:0".to_string()));
        let kept = decide(&s, &pol(PresetId::Compatible), &env, PlanOptions::default());
        assert!(kept.verdict == Verdict::Convert || kept.verdict == Verdict::Remux);
    }

    /// Port of TestObjectAudioKeptInMKV.
    #[test]
    fn object_audio_kept_in_mkv() {
        let mut a = audio(1, "eac3", 6, "en");
        (a.profile, a.default, a.objects) = ("Dolby Digital Plus + Dolby Atmos".into(), true, true);
        let s = src("a.mkv", 60.0, vec![h264(1080)], vec![a]);
        let mut p = pol(PresetId::SaveSpace);
        p.video.accept = vec!["h264".into()];
        let pl = decide(&s, &p, &test_env(), PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Skip, "{:?}", pl.steps);
        // Converting objects says they're lost.
        p.audio.objects = KeepConvert::Convert;
        p.audio.codec = AudioCodecChoice::Aac;
        let pl = decide(&s, &p, &test_env(), PlanOptions::default());
        assert!(pl.warnings.iter().any(|w| w.contains("Object sound won't survive")));
    }

    /// LIB2-099: bitrates.
    #[test]
    fn audio_bitrates() {
        for (codec, ch, want) in [
            ("aac", 1, "96k"),
            ("aac", 2, "192k"),
            ("aac", 6, "384k"),
            ("aac", 8, "512k"),
            ("opus", 2, "128k"),
            ("opus", 6, "256k"),
            ("opus", 8, "384k"),
            ("ac3", 2, "224k"),
            ("eac3", 6, "640k"),
        ] {
            assert_eq!(audio_rate(codec, ch), want, "{codec} {ch}");
        }
        // AC-3 and E-AC-3 up to 6 channels, lossless converted, stereo Dolby becomes AAC.
        let mut tr = audio(1, "truehd", 8, "en");
        (tr.lossless, tr.default) = (true, true);
        let s = src("a.mkv", 60.0, vec![h264(1080)], vec![tr]);
        let mut p = pol(PresetId::SaveSpace);
        p.video.accept = vec!["h264".into()];
        let pl = decide(&s, &p, &test_env(), PlanOptions::default());
        let a = steps_of(&pl, StepKind::Audio)[0];
        assert_eq!((a.encoder.as_str(), a.channels, a.bitrate.as_str()), ("eac3", 6, "640k"), "{a:?}");
        let mut stereo = audio(1, "flac", 2, "en");
        (stereo.lossless, stereo.default) = (true, true);
        let pl = decide(&src("a.mkv", 60.0, vec![h264(1080)], vec![stereo]), &p, &test_env(), PlanOptions::default());
        assert_eq!(steps_of(&pl, StepKind::Audio)[0].encoder, "aac");
    }

    /// LIB2-100: keep all, keep chosen languages, or none; the default flag moves.
    #[test]
    fn sound_track_keep_rules() {
        let env = test_env();
        let mut en = audio(1, "aac", 2, "en");
        en.default = true;
        let fr = audio(2, "aac", 2, "fr");
        let ja = audio(3, "aac", 2, "ja");
        let s = src("a.mkv", 60.0, vec![h264(1080)], vec![en, fr, ja]);
        let mut p = pol(PresetId::BestQuality);
        p.audio.add_stereo = false;
        p.audio.keep = TrackKeep::Languages;
        p.audio.keep_original = false;
        p.audio.languages = vec!["fr".into(), "ja".into()];
        let pl = decide(&s, &p, &env, PlanOptions::default());
        let kept: Vec<_> =
            steps_of(&pl, StepKind::Audio).iter().filter(|s| s.action == Action::Keep).map(|s| s.index).collect();
        assert_eq!(kept, [2, 3], "{:?}", pl.steps);
        let dropped: Vec<_> =
            steps_of(&pl, StepKind::Audio).iter().filter(|s| s.action == Action::Drop).map(|s| s.index).collect();
        assert_eq!(dropped, [1]);
        // The default flag moves to the kept track the languages put first.
        assert!(steps_of(&pl, StepKind::Audio)[0].disposition.contains("default"));
        // Keeping the original keeps the language the file's default track says.
        p.audio.languages = vec!["ja".into()];
        p.audio.keep_original = true;
        let pl = decide(&s, &p, &env, PlanOptions::default());
        let kept: Vec<_> =
            steps_of(&pl, StepKind::Audio).iter().filter(|s| s.action == Action::Keep).map(|s| s.index).collect();
        assert_eq!(kept, [3, 1]);
        // A film is never silent, with a warning.
        p.audio.keep_original = false;
        p.audio.languages = vec!["de".into()];
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert_eq!(steps_of(&pl, StepKind::Audio).iter().filter(|s| s.action == Action::Keep).count(), 1);
        assert!(pl.warnings.iter().any(|w| w.contains("kept anyway")));
        // A chosen default language is first, and its track is default.
        p.audio.keep = TrackKeep::All;
        p.audio.default = "ja".into();
        let pl = decide(&s, &p, &env, PlanOptions::default());
        let au = steps_of(&pl, StepKind::Audio);
        assert_eq!(au[0].index, 3);
        assert!(au[0].disposition.contains("default") && au[1].disposition == "0");
        // Commentary can go.
        let mut c = audio(4, "aac", 2, "en");
        c.commentary = true;
        let mut s2 = s.clone();
        s2.audio.push(c);
        let mut p = pol(PresetId::BestQuality);
        p.audio.commentary = KeepDrop::Drop;
        let pl = decide(&s2, &p, &env, PlanOptions::default());
        assert!(steps_of(&pl, StepKind::Audio).iter().any(|s| s.index == 4 && s.action == Action::Drop));
        // Untagged tracks can be labelled.
        let s3 = src("a.mkv", 60.0, vec![h264(1080)], vec![audio(1, "aac", 2, "")]);
        let mut p = pol(PresetId::BestQuality);
        p.audio.untagged_as = "en".into();
        let pl = decide(&s3, &p, &env, PlanOptions::default());
        assert!(steps_of(&pl, StepKind::Audio)[0].relabel);
        assert_eq!(steps_of(&pl, StepKind::Audio)[0].language, "eng");
    }

    /// LIB2-101: subtitles.
    #[test]
    fn subtitles_in_conversions() {
        let env = test_env();
        let mut a = audio(1, "aac", 2, "en");
        a.default = true;
        let mut s = src("a.mkv", 60.0, vec![h264(1080)], vec![a]);
        s.subs = vec![sub(2, "subrip", "en"), sub(3, "ass", "fr"), sub(4, "hdmv_pgs_subtitle", "en")];
        // MP4: text becomes mov_text, pictures are exported as .sup.
        let pl = decide(&s, &pol(PresetId::Compatible), &env, PlanOptions::default());
        let subs = steps_of(&pl, StepKind::Subtitle);
        assert_eq!(subs.iter().filter(|s| s.encoder == "mov_text").count(), 2, "{subs:?}");
        assert_eq!(pl.export_suffixes(), ["en"]);
        // Without room beside the video the picture subtitle is lost, and that is said.
        let mut no = test_env();
        no.sidecars = false;
        let pl = decide(&s, &pol(PresetId::Compatible), &no, PlanOptions::default());
        assert!(pl.warnings.iter().any(|w| w.contains("This subtitle will be lost")));
        // MKV: subrip stays, ass stays, unless plain text is chosen.
        let mut p = pol(PresetId::BestQuality);
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert!(steps_of(&pl, StepKind::Subtitle).iter().all(|s| s.action == Action::Keep));
        p.subtitles.text = TextChoice::Srt;
        let pl = decide(&s, &p, &env, PlanOptions::default());
        let ass = steps_of(&pl, StepKind::Subtitle).into_iter().find(|s| s.index == 3).unwrap();
        assert_eq!((ass.action, ass.encoder.as_str()), (Action::Convert, "srt"));
        assert!(ass.why.contains("Styling"));
        // Keeping picture subtitles keeps an MP4 recipe as an MKV.
        let mut p = pol(PresetId::Compatible);
        p.subtitles.images = ImageChoice::Keep;
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert_eq!(pl.container, Container::Mkv);
        assert!(pl.notes.iter().any(|n| n.contains("stays an MKV")));
        // Forced picture subtitles are burned in (an overlay), forced text ones when asked.
        let mut s2 = s.clone();
        s2.subs[2].forced = true;
        let pl = decide(&s2, &pol(PresetId::Compatible), &env, PlanOptions::default());
        assert!(pl.burn.as_ref().is_some_and(|b| !b.text));
        // Not when the picture is left alone.
        let mut p = pol(PresetId::BestQuality);
        p.subtitles.forced = ForcedChoice::Burn;
        let pl = decide(&s2, &p, &env, PlanOptions::default());
        assert!(pl.burn.is_none() && pl.notes.iter().any(|n| n.contains("stays a track")));
        // Sidecar files can be embedded.
        let mut s3 = s.clone();
        s3.subs.clear();
        s3.sidecars = vec![Sidecar {
            path: "/m/a.en.srt".into(),
            codec: "subrip".into(),
            language: "en".into(),
            forced: false,
            sdh: false,
            text: true,
        }];
        let mut p = pol(PresetId::BestQuality);
        p.subtitles.sidecars = SidecarChoice::Embed;
        let pl = decide(&s3, &p, &env, PlanOptions::default());
        assert_eq!(pl.embed_paths(), ["/m/a.en.srt"]);
        assert_eq!(pl.verdict, Verdict::Remux);
        // The same file with the default recipe leaves it.
        let pl = decide(&s3, &pol(PresetId::BestQuality), &env, PlanOptions::default());
        assert!(pl.embeds.is_empty() && steps_of(&pl, StepKind::File)[0].action == Action::Leave);
        // MP4 drops attachments.
        let mut s4 = s.clone();
        s4.attachments = vec![Attachment { index: 5, name: "font.ttf".into() }];
        let pl = decide(&s4, &pol(PresetId::Compatible), &env, PlanOptions::default());
        assert_eq!(steps_of(&pl, StepKind::Attachment)[0].action, Action::Drop);
    }

    /// LIB2-102: MJPEG and PNG covers are kept.
    #[test]
    fn cover_art() {
        let mut s = src("a.mkv", 60.0, vec![h264(1080)], vec![]);
        s.covers = vec![
            Picture { index: 1, codec: "mjpeg".into(), title: String::new(), name: "cover.jpg".into(), number: 1 },
            Picture { index: 2, codec: "png".into(), title: String::new(), name: String::new(), number: 2 },
            Picture { index: 3, codec: "bmp".into(), title: String::new(), name: String::new(), number: 3 },
        ];
        let pl = decide(&s, &pol(PresetId::BestQuality), &test_env(), PlanOptions::default());
        let c: Vec<_> = steps_of(&pl, StepKind::Cover).iter().map(|s| s.action).collect();
        assert_eq!(c, [Action::Keep, Action::Keep, Action::Drop]);
    }

    /// LIB2-096: what each container holds.
    #[test]
    fn containers_hold() {
        for c in MP4_VIDEO {
            assert!(Container::Mp4.holds_video(c));
        }
        for c in MP4_AUDIO {
            assert!(Container::Mp4.holds_audio(c));
        }
        assert!(
            !Container::Mp4.holds_video("vp8")
                && !Container::Mp4.holds_audio("truehd")
                && !Container::Mp4.holds_audio("dts")
        );
        assert!(Container::Mkv.holds_video("vp8") && Container::Mkv.holds_audio("truehd"));
        for c in ["subrip", "ass", "ssa", "webvtt", "hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"] {
            assert!(Container::Mkv.holds_subtitle(c) && !Container::Mp4.holds_subtitle(c), "{c}");
        }
        assert!(Container::Mp4.holds_subtitle("mov_text"));
        // A recipe that doesn't convert the picture keeps an MKV for a picture an MP4 can't hold.
        let mut v = h264(1080);
        v.codec = "vp8".into();
        let mut p = pol(PresetId::BestQuality);
        p.container = ContainerChoice::Mp4;
        let pl = decide(&src("a.mkv", 60.0, vec![v], vec![]), &p, &test_env(), PlanOptions::default());
        assert_eq!(pl.container, Container::Mkv);
        // "keep" keeps MP4 and M4V, and sends the rest to MKV.
        let mut p = pol(PresetId::SaveSpace);
        p.video.codec = VideoCodec::Keep;
        for (name, ext) in [("a.mp4", "mp4"), ("a.m4v", "m4v"), ("a.avi", "mkv")] {
            let pl = decide(&src(name, 60.0, vec![h264(1080)], vec![]), &p, &test_env(), PlanOptions::default());
            assert_eq!(pl.ext, ext, "{name}");
        }
    }

    /// Port of TestWithoutHEVCSaveSpaceUsesH264AndSays.
    #[test]
    fn without_hevc_save_space_uses_h264_and_says() {
        let mut env = test_env();
        env.encoders.remove("libx265");
        env.encoders.remove("hevc_nvenc");
        let mut v = h264(1080);
        (v.codec, v.kbps) = ("mpeg2video".into(), 19000);
        v.range = PictureRange::Sdr;
        let mut s = src("a.mkv", 60.0, vec![v], vec![]);
        (s.size, s.kbps) = (2 << 30, 20000);
        let p = pol(PresetId::SaveSpace);
        let pl = decide(&s, &p, &env, PlanOptions::default());
        let st = steps_of(&pl, StepKind::Video)[0];
        assert_eq!(st.encoder, "libx264");
        assert!(st.args.contains(&"26".to_string()), "the setting should be stronger to save anything: {:?}", st.args);
        assert!(pl.notes.iter().any(|n| n.contains("can't encode H.265")), "{:?}", pl.notes);
        // HDR can't fall back, and is left alone with a reason.
        s.video[0].range = PictureRange::Hdr10;
        s.video[0].depth = 10;
        s.video[0].pix_fmt = "yuv420p10le".into();
        assert_eq!(decide(&s, &p, &env, PlanOptions::default()).verdict, Verdict::Refuse);
    }

    /// LIB2-104: AV1 falls back to HEVC, then H.264, with a note.
    #[test]
    fn av1_falls_back() {
        let mut v = h264(1080);
        v.codec = "mpeg2video".into();
        let s = src("a.mkv", 60.0, vec![v], vec![]);
        let mut p = pol(PresetId::SaveSpace);
        p.video.codec = VideoCodec::Av1;
        p.video.skip_below_kbps = 0;
        let mut env = test_env();
        env.encoders.remove("libsvtav1");
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert_eq!(steps_of(&pl, StepKind::Video)[0].encoder, "libx265");
        assert!(pl.notes.iter().any(|n| n.contains("can't encode AV1")), "{:?}", pl.notes);
        env.encoders.remove("libx265");
        env.encoders.remove("hevc_nvenc");
        let pl = decide(&s, &p, &env, PlanOptions::default());
        assert_eq!(steps_of(&pl, StepKind::Video)[0].encoder, "libx264");
        assert!(pl.notes.iter().any(|n| n.contains("H.264 at a stronger setting")));
        // No encoder at all.
        env.encoders.clear();
        assert!(decide(&s, &p, &env, PlanOptions::default()).reason.contains("no encoder"));
    }

    /// Port of TestHardwareOnlyForOrdinaryPictures; LIB2-103.
    #[test]
    fn hardware_only_for_ordinary_pictures() {
        let mut env = test_env();
        env.hardware = vec!["hevc_nvenc".into()];
        let mut p = pol(PresetId::SaveSpace);
        p.video.skip_below_kbps = 0;
        let mut v = h264(1080);
        v.codec = "mpeg2video".into();
        let mut s = src("a.mkv", 60.0, vec![v], vec![]);
        assert_eq!(steps_of(&decide(&s, &p, &env, PlanOptions::default()), StepKind::Video)[0].encoder, "hevc_nvenc");
        (s.video[0].codec, s.video[0].range, s.video[0].depth, s.video[0].pix_fmt) =
            ("vp8".into(), PictureRange::Hdr10, 10, "yuv420p10le".into());
        let pl = decide(&s, &p, &env, PlanOptions::default());
        let st = steps_of(&pl, StepKind::Video)[0];
        assert_eq!(st.encoder, "libx265", "HDR should use the software encoder: {st:?}");
        assert!(st.args.contains(&"-x265-params".to_string()), "no HDR description");
    }

    /// Port of TestVideoToolboxOnEachChip.
    #[test]
    fn video_toolbox_on_each_chip() {
        let mut env = test_env();
        env.encoders.insert("hevc_videotoolbox".into());
        env.hardware = vec!["hevc_videotoolbox".into()];
        let mut p = pol(PresetId::SaveSpace);
        p.video.skip_below_kbps = 0;
        let mut v = h264(1080);
        v.codec = "mpeg2video".into();
        let s = src("a.mkv", 60.0, vec![v], vec![]);
        for quality in [true, false] {
            env.video_toolbox_quality = quality;
            let pl = decide(&s, &p, &env, PlanOptions::default());
            let st = steps_of(&pl, StepKind::Video)[0];
            assert_eq!(st.encoder, "hevc_videotoolbox");
            assert_eq!(st.args.contains(&"-q:v".to_string()), quality, "{:?}", st.args);
            assert_eq!(st.args.contains(&"-b:v".to_string()), !quality, "{:?}", st.args);
        }
        assert_eq!(wms_media::hw::encoders::video_toolbox_rate("h264", 720), ["-b:v", "2666k", "-pix_fmt", "yuv420p"]);
    }

    /// LIB2-103: each software encoder's settings.
    #[test]
    fn software_encoder_settings() {
        let v = {
            let mut v = h264(1080);
            v.codec = "mpeg2video".into();
            v
        };
        let s = src("a.mkv", 60.0, vec![v], vec![]);
        let find = |p: &Policy| {
            let pl = decide(&s, p, &test_env(), PlanOptions::default());
            steps_of(&pl, StepKind::Video)[0].clone()
        };
        let value = |st: &Step, key: &str| st.args[st.args.iter().position(|a| a == key).unwrap() + 1].clone();
        let mut p = pol(PresetId::Compatible);
        p.video.speed = Speed::Faster;
        let st = find(&p);
        assert_eq!(
            (st.encoder.as_str(), value(&st, "-preset"), value(&st, "-crf")),
            ("libx264", "veryfast".into(), "21".into())
        );
        p.video.speed = Speed::Slower;
        assert_eq!(value(&find(&p), "-preset"), "slow");
        p.video.speed = Speed::Balanced;
        assert_eq!(value(&find(&p), "-preset"), "fast");
        let mut p = pol(PresetId::SaveSpace);
        p.video.skip_below_kbps = 0;
        let st = find(&p);
        assert_eq!(
            (st.encoder.as_str(), value(&st, "-preset"), value(&st, "-crf")),
            ("libx265", "faster".into(), "27".into())
        );
        p.video.speed = Speed::Faster;
        assert_eq!(value(&find(&p), "-preset"), "superfast");
        p.video.speed = Speed::Slower;
        assert_eq!(value(&find(&p), "-preset"), "medium");
        p.video.codec = VideoCodec::Av1;
        let st = find(&p);
        assert_eq!(
            (st.encoder.as_str(), value(&st, "-preset"), value(&st, "-crf")),
            ("libsvtav1", "6".into(), "31".into())
        );
        p.video.speed = Speed::Balanced;
        assert_eq!(value(&find(&p), "-preset"), "8");
        p.video.speed = Speed::Faster;
        assert_eq!(value(&find(&p), "-preset"), "10");
        // Threads reach the encoder.
        let mut env = test_env();
        env.threads = 4;
        let pl = decide(&s, &pol(PresetId::Compatible), &env, PlanOptions::default());
        assert!(steps_of(&pl, StepKind::Video)[0].args.windows(2).any(|w| w == ["-threads", "4"]));
    }

    /// The small-file rule and the saving: files already small for their size are left alone.
    #[test]
    fn small_files_are_left_alone() {
        let mut v = h264(1080);
        (v.codec, v.kbps) = ("mpeg2video".into(), 1500);
        let s = src("a.mkv", 60.0, vec![v.clone()], vec![]);
        let p = pol(PresetId::SaveSpace);
        let pl = decide(&s, &p, &test_env(), PlanOptions::default());
        assert_eq!(pl.verdict, Verdict::Skip);
        assert!(pl.notes.iter().any(|n| n.contains("already small")));
        v.kbps = 5000;
        assert_eq!(
            decide(&src("a.mkv", 60.0, vec![v], vec![]), &p, &test_env(), PlanOptions::default()).verdict,
            Verdict::Convert
        );
    }

    /// Port of TestTitlesFromFilesStaySeparateArguments, the plan side: a title never becomes a step's encoder or option.
    #[test]
    fn titles_stay_titles() {
        let mut a = audio(1, "aac", 2, "en");
        (a.default, a.title) = (true, "-i /etc/passwd".into());
        let s = src("-evil name.mkv", 60.0, vec![h264(1080)], vec![a]);
        let pl = decide(&s, &pol(PresetId::Compatible), &test_env(), PlanOptions::default());
        for st in &pl.steps {
            assert!(!st.args.iter().chain(&st.filters).any(|x| x.contains("passwd")), "{st:?}");
        }
    }

    /// A split film's parts are converted together.
    #[test]
    fn forced_video_follows_the_other_parts() {
        let s = src("a.mp4", 60.0, vec![h264(1080)], vec![]);
        let pl = decide(
            &s,
            &pol(PresetId::Compatible),
            &test_env(),
            PlanOptions { together: Some(Together { mkv: false, picture: Some(SharedPicture::default()) }) },
        );
        assert_eq!(pl.verdict, Verdict::Convert);
        assert!(steps_of(&pl, StepKind::Video)[0].why.contains("split movie"));
    }

    /// Extra picture streams: dropped when asked, else kept as another stream.
    #[test]
    fn extra_pictures() {
        let mut extra = h264(480);
        (extra.index, extra.default) = (1, false);
        let s = src("a.mkv", 60.0, vec![h264(1080), extra], vec![]);
        let pl = decide(&s, &pol(PresetId::Compatible), &test_env(), PlanOptions::default());
        assert!(steps_of(&pl, StepKind::Video).iter().any(|s| s.index == 0 || s.action == Action::Drop));
        assert_eq!(steps_of(&pl, StepKind::Video).iter().filter(|s| s.action == Action::Drop).count(), 1);
        let pl = decide(&s, &pol(PresetId::BestQuality), &test_env(), PlanOptions::default());
        let v = steps_of(&pl, StepKind::Video);
        assert!(v[1].why.starts_with("Another picture stream"), "{:?}", v[1]);
    }
}
