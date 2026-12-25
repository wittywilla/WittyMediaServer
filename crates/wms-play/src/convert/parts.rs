// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A film split over several files. The files stay separate and play one after the other as one film, so what is made of
//! them has to match: the same kind of file and, when the picture of any of them is converted, the same format, size,
//! frame rate and colour depth for all. Each part is planned alone first; what those plans say is what all of them then
//! share.

use wms_media::{Stereo3d, flatten_filter};

use super::encoders::output_height;
use super::plan::{Action, Container, Plan, StepKind};
use super::policy::{HdrChoice, Policy, ThreeDChoice, VideoCodec};
use super::source::{Packing, Source, VideoStream};

/// Frame rates closer than this are the same one: 23.976 and 24 are not.
const SAME_RATE: f64 = 0.02;

/// What the parts of a split film have in common, for the plan of each.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Together {
    /// Every part becomes an MKV, because one of them has to and the others wouldn't.
    pub mkv: bool,
    /// The main picture of every part is converted, to this.
    pub picture: Option<SharedPicture>,
}

/// The one picture all parts get.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SharedPicture {
    /// Width and height in square pixels, when the parts differ in size or shape; a part of another shape gets black
    /// bars rather than being stretched. `None` when they are the same already.
    pub size: Option<(u32, u32)>,
    /// Frames a second, when the parts differ; 0 when they don't.
    pub rate: f64,
    /// Bits a sample, 8 or 10; 0 for each picture's own.
    pub bits: u32,
}

/// How a picture's colours come out.
fn colours(v: &VideoStream, p: &Policy) -> &'static str {
    if p.video.hdr == HdrChoice::Tonemap || (v.range == wms_media::PictureRange::Sdr && !v.dv) {
        "an ordinary picture"
    } else if v.range == wms_media::PictureRange::Hlg {
        "HLG"
    } else {
        "HDR10"
    }
}

