// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playlists (LIB2-036 to 039): the VOD playlist written ahead from the duration, the growing one rewritten from
//! FFmpeg's own, the master and ladder playlists, and the subtitle rendition's. Pure text.

use std::fmt::Write;

use super::command::GROWING_TARGET;
use super::spec::Variant;

/// The number of segments for a duration (at least 1).
pub fn segment_count(duration: f64, seg_sec: f64) -> u32 {
    let mut n = (duration / seg_sec) as u32;
    if f64::from(n) * seg_sec < duration - 0.05 {
        n += 1;
    }
    n.max(1)
}

fn target(sec: f64) -> u32 {
    (sec + 0.999) as u32
}

/// The VOD playlist (LIB2-036): every segment listed, the last one as long as what is left. `seg_url(n)` names segment
/// `n`, `init_url` the fMP4 init segment.
pub fn vod_playlist(duration: f64, seg_sec: f64, init_url: &str, seg_url: impl Fn(u32) -> String) -> String {
    let n = segment_count(duration, seg_sec);
    let mut b = String::new();
    let _ = write!(
        b,
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"{init_url}\"\n",
        target(seg_sec)
    );
    for i in 0..n {
        let mut d = seg_sec;
        if i == n - 1 {
            d = duration - f64::from(i) * seg_sec;
            if d <= 0.0 {
                d = seg_sec;
            }
        }
        let _ = write!(b, "#EXTINF:{d:.3},\n{}\n", seg_url(i));
    }
    b.push_str("#EXT-X-ENDLIST\n");
    b
}

/// Renames the segments in FFmpeg's growing playlist (LIB2-037) and makes players start at its beginning (a playlist that
/// is still growing otherwise starts near its end, as if it were live). `seg_url(None)` names the init segment,
/// `seg_url(Some(n))` segment `n`. FFmpeg raises the target duration when a long gap between keyframes comes along, which
/// players may refuse in a playlist they already know, so it starts at 10 s at least.
pub fn rewrite_growing(text: &str, seg_url: impl Fn(Option<u32>) -> String) -> String {
    let mut out = String::new();
    for line in text.replace("\r\n", "\n").split('\n') {
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXT-X-MAP:") {
            let _ = writeln!(out, "#EXT-X-MAP:URI=\"{}\"", seg_url(None));
        } else if let Some(n) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            let _ = writeln!(out, "#EXT-X-TARGETDURATION:{}", n.trim().parse::<u32>().unwrap_or(0).max(GROWING_TARGET));
        } else if line.starts_with("#EXT-X-VERSION:") {
            let _ = write!(out, "{line}\n#EXT-X-START:TIME-OFFSET=0,PRECISE=YES\n");
        } else if line.starts_with('#') {
            let _ = writeln!(out, "{line}");
        } else {
            let name = line.strip_prefix("seg").unwrap_or(line);
            let name = name.strip_suffix(".m4s").unwrap_or(name);
            if let Ok(n) = name.parse::<u32>() {
                let _ = writeln!(out, "{}", seg_url(Some(n)));
            }
        }
    }
    out
}

/// One rung of a ladder: its media playlist and what it holds.
#[derive(Debug, Clone)]
pub struct LadderEntry {
    /// The media playlist's address.
    pub media: String,
    /// What the rung holds.
    pub variant: Variant,
}

/// The master playlist of one stream (LIB2-038): its subtitle renditions in group `subs`, then the stream with BANDWIDTH
/// (8000 kbit/s assumed when unknown), CODECS, RESOLUTION and VIDEO-RANGE. `subs(i)` names the playlist of rendition `i`.
pub fn master_playlist(variant: Option<&Variant>, media: &str, subs: impl Fn(usize) -> String) -> String {
    let v = variant.cloned().unwrap_or_default();
    ladder_playlist(variant, &[LadderEntry { media: media.to_string(), variant: v }], subs)
}

