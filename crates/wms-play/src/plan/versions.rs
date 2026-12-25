// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which copy of a title suits a device: what it can play without converting the picture, what its screen shows and what
//! its connection carries.

use std::cmp::Reverse;

use wms_media::MediaInfo;

use super::decide::{Method, PlanRequest, VideoAction, plan};
use super::device::PlaybackDevice;
use super::quality::size_class;

/// The picture sizes people buy screens and movies in.
const SIZES: [u32; 5] = [480, 720, 1080, 1440, 2160];

/// What the device can take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reach {
    /// The screen's short side, or the most lines anyone asked for. 0 when unknown.
    pub lines: u32,
    /// The most the connection and the limits let through, in kbit/s. 0 is no limit.
    pub kbps: u32,
}

/// One copy, as this device would get it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// Its size class: 2160 for a 4K picture, 1080 for a 1080p one, however wide. 0 when unknown.
    pub lines: u32,
    /// The whole file's rate, in kbit/s. 0 when unknown.
    pub kbps: u32,
    /// How it would reach the device.
    pub method: Method,
    /// The picture would be converted.
    pub converts_picture: bool,
    /// An HDR picture would be converted to SDR.
    pub tone_maps: bool,
}

impl Candidate {
    /// What a file would be to this device.
    pub fn of(info: &MediaInfo, device: &PlaybackDevice, request: &PlanRequest) -> Candidate {
        let chosen = plan(info, device, request);
        let video = info.video().and_then(|s| s.video.as_ref());
        Candidate {
            lines: video.map_or(0, |v| size_class(v.width, v.height)),
            kbps: info.bitrate.map_or(0, |b| u32::try_from(b / 1000).unwrap_or(u32::MAX)),
            method: chosen.method,
            converts_picture: chosen.video.as_ref().is_some_and(|v| v.action == VideoAction::Convert),
            tone_maps: chosen.tone_map(),
        }
    }
}

/// The smallest usual size that fills a screen this tall, with a tenth to spare.
fn wanted(lines: u32) -> u32 {
    if lines == 0 {
        return u32::MAX;
    }
    SIZES.into_iter().find(|s| u64::from(*s) * 10 >= u64::from(lines) * 9).unwrap_or(u32::MAX)
}

/// The place of the copy that suits the device best; the first of equals, so the main one wins a draw.
///
/// A copy that needs no converting of its picture and fits the connection comes before any that doesn't. Among those,
/// the sharpest that is not bigger than the screen calls for, then the one needing the least work. Where every copy
/// needs converting, the cheapest one that still fills the screen.
pub fn best(copies: &[Candidate], reach: Reach) -> Option<usize> {
    let want = wanted(reach.lines);
    let score = |c: &Candidate| {
        let fits = !c.converts_picture && (reach.kbps == 0 || c.kbps <= reach.kbps);
        let work = match c.method {
            Method::Direct => 2,
            Method::Remux => 1,
            Method::Transcode => 0,
        };
        if fits {
            let not_over = c.lines <= want;
            let size = if not_over { i64::from(c.lines) } else { -i64::from(c.lines) };
            (true, not_over, size, work, i64::from(c.kbps))
        } else {
            let fills = c.lines >= want.min(1080);
            let size = if fills { -i64::from(c.lines) } else { i64::from(c.lines) };
            (false, fills, size, i32::from(!c.tone_maps), -i64::from(c.kbps))
        }
    };
    copies.iter().enumerate().max_by_key(|(at, c)| (score(c), Reverse(*at))).map(|(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(lines: u32, kbps: u32, method: Method) -> Candidate {
        Candidate { lines, kbps, method, converts_picture: method == Method::Transcode, tone_maps: false }
    }

    #[test]
    fn the_screen_and_the_connection_choose() {
        let both = [copy(1080, 8_000, Method::Direct), copy(2160, 60_000, Method::Direct)];
        let on = |lines, kbps| best(&both, Reach { lines, kbps });
        assert_eq!(on(2160, 0), Some(1), "a 4K screen");
        assert_eq!(on(0, 0), Some(1), "an unknown screen gets the best");
        assert_eq!(on(1080, 0), Some(0));
        assert_eq!(on(1170, 0), Some(0), "a phone");
        assert_eq!(on(800, 0), Some(0), "a small laptop still takes 1080p over 4K");
        assert_eq!(on(2160, 20_000), Some(0), "a slow connection");
        assert_eq!(on(2160, 2_000), Some(0), "too slow for either: the cheaper to convert");
    }

    #[test]
    fn what_plays_as_it_is_comes_first() {
        let reach = Reach { lines: 2160, kbps: 0 };
        let one = [copy(2160, 40_000, Method::Transcode), copy(1080, 8_000, Method::Direct)];
        assert_eq!(best(&one, reach), Some(1));
        let same = [copy(1080, 8_000, Method::Remux), copy(1080, 8_000, Method::Direct)];
        assert_eq!(best(&same, reach), Some(1));
        let twins = [copy(1080, 8_000, Method::Direct), copy(1080, 8_000, Method::Direct)];
        assert_eq!(best(&twins, reach), Some(0), "the main one wins a draw");
        let neither = [copy(2160, 40_000, Method::Transcode), copy(1080, 8_000, Method::Transcode)];
        assert_eq!(best(&neither, reach), Some(1));
        assert_eq!(best(&[], reach), None);
    }
}
