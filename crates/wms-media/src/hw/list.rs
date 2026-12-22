// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The video encoders this machine can use, as a module is told them (`GET /v1/system/encoders`): the software
//! encoders FFmpeg was built with and the hardware encoders whose test encode passed. Made from what the probe found
//! once, so asking costs nothing.

use std::collections::BTreeSet;

use super::probe::Probe;

/// How an encoder reaches the hardware, or that it doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderApi {
    /// NVIDIA NVENC.
    Nvenc,
    /// Intel Quick Sync.
    Qsv,
    /// VAAPI (Linux, Intel and AMD).
    Vaapi,
    /// Apple VideoToolbox.
    VideoToolbox,
    /// AMD AMF.
    Amf,
    /// Video4Linux2 memory to memory (boards).
    V4l2m2m,
    /// The processor.
    Software,
}

impl EncoderApi {
    /// The word the Module API uses.
    pub fn word(self) -> &'static str {
        match self {
            EncoderApi::Nvenc => "nvenc",
            EncoderApi::Qsv => "qsv",
            EncoderApi::Vaapi => "vaapi",
            EncoderApi::VideoToolbox => "videotoolbox",
            EncoderApi::Amf => "amf",
            EncoderApi::V4l2m2m => "v4l2m2m",
            EncoderApi::Software => "software",
        }
    }
}

/// One encoder a module may ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderInfo {
    /// FFmpeg's name for it.
    pub name: String,
    /// The codec it makes (`h264`, `hevc`, `av1`, `vp9`).
    pub codec: &'static str,
    /// How it is reached.
    pub api: EncoderApi,
    /// Whether it uses hardware.
    pub hardware: bool,
}

/// The software encoders worth offering, with their codecs.
const SOFTWARE: [(&str, &str); 5] =
    [("libx264", "h264"), ("libx265", "hevc"), ("libsvtav1", "av1"), ("libaom-av1", "av1"), ("libvpx-vp9", "vp9")];

fn api_of(vendor: &str) -> EncoderApi {
    match vendor {
        "nvidia" => EncoderApi::Nvenc,
        "intel" => EncoderApi::Qsv,
        "apple" => EncoderApi::VideoToolbox,
        "amd" => EncoderApi::Amf,
        _ => EncoderApi::Vaapi,
    }
}

/// The encoders that can be used: every software one in `compiled` (FFmpeg's `-encoders`), then each hardware one whose
/// test encode passed (none when the probe hasn't run), the hardware first among the same codec being the order they are
/// preferred.
pub fn usable_encoders(compiled: &BTreeSet<String>, probe: Option<&Probe>) -> Vec<EncoderInfo> {
    let mut out = Vec::new();
    if let Some(p) = probe {
        for s in p.status.iter().filter(|s| s.compiled && s.working) {
            out.push(EncoderInfo {
                name: s.encoder.name.to_owned(),
                codec: "h264",
                api: api_of(s.encoder.vendor),
                hardware: true,
            });
        }
    }
    for (name, codec) in SOFTWARE {
        if compiled.contains(name) {
            out.push(EncoderInfo { name: name.to_owned(), codec, api: EncoderApi::Software, hardware: false });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_comes_from_the_build_and_hardware_only_when_its_test_passed() {
        let compiled: BTreeSet<String> =
            ["libx264", "libx265", "h264_nvenc", "mpeg4"].into_iter().map(String::from).collect();
        let none = usable_encoders(&compiled, None);
        assert_eq!(none.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["libx264", "libx265"]);
        assert!(none.iter().all(|e| !e.hardware && e.api == EncoderApi::Software));
        assert_eq!(none[1].codec, "hevc");
    }

    #[tokio::test]
    async fn the_real_ffmpegs_software_encoders_are_listed() {
        let Ok(tools) = crate::Tools::locate(crate::Locate::from_env()).await else { return };
        let list = usable_encoders(&tools.encoders, None);
        for e in &list {
            assert!(tools.encoders.contains(&e.name) && !e.hardware, "{e:?}");
        }
        assert_eq!(list.iter().any(|e| e.name == "libx264"), tools.has_encoder("libx264"));
    }
}
