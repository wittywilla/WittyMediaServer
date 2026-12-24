// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Table tests for the plan. Titles are invented; nothing here touches a file or plays a sound.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use wms_media::{AudioFacts, Hdr, MediaInfo, StreamInfo, StreamKind, VideoFacts};

use super::*;

const MP4: &str = "mov,mp4,m4a,3gp,3g2,mj2";
const MKV: &str = "matroska,webm";

fn stream(index: u32, kind: StreamKind, codec: &str) -> StreamInfo {
    StreamInfo {
        index,
        kind,
        codec: codec.to_string(),
        codec_tag: String::new(),
        profile: None,
        level: None,
        bitrate: None,
        language: None,
        title: None,
        default: false,
        forced: false,
        accessibility: false,
        hearing_impaired: false,
        commentary: false,
        video: None,
        audio: None,
        filename: None,
    }
}

/// "The Paper Lantern (2011)": 1080p H.264 in MP4, 8 Mb/s, stereo AAC.
fn h264_mp4() -> MediaInfo {
    let mut v = stream(0, StreamKind::Video, "h264");
    v.codec_tag = "avc1".into();
    v.video = Some(VideoFacts {
        width: 1920,
        height: 1080,
        bit_depth: Some(8),
        frame_rate: Some((24, 1)),
        ..VideoFacts::default()
    });
    let mut a = stream(1, StreamKind::Audio, "aac");
    a.language = Some("eng".into());
    a.audio = Some(AudioFacts { channels: 2, ..AudioFacts::default() });
    MediaInfo { container: MP4.into(), bitrate: Some(8_000_000), streams: vec![v, a], ..MediaInfo::default() }
}

fn video(i: &mut MediaInfo) -> &mut StreamInfo {
    i.streams.iter_mut().find(|s| s.kind == StreamKind::Video).unwrap()
}
fn vf(i: &mut MediaInfo) -> &mut VideoFacts {
    video(i).video.as_mut().unwrap()
}
fn audio0(i: &mut MediaInfo) -> &mut StreamInfo {
    i.streams.iter_mut().find(|s| s.kind == StreamKind::Audio).unwrap()
}
fn add_audio(i: &mut MediaInfo, codec: &str) {
    let n = i.streams.len() as u32;
    let mut a = stream(n, StreamKind::Audio, codec);
    a.audio = Some(AudioFacts { channels: 2, ..AudioFacts::default() });
    i.streams.push(a);
}
fn add_sub(i: &mut MediaInfo, codec: &str) {
    let n = i.streams.len() as u32;
    i.streams.push(stream(n, StreamKind::Subtitle, codec));
}
fn container(i: &mut MediaInfo, c: &str) {
    i.container = c.into();
}
fn channels(i: &mut MediaInfo, n: u32) {
    audio0(i).audio.as_mut().unwrap().channels = n;
}

fn req() -> PlanRequest {
    PlanRequest { subtitle: SubtitleWish::Off, ..PlanRequest::default() }
}
fn first_sub() -> PlanRequest {
    PlanRequest { subtitle: SubtitleWish::Track(0), ..PlanRequest::default() }
}

type Src = fn(&mut MediaInfo);
type Rq = fn(&mut PlanRequest);

fn run(device: &PlaybackDevice, src: Option<Src>, q: Option<Rq>) -> Plan {
    let mut i = h264_mp4();
    if let Some(f) = src {
        f(&mut i);
    }
    let mut r = req();
    if let Some(f) = q {
        f(&mut r);
    }
    plan(&i, device, &r)
}

fn dev(id: &str) -> PlaybackDevice {
    preset(id).unwrap_or_else(|| panic!("no preset {id}"))
}

fn copies_audio(p: &Plan) -> bool {
    p.audio.as_ref().is_some_and(|a| a.action == AudioAction::Copy)
}

// What a browser that says nothing about itself gets. The simplest way that plays: direct, then rewrapped, then with
// only the sound converted, and only then with the picture converted.
#[test]
fn web_browser_table() {
    struct C {
        name: &'static str,
        src: Option<Src>,
        q: Option<Rq>,
        want: Method,
        copy_audio: bool,
    }
    let c = |name, src, q, want, copy_audio| C { name, src, q, want, copy_audio };
    let cases: Vec<C> = vec![
        c("h264 mp4 aac", None, None, Method::Direct, false),
        c(
            "vp9 webm opus",
            Some(|i| {
                container(i, "webm");
                video(i).codec = "vp9".into();
                audio0(i).codec = "opus".into();
            }),
            None,
            Method::Direct,
            false,
        ),
        c(
            "av1 mov mp3",
            Some(|i| {
                video(i).codec = "av1".into();
                audio0(i).codec = "mp3".into();
            }),
            None,
            Method::Direct,
            false,
        ),
        c("no sound", Some(|i| i.streams.retain(|s| s.kind != StreamKind::Audio)), None, Method::Direct, false),
        c(
            "text subtitle needs no conversion",
            Some(|i| add_sub(i, "subrip")),
            Some(|q| q.subtitle = SubtitleWish::Track(0)),
            Method::Direct,
            false,
        ),
        c("under the height cap", None, Some(|q| q.limits.max_height = 1080), Method::Direct, false),
        c("only the container is wrong", Some(|i| container(i, MKV)), None, Method::Remux, true),
        c("split across files", None, Some(|q| q.file_parts = 2), Method::Remux, true),
        c("second sound track", Some(|i| add_audio(i, "aac")), Some(|q| q.audio_track = Some(1)), Method::Remux, true),
        c(
            "another video stream",
            Some(|i| {
                let mut v = stream(9, StreamKind::Video, "h264");
                v.video = Some(VideoFacts { width: 1280, height: 720, bit_depth: Some(8), ..VideoFacts::default() });
                i.streams.push(v);
            }),
            Some(|q| q.video_track = 1),
            Method::Remux,
            true,
        ),
        c("direct play off", None, Some(|q| q.allow_direct = false), Method::Remux, true),
        c("only the sound is wrong", Some(|i| audio0(i).codec = "ac3".into()), None, Method::Remux, false),
        c(
            "dts in mkv",
            Some(|i| {
                container(i, MKV);
                audio0(i).codec = "dts".into();
            }),
            None,
            Method::Remux,
            false,
        ),
        c(
            "truehd in mkv",
            Some(|i| {
                container(i, MKV);
                audio0(i).codec = "truehd".into();
            }),
            None,
            Method::Remux,
            false,
        ),
        c("hevc can't be decoded", Some(|i| video(i).codec = "hevc".into()), None, Method::Transcode, false),
        c(
            "mpeg-2 can't be decoded",
            Some(|i| {
                video(i).codec = "mpeg2video".into();
                container(i, "mpeg");
            }),
            None,
            Method::Transcode,
            false,
        ),
        c("asked to convert", None, Some(|q| q.force_transcode = true), Method::Transcode, false),
        c("over the height cap", None, Some(|q| q.limits.max_height = 720), Method::Transcode, false),
        c(
            "picture subtitles",
            Some(|i| add_sub(i, "hdmv_pgs_subtitle")),
            Some(|q| q.subtitle = SubtitleWish::Track(0)),
            Method::Transcode,
            false,
        ),
        c(
            "styled subtitles asked for",
            Some(|i| add_sub(i, "ass")),
            Some(|q| {
                q.subtitle = SubtitleWish::Track(0);
                q.burn_subtitle = true;
            }),
            Method::Transcode,
            false,
        ),
        c(
            "hdr on an ordinary screen",
            Some(|i| {
                container(i, MKV);
                video(i).codec = "vp9".into();
                audio0(i).codec = "opus".into();
                let f = vf(i);
                f.bit_depth = Some(10);
                f.hdr = vec![Hdr::Hdr10];
            }),
            None,
            Method::Transcode,
            false,
        ),
        c("interlaced", Some(|i| vf(i).interlaced = true), None, Method::Transcode, false),
        c("10-bit h264", Some(|i| vf(i).bit_depth = Some(10)), None, Method::Transcode, false),
        c(
            "10-bit vp9 plays",
            Some(|i| {
                container(i, "webm");
                video(i).codec = "vp9".into();
                audio0(i).codec = "opus".into();
                vf(i).bit_depth = Some(10);
            }),
            None,
            Method::Direct,
            false,
        ),
        c(
            "3D in 2D",
            Some(|i| vf(i).stereo = Some(wms_media::Stereo3d::SideBySide)),
            Some(|q| q.flatten_3d = true),
            Method::Transcode,
            false,
        ),
        c("3D as it is", Some(|i| vf(i).stereo = Some(wms_media::Stereo3d::SideBySide)), None, Method::Direct, false),
        c(
            "over the limit away from home",
            None,
            Some(|q| {
                q.remote = true;
                q.remote_limits.max_kbps = 4000;
            }),
            Method::Transcode,
            false,
        ),
        c(
            "sound only goes through a stream",
            Some(|i| i.streams.retain(|s| s.kind != StreamKind::Video)),
            None,
            Method::Transcode,
            false,
        ),
    ];
    let web = dev("web");
    for c in cases {
        let p = run(&web, c.src, c.q);
        assert_eq!(p.method, c.want, "{}: {:?}", c.name, p.reasons);
        if p.method == Method::Remux {
            assert_eq!(copies_audio(&p), c.copy_audio, "{}: copies the sound", c.name);
            assert_eq!(p.video.as_ref().unwrap().action, VideoAction::Copy, "{}", c.name);
        }
        if p.method == Method::Direct {
            assert!(p.reasons.is_empty(), "{}: direct with reasons", c.name);
        }
    }
}

