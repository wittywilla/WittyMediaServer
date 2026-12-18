// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg filter chains: tone mapping (LIB2-060 to 062), burned-in subtitles (LIB2-043) and holes in the input's clock
//! (LIB2-044). Pure text in, text out.

use std::fmt::Write;
use std::path::Path;

use super::spec::{HdrRange, Hole};

fn trc(range: HdrRange) -> &'static str {
    match range {
        HdrRange::Pq => "smpte2084",
        HdrRange::Hlg => "arib-std-b67",
    }
}

/// The processor's tone map chain at the picture's own size.
pub fn tone_map_chain(range: HdrRange) -> String {
    tone_map_to(range, 0)
}

/// The processor's tone map chain (LIB2-061): the frames are told what they are, linear light at 100 nits, a Hable
/// curve with no desaturation, back to BT.709 and `yuv420p`, and told again what they are. With `max_height` set the
/// picture is brought down to at most that many lines on the way into linear light, so the rest works on the smaller
/// picture (LIB2-060): mapping works in floating point on every pixel, and a 4K film shown at 1080p was mapped at its
/// full size and then shrunk, which took half as long again.
pub fn tone_map_to(range: HdrRange, max_height: u32) -> String {
    let size = if max_height > 0 { format!("w=-2:h='min(ih,{max_height})':") } else { String::new() };
    format!(
        "setparams=color_primaries=bt2020:color_trc={}:colorspace=bt2020nc,\
         zscale={size}t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p,\
         setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709",
        trc(range)
    )
}

/// The global options that give the filters a Vulkan device, for [`placebo_chain`].
pub const VULKAN_DEVICE: [&str; 4] = ["-init_hw_device", "vulkan=vk", "-filter_hw_device", "vk"];

/// Tone mapping on the graphics chip with libplacebo (LIB2-062): needs a real Vulkan device (see
/// [`software_vulkan_device`]) and the options in [`VULKAN_DEVICE`]. It takes frames in the computer's memory and gives
/// them back as `yuv420p`, bringing the picture to at most `max_height` lines on the way (0 for a picture already
/// brought to size). The picture comes off the chip as RGBA in one plane and is made YUV by the processor: brought off
/// as NV12, Intel's Vulkan driver copied the brightness plane alone and every picture came out green.
pub fn placebo_chain(range: HdrRange, max_height: u32) -> String {
    let size = if max_height > 0 {
        format!("w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,{max_height})/2)*2':")
    } else {
        String::new()
    };
    format!(
        "setparams=color_primaries=bt2020:color_trc={}:colorspace=bt2020nc,\
         libplacebo={size}tonemapping=hable:colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv:format=rgba,\
         hwdownload,format=rgba,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
         setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv",
        trc(range)
    )
}

/// Names the Vulkan device FFmpeg chose when it is a software one (Mesa's llvmpipe or lavapipe, SwiftShader), from its
/// verbose output ("Device 0 selected: llvmpipe (LLVM 19.1.7, 256 bits) (software) (0x0)"). Empty for a real graphics
/// chip, or no Vulkan at all. Such a device would do the work on the processor after all, so it is refused.
pub fn software_vulkan_device(log: &str) -> String {
    for line in log.lines() {
        let Some(i) = line.find("selected:") else { continue };
        let dev = line[i + "selected:".len()..].trim();
        let low = dev.to_lowercase();
        if ["(software)", "llvmpipe", "lavapipe", "swiftshader"].iter().any(|w| low.contains(w)) {
            return dev.split(" (").next().unwrap_or(dev).to_string();
        }
        return String::new();
    }
    String::new()
}

/// Writes a path for a quoted value in a filter graph, which is read twice: by the graph, where only a quote means
/// anything inside quotes, then by the option. The option's name is written out by the caller, or a name holding `=`
/// would be read as an option of its own.
pub fn escape_filter_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    // Windows paths use backslashes between folders; elsewhere a backslash is part of a name.
    #[cfg(windows)]
    let s = s.replace('\\', "/");
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("'\\\\\\''"),
            _ => out.push(c),
        }
    }
    out
}

fn after_seek(start: f64, f: String) -> String {
    if start > 0.0 { format!("setpts=PTS+{start:.3}/TB,{f},setpts=PTS-STARTPTS") } else { f }
}

/// Draws text subtitles from the file itself. The filter counts from the start of the file while the picture, after a
/// seek, counts from where it started, so the clock is put right around it.
pub fn text_subtitle_filter(path: &Path, stream: u32, start: f64) -> String {
    after_seek(start, format!("subtitles=filename='{}':si={stream}", escape_filter_path(path)))
}

/// Draws a subtitle file beside the video.
pub fn text_subtitle_file_filter(path: &Path, start: f64) -> String {
    after_seek(start, format!("subtitles='{}'", escape_filter_path(path)))
}

/// How early a run that started before its first frame stops throwing frames away, seconds. Holes are as long as the
/// times a disc's tables give, which are rounded, so the frames behind them can lie this little ahead of their time.
/// Less than any frame, or it would let in the one before.
pub const HOLE_SLACK: f64 = 0.008;

/// How far ahead of the stream's time the input's clock is at a point where FFmpeg starts to read. At the very start
/// it reads from the start, so a hole there is still ahead.
pub fn holes_passed(holes: &[Hole], read: f64) -> f64 {
    holes.iter().filter(|h| read > 0.0 && h.at <= read).map(|h| h.length).sum()
}

