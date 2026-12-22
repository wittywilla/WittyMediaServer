// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The parts of an H.264 sequence parameter set a header reader needs: profile, level, chroma, bit depth, whether
//! the picture is progressive, the sample aspect ratio and the colour description. Anything it can't read (scaling
//! lists) is `None`.

/// What the set says.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sps {
    pub profile_idc: u8,
    pub constraints: u8,
    pub level_idc: u8,
    pub chroma_format_idc: u32,
    pub bit_depth: u8,
    pub frame_mbs_only: bool,
    /// Lines of the coded picture, before cropping.
    pub height: u32,
    pub sar: Option<(u32, u32)>,
    pub primaries: Option<u8>,
    pub transfer: Option<u8>,
    pub full_range: bool,
}

struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn u1(&mut self) -> Option<u32> {
        let byte = *self.b.get(self.pos / 8)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(bit as u32)
    }

    fn u(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.u1()?;
        }
        Some(v)
    }

    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.u1()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(((1u64 << zeros) - 1 + self.u(zeros)? as u64) as u32)
    }

    fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 1 { k.div_ceil(2) as i32 } else { -((k / 2) as i32) })
    }
}

/// Parses a NAL unit holding a sequence parameter set (with its one-byte NAL header).
pub(crate) fn parse_sps(nal: &[u8]) -> Option<Sps> {
    if nal.first()? & 0x1F != 7 {
        return None;
    }
    // Take the emulation prevention bytes out.
    let mut rbsp = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in &nal[1..] {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        rbsp.push(b);
    }
    let mut r = Bits { b: &rbsp, pos: 0 };
    let profile_idc = r.u(8)? as u8;
    let constraints = r.u(8)? as u8;
    let level_idc = r.u(8)? as u8;
    r.ue()?; // sps id
    let (mut chroma, mut depth) = (1, 8);
    if matches!(profile_idc, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        chroma = r.ue()?;
        if chroma == 3 {
            r.u1()?;
        }
        depth = 8 + r.ue()?;
        let chroma_depth = 8 + r.ue()?;
        if depth != chroma_depth || depth > 14 {
            return None;
        }
        r.u1()?; // lossless transform bypass
        if r.u1()? == 1 {
            return None; // scaling lists: not read
        }
    }
    r.ue()?; // log2_max_frame_num
    match r.ue()? {
        0 => {
            r.ue()?;
        }
        1 => {
            r.u1()?;
            r.se()?;
            r.se()?;
            let n = r.ue()?;
            if n > 255 {
                return None;
            }
            for _ in 0..n {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?; // max_num_ref_frames
    r.u1()?; // gaps
    r.ue()?; // width in macroblocks
    let map_units = r.ue()?.min(1 << 16) + 1;
    let frame_mbs_only = r.u1()? == 1;
    let height = map_units * 16 * if frame_mbs_only { 1 } else { 2 };
    if !frame_mbs_only {
        r.u1()?; // mb adaptive
    }
    r.u1()?; // direct 8x8
    if r.u1()? == 1 {
        for _ in 0..4 {
            r.ue()?;
        }
    }
    let mut sps = Sps {
        profile_idc,
        constraints,
        level_idc,
        chroma_format_idc: chroma,
        bit_depth: depth as u8,
        frame_mbs_only,
        height,
        sar: None,
        primaries: None,
        transfer: None,
        full_range: false,
    };
    if r.u1()? == 1 {
        // VUI
        if r.u1()? == 1 {
            let idc = r.u(8)?;
            sps.sar = match idc {
                0 => None,
                255 => {
                    let (w, h) = (r.u(16)?, r.u(16)?);
                    (w > 0 && h > 0).then_some((w, h))
                }
                1..=16 => Some(
                    [
                        (1, 1),
                        (12, 11),
                        (10, 11),
                        (16, 11),
                        (40, 33),
                        (24, 11),
                        (20, 11),
                        (32, 11),
                        (80, 33),
                        (18, 11),
                        (15, 11),
                        (64, 33),
                        (160, 99),
                        (4, 3),
                        (3, 2),
                        (2, 1),
                    ][idc as usize - 1],
                ),
                _ => None,
            };
        }
        if r.u1()? == 1 {
            r.u1()?; // overscan appropriate
        }
        if r.u1()? == 1 {
            r.u(3)?; // video format
            sps.full_range = r.u1()? == 1;
            if r.u1()? == 1 {
                sps.primaries = Some(r.u(8)? as u8);
                sps.transfer = Some(r.u(8)? as u8);
                r.u(8)?; // matrix
            }
        }
    }
    Some(sps)
}

/// What a live H.264 picture is, as far as deciding whether it can go to a player unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H264Picture {
    /// Every picture is a whole frame.
    pub progressive: bool,
    /// Eight bits a sample, 4:2:0: what every player decodes.
    pub plain: bool,
    /// Lines of the coded picture (1088 for a picture of 1080).
    pub height: u32,
    /// The level, times ten.
    pub level: u8,
}

/// Finds the sequence parameter set in the start of an H.264 stream with start codes (as a transport stream carries
/// it) and says what the picture is. None when there is none that can be read.
pub fn h264_picture(es: &[u8]) -> Option<H264Picture> {
    let mut at = 0;
    while let Some(i) = es.get(at..)?.windows(4).position(|w| w[..3] == [0, 0, 1] && w[3] & 0x1F == 7) {
        let nal = &es[at + i + 3..];
        let end = nal.windows(3).position(|w| w == [0, 0, 1] || w == [0, 0, 0]).unwrap_or(nal.len());
        if let Some(s) = parse_sps(&nal[..end]) {
            return Some(H264Picture {
                progressive: s.frame_mbs_only,
                plain: s.bit_depth == 8 && s.chroma_format_idc == 1,
                height: s.height,
                level: s.level_idc,
            });
        }
        at += i + 4;
    }
    None
}

impl Sps {
    /// FFmpeg's name for the profile.
    pub fn profile_name(&self) -> Option<&'static str> {
        let c = |bit: u8| self.constraints & (0x80 >> bit) != 0;
        Some(match self.profile_idc {
            66 if c(1) => "Constrained Baseline",
            66 => "Baseline",
            77 => "Main",
            88 => "Extended",
            100 if c(4) && c(5) => "Constrained High",
            100 => "High",
            110 if c(3) => "High 10 Intra",
            110 => "High 10",
            122 if c(3) => "High 4:2:2 Intra",
            122 => "High 4:2:2",
            244 if c(3) => "High 4:4:4 Intra",
            244 => "High 4:4:4 Predictive",
            _ => return None,
        })
    }
}

/// The sequence parameter sets in an `avcC` record.
pub(crate) fn avcc_sps(avcc: &[u8]) -> Option<&[u8]> {
    if avcc.len() < 8 || avcc[0] != 1 {
        return None;
    }
    let count = avcc[5] & 0x1F;
    if count == 0 {
        return None;
    }
    let len = u16::from_be_bytes([avcc[6], avcc[7]]) as usize;
    avcc.get(8..8 + len)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_baseline_set_is_read() {
        // 640x480 Baseline level 3.0 from a typical encoder: no VUI.
        let nal = [0x67, 0x42, 0xC0, 0x1E, 0xDA, 0x02, 0x80, 0xF6, 0x80];
        let s = parse_sps(&nal).unwrap();
        assert_eq!((s.profile_idc, s.level_idc, s.bit_depth, s.chroma_format_idc), (66, 30, 8, 1));
        assert!(s.frame_mbs_only);
        assert_eq!(s.profile_name(), Some("Constrained Baseline"));
    }

    #[test]
    fn a_live_picture_is_told_from_its_start() {
        let mut es = vec![0, 0, 0, 1, 0x09, 0xF0, 0, 0, 0, 1];
        es.extend([0x67, 0x42, 0xC0, 0x1E, 0xDA, 0x02, 0x80, 0xF6, 0x80]);
        es.extend([0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80]);
        let p = h264_picture(&es).unwrap();
        assert_eq!(p, H264Picture { progressive: true, plain: true, height: 480, level: 30 });
        assert!(h264_picture(&es[..9]).is_none() && h264_picture(&[]).is_none());
    }

    #[test]
    fn truncated_data_is_none() {
        assert!(parse_sps(&[0x67, 0x64]).is_none());
        assert!(parse_sps(&[0x68, 0xCE, 0x3C, 0x80]).is_none());
        assert!(parse_sps(&[]).is_none());
    }
}