#[test]
fn decide_by_device() {
    struct C {
        name: &'static str,
        device: &'static str,
        src: Option<Src>,
        q: Option<Rq>,
        mode: Method,
        copy_audio: bool,
        sub: SubtitleDelivery,
        reason: Option<ReasonCode>,
    }
    use SubtitleDelivery as S;
    let c =
        |name, device, src, q, mode, copy_audio, sub, reason| C { name, device, src, q, mode, copy_audio, sub, reason };
    let sub0: Rq = |q| q.subtitle = SubtitleWish::Track(0);
    let hevc_mkv: Src = |i| {
        container(i, MKV);
        video(i).codec = "hevc".into();
        video(i).codec_tag = "hev1".into();
    };
    let cases = vec![
        c("apple: mp4 plays directly", "appletv", None, None, Method::Direct, false, S::None, None),
        c(
            "apple: mkv h264 rewraps, sound kept",
            "appletv",
            Some(|i| container(i, MKV)),
            None,
            Method::Remux,
            true,
            S::None,
            Some(ReasonCode::Container),
        ),
        c(
            "apple: mkv hevc rewraps",
            "appletv",
            Some(hevc_mkv),
            None,
            Method::Remux,
            true,
            S::None,
            Some(ReasonCode::Container),
        ),
        c(
            "apple: hev1 mp4 is retagged",
            "appletv",
            Some(|i| {
                video(i).codec = "hevc".into();
                video(i).codec_tag = "hev1".into();
            }),
            None,
            Method::Remux,
            true,
            S::None,
            Some(ReasonCode::VideoTag),
        ),
        c(
            "apple: hvc1 mp4 direct",
            "appletv",
            Some(|i| {
                video(i).codec = "hevc".into();
                video(i).codec_tag = "hvc1".into();
            }),
            None,
            Method::Direct,
            false,
            S::None,
            None,
        ),
        c(
            "apple: dts converted, picture copied",
            "appletv",
            Some(|i| {
                container(i, MKV);
                audio0(i).codec = "dts".into();
            }),
            None,
            Method::Remux,
            false,
            S::None,
            Some(ReasonCode::AudioCodec),
        ),
        c(
            "apple: ac3 kept in hls",
            "appletv",
            Some(|i| {
                container(i, MKV);
                audio0(i).codec = "ac3".into();
            }),
            None,
            Method::Remux,
            true,
            S::None,
            None,
        ),
        c(
            "apple: mpeg2 converts",
            "appletv",
            Some(|i| {
                container(i, MKV);
                video(i).codec = "mpeg2video".into();
            }),
            None,
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::HlsVideoCodec),
        ),
        c(
            "apple: text sub becomes a rendition",
            "appletv",
            Some(|i| add_sub(i, "subrip")),
            Some(sub0),
            Method::Remux,
            true,
            S::Hls,
            Some(ReasonCode::Subtitle),
        ),
        c(
            "apple: mov_text stays embedded",
            "appletv",
            Some(|i| add_sub(i, "mov_text")),
            Some(sub0),
            Method::Direct,
            false,
            S::Embedded,
            None,
        ),
        c(
            "apple: pgs burns in",
            "appletv",
            Some(|i| add_sub(i, "hdmv_pgs_subtitle")),
            Some(sub0),
            Method::Transcode,
            false,
            S::Burn,
            Some(ReasonCode::Subtitle),
        ),
        c(
            "apple: other sound track needs no new stream",
            "appletv",
            Some(|i| add_audio(i, "aac")),
            Some(|q| q.audio_track = Some(1)),
            Method::Direct,
            false,
            S::None,
            None,
        ),
        c(
            "apple hd: hevc converts",
            "appletv-hd",
            Some(|i| {
                video(i).codec = "hevc".into();
                video(i).codec_tag = "hvc1".into();
            }),
            None,
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::VideoCodec),
        ),
        c(
            "apple hd: 4k converts",
            "appletv-hd",
            Some(|i| {
                vf(i).width = 3840;
                vf(i).height = 2160;
            }),
            None,
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::VideoHeight),
        ),
        c(
            "hdr on an sdr display",
            "appletv-hd",
            Some(|i| vf(i).hdr = vec![Hdr::Hdr10]),
            None,
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::VideoRange),
        ),
        c(
            "android: mkv plays directly",
            "androidtv",
            Some(|i| container(i, MKV)),
            None,
            Method::Direct,
            false,
            S::None,
            None,
        ),
        c(
            "android: ac3 rewrapped with converted sound",
            "androidtv",
            Some(|i| {
                container(i, MKV);
                audio0(i).codec = "ac3".into();
            }),
            None,
            Method::Remux,
            false,
            S::None,
            Some(ReasonCode::AudioCodec),
        ),
        c(
            "android: pgs drawn by the player",
            "androidtv",
            Some(|i| {
                container(i, MKV);
                add_sub(i, "hdmv_pgs_subtitle");
            }),
            Some(sub0),
            Method::Direct,
            false,
            S::Embedded,
            None,
        ),
        c(
            "android: ass embedded",
            "androidtv",
            Some(|i| {
                container(i, MKV);
                add_sub(i, "ass");
            }),
            Some(sub0),
            Method::Direct,
            false,
            S::Embedded,
            None,
        ),
        c(
            "android: microdvd goes sidecar",
            "androidtv",
            Some(|i| {
                container(i, MKV);
                add_sub(i, "microdvd");
            }),
            Some(sub0),
            Method::Direct,
            false,
            S::Sidecar,
            None,
        ),
        c(
            "asked to burn styled subtitles",
            "androidtv",
            Some(|i| {
                container(i, MKV);
                add_sub(i, "ass");
            }),
            Some(|q| {
                q.subtitle = SubtitleWish::Track(0);
                q.burn_subtitle = true;
            }),
            Method::Transcode,
            false,
            S::Burn,
            Some(ReasonCode::BurnSubtitle),
        ),
        c(
            "styled kept: not drawn styled here, so burned",
            "androidtv",
            Some(|i| {
                container(i, MKV);
                add_sub(i, "ass");
            }),
            Some(|q| {
                q.subtitle = SubtitleWish::Track(0);
                q.keep_styling = true;
            }),
            Method::Transcode,
            false,
            S::Burn,
            Some(ReasonCode::Subtitle),
        ),
        c(
            "10-bit h264 converts",
            "androidtv",
            Some(|i| vf(i).bit_depth = Some(10)),
            None,
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::VideoDepth),
        ),
        c(
            "interlaced converts",
            "androidtv",
            Some(|i| vf(i).interlaced = true),
            None,
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::Interlaced),
        ),
        c(
            "too much data converts",
            "androidtv",
            None,
            Some(|q| q.max_bitrate_kbps = Some(2000)),
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::VideoBitrate),
        ),
        c(
            "forced conversion wins",
            "androidtv",
            None,
            Some(|q| q.force_transcode = true),
            Method::Transcode,
            false,
            S::None,
            Some(ReasonCode::Forced),
        ),
    ];
    for c in cases {
        let p = run(&dev(c.device), c.src, c.q);
        assert_eq!(p.method, c.mode, "{}: {:?}", c.name, p.reasons);
        if p.method == Method::Remux {
            assert_eq!(copies_audio(&p), c.copy_audio, "{}", c.name);
            assert!(p.fmp4, "{}: HLS is fMP4", c.name);
        }
        assert_eq!(p.subtitle.delivery, c.sub, "{}", c.name);
        if let Some(r) = c.reason {
            assert!(p.has_reason(r), "{}: {:?} lacks {:?}", c.name, p.reasons, r);
        }
        if p.method == Method::Direct {
            assert!(p.reasons.is_empty(), "{}", c.name);
        }
    }
}