/// How big a picture comes out when its file is converted alone, in square pixels.
fn size_alone(v: &VideoStream, p: &Policy) -> (u32, u32) {
    let (mut w, mut h) = (f64::from(v.width) * v.pixel, f64::from(v.height));
    if p.video.three_d == ThreeDChoice::Flatten
        && let Some(packing) = v.stereo
    {
        let mode = if packing == Packing::Sbs { Stereo3d::SideBySide } else { Stereo3d::TopBottom };
        // A half-width eye is stretched back, so only a full-width pair gets smaller.
        if flatten_filter(mode, v.width, v.height).is_some_and(|f| !f.contains("scale")) {
            if packing == Packing::Sbs { w /= 2.0 } else { h /= 2.0 }
        }
    }
    let capped = f64::from(output_height(h as u32, p.video.max_height));
    if capped < h {
        (w, h) = (w * capped / h, capped);
    }
    let even = |n: f64| ((n / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// Works out what the parts of a film have to share, from what each would become alone. `None` when nothing would be done
/// to any of them.
///
/// # Errors
/// Why the film can't be converted: its parts can't be made alike.
pub fn together(parts: &[(&Source, &Plan)], p: &Policy) -> Result<Option<Together>, String> {
    if !parts.iter().any(|(_, plan)| plan.does_work()) {
        return Ok(None);
    }
    let mkv = parts.iter().any(|(_, plan)| plan.container == Container::Mkv);
    let mkv = mkv && parts.iter().any(|(_, plan)| plan.container != Container::Mkv);
    let converted = |plan: &Plan| {
        let main = plan.steps_of(StepKind::Video).next();
        main.is_some_and(|s| s.action == Action::Convert)
    };
    if p.video.codec == VideoCodec::Keep || !parts.iter().any(|(_, plan)| converted(plan)) {
        return Ok(Some(Together { mkv, picture: None }));
    }
    let pictures: Vec<&VideoStream> = parts.iter().filter_map(|(s, _)| s.main().map(|i| &s.video[i])).collect();
    let (Some(first), true) = (pictures.first(), pictures.len() == parts.len()) else {
        return Err("Some of its parts have a picture and others only sound.".into());
    };
    if let Some(other) = pictures.iter().find(|v| colours(v, p) != colours(first, p)) {
        return Err(format!(
            "Its parts differ: one is {} and another is {}. Choose an ordinary picture for HDR to convert them.",
            colours(first, p),
            colours(other, p)
        ));
    }
    let sizes: Vec<(u32, u32)> = pictures.iter().map(|v| size_alone(v, p)).collect();
    let same = sizes.iter().all(|s| *s == sizes[0])
        && pictures.iter().all(|v| (v.pixel - first.pixel).abs() < 0.001 && v.stereo == first.stereo);
    // The largest of them, so that no part loses anything.
    let size = if same { None } else { sizes.iter().copied().max_by_key(|(w, h)| u64::from(*w) * u64::from(*h)) };
    let fastest = pictures.iter().map(|v| v.fps).fold(0.0, f64::max);
    let rates_differ = pictures.iter().any(|v| v.fps > 0.0 && fastest - v.fps > SAME_RATE);
    // A picture that is made ordinary comes out with 8 bits, so then all of them do.
    let hdr = |v: &&VideoStream| v.range != wms_media::PictureRange::Sdr || v.dv;
    let made_ordinary = p.video.hdr == HdrChoice::Tonemap && pictures.iter().any(hdr);
    let ten = !p.video.eight_bit && !made_ordinary && pictures.iter().any(|v| v.depth > 8 || hdr(v));
    Ok(Some(Together {
        mkv,
        picture: Some(SharedPicture {
            size,
            rate: if rates_differ { fastest.min(120.0) } else { 0.0 },
            bits: if ten { 10 } else { 8 },
        }),
    }))
}

/// The filters that bring a picture to the size all parts get. `shape` is how wide one of its pixels is.
pub(crate) fn to_size(from: (u32, u32), shape: f64, to: (u32, u32)) -> Vec<String> {
    let (w, h) = to;
    let mut out = Vec::new();
    if (shape - 1.0).abs() >= 0.001 {
        out.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2:flags=bicubic".into());
        out.push("setsar=1".into());
    }
    if from != to || !out.is_empty() {
        out.push(format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=bicubic"));
        out.push(format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"));
        out.push("setsar=1".into());
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::plan::tests::{src, test_env};
    use super::super::plan::{PlanOptions, Verdict, decide};
    use super::super::policy::{PresetId, preset_policy};
    use super::super::source::tests::h264;
    use super::*;

    fn policy(change: impl FnOnce(&mut Policy)) -> Policy {
        let mut p = preset_policy(PresetId::Compatible).unwrap();
        change(&mut p);
        p
    }

    /// Plans these pictures as the parts of one film.
    fn parts(pictures: Vec<(&str, VideoStream)>, p: &Policy) -> Result<Vec<Plan>, String> {
        let env = test_env();
        let sources: Vec<Source> = pictures.into_iter().map(|(name, v)| src(name, 60.0, vec![v], vec![])).collect();
        let alone: Vec<Plan> = sources.iter().map(|s| decide(s, p, &env, PlanOptions::default())).collect();
        let pairs: Vec<(&Source, &Plan)> = sources.iter().zip(&alone).collect();
        let shared = together(&pairs, p)?;
        Ok(match shared {
            None => alone,
            some => sources.iter().map(|s| decide(s, p, &env, PlanOptions { together: some })).collect(),
        })
    }

    fn picture(plan: &Plan) -> &super::super::plan::Step {
        plan.steps_of(StepKind::Video).next().unwrap()
    }

    #[test]
    fn parts_that_need_nothing_are_left_alone() {
        let plans = parts(vec![("a.mp4", h264(1080)), ("b.mp4", h264(720))], &policy(|_| {})).unwrap();
        assert!(plans.iter().all(|p| p.verdict == Verdict::Skip), "{plans:?}");
    }

    #[test]
    fn one_part_that_is_converted_takes_the_others_along() {
        let old = VideoStream { codec: "mpeg4".into(), ..h264(1080) };
        let plans = parts(vec![("a.mp4", old), ("b.mp4", h264(1080))], &policy(|_| {})).unwrap();
        assert!(plans.iter().all(|p| p.verdict == Verdict::Convert));
        let (a, b) = (picture(&plans[0]), picture(&plans[1]));
        assert_eq!((&a.encoder, &a.args, &a.filters, a.cfr), (&b.encoder, &b.args, &b.filters, b.cfr));
        assert!(b.why.contains("split movie"), "{}", b.why);
    }

    #[test]
    fn different_sizes_shapes_and_rates_become_one() {
        let old = VideoStream { codec: "mpeg4".into(), width: 720, height: 576, pixel: 16.0 / 15.0, ..h264(576) };
        let big = VideoStream { fps: 25.0, ..h264(1080) };
        let plans = parts(vec![("a.avi", old), ("b.mp4", big)], &policy(|_| {})).unwrap();
        let (a, b) = (picture(&plans[0]), picture(&plans[1]));
        assert_eq!((&a.encoder, &a.args), (&b.encoder, &b.args));
        assert_eq!((a.cfr, b.cfr), (25.0, 25.0));
        assert_eq!(
            a.filters,
            [
                "scale=trunc(iw*sar/2)*2:trunc(ih/2)*2:flags=bicubic",
                "setsar=1",
                "scale=1920:1080:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=bicubic",
                "pad=1920:1080:(ow-iw)/2:(oh-ih)/2",
                "setsar=1"
            ]
        );
        assert!(b.filters.is_empty(), "the largest is that size already: {:?}", b.filters);
        assert!(a.to.contains("1080p") && b.to.contains("1080p"));
        // The recipe's largest height holds for all of them.
        let old = VideoStream { codec: "mpeg4".into(), ..h264(480) };
        let small = policy(|p| p.video.max_height = 720);
        let plans = parts(vec![("a.avi", old), ("b.mp4", h264(1080))], &small).unwrap();
        for plan in &plans {
            let filters = picture(plan).filters.join(",");
            assert!(filters.contains("pad=1280:720") && !filters.contains("scale=-2"), "{filters}");
        }
    }

    #[test]
    fn ten_bits_and_the_kind_of_file_are_shared() {
        let keep = policy(|p| {
            p.video.codec = VideoCodec::Hevc;
            p.video.accept.clear();
            p.video.eight_bit = false;
            p.container = super::super::policy::ContainerChoice::Keep;
        });
        let ten = VideoStream { depth: 10, pix_fmt: "yuv420p10le".into(), ..h264(1080) };
        let plans = parts(vec![("a.mp4", h264(1080)), ("b.mkv", ten)], &keep).unwrap();
        assert_eq!(picture(&plans[0]).args, picture(&plans[1]).args);
        assert!(picture(&plans[0]).args.contains(&"yuv420p10le".to_owned()));
        assert!(plans.iter().all(|p| p.container == Container::Mkv && p.ext == "mkv"));
    }

    #[test]
    fn hdr_and_an_ordinary_picture_cannot_be_one_film() {
        let recipe = |hdr| {
            policy(|p| {
                p.video.codec = VideoCodec::Hevc;
                p.video.accept.clear();
                p.video.eight_bit = false;
                p.video.hdr = hdr;
            })
        };
        let hdr = || VideoStream {
            depth: 10,
            pix_fmt: "yuv420p10le".into(),
            range: wms_media::PictureRange::Hdr10,
            ..h264(1080)
        };
        let both = || vec![("a.mkv", h264(1080)), ("b.mkv", hdr())];
        let why = parts(both(), &recipe(HdrChoice::Keep)).unwrap_err();
        assert!(why.contains("ordinary picture") && why.contains("HDR10"), "{why}");
        let ten = VideoStream { depth: 10, pix_fmt: "yuv420p10le".into(), ..h264(1080) };
        let plans = parts(vec![("a.mkv", ten), ("b.mkv", hdr())], &recipe(HdrChoice::Tonemap)).unwrap();
        assert!(plans.iter().all(|p| p.verdict == Verdict::Convert));
        assert!(plans.iter().all(|p| picture(p).args.contains(&"yuv420p".to_owned())), "{plans:?}");
        assert_eq!(picture(&plans[0]).encoder, picture(&plans[1]).encoder);
    }
}