/// Takes the holes still ahead out of a run of FFmpeg that started reading at `read`, with its clock counting from
/// there: which frames to keep, and their times once the holes are closed. None when there is nothing to do.
pub fn hole_exprs(holes: &[Hole], read: f64) -> Option<(String, String)> {
    let mut inside = Vec::new();
    let mut after = Vec::new();
    let mut passed = 0.0;
    for h in holes {
        if read > 0.0 && h.at <= read {
            continue;
        }
        let from = h.at - read + passed;
        passed += h.length;
        inside.push(format!("between(t,{:.6},{:.6})", from, from + h.length));
        after.push(format!("gte(T,{:.6})*{:.6}", from + h.length, h.length));
    }
    if inside.is_empty() {
        return None;
    }
    let mut keep = String::from("not(");
    keep.push_str(&inside.join("+"));
    keep.push(')');
    let mut shift = String::from("PTS-(");
    shift.push_str(&after.join("+"));
    let _ = write!(shift, ")/TB");
    Some((keep, shift))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Port of TestTextSubtitleFilter: every awkward name stays a name.
    #[test]
    fn text_subtitle_filter_escapes_names() {
        let cases = [
            ("/media/film.mkv", "subtitles=filename='/media/film.mkv':si=2"),
            ("C:/Media/My Film.mkv", "subtitles=filename='C\\:/Media/My Film.mkv':si=2"),
            ("/media/Don't [Look] Up.mkv", "subtitles=filename='/media/Don'\\\\\\''t [Look] Up.mkv':si=2"),
        ];
        for (name, want) in cases {
            assert_eq!(text_subtitle_filter(Path::new(name), 2, 0.0), want);
        }
        let got = text_subtitle_filter(Path::new("/a.mkv"), 0, 90.5);
        assert!(got.starts_with("setpts=PTS+90.500/TB,subtitles=") && got.ends_with(",setpts=PTS-STARTPTS"), "{got}");
        assert_eq!(text_subtitle_file_filter(Path::new("/a b.srt"), 0.0), "subtitles='/a b.srt'");
    }

    #[test]
    fn hole_exprs_close_the_gaps() {
        let holes = [Hole { at: 0.0, length: 0.5 }, Hole { at: 10.0, length: 4.0 }, Hole { at: 20.0, length: 4.0 }];
        let (keep, shift) = hole_exprs(&holes, 0.0).unwrap();
        assert_eq!(
            keep,
            "not(between(t,0.000000,0.500000)+between(t,10.500000,14.500000)+between(t,24.500000,28.500000))"
        );
        assert_eq!(shift, "PTS-(gte(T,0.500000)*0.500000+gte(T,14.500000)*4.000000+gte(T,28.500000)*4.000000)/TB");
        assert_eq!(holes_passed(&holes, 0.0), 0.0);
        let (keep, shift) = hole_exprs(&holes, 12.0).unwrap();
        assert_eq!(keep, "not(between(t,8.000000,12.000000))");
        assert_eq!(shift, "PTS-(gte(T,12.000000)*4.000000)/TB");
        assert_eq!(holes_passed(&holes, 12.0), 4.5);
        assert!(hole_exprs(&holes, 21.0).is_none());
        assert!(hole_exprs(&[], 0.0).is_none());
    }

    #[test]
    fn software_chain_is_the_documented_one() {
        let c = tone_map_chain(HdrRange::Pq);
        assert!(c.starts_with(
            "setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc,zscale=t=linear:npl=100,"
        ));
        assert!(c.contains(
            "format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p,"
        ));
        assert!(c.ends_with("setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709"));
        assert!(tone_map_chain(HdrRange::Hlg).contains("arib-std-b67"));
        assert!(tone_map_to(HdrRange::Pq, 1080).contains("zscale=w=-2:h='min(ih,1080)':t=linear:npl=100"));
    }

    #[test]
    fn placebo_chain_comes_off_the_chip_in_one_plane() {
        let c = placebo_chain(HdrRange::Pq, 0);
        assert!(
            c.contains("libplacebo=tonemapping=hable:") && c.contains("format=rgba,hwdownload,format=rgba,"),
            "{c}"
        );
        assert!(
            placebo_chain(HdrRange::Hlg, 1080)
                .contains("libplacebo=w='trunc(iw*sar*oh/ih/2)*2':h='trunc(min(ih,1080)/2)*2':tonemapping=hable")
        );
    }

    /// Port of TestSoftwareVulkanIsNoGraphicsChip.
    #[test]
    fn software_vulkan_is_no_graphics_chip() {
        let cases = [
            (
                "[AVHWDeviceContext @ 0x1] GPU listing:\n[AVHWDeviceContext @ 0x1]     0: llvmpipe (LLVM 19.1.7, 256 bits) (software) (0x0)\n[AVHWDeviceContext @ 0x1] Device 0 selected: llvmpipe (LLVM 19.1.7, 256 bits) (software) (0x0)\n",
                "llvmpipe",
            ),
            (
                "[AVHWDeviceContext @ 0x1] Device 0 selected: SwiftShader Device (Subzero) (cpu) (0x0)\n",
                "SwiftShader Device",
            ),
            ("[AVHWDeviceContext @ 0x1] Device 0 selected: Intel(R) Graphics (ADL-N) (integrated) (0x46d1)\n", ""),
            ("[AVHWDeviceContext @ 0x1] Device 0 selected: NVIDIA GeForce RTX 3070 (discrete) (0x2484)\n", ""),
            ("Failed to set value 'vulkan=vk' for option 'init_hw_device'", ""),
        ];
        for (log, want) in cases {
            assert_eq!(software_vulkan_device(log), want, "{log}");
        }
    }
}