#[test]
fn hevc_in_hls_is_always_fmp4_and_retagged() {
    let p = run(
        &dev("appletv"),
        Some(|i| {
            video(i).codec = "hevc".into();
            video(i).codec_tag = "hev1".into();
        }),
        None,
    );
    assert_eq!(p.method, Method::Remux);
    assert!(p.fmp4);
}

#[test]
fn device_lists_the_tags_it_needs() {
    // A device that wants a tag says so; one that doesn't says nothing.
    let mut d = dev("androidtv");
    d.video.iter_mut().find(|v| v.codec == "hevc").unwrap().codec_tags = vec!["hvc1".into()];
    let p = run(
        &d,
        Some(|i| {
            video(i).codec = "hevc".into();
            video(i).codec_tag = "hev1".into();
        }),
        None,
    );
    assert!(p.has_reason(ReasonCode::VideoTag));
    let p = run(
        &dev("androidtv"),
        Some(|i| {
            video(i).codec = "hevc".into();
            video(i).codec_tag = "hev1".into();
            container(i, MKV);
        }),
        None,
    );
    assert_eq!(p.method, Method::Direct);
}

fn hevc_hdr() -> MediaInfo {
    let mut i = h264_mp4();
    video(&mut i).codec = "hevc".into();
    video(&mut i).codec_tag = "hvc1".into();
    vf(&mut i).bit_depth = Some(10);
    vf(&mut i).hdr = vec![Hdr::Hdr10];
    i
}

/// The rate the owner chose for converted stereo sound is followed.
#[test]
fn the_owners_sound_choices_are_followed() {
    let sound = |device: &str, request: PlanRequest| {
        let p = plan(&h264_mp4(), &dev(device), &PlanRequest { force_transcode: true, ..request });
        let a = p.audio.unwrap();
        (a.action, a.codec, a.channels, a.bitrate_kbps)
    };
    let mut no_aac = h264_mp4();
    let s = no_aac.streams.iter_mut().find(|s| s.kind == wms_media::StreamKind::Audio).unwrap();
    s.codec = "dts".into();
    let sound_of = |request: PlanRequest| {
        let a = plan(&no_aac, &dev("web"), &PlanRequest { force_transcode: true, ..request }).audio.unwrap();
        (a.codec, a.channels, a.bitrate_kbps)
    };
    assert_eq!(sound_of(req()), ("aac".into(), 2, Some(192)));
    assert_eq!(sound_of(PlanRequest { audio_kbps: 96, ..req() }), ("aac".into(), 2, Some(96)));
    // The viewer's own rate wins, and sound the device plays as it is isn't touched by the plan.
    let own = PlanRequest { choice: Choice::parse("a128"), audio_kbps: 96, ..req() };
    assert_eq!(sound_of(own).2, Some(128));
    assert_eq!(sound("web", req()).0, AudioAction::Copy);
}

/// A browser plays an MP3 file and refuses MP3 in a stream, so a stream's sound is never MP3.
#[test]
fn a_stream_never_carries_mp3() {
    let mut film = h264_mp4();
    film.container = "avi".into();
    film.streams.iter_mut().find(|s| s.kind == wms_media::StreamKind::Audio).unwrap().codec = "mp3".into();
    for force_transcode in [false, true] {
        let p = plan(&film, &dev("web"), &PlanRequest { force_transcode, ..req() });
        assert_ne!(p.method, Method::Direct);
        let sound = p.audio.unwrap();
        assert_eq!((sound.action, sound.codec.as_str()), (AudioAction::Convert, "aac"));
    }
}

/// FFmpeg is asked for a picture by its place among the pictures, not among everything in the file.
#[test]
fn a_file_with_its_sound_or_a_cover_first_gives_its_picture() {
    let mut film = h264_mp4();
    let at = film.streams.iter().position(|s| s.kind == wms_media::StreamKind::Video).unwrap();
    let picture = film.streams.remove(at);
    film.streams.push(picture.clone());
    let place = |film: &mut MediaInfo| {
        film.streams.iter_mut().zip(0..).for_each(|(s, n)| s.index = n);
        plan(film, &dev("web"), &PlanRequest { force_transcode: true, ..req() }).video.unwrap().track.ordinal
    };
    assert_eq!(place(&mut film), 0);
    let mut cover = picture;
    cover.video.as_mut().unwrap().still = true;
    film.streams.insert(0, cover);
    assert_eq!(place(&mut film), 1);
}

#[test]
fn tone_map_only_when_needed() {
    let i = hevc_hdr();
    let p = plan(&i, &dev("appletv"), &req());
    assert!(p.method == Method::Direct && !p.tone_map(), "apple tv 4k shows hdr10: {p:?}");
    let p = plan(&i, &dev("androidtv"), &req());
    assert!(p.method == Method::Transcode && p.tone_map(), "android without hdr tone maps");
    assert!(p.has_reason(ReasonCode::VideoRange));
    // An app reporting hdr10 plays it.
    let mut d = dev("androidtv");
    d.video.iter_mut().find(|v| v.codec == "hevc").unwrap().hdr = vec![HdrFormat::Hdr10];
    assert_eq!(plan(&i, &d, &req()).method, Method::Direct);
    // SDR is never tone mapped, whatever the device.
    let p = run(&dev("androidtv"), Some(|i| vf(i).interlaced = true), None);
    assert!(!p.tone_map());
    // HDR the device shows, converted for another reason: the HDR is kept, not mapped.
    let p = plan(
        &i,
        &d,
        &PlanRequest { max_bitrate_kbps: Some(2000), subtitle: SubtitleWish::Off, ..PlanRequest::default() },
    );
    let t = p.video.unwrap().target.unwrap();
    assert!(!t.tone_map && t.hdr == Some(HdrFormat::Hdr10) && t.codec == "hevc" && t.bit_depth == 10, "{t:?}");
}

#[test]
fn dolby_vision_falls_back_to_its_base_layer() {
    let mut i = hevc_hdr();
    vf(&mut i).hdr = vec![Hdr::DolbyVision];
    vf(&mut i).dolby_vision = Some((5, 0));
    // Profile 5 has no base layer: a TV that plays profile 5 plays it, others tone map.
    assert_eq!(plan(&i, &dev("appletv"), &req()).method, Method::Direct);
    let p = plan(&i, &dev("androidtv"), &req());
    assert!(p.tone_map());
    assert!(p.explanation.picture.contains("Dolby Vision"), "{}", p.explanation.picture);
    // Profile 8.1 carries HDR10 as its base layer.
    vf(&mut i).dolby_vision = Some((8, 1));
    vf(&mut i).hdr = vec![Hdr::DolbyVision, Hdr::Hdr10];
    let mut d = dev("androidtv");
    d.video.iter_mut().find(|v| v.codec == "hevc").unwrap().hdr = vec![HdrFormat::Hdr10];
    assert_eq!(plan(&i, &d, &req()).method, Method::Direct);
    // Profile 8.2 has an SDR base layer: nothing to map.
    vf(&mut i).dolby_vision = Some((8, 2));
    vf(&mut i).hdr = vec![Hdr::DolbyVision];
    assert_eq!(plan(&i, &dev("androidtv"), &req()).method, Method::Direct);
}