/// A master playlist offering several rungs of the same stream (LIB2-039), with this stream's subtitle renditions shared
/// by all of them. The first rung is where players start (the HLS specification has them start with the first one listed),
/// so the server, which knows what the connection was measured to carry, chooses it.
pub fn ladder_playlist(stream: Option<&Variant>, rungs: &[LadderEntry], subs: impl Fn(usize) -> String) -> String {
    let empty = Variant::default();
    let v = stream.unwrap_or(&empty);
    let mut b = String::from("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    let yn = |on: bool| if on { "YES" } else { "NO" };
    let mut seen: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    for (i, r) in v.subtitles.iter().enumerate() {
        let mut name = r.name.replace('"', "'").replace(['\n', '\r'], " ");
        // Names must differ within the group.
        let c = seen.entry(name.clone()).or_insert(0);
        *c += 1;
        if *c > 1 {
            name = format!("{name} ({c})");
        }
        let _ = write!(
            b,
            "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"{name}\",DEFAULT={},AUTOSELECT={},FORCED={}",
            yn(r.default),
            yn(r.default || r.forced),
            yn(r.forced)
        );
        if !r.language.is_empty() {
            let _ = write!(b, ",LANGUAGE=\"{}\"", r.language);
        }
        let _ = writeln!(b, ",URI=\"{}\"", subs(i));
    }
    for e in rungs {
        let rv = &e.variant;
        let kbps = if rv.bandwidth_kbps == 0 { 8000 } else { rv.bandwidth_kbps };
        let _ = write!(b, "#EXT-X-STREAM-INF:BANDWIDTH={},AVERAGE-BANDWIDTH={}", kbps * 1000, kbps * 1000);
        if !rv.codecs.is_empty() {
            let _ = write!(b, ",CODECS=\"{}\"", rv.codecs);
        }
        if rv.width > 0 && rv.height > 0 {
            let _ = write!(b, ",RESOLUTION={}x{}", rv.width, rv.height);
        }
        if !rv.range.is_empty() {
            let _ = write!(b, ",VIDEO-RANGE={}", rv.range);
        }
        if !v.subtitles.is_empty() {
            b.push_str(",SUBTITLES=\"subs\"");
        }
        let _ = write!(b, "\n{}\n", e.media);
    }
    b
}

/// The media playlist of one subtitle rendition: the whole track as a single WebVTT file, which is allowed for video on
/// demand. It covers the stream (`duration` less where it starts).
pub fn subtitle_playlist(duration: f64, start_sec: f64, vtt: &str) -> String {
    let d = (duration - start_sec).max(1.0);
    format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:{d:.3},\n{vtt}\n#EXT-X-ENDLIST\n",
        target(d)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hls::spec::Rendition;

    #[test]
    fn counts_segments() {
        assert_eq!(segment_count(10.0, 4.0), 3);
        assert_eq!(segment_count(8.0, 4.0), 2);
        assert_eq!(segment_count(8.03, 4.0), 2, "a sliver under 50 ms isn't a segment");
        assert_eq!(segment_count(0.0, 4.0), 1);
        assert_eq!(segment_count(3600.0, 2.0), 1800);
    }

    #[test]
    fn vod_lists_every_segment() {
        let p = vod_playlist(10.0, 4.0, "init.mp4?st=x", |n| format!("seg/{n}.m4s"));
        for want in [
            "#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:4\n",
            "#EXT-X-PLAYLIST-TYPE:VOD\n",
            "#EXT-X-MAP:URI=\"init.mp4?st=x\"\n",
            "#EXTINF:4.000,\nseg/0.m4s\n#EXTINF:4.000,\nseg/1.m4s\n#EXTINF:2.000,\nseg/2.m4s\n",
            "#EXT-X-ENDLIST\n",
        ] {
            assert!(p.contains(want), "no {want:?} in:\n{p}");
        }
        assert_eq!(p.matches("#EXTINF").count(), 3);
    }

    /// Port of TestRewriteGrowing.
    #[test]
    fn growing_playlist_is_rewritten() {
        let input = "#EXTM3U\r\n#EXT-X-VERSION:7\r\n#EXT-X-TARGETDURATION:4\r\n#EXT-X-PLAYLIST-TYPE:EVENT\r\n#EXT-X-MAP:URI=\"init.mp4\"\r\n#EXTINF:4.000,\r\nseg00000.m4s\r\n#EXTINF:3.500,\r\nseg00012.m4s\r\n";
        let got = rewrite_growing(input, |n| match n {
            None => "seg/init.mp4?st=x".to_string(),
            Some(n) => format!("seg/{}.m4s?st=x", char::from(b'a' + n as u8)),
        });
        for want in [
            "#EXT-X-VERSION:7\n#EXT-X-START:TIME-OFFSET=0,PRECISE=YES\n",
            "#EXT-X-TARGETDURATION:10\n",
            "#EXT-X-MAP:URI=\"seg/init.mp4?st=x\"",
            "seg/a.m4s?st=x\n",
            "seg/m.m4s?st=x\n",
        ] {
            assert!(got.contains(want), "no {want:?} in:\n{got}");
        }
        assert!(!got.contains("seg00000") && !got.contains('\r'), "{got}");
        assert!(
            rewrite_growing("#EXT-X-TARGETDURATION:17\n", |_| String::new()).contains(":17\n"),
            "a longer target duration has to stay"
        );
    }

    fn subs() -> Variant {
        Variant {
            bandwidth_kbps: 5000,
            codecs: "hvc1.2.4.L150.B0,mp4a.40.2".into(),
            width: 3840,
            height: 2160,
            range: "PQ".into(),
            subtitles: vec![
                Rendition {
                    stream: 2,
                    name: "The \"big\" one".into(),
                    language: "en".into(),
                    default: true,
                    ..Rendition::default()
                },
                Rendition {
                    stream: 3,
                    name: "The 'big' one".into(),
                    language: "en".into(),
                    forced: true,
                    ..Rendition::default()
                },
                Rendition { stream: 4, name: "Unknown".into(), ..Rendition::default() },
            ],
        }
    }

    /// Port of TestMasterPlaylist.
    #[test]
    fn master_playlist_describes_the_stream() {
        let v = subs();
        let got = master_playlist(Some(&v), "playlist.m3u8?st=x", |i| format!("subs/{i}.m3u8?st=x"));
        for want in [
            "#EXT-X-VERSION:7\n",
            "NAME=\"The 'big' one\",DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,LANGUAGE=\"en\",URI=\"subs/0.m3u8?st=x\"",
            "NAME=\"The 'big' one (2)\",DEFAULT=NO,AUTOSELECT=YES,FORCED=YES,LANGUAGE=\"en\",URI=\"subs/1.m3u8?st=x\"",
            "NAME=\"Unknown\",DEFAULT=NO,AUTOSELECT=NO,FORCED=NO,URI=\"subs/2.m3u8?st=x\"",
            "BANDWIDTH=5000000,AVERAGE-BANDWIDTH=5000000,CODECS=\"hvc1.2.4.L150.B0,mp4a.40.2\",RESOLUTION=3840x2160,VIDEO-RANGE=PQ,SUBTITLES=\"subs\"",
            "\nplaylist.m3u8?st=x\n",
        ] {
            assert!(got.contains(want), "no {want:?} in:\n{got}");
        }
        // Without subtitles there is no group to point at, and an unknown rate is assumed to be 8000 kbit/s.
        let plain = master_playlist(None, "p", |_| String::new());
        assert!(!plain.contains("SUBTITLES") && plain.contains("BANDWIDTH=8000000,"), "{plain}");
    }

    /// Port of TestLadderPlaylistStartsWithTheFirstRung.
    #[test]
    fn ladder_starts_with_the_first_rung_and_shares_subtitles() {
        let stream = Variant {
            subtitles: vec![Rendition { name: "English".into(), language: "en".into(), ..Rendition::default() }],
            ..Variant::default()
        };
        let rung = |kbps, w, h, media: &str| LadderEntry {
            media: media.into(),
            variant: Variant {
                bandwidth_kbps: kbps,
                codecs: "avc1.640028,mp4a.40.2".into(),
                width: w,
                height: h,
                range: "SDR".into(),
                subtitles: vec![],
            },
        };
        let got = ladder_playlist(
            Some(&stream),
            &[
                rung(1400, 854, 480, "../v-a-q480/playlist.m3u8?st=x"),
                rung(2800, 1280, 720, "../v-a-q720/playlist.m3u8?st=x"),
            ],
            |_| "subs/0.m3u8?st=x".into(),
        );
        let (a, b) = (got.find("q480"), got.find("q720"));
        assert!(a.is_some() && a < b, "the start rung comes first:\n{got}");
        for want in [
            "BANDWIDTH=1400000,AVERAGE-BANDWIDTH=1400000,CODECS=\"avc1.640028,mp4a.40.2\",RESOLUTION=854x480,VIDEO-RANGE=SDR,SUBTITLES=\"subs\"",
            "BANDWIDTH=2800000,AVERAGE-BANDWIDTH=2800000,CODECS=\"avc1.640028,mp4a.40.2\",RESOLUTION=1280x720,VIDEO-RANGE=SDR,SUBTITLES=\"subs\"",
            "URI=\"subs/0.m3u8?st=x\"",
        ] {
            assert!(got.contains(want), "no {want:?} in:\n{got}");
        }
        assert_eq!(got.matches("#EXT-X-MEDIA:").count(), 1, "the rungs share one subtitle group");
    }

    /// Port of TestSubtitlePlaylistCoversTheStream.
    #[test]
    fn subtitle_playlist_covers_the_stream() {
        let got = subtitle_playlist(100.5, 40.0, "0.vtt");
        for want in
            ["#EXT-X-TARGETDURATION:61\n", "#EXTINF:60.500,\n0.vtt\n", "#EXT-X-PLAYLIST-TYPE:VOD\n", "#EXT-X-ENDLIST\n"]
        {
            assert!(got.contains(want), "no {want:?} in:\n{got}");
        }
    }
}