#[test]
fn the_screen_and_the_decoder_are_fitted_together() {
    let i = hevc_hdr();
    let mut d = dev("appletv");
    d.display = Some(DisplaySupport { width: Some(3840), height: Some(2160), frames_per_second: None, hdr: vec![] });
    // The decoder takes HDR10 but the screen shows SDR only: it is mapped.
    assert!(plan(&i, &d, &req()).tone_map());
    d.display = Some(DisplaySupport { height: Some(2160), hdr: vec![HdrFormat::Hdr10], ..DisplaySupport::default() });
    assert_eq!(plan(&i, &d, &req()).method, Method::Direct);
    // A smaller screen: the picture is fitted to it.
    d.display = Some(DisplaySupport { height: Some(720), hdr: vec![HdrFormat::Hdr10], ..DisplaySupport::default() });
    let p = plan(&i, &d, &req());
    assert!(p.has_reason(ReasonCode::VideoHeight));
    assert_eq!(p.video.unwrap().target.unwrap().height, Some(720));
}

/// Colour kept finer than 4:2:0 is converted for a device that doesn't say which profiles it decodes.
#[test]
fn fine_colour_is_converted() {
    let mut s = h264_mp4();
    assert_eq!(plan(&s, &dev("web"), &req()).method, Method::Direct);
    vf(&mut s).pixel_format = Some("yuv444p".into());
    let p = plan(&s, &dev("web"), &req());
    assert!(p.has_reason(ReasonCode::VideoProfile) && p.method == Method::Transcode, "{:?}", p.reasons);
}

#[test]
fn profiles_levels_modes_and_frame_rates() {
    let mut d = dev("androidtv");
    {
        let h = d.video.iter_mut().find(|v| v.codec == "h264").unwrap();
        h.profiles = vec!["main".into(), "high".into()];
        h.max_level = Some(41);
        h.modes = vec![VideoMode { width: 1920, height: 1080, frames_per_second: Some(30) }];
    }
    let src = h264_mp4();
    assert_eq!(plan(&src, &d, &req()).method, Method::Direct);
    let mut s = h264_mp4();
    video(&mut s).profile = Some("High 10".into());
    assert!(plan(&s, &d, &req()).has_reason(ReasonCode::VideoProfile));
    let mut s = h264_mp4();
    video(&mut s).profile = Some("High".into());
    video(&mut s).level = Some(51);
    assert!(plan(&s, &d, &req()).has_reason(ReasonCode::VideoLevel));
    let mut s = h264_mp4();
    vf(&mut s).frame_rate = Some((60, 1));
    assert!(plan(&s, &d, &req()).has_reason(ReasonCode::VideoFramerate));
    let mut s = h264_mp4();
    vf(&mut s).frame_rate = Some((30000, 1001));
    assert_eq!(plan(&s, &d, &req()).method, Method::Direct);
    let mut s = h264_mp4();
    vf(&mut s).width = 3840;
    vf(&mut s).height = 2160;
    assert!(plan(&s, &d, &req()).has_reason(ReasonCode::VideoHeight));
}

#[test]
fn audio_limits_come_from_the_device() {
    let mut d = dev("web");
    d.audio.iter_mut().find(|a| a.codec == "aac").unwrap().max_channels = Some(2);
    let mut s = h264_mp4();
    channels(&mut s, 6);
    assert!(plan(&s, &d, &req()).has_reason(ReasonCode::AudioChannels));
    let mut d = dev("web");
    d.audio.iter_mut().find(|a| a.codec == "aac").unwrap().max_sample_rate = Some(48000);
    let mut s = h264_mp4();
    audio0(&mut s).audio.as_mut().unwrap().sample_rate = Some(96000);
    assert!(plan(&s, &d, &req()).has_reason(ReasonCode::AudioFormat));
    // A codec the device only passes through still plays as it is.
    let mut d = dev("web");
    d.audio.push(AudioSupport {
        codec: "dts".into(),
        decodes: Some(false),
        passthrough: Some(true),
        ..AudioSupport::default()
    });
    let mut s = h264_mp4();
    audio0(&mut s).codec = "dts".into();
    assert!(!plan(&s, &d, &req()).has_reason(ReasonCode::AudioCodec));
    // A container that doesn't hold the sound codec.
    let mut s = h264_mp4();
    audio0(&mut s).codec = "vorbis".into();
    assert!(plan(&s, &dev("web"), &req()).has_reason(ReasonCode::Container));
}

#[test]
fn what_the_device_reports_changes_the_answer() {
    let mut hevc = h264_mp4();
    video(&mut hevc).codec = "hevc".into();
    container(&mut hevc, MKV);
    let all = |video: Vec<VideoSupport>| DeviceOverrides {
        containers: Some(vec![ContainerSupport { name: "mp4".into(), ..ContainerSupport::default() }]),
        video: Some(video),
        ..DeviceOverrides::default()
    };
    let sup = |c: &str| VideoSupport { codec: c.into(), ..VideoSupport::default() };
    let d = dev("web").with_overrides(&all(vec![sup("h264"), sup("hevc")]));
    // A browser that decodes HEVC: a MKV is rewrapped, not converted.
    let p = plan(&hevc, &d, &req());
    assert!(p.method == Method::Remux && p.fmp4, "{p:?}");
    // In MP4 it plays as it is.
    container(&mut hevc, MP4);
    assert_eq!(plan(&hevc, &d, &req()).method, Method::Direct);
    // Dolby sound where it's decoded.
    let mut ac3 = h264_mp4();
    audio0(&mut ac3).codec = "ac3".into();
    let mut o = DeviceOverrides::default();
    let mut audio = dev("web").audio;
    audio.push(AudioSupport { codec: "ac3".into(), ..AudioSupport::default() });
    o.audio = Some(audio);
    o.containers = Some(vec![ContainerSupport { name: "mp4".into(), ..ContainerSupport::default() }]);
    assert_eq!(plan(&ac3, &dev("web").with_overrides(&o), &req()).method, Method::Direct);
    // No streams: nothing to rewrap into.
    let mut mkv = h264_mp4();
    container(&mut mkv, MKV);
    let d = dev("web").with_overrides(&DeviceOverrides { hls: Some(false), ..DeviceOverrides::default() });
    let p = plan(&mkv, &d, &req());
    assert_eq!(p.method, Method::Transcode);
    assert!(p.has_reason(ReasonCode::RemuxUnavailable));
    // 10-bit H.264 where it's decoded.
    let mut d = dev("web");
    d.video[0].max_bit_depth = Some(10);
    let mut s = h264_mp4();
    vf(&mut s).bit_depth = Some(10);
    assert_eq!(plan(&s, &d, &req()).method, Method::Direct);
    // An override replaces the lists whole, other fields stay.
    let d = dev("appletv").with_overrides(&DeviceOverrides { hls: Some(false), ..DeviceOverrides::default() });
    assert!(d.surround && !d.hls && d.video.len() == 2);
}

#[test]
fn device_claims_are_cleaned() {
    let d = PlaybackDevice {
        video: vec![
            VideoSupport {
                codec: " AV1 ".into(),
                modes: vec![VideoMode { width: 99_999_999, height: 99_999_999, frames_per_second: None }],
                ..VideoSupport::default()
            },
            VideoSupport { codec: "h264".into(), ..VideoSupport::default() },
            VideoSupport { codec: "../../etc".into(), ..VideoSupport::default() },
            VideoSupport { codec: "".into(), ..VideoSupport::default() },
            VideoSupport { codec: "<script>".into(), ..VideoSupport::default() },
        ],
        audio: (0..100)
            .map(|i| AudioSupport { codec: format!("x{i}"), max_channels: Some(99), ..AudioSupport::default() })
            .collect(),
        ..PlaybackDevice::default()
    };
    let c = d.cleaned();
    let names: Vec<&str> = c.video.iter().map(|v| v.codec.as_str()).collect();
    assert_eq!(names, ["av1", "h264"]);
    assert_eq!(c.video[0].modes[0].height, 8640);
    assert_eq!(c.audio.len(), 32);
    assert!(c.audio.iter().all(|a| a.max_channels == Some(16)));
    assert_eq!(PlaybackDevice::default().cleaned(), PlaybackDevice::default());
}

#[test]
fn stereo_for_browsers_surround_for_tvs() {
    let mut s = h264_mp4();
    channels(&mut s, 6);
    audio0(&mut s).codec = "dts".into();
    let w = plan(&s, &dev("web"), &req());
    assert_eq!(w.audio.unwrap().channels, 2);
    let tv = plan(&s, &dev("appletv"), &req());
    let a = tv.audio.unwrap();
    assert_eq!((a.channels, a.bitrate_kbps), (6, Some(384)));
    // The viewer can ask for either.
    let c2 = PlanRequest { choice: Choice::parse("c2"), ..req() };
    assert_eq!(plan(&s, &dev("appletv"), &c2).audio.unwrap().channels, 2);
    let c6 = PlanRequest { choice: Choice::parse("c6"), ..req() };
    assert_eq!(plan(&s, &dev("web"), &c6).audio.unwrap().channels, 6);
}

#[test]
fn presets_are_the_four_devices() {
    let ids: Vec<&str> = presets().iter().map(|p| p.id).collect();
    assert_eq!(ids, ["web", "appletv", "appletv-hd", "androidtv"]);
    assert!(preset("toaster").is_none());
    let web = web_browser();
    let names: Vec<&str> = web.containers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["mp4", "mov", "webm"]);
    let vids: Vec<&str> = web.video.iter().map(|v| v.codec.as_str()).collect();
    assert_eq!(vids, ["h264", "vp8", "vp9", "av1"]);
    assert!(web.hls && !web.surround);
    let tv = apple_tv_4k();
    let hevc = tv.video_support("hevc").unwrap();
    assert_eq!(hevc.codec_tags, ["hvc1"]);
    assert_eq!(hevc.hdr, [HdrFormat::Hdr10, HdrFormat::Hlg, HdrFormat::DolbyVision]);
    assert_eq!(hevc.dolby_vision_profiles, [DolbyVisionProfile::P5]);
    assert!(tv.subtitles.iter().any(|s| s.format == "mov_text"));
    let hd = apple_tv_hd();
    assert!(hd.video_support("hevc").is_none() && hd.video[0].modes[0].height == 1080);
    let atv = android_tv();
    assert_eq!(atv.containers.len(), 5);
    assert!(atv.video_support("vp9").is_some() && atv.video_support("hevc").unwrap().max_bit_depth == Some(10));
    // The device's JSON is the contract's.
    let j = serde_json::to_value(&tv).unwrap();
    assert!(j["video"][1]["dolbyVisionProfiles"].is_array() && j["video"][1]["maxBitDepth"] == 10);
    let back: PlaybackDevice = serde_json::from_value(j).unwrap();
    assert_eq!(back, tv);
}

#[test]
fn choose_the_tracks() {
    let a = |lang: &str, default: bool, commentary: bool| AudioCandidate { language: lang.into(), default, commentary };
    let s = |lang: &str, forced: bool, sdh: bool| SubtitleCandidate { language: lang.into(), forced, sdh };
    let audio = [a("eng", false, true), a("jpn", false, false), a("eng", true, false)];
    let subs = [s("eng", true, false), s("eng", false, true), s("eng", false, false), s("nld", false, false)];
    let cases: [(&str, &str, &str, usize, Option<usize>); 5] = [
        ("defaults: the marked track, its forced subtitles", "", "", 2, Some(0)),
        ("language wanted, tags differ", "ja-JP", "", 1, None),
        ("regular subtitles before forced and SDH", "", "en", 2, Some(2)),
        ("three letter and two letter codes match", "eng", "nl", 2, Some(3)),
        ("language not there", "fr", "de", 2, Some(0)),
    ];
    for (name, al, sl, ea, es) in cases {
        let got = choose_tracks(&audio, &subs, al, sl);
        assert_eq!((got.audio, got.subtitle), (ea, es), "{name}");
    }
    let got = choose_tracks(&[], &[], "en", "en");
    assert_eq!((got.audio, got.subtitle), (0, None));
    assert_eq!(choose_tracks(&[a("eng", false, true)], &[], "", "").audio, 0);
}

#[test]
fn plan_chooses_and_names_the_tracks() {
    let mut i = h264_mp4();
    audio0(&mut i).title = Some("Director's Commentary".into());
    add_audio(&mut i, "aac");
    i.streams.last_mut().unwrap().language = Some("jpn".into());
    add_sub(&mut i, "subrip");
    i.streams.last_mut().unwrap().language = Some("eng".into());
    // Default: the first track that isn't commentary.
    let p = plan(&i, &dev("web"), &PlanRequest::default());
    assert_eq!(p.audio_track, Some(TrackRef { ordinal: 1, stream_index: 2 }));
    assert!(p.has_reason(ReasonCode::AudioTrack), "web can't switch tracks");
    assert!(p.subtitle_track.is_none());
    // A wanted subtitle language.
    let p = plan(&i, &dev("web"), &PlanRequest { subtitle_language: "en".into(), ..PlanRequest::default() });
    assert_eq!(p.subtitle_track, Some(TrackRef { ordinal: 0, stream_index: 3 }));
    // Off, and a track that isn't there.
    let p = plan(
        &i,
        &dev("web"),
        &PlanRequest { subtitle: SubtitleWish::Track(9), audio_track: Some(9), ..PlanRequest::default() },
    );
    assert!(p.subtitle_track.is_none() && p.audio_track.unwrap().ordinal == 1);
}

#[test]
fn languages() {
    for (w, want) in [
        ("en", Some("en")),
        ("eng", Some("en")),
        ("English", Some("en")),
        ("pt-BR", Some("pt")),
        ("nld", Some("nl")),
        ("dutch", Some("nl")),
        ("xx", None),
        ("forced", None),
        ("a", None),
    ] {
        assert_eq!(language_from_word(w).as_deref(), want, "{w}");
    }
    for (a, b, want) in [
        ("eng", "en", true),
        ("en-US", "eng", true),
        ("dut", "nl", true),
        ("nld", "dut", true),
        ("und", "und", false),
        ("", "", false),
        ("fr", "de", false),
    ] {
        assert_eq!(same_language(a, b), want, "{a} {b}");
    }
    assert_eq!(language_name("ger"), Some("German"));
    assert_eq!(language_name("zz"), None);
}

#[test]
fn the_resume_rule() {
    let p = |position_ms, duration_ms, watched| SavedProgress { position_ms, duration_ms, watched };
    assert_eq!(resume_point(ResumeKind::Video, &p(30_000, 6_000_000, false)), 0, "started under a minute ago");
    assert_eq!(resume_point(ResumeKind::Video, &p(60_000, 6_000_000, false)), 0, "a minute exactly still starts over");
    assert_eq!(resume_point(ResumeKind::Video, &p(60_001, 6_000_000, false)), 60_001);
    assert_eq!(resume_point(ResumeKind::Video, &p(600_000, 6_000_000, false)), 600_000);
    assert_eq!(resume_point(ResumeKind::Video, &p(600_000, 6_000_000, true)), 0, "finished");
    assert_eq!(
        resume_point(ResumeKind::Video, &p(5_800_000, 6_000_000, false)),
        0,
        "past 92 percent counts as finished"
    );
    assert_eq!(resume_point(ResumeKind::Video, &p(0, 0, false)), 0);
    assert_eq!(resume_point(ResumeKind::Book, &p(5_000, 0, false)), 5_000, "books keep any position");
    assert_eq!(resume_point(ResumeKind::Disc, &p(5_000, 0, false)), 5_000);
    assert_eq!(resume_point(ResumeKind::Spoken, &p(5_000, 0, false)), 5_000);
    assert_eq!(resume_point(ResumeKind::Song, &p(500_000, 0, false)), 0, "songs start over");
    assert!(is_watched(&p(0, 0, true)) && is_watched(&p(93, 100, false)) && !is_watched(&p(92, 100, false)));
    // In the plan: the saved place when nothing says otherwise, the asked place when it does.
    let i = h264_mp4();
    let saved = Some(p(600_000, 6_000_000, false));
    let pl = plan(&i, &dev("web"), &PlanRequest { saved, ..req() });
    assert_eq!((pl.position_ms, pl.resume_ms), (600_000, 600_000));
    let pl = plan(&i, &dev("web"), &PlanRequest { saved, position_ms: Some(5_000), ..req() });
    assert_eq!((pl.position_ms, pl.resume_ms), (5_000, 600_000));
}

#[test]
fn parse_choice() {
    for (input, want) in [
        ("", ""),
        ("auto", ""),
        ("original", "original"),
        ("h720-b4000", "h720-b4000"),
        ("b4000,h720", "h720-b4000"),
        ("h720;b4000;vh264;a128;c2", "h720-b4000-vh264-a128-c2"),
        ("h99999-b5", ""),
        ("h720-vav1-a100-c3", "h720"),
        ("x720-h-b", ""),
    ] {
        assert_eq!(Choice::parse(input).short(), want, "{input}");
    }
    assert!(!Choice::parse("auto").set && Choice::parse("original").set);
}

#[test]
fn presets_for_a_picture() {
    let names = |w, h| presets_for(w, h).iter().map(|p| p.name).collect::<Vec<_>>();
    let all = ["4K", "1080p", "720p", "480p", "360p"];
    assert_eq!(names(3840, 2160), all);
    assert_eq!(names(1920, 1080), all[1..]);
    assert_eq!(names(1920, 800), all[1..]);
    assert_eq!(names(1920, 1072), all[1..]);
    assert_eq!(names(720, 576), all[3..]);
    assert_eq!(names(1080, 1920), all[1..]);
    assert_eq!(names(0, 0), all);
    assert_eq!(QUALITY_PRESETS.iter().map(|p| p.kbps).collect::<Vec<_>>(), [20000, 8000, 4000, 1500, 800]);
}

#[test]
fn presets_for_a_source() {
    let g = presets_for_source(1920, 1080, 6400);
    assert!(g[0].name == "720p" && g[0].kbps == 4000, "{g:?}");
    let g = presets_for_source(1920, 1080, 3000);
    assert!(g[0].name == "720p" && g[0].kbps == 3000, "{g:?}");
    let g = presets_for_source(1920, 1080, 30000);
    assert!(g[0].name == "1080p" && g[0].kbps == 8000, "{g:?}");
    assert_eq!(presets_for_source(0, 0, 0).len(), QUALITY_PRESETS.len());
}

#[test]
fn fit_height_for_wide_pictures() {
    for (max, w, h, want) in
        [(720, 1920, 1080, 720), (720, 1920, 800, 532), (720, 720, 576, 720), (720, 1080, 1920, 720), (0, 1920, 800, 0)]
    {
        assert_eq!(fit_height(max, w, h), want, "{max} {w}x{h}");
    }
    // In the plan: a wide film at "720p" comes out 1280 wide.
    let mut i = h264_mp4();
    vf(&mut i).height = 800;
    let p = plan(&i, &dev("web"), &PlanRequest { choice: Choice::parse("h720"), ..req() });
    let t = p.video.unwrap().target.unwrap();
    assert_eq!((t.width, t.height), (Some(1276), Some(532)));
}

#[test]
fn a_choice_never_goes_over_the_limits() {
    let c = Choice::parse("original")
        .within(&[Limits { max_kbps: 4000, max_height: 0 }, Limits { max_height: 720, max_kbps: 0 }]);
    assert_eq!((c.max_height, c.max_kbps), (720, 4000));
    let c = Choice::parse("h480-b1500").within(&[Limits { max_height: 720, max_kbps: 4000 }]);
    assert_eq!((c.max_height, c.max_kbps), (480, 1500));
}

#[test]
fn the_rate_is_a_cap_on_the_picture_with_the_sound_inside() {
    assert_eq!(split_total_kbps(8000, 0, 192), (7808, 192));
    assert_eq!(split_total_kbps(800, 0, 192), (672, 128));
    assert_eq!(split_total_kbps(8000, 320, 192), (7808, 320), "a rate the viewer chose stays");
    assert_eq!(split_total_kbps(800, 96, 192), (704, 96));
    assert_eq!(split_total_kbps(8000, 0, 384), (7808, 192), "surround sound is held to 192 under a cap");
    assert_eq!(split_total_kbps(200, 0, 192).0, 200);
    // In the plan.
    let p = plan(&h264_mp4(), &dev("web"), &PlanRequest { choice: Choice::parse("h1080-b8000"), ..req() });
    assert_eq!(p.max_total_kbps, Some(8000));
    assert_eq!(p.method, Method::Direct, "1080p at 8 Mbps is within 1080p and 8 Mbps");
    let p = plan(&h264_mp4(), &dev("web"), &PlanRequest { choice: Choice::parse("h360-b800"), ..req() });
    let v = p.video.unwrap().target.unwrap();
    assert_eq!(v.bitrate_kbps, Some(672));
    let mut dts = h264_mp4();
    audio0(&mut dts).codec = "dts".into();
    let p = plan(&dts, &dev("web"), &PlanRequest { choice: Choice::parse("h360-b800"), ..req() });
    assert_eq!(p.audio.unwrap().bitrate_kbps, Some(128));
    let p = plan(&h264_mp4(), &dev("web"), &PlanRequest { choice: Choice::parse("original"), ..req() });
    assert_eq!(p.max_total_kbps, None);
}

#[test]
fn a_choice_changes_the_decision() {
    let mut d = dev("web");
    d.video.push(VideoSupport { codec: "hevc".into(), ..VideoSupport::default() });
    d.containers[0].video_codecs.as_mut().unwrap().push("hevc".into());
    let mut src = h264_mp4();
    src.bitrate = Some(6_000_000);
    let go = |choice: &str, s: &MediaInfo| plan(s, &d, &PlanRequest { choice: Choice::parse(choice), ..req() });
    assert_eq!(go("h1080-b8000", &src).method, Method::Direct);
    assert_eq!(go("original", &src).method, Method::Direct);
    let p = go("h720-b4000", &src);
    assert!(
        p.method == Method::Transcode
            && p.has_reason(ReasonCode::VideoHeight)
            && p.has_reason(ReasonCode::VideoBitrate)
    );
    let p = go("b4000", &src);
    assert!(p.method == Method::Transcode && !p.has_reason(ReasonCode::VideoHeight));
    let mut hevc = src.clone();
    video(&mut hevc).codec = "hevc".into();
    assert_eq!(go("", &hevc).method, Method::Direct, "HEVC plays as it is where the device plays it");
    let p = go("vh264", &hevc);
    assert!(p.method == Method::Transcode && p.has_reason(ReasonCode::VideoCodec));
    assert_eq!(go("vh264", &src).method, Method::Direct);
    let mut sur = src.clone();
    channels(&mut sur, 6);
    let p = go("c2", &sur);
    assert!(p.method != Method::Direct && p.audio.unwrap().channels == 2);
}

#[test]
fn choose_the_stream_mode() {
    use StreamFrom as F;
    use StreamMode::{Robust as R, Standard as S};
    for (server, device, away, mode, from) in [
        (None, None, false, S, F::Default),
        (None, None, true, S, F::Default),
        (Some(S), None, true, S, F::Default),
        (Some(R), None, true, R, F::Server),
        (Some(R), None, false, S, F::Default),
        (Some(S), Some(R), false, R, F::Device),
        (Some(R), Some(S), true, S, F::Device),
        (Some(R), StreamMode::parse("fast"), true, R, F::Server),
    ] {
        assert_eq!(choose_stream_mode(server, device, away), (mode, from), "{server:?} {device:?} {away}");
    }
    assert!(valid_stream_mode("robust") && !valid_stream_mode(""));
}

#[test]
fn the_robust_ladder() {
    let r = |h, k| Rung { height: h, kbps: k };
    struct C(&'static str, u32, u32, u32, u32, Vec<Rung>, usize);
    let cases = vec![
        C(
            "fast connection: starts at the top",
            1080,
            0,
            0,
            20000,
            vec![r(1080, 5000), r(720, 2800), r(480, 1400), r(360, 800)],
            0,
        ),
        C(
            "3 Mb/s: 480p, one rung above to climb to",
            1080,
            0,
            0,
            3000,
            vec![r(720, 2800), r(480, 1400), r(360, 800), r(240, 400)],
            1,
        ),
        C(
            "not measured: starts in the middle",
            1080,
            0,
            0,
            0,
            vec![r(720, 2800), r(480, 1400), r(360, 800), r(240, 400)],
            1,
        ),
        C("a very slow connection starts at the bottom", 1080, 0, 0, 300, vec![r(360, 800), r(240, 400)], 1),
        C("never taller than the picture", 480, 0, 0, 20000, vec![r(480, 1400), r(360, 800), r(240, 400)], 0),
        C(
            "the server's height limit",
            2160,
            720,
            0,
            20000,
            vec![r(720, 2800), r(480, 1400), r(360, 800), r(240, 400)],
            0,
        ),
        C("the limit away from home", 1080, 0, 2000, 20000, vec![r(480, 1400), r(360, 800), r(240, 400)], 0),
        C("a tiny picture still gets one rung", 144, 0, 0, 20000, vec![r(144, 400)], 0),
        C("a limit below every rung", 1080, 0, 250, 20000, vec![r(240, 250)], 0),
    ];
    for C(name, src, max_h, cap, measured, want, start) in cases {
        let l = robust_ladder(src, max_h, cap, measured);
        assert_eq!((l.rungs.clone(), l.start), (want, start), "{name}");
        assert!(l.rungs.len() <= 4);
    }
}

#[test]
fn robust_only_when_the_file_fits() {
    assert!(fits_robust(2000, 5000));
    assert!(!fits_robust(3000, 5000));
    assert!(!fits_robust(1000, 0) && !fits_robust(0, 5000));
}

#[test]
fn robust_converts_what_standard_plays() {
    let web = dev("web");
    let src = h264_mp4();
    assert_eq!(plan(&src, &web, &req()).method, Method::Direct);
    let robust = PlanRequest { device_stream_mode: Some(StreamMode::Robust), ..req() };
    let p = plan(&src, &web, &robust);
    assert_eq!(p.method, Method::Transcode);
    assert!(p.has_reason(ReasonCode::RobustStream));
    assert_eq!(p.stream.mode, StreamMode::Robust);
    assert_eq!(p.stream.segment_sec, 2);
    assert!(p.stream.ladder.is_some());
    assert!(p.explanation.streaming.as_deref().unwrap().contains("Robust streaming, chosen on this device"));
    // A file that fits the measured connection goes as it is, with no ladder.
    let mut small = h264_mp4();
    small.bitrate = Some(2_000_000);
    let p = plan(&small, &web, &PlanRequest { measured_kbps: Some(9000), ..robust.clone() });
    assert_eq!(p.method, Method::Direct);
    assert!(p.stream.ladder.is_none());
    assert!(p.explanation.streaming.unwrap().contains("as it is"));
    // The server's choice applies away from home only.
    let server = PlanRequest { server_stream_mode: Some(StreamMode::Robust), ..req() };
    assert_eq!(plan(&src, &web, &server).stream.mode, StreamMode::Standard);
    let away = PlanRequest { remote: true, ..server };
    let p = plan(&src, &web, &away);
    assert_eq!((p.stream.mode, p.stream.from), (StreamMode::Robust, StreamFrom::Server));
}

#[test]
fn player_hints() {
    let (std, rob) = (hints(StreamMode::Standard), hints(StreamMode::Robust));
    assert!(
        rob.buffer_sec > std.buffer_sec && rob.retries > std.retries && rob.resume_on_drop && rob.step_down_on_stall
    );
    assert!(!std.resume_on_drop && !std.step_down_on_stall);
    assert_eq!(
        (std.buffer_sec, std.max_buffer_sec, std.retries, std.first_retry_ms, std.segment_timeout_ms),
        (30, 90, 6, 1000, 60_000)
    );
    assert_eq!(
        (rob.buffer_sec, rob.max_buffer_sec, rob.retries, rob.first_retry_ms, rob.max_retry_ms, rob.segment_timeout_ms),
        (60, 120, 8, 500, 8000, 30_000)
    );
    assert_eq!(plan(&h264_mp4(), &dev("web"), &req()).stream.hints, std);
    assert_eq!((STANDARD_SEGMENT_SEC, ROBUST_SEGMENT_SEC), (4, 2));
}

#[test]
fn streaming_in_words() {
    assert_eq!(explain_streaming(StreamMode::Standard, StreamFrom::Default, &[], 0), "");
    let s = explain_streaming(
        StreamMode::Robust,
        StreamFrom::Device,
        &[
            Rung { height: 480, kbps: 1400 },
            Rung { height: 720, kbps: 2800 },
            Rung { height: 360, kbps: 800 },
            Rung { height: 240, kbps: 400 },
        ],
        3000,
    );
    for want in ["this device", "3 Mb/s", "480p", "1.4 Mb/s", "240p"] {
        assert!(s.contains(want), "{s:?} should mention {want:?}");
    }
    assert!(explain_streaming(StreamMode::Robust, StreamFrom::Server, &[], 9000).contains("as it is"));
    assert!(explain_streaming(StreamMode::Robust, StreamFrom::Server, &[], 0).contains("nobody measured"));
}

#[test]
fn plain_language_explanations() {
    let web = dev("web");
    let e = plan(&h264_mp4(), &web, &req()).explanation;
    assert!(e.load == Load::None && e.summary.contains("as it is") && e.reasons.is_empty(), "{e:?}");
    let mut s = h264_mp4();
    container(&mut s, MKV);
    let e = plan(&s, &web, &req()).explanation;
    assert!(
        e.load == Load::Light
            && e.summary.contains("Rewrapping")
            && e.source.contains("Matroska")
            && e.reasons.len() == 1,
        "{e:?}"
    );
    audio0(&mut s).codec = "dts".into();
    let e = plan(&s, &web, &req()).explanation;
    assert!(
        e.summary.contains("only the sound") && e.sound.contains("AAC") && e.picture.contains("untouched"),
        "{e:?}"
    );
    video(&mut s).codec = "mpeg2video".into();
    let e = plan(&s, &web, &req()).explanation;
    assert!(e.load == Load::Heavy && e.picture.contains("Converted"), "{e:?}");
    assert!(e.source.contains("MPEG-2"));
    let mut with_sub = h264_mp4();
    add_sub(&mut with_sub, "subrip");
    let e = plan(&with_sub, &dev("web"), &first_sub()).explanation;
    assert!(e.subtitles.is_some());
    let a = explain_audio_file(false, "ape", "ape");
    assert!(a.load == Load::Light && a.source.contains("Monkey"), "{a:?}");
    assert_eq!(explain_audio_file(true, "mp3", "mp3").load, Load::None);
    assert!(explain_audio_file(false, "mid", "midi").sound.contains("FLAC"));
}

#[test]
fn every_reason_has_a_stable_code_and_words() {
    let mut seen = std::collections::HashSet::new();
    for code in ReasonCode::ALL.iter().copied() {
        assert!(seen.insert(code.as_str()), "{} twice", code.as_str());
        assert!(!reason_text(code).is_empty());
        assert_eq!(serde_json::to_value(code).unwrap(), code.as_str());
        assert_eq!(PlanReason::new(code).detail, reason_text(code));
    }
    // The codes the contract and the parity row name.
    for want in [
        "forced",
        "direct-play-off",
        "container",
        "video-codec",
        "video-tag",
        "video-height",
        "video-bitrate",
        "video-depth",
        "video-range",
        "interlaced",
        "audio-codec",
        "audio-channels",
        "audio-track",
        "subtitle",
        "no-video",
        "burn-subtitle",
        "hls-video-codec",
        "remux-unavailable",
        "split-file",
        "video-track",
        "flatten-3d",
        "remote-limit",
        "robust-stream",
    ] {
        assert!(seen.contains(want), "{want}");
    }
    let p = run(&dev("web"), Some(|i| container(i, MKV)), None);
    let j = serde_json::to_value(&p.reasons).unwrap();
    assert_eq!(j[0]["code"], "container");
    assert!(j[0]["detail"].as_str().unwrap().contains("can't open"));
}

#[test]
fn the_plan_is_json() {
    let p = plan(&h264_mp4(), &dev("web"), &req());
    let j = serde_json::to_value(&p).unwrap();
    assert_eq!(j["method"], "direct");
    assert_eq!(j["stream"]["mode"], "standard");
    assert_eq!(j["video"]["action"], "copy");
    let back: Plan = serde_json::from_value(j).unwrap();
    assert_eq!(back, p);
}

/// LIB2-003: the containers a browser and Android TV play as they are.
#[test]
fn a_container_on_the_device_list_plays_directly() {
    assert_eq!(run(&dev("web"), None, None).method, Method::Direct, "mp4");
    let webm: Src = |i| {
        container(i, "webm");
        video(i).codec = "vp9".into();
        video(i).codec_tag = String::new();
        audio0(i).codec = "opus".into();
    };
    assert_eq!(run(&dev("web"), Some(webm), None).method, Method::Direct, "webm");
    // A Matroska file isn't WebM, whatever it holds, nor is one nobody looked at (FFmpeg gives it both names).
    let unsettled: Src = |i| {
        container(i, MKV);
        video(i).codec = "vp9".into();
        video(i).codec_tag = String::new();
        audio0(i).codec = "opus".into();
    };
    assert_ne!(run(&dev("web"), Some(unsettled), None).method, Method::Direct, "matroska");
    let mkv: Src = |i| container(i, MKV);
    let ts: Src = |i| container(i, "mpegts");
    for src in [mkv, ts] {
        assert_eq!(run(&dev("androidtv"), Some(src), None).method, Method::Direct);
        assert_ne!(run(&dev("web"), Some(src), None).method, Method::Direct);
    }
}

/// LIB2-007: a rewrap copies the picture, and converts sound the device has too few channels for.
#[test]
fn a_remux_converts_only_sound_that_does_not_fit() {
    let mut stereo = dev("web");
    for a in &mut stereo.audio {
        a.max_channels = Some(2);
    }
    let surround: Src = |i| {
        container(i, MKV);
        channels(i, 6);
    };
    for (device, sound) in [(dev("web"), AudioAction::Copy), (stereo, AudioAction::Convert)] {
        let p = run(&device, Some(surround), None);
        assert_eq!(p.method, Method::Remux, "{:?}", p.reasons);
        assert_eq!(p.video.unwrap().action, VideoAction::Copy);
        assert_eq!(p.audio.unwrap().action, sound);
    }
}

/// LIB2-009 and LIB2-012: what the browser and Android TV presets hold.
#[test]
fn the_browser_and_android_presets_hold_what_they_should() {
    let web = dev("web");
    assert!(web.subtitles.iter().any(|s| s.format == "webvtt" && s.sidecar == Some(true)));
    let atv = dev("androidtv");
    let names: Vec<&str> = atv.containers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["mp4", "mov", "matroska", "webm", "mpegts"]);
    let video: Vec<(&str, Option<u8>, u32)> =
        atv.video.iter().map(|v| (v.codec.as_str(), v.max_bit_depth, v.modes[0].height)).collect();
    assert_eq!(video, [("h264", Some(8), 2160), ("hevc", Some(10), 2160), ("vp9", Some(10), 2160)]);
    for format in ["subrip", "ass", "ssa", "mov_text", "hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "webvtt"] {
        assert!(atv.subtitles.iter().any(|s| s.format == format && s.embedded == Some(true)), "{format}");
    }
    assert!(atv.subtitles.iter().any(|s| s.format == "webvtt" && s.sidecar == Some(true) && s.hls == Some(true)));
    assert!(atv.hls);
}

/// LIB2-018: the edges of what a choice may ask for.
#[test]
fn a_choice_is_held_to_its_limits() {
    for (input, want) in [
        ("h144-b200", "h144-b200"),
        ("h4320-b400000", "h4320-b400000"),
        ("h143-b199", ""),
        ("h4321-b400001", ""),
        ("a96", "a96"),
        ("a128", "a128"),
        ("a160", "a160"),
        ("a192", "a192"),
        ("a256", "a256"),
        ("a320", "a320"),
        ("a384", "a384"),
        ("a97", ""),
        ("c2", "c2"),
        ("c6", "c6"),
    ] {
        assert_eq!(Choice::parse(input).short(), want, "{input}");
    }
}

/// LIB2-019: the easy menu's sizes.
#[test]
fn the_easy_menu_has_these_sizes() {
    let menu: Vec<(&str, u32, u32)> = QUALITY_PRESETS.iter().map(|p| (p.name, p.height, p.kbps)).collect();
    let want =
        [("4K", 2160, 20000), ("1080p", 1080, 8000), ("720p", 720, 4000), ("480p", 480, 1500), ("360p", 360, 800)];
    assert_eq!(menu, want);
}

/// A song goes out as it is only to a device that says it plays such a file; a kind it doesn't name is converted.
#[test]
fn a_song_is_sent_as_it_is_only_to_a_device_that_plays_it() {
    let song = |file: &str, codec: &str| {
        let mut i = h264_mp4();
        i.streams.clear();
        container(&mut i, file);
        add_audio(&mut i, codec);
        i
    };
    let sent = |device: &PlaybackDevice, file: &str, codec: &str| {
        plan(&song(file, codec), device, &PlanRequest { song: true, ..req() })
    };
    let web = dev("web");
    for (file, codec) in [
        ("mp3", "mp3"),
        ("flac", "flac"),
        ("aac", "aac"),
        ("wav", "pcm_s16le"),
        ("ogg", "vorbis"),
        ("ogg", "opus"),
        ("mov,mp4,m4a,3gp,3g2,mj2", "aac"),
    ] {
        let p = sent(&web, file, codec);
        assert_eq!((p.method, p.reasons.len()), (Method::Direct, 0), "{codec} in {file}: {:?}", p.reasons);
    }
    for (file, codec) in [
        ("libopenmpt", "pcm_f32le"),
        ("libgme", "pcm_s16le"),
        ("asf", "wmav2"),
        ("ape", "ape"),
        ("wv", "wavpack"),
        ("dsf", "dsd_lsbf_planar"),
        ("tta", "tta"),
        ("ac3", "ac3"),
        ("mpc", "musepack7"),
        ("aiff", "pcm_s16be"),
        ("mp3", "mp2"),
        ("mov,mp4,m4a,3gp,3g2,mj2", "alac"),
    ] {
        let p = sent(&web, file, codec);
        assert_eq!(p.method, Method::Transcode, "{codec} in {file}");
        assert!(!p.has_reason(ReasonCode::NoVideo), "having no picture is no reason for a song");
        assert_eq!(p.audio.map(|a| a.codec), Some("aac".to_owned()));
    }
    // Knowing Opus isn't opening Ogg.
    let mut few = web.clone();
    few.audio.retain(|a| a.codec != "vorbis");
    assert_eq!(sent(&few, "ogg", "opus").method, Method::Transcode);
    // An app that names the codec gets the file, and `pcm` is all of them.
    let named = |c: &str| super::AudioSupport { codec: c.into(), ..Default::default() };
    let app = PlaybackDevice { audio: vec![named("ape"), named("pcm")], ..PlaybackDevice::default() };
    assert_eq!(sent(&app, "ape", "ape").method, Method::Direct);
    assert_eq!(sent(&app, "aiff", "pcm_s24be").method, Method::Direct);
}
